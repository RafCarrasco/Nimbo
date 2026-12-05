//! Confere o cliente do banco contra os emuladores locais (`npm run emulators`), com as regras de
//! verdade: login, leitura recusada e liberada, gravação, mudança feita por outra conexão,
//! mensagem grande (em pedaços), presença que some quando a conexão cai, e reconexão. Depois, a
//! administração e os grupos (presença na comunidade, quem enxerga quem, convite, fila do grupo, o que
//! quem cuida pode e o que o banco recusa, apelido e banimento).
//!
//! Os índices de categorias e canais também: cada conta descobre só o que enxerga, os códigos não
//! aparecem para quem está de fora, e trocar cargos ou níveis não derruba quem continua com acesso.
//!
//! As ordens da equipe (mover e desconectar quem está num canal): quem pode dar, quem lê, que a ordem
//! é cumprida uma vez só e apagada, e que a sessão que não obedece é removida.
//!
//! Usa contas de teste novas a cada rodada e apaga o que criou.

use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use nimbo_core::Json;
use nimbo_core::auth::{self, Session};
use nimbo_core::config::Project;
use nimbo_core::room::{Room, RoomOrder, Signal};
use nimbo_core::rtdb::{Db, DbError, Event, Status};
use serde_json::json;

type AnyError = Box<dyn std::error::Error>;
const WAIT: Duration = Duration::from_secs(8);

/// Grava direto no emulador como administrador (o emulador aceita `Bearer owner`), para fazer o
/// papel do proprietário aprovando alguém.
fn admin(method: &str, path: &str, body: &Json) -> Result<(), AnyError> {
    let project = Project::emulator();
    let url = format!(
        "http://{}/{path}.json?ns={}",
        project.db_host, project.db_namespace
    );
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let request = ureq::http::Request::builder()
        .method(method)
        .uri(&url)
        .header("Authorization", "Bearer owner")
        .header("Content-Type", "application/json")
        .body(body.to_string())?;
    let status = agent.run(request)?.status();
    if !status.is_success() {
        return Err(format!("emulador recusou {method} {path}: {status}").into());
    }
    Ok(())
}

fn watch(db: &Db, path: &str) -> Receiver<Event> {
    let (tx, rx) = channel();
    db.listen(path, move |event| drop(tx.send(event.clone())));
    rx
}

fn expect(
    rx: &Receiver<Event>,
    what: &str,
    pass: impl Fn(&Event) -> bool,
) -> Result<Event, AnyError> {
    let until = Instant::now() + WAIT;
    let mut seen = Vec::new();
    while let Ok(event) = rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
        if pass(&event) {
            return Ok(event);
        }
        seen.push(format!("{event:?}"));
    }
    Err(format!("não chegou: {what}. Chegou: {}", seen.join(" | ")).into())
}

fn account(project: &Project, name: &str) -> Result<(Session, Db), AnyError> {
    let session = auth::sign_in_google(project, &auth::dev_credential(name), "")?;
    let db = Db::connect(project);
    db.set_token(Some(session.id_token.clone()));
    Ok((session, db))
}

/// Espera uma condição ficar verdadeira, conferindo de 50 em 50 ms.
fn wait_until(what: &str, mut pass: impl FnMut() -> bool) -> Result<(), AnyError> {
    let deadline = Instant::now() + WAIT;
    while !pass() {
        if Instant::now() > deadline {
            return Err(format!("não aconteceu: {what}").into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

fn step(name: &str) {
    println!("ok  {name}");
}

pub fn run() -> Result<(), AnyError> {
    let project = Project::emulator();
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
    let (name_a, name_b) = (format!("core-a{stamp}"), format!("core-b{stamp}"));
    let (a, db_a) = account(&project, &name_a)?;
    let (b, db_b) = account(&project, &name_b)?;
    let result = checks(&project, &a, &db_a, &b, &db_b);
    for uid in [&a.uid, &b.uid] {
        for path in [
            "community/approved",
            "community/requests",
            "community/avatars",
            "rooms/geral/members",
        ] {
            let _ = admin("DELETE", &format!("{path}/{uid}"), &Json::Null);
        }
    }
    result?;
    admin_checks(&project, stamp)?;
    group_checks(&project, stamp)?;
    println!("tudo certo");
    Ok(())
}

/// O que o proprietário lê da administração (a raiz `community` inteira ninguém lê).
fn owner_view(db: &Db) -> Result<Json, AnyError> {
    let mut all = serde_json::Map::new();
    for path in [
        "approved",
        "requests",
        "roleDefs",
        "memberRoles",
        "roleMembers",
    ] {
        all.insert(path.to_owned(), db.get(&format!("community/{path}"))?);
    }
    Ok(Json::Object(all))
}

/// Administração com as regras de verdade: o que o proprietário pode, o que o administrador pode e o
/// que o banco recusa, e o que cada um enxerga de cargos (só o proprietário conhece).
fn admin_checks(project: &Project, stamp: u128) -> Result<(), AnyError> {
    use nimbo_core::admin;
    use nimbo_core::community::{Community, Level, Snapshot};

    let (owner, db_o) = account(project, &format!("core-o{stamp}"))?;
    let (moderator, db_m) = account(project, &format!("core-m{stamp}"))?;
    let (member, db_x) = account(project, &format!("core-x{stamp}"))?;
    let (newcomer, db_n) = account(project, &format!("core-n{stamp}"))?;
    let people = [&owner.uid, &moderator.uid, &member.uid, &newcomer.uid];
    for uid in &people[..3] {
        admin("PUT", &format!("community/approved/{uid}"), &json!(true))?;
    }
    admin(
        "PUT",
        &format!("community/roles/{}", owner.uid),
        &json!("owner"),
    )?;
    admin(
        "PUT",
        &format!("community/roles/{}", moderator.uid),
        &json!("admin"),
    )?;
    let result = (|| -> Result<(), AnyError> {
        let denied = |result: Result<(), DbError>, what: &str| -> Result<(), AnyError> {
            match result {
                Err(DbError::Denied) => Ok(()),
                other => Err(format!("{what} devia ser recusado, deu {other:?}").into()),
            }
        };
        // Cargos: só o proprietário cria e dá; o administrador é recusado.
        let role = admin::create_role(&db_o, "Teste", "#4cc3f5")
            .map_err(|e| format!("create_role: {e}"))?;
        admin::update_role(&db_o, &role, "Grupo de teste", "#ff7ac6")
            .map_err(|e| format!("update_role: {e}"))?;
        admin::set_member_role(&db_o, &member.uid, &role, true)
            .map_err(|e| format!("set_member_role: {e}"))?;
        denied(
            admin::set_member_role(&db_m, &moderator.uid, &role, true),
            "administrador se dar cargo",
        )?;
        denied(
            admin::set_level(&db_m, &member.uid, Level::Admin),
            "administrador promover alguém",
        )?;
        let both = owner_view(&db_o)?;
        if both["memberRoles"][&member.uid][&role] != true
            || both["roleMembers"][&role][&member.uid] != true
        {
            return Err("memberRoles e roleMembers não foram gravados juntos".into());
        }
        // O que cada um enxerga: o membro conhece o próprio cargo (o id), nunca nome nem cor.
        let seen_by_member = Community::start(&db_x, &member.uid, || {});
        let seen_by_owner = Community::start(&db_o, &owner.uid, || {});
        wait_until("o membro carrega a comunidade com o próprio cargo", || {
            let data = seen_by_member.snapshot();
            data.loaded
                && data
                    .member_roles
                    .get(&member.uid)
                    .is_some_and(|set| set.contains(&role))
        })?;
        let data = seen_by_member.snapshot();
        if !data.role_defs.is_empty()
            || data.role_color(&member.uid).is_some()
            || !data.restricted_label(Some(Level::Admin), None).is_empty()
        {
            return Err("quem não é proprietário recebeu nome, cor ou cadeado de cargo".into());
        }
        wait_until(
            "o proprietário vê o cargo com nome, cor e uma pessoa",
            || {
                let data = seen_by_owner.snapshot();
                data.role_defs
                    .get(&role)
                    .is_some_and(|def| def.name == "Grupo de teste")
                    && data.role_count(&role) == 1
                    && data.role_color(&member.uid) == Some("#ff7ac6")
            },
        )?;
        step(
            "cargos: o proprietário cria e dá; o administrador é recusado; só o proprietário vê nome e cor",
        );

        // Canais: o administrador cria, edita, muda o nível e exclui; "só o proprietário" e cargos, não.
        let channel = admin::create_channel(&db_m, &moderator.uid, "canal de teste", "", "lives")
            .map_err(|e| format!("create_channel: {e}"))?;
        let in_category = format!("community/categoryChannels/lives/{channel}");
        let in_role = format!("community/roleChannels/{role}/{channel}");
        if admin_get(&in_category)? != true {
            return Err("o canal novo não entrou no índice da categoria".into());
        }
        admin::edit_channel(&db_m, &channel, "canal editado", "descrição nova")
            .map_err(|e| format!("edit_channel: {e}"))?;
        admin::set_access(&db_m, false, &channel, Level::Admin)
            .map_err(|e| format!("set_access: {e}"))?;
        denied(
            admin::set_access(&db_m, false, &channel, Level::Owner),
            "administrador pôr 'só o proprietário'",
        )?;
        denied(
            admin::set_channel_roles(&db_m, &channel, std::slice::from_ref(&role), &[], "lives"),
            "administrador marcar cargo",
        )?;
        admin::set_access(&db_m, false, &channel, Level::Member)
            .map_err(|e| format!("set_access: {e}"))?;
        if !admin_get("community/accessRev")?.is_number() {
            return Err("mudar o nível de um canal não carimbou accessRev".into());
        }
        // Canal privado do cargo: quem tem vê; o administrador sem o cargo deixa de ver. No índice, o
        // canal passa da categoria para o cargo.
        admin::set_channel_roles(&db_o, &channel, std::slice::from_ref(&role), &[], "lives")
            .map_err(|e| format!("set_channel_roles: {e}"))?;
        if admin_get(&in_role)? != true || !admin_get(&in_category)?.is_null() {
            return Err("o canal com cargo próprio não trocou de índice".into());
        }
        if db_x.get(&format!("community/channels/{channel}"))?["name"] != "canal editado" {
            return Err("quem tem o cargo não leu o canal privado".into());
        }
        if db_m.get(&format!("community/channels/{channel}")) != Err(DbError::Denied) {
            return Err("administrador sem o cargo leu o canal privado".into());
        }
        denied(
            admin::edit_channel(&db_m, &channel, "às cegas", ""),
            "administrador editar canal que não vê",
        )?;
        if admin::edit_channel(&db_o, "geral", "Outro nome", "").is_ok() {
            return Err("canal padrão foi editado".into());
        }
        admin::set_channel_roles(&db_o, &channel, &[], std::slice::from_ref(&role), "lives")
            .map_err(|e| format!("set_channel_roles: {e}"))?;
        if admin_get(&in_category)? != true || !admin_get(&in_role)?.is_null() {
            return Err("o canal sem cargo próprio não voltou para o índice da categoria".into());
        }
        admin::delete_channel(&db_m, &channel, "lives", &[])
            .map_err(|e| format!("delete_channel: {e}"))?;
        if !db_o
            .get(&format!("community/channels/{channel}"))?
            .is_null()
            || !admin_get(&in_category)?.is_null()
        {
            return Err("canal excluído continua lá, ou ficou no índice".into());
        }
        // Categoria: o administrador só cria já presa a um grupo de que cuida (aberta, só o dono).
        match admin::create_category(&db_m, &moderator.uid, "categoria aberta", &[]) {
            Err(DbError::Denied) => {}
            other => {
                return Err(format!(
                    "administrador criar categoria aberta a todos devia ser recusado, deu {other:?}"
                )
                .into());
            }
        }
        match admin::create_category(
            &db_m,
            &moderator.uid,
            "categoria alheia",
            std::slice::from_ref(&role),
        ) {
            Err(DbError::Denied) => {}
            other => {
                return Err(format!(
                    "administrador criar categoria num grupo de que não cuida devia ser recusado, deu {other:?}"
                )
                .into());
            }
        }
        nimbo_core::group::set_manager(
            &db_o,
            &moderator.uid,
            &role,
            Some(nimbo_core::group::ManagerPerms {
                accept: true,
                members: false,
            }),
        )
        .map_err(|e| format!("set_manager: {e}"))?;
        let category = admin::create_category(
            &db_m,
            &moderator.uid,
            "categoria de teste",
            std::slice::from_ref(&role),
        )
        .map_err(|e| format!("create_category: {e}"))?;
        if db_x.get(&format!("community/categories/{category}"))?["name"] != "categoria de teste" {
            return Err("quem tem o cargo não leu a categoria do grupo".into());
        }
        // A categoria de um grupo fica só no índice do grupo, nunca na lista aberta a todos.
        let in_role = format!("community/roleCategories/{role}/{category}");
        if admin_get(&in_role)? != true
            || !admin_get(&format!("community/categoryIds/{category}"))?.is_null()
        {
            return Err("a categoria do grupo não ficou só no índice do grupo".into());
        }
        admin::rename_category(&db_m, &category, "categoria renomeada")
            .map_err(|e| format!("rename_category: {e}"))?;
        // Um canal nela, levado para a categoria padrão e de volta: o índice acompanha.
        let moved = admin::create_channel(&db_m, &moderator.uid, "canal que muda", "", &category)
            .map_err(|e| format!("create_channel: {e}"))?;
        let there = format!("community/categoryChannels/{category}/{moved}");
        let here = format!("community/categoryChannels/lives/{moved}");
        admin::move_channel(&db_m, &moved, &category, "lives", false)
            .map_err(|e| format!("move_channel: {e}"))?;
        if admin_get(&here)? != true
            || !admin_get(&there)?.is_null()
            || admin_get(&format!("community/channels/{moved}/categoryId"))? != "lives"
        {
            return Err("mover o canal não levou o índice junto".into());
        }
        admin::move_channel(&db_m, &moved, "lives", &category, false)
            .map_err(|e| format!("move_channel: {e}"))?;
        if admin_get(&there)? != true || !admin_get(&here)?.is_null() {
            return Err("mover o canal de volta não levou o índice junto".into());
        }
        admin::delete_channel(&db_m, &moved, &category, &[])
            .map_err(|e| format!("delete_channel: {e}"))?;
        admin::delete_category(&db_m, &category, std::slice::from_ref(&role))
            .map_err(|e| format!("delete_category: {e}"))?;
        if !admin_get(&in_role)?.is_null()
            || !admin_get(&format!("community/categoryChannels/{category}"))?.is_null()
            || !admin_get(&format!("community/categories/{category}"))?.is_null()
        {
            return Err("excluir a categoria deixou sobra nos índices".into());
        }
        step(
            "canais e categorias: o administrador cria, edita, move e exclui o que vê, com o índice junto; categoria nova só num grupo de que cuida; cargo e 'só o proprietário' só o dono",
        );

        // Ordens: a equipe move e desconecta quem está no canal; quem obedece é o app da pessoa.
        let order_of = |uid: &str| format!("rooms/geral/orders/{uid}");
        let seat_of = |uid: &str| format!("rooms/geral/members/{uid}");
        denied(
            admin::order_member(&db_m, "geral", &member.uid, &moderator.uid, None),
            "ordenar a quem não está no canal",
        )?;
        // Ordem que sobrou de uma sessão que caiu não vale para a entrada nova.
        admin(
            "PUT",
            &order_of(&member.uid),
            &json!({ "by": moderator.uid, "at": 1 }),
        )?;
        let enter = |db: &Db, uid: &str| {
            Room::join(db, uid, "geral", "selftest", || {})
                .map_err(|e| format!("entrar no canal: {e}"))
        };
        let seat = enter(&db_x, &member.uid)?;
        let owner_seat = enter(&db_o, &owner.uid)?;
        let moderator_seat = enter(&db_m, &moderator.uid)?;
        if !admin_get(&order_of(&member.uid))?.is_null() || seat.take_order().is_some() {
            return Err("a ordem antiga valeu para a entrada nova".into());
        }
        denied(
            admin::order_member(&db_x, "geral", &moderator.uid, &member.uid, None),
            "membro dar ordem",
        )?;
        denied(
            admin::order_member(&db_m, "geral", &owner.uid, &moderator.uid, None),
            "administrador dar ordem ao proprietário",
        )?;
        denied(
            admin::order_member(&db_m, "geral", &moderator.uid, &moderator.uid, None),
            "dar ordem a si mesmo",
        )?;
        denied(
            admin::order_member(&db_m, "geral", &member.uid, &owner.uid, None),
            "ordem em nome de outra conta",
        )?;
        denied(
            admin::order_member(&db_m, "geral", &member.uid, &moderator.uid, Some("geral")),
            "mover para o canal em que a pessoa já está",
        )?;
        denied(
            admin::order_member(
                &db_m,
                "geral",
                &member.uid,
                &moderator.uid,
                Some("canal-que-nao-existe"),
            ),
            "mover para um canal que não existe",
        )?;
        // Mover: a ordem chega só a quem foi movido, uma vez, e some do banco.
        admin::order_member(
            &db_m,
            "geral",
            &member.uid,
            &moderator.uid,
            Some("competitivo"),
        )
        .map_err(|e| format!("order_member: {e}"))?;
        let mut got = None;
        wait_until("a ordem de mover chega a quem foi movido", || {
            got = got.take().or_else(|| seat.take_order());
            got.is_some()
        })?;
        let wanted = RoomOrder {
            by: moderator.uid.clone(),
            to: Some("competitivo".to_owned()),
        };
        if got.as_ref() != Some(&wanted) {
            return Err(format!("a ordem de mover chegou errada: {got:?}").into());
        }
        wait_until("a ordem cumprida some do banco", || {
            admin_get(&order_of(&member.uid)).is_ok_and(|order| order.is_null())
        })?;
        if seat.take_order().is_some()
            || owner_seat.take_order().is_some()
            || moderator_seat.take_order().is_some()
        {
            return Err("a ordem chegou duas vezes, ou a quem não era o destino".into());
        }
        // Só a própria conta lê a ordem dela: nem a equipe que a deu.
        for (db, who) in [(&db_m, "o administrador"), (&db_o, "o proprietário")] {
            if !matches!(db.get(&order_of(&member.uid)), Err(DbError::Denied)) {
                return Err(format!("{who} leu a ordem de outra pessoa").into());
            }
        }
        db_x.get(&order_of(&member.uid))
            .map_err(|e| format!("ler a própria ordem: {e}"))?;
        // Desconectar: o app que obedece sai sozinho e a sessão dele não é mexida.
        let (db, target, by) = (db_m.clone(), member.uid.clone(), moderator.uid.clone());
        let asked =
            std::thread::spawn(move || admin::disconnect_member(&db, "geral", &target, &by));
        let mut got = None;
        wait_until("a ordem de sair chega", || {
            got = got.take().or_else(|| seat.take_order());
            got.is_some()
        })?;
        if got.is_some_and(|order| order.to.is_some() || order.by != moderator.uid) {
            return Err("a ordem de sair chegou com destino, ou de outra pessoa".into());
        }
        seat.leave();
        asked
            .join()
            .map_err(|_| "desconectar: a thread caiu")?
            .map_err(|e| format!("disconnect_member: {e}"))?;
        if !admin_get(&seat_of(&member.uid))?.is_null()
            || !admin_get(&order_of(&member.uid))?.is_null()
        {
            return Err("desconectar deixou a sessão ou a ordem para trás".into());
        }
        // Sessão que não obedece (travada, ou app que ainda não conhece as ordens): é removida.
        admin(
            "PUT",
            &seat_of(&member.uid),
            &json!({ "joinedAt": 1, "app": "antigo" }),
        )?;
        admin::disconnect_member(&db_m, "geral", &member.uid, &moderator.uid)
            .map_err(|e| format!("disconnect_member (sessão travada): {e}"))?;
        if !admin_get(&seat_of(&member.uid))?.is_null()
            || !admin_get(&order_of(&member.uid))?.is_null()
        {
            return Err("a sessão que não obedeceu continuou no canal, ou a ordem ficou".into());
        }
        owner_seat.leave();
        moderator_seat.leave();
        step(
            "ordens: a equipe move e desconecta quem está no canal, nunca o proprietário; só a própria conta lê e cumpre a ordem dela, uma vez; sessão que não obedece é removida",
        );

        // Emoji e ordem: a equipe escolhe o emoji e arrasta o que enxerga; nos lugares que vêm com o
        // Nimbo, só o proprietário. Arrastar grava só o que foi arrastado.
        let seen_by_moderator = Community::start(&db_m, &moderator.uid, || {});
        let open = |name: &str| {
            admin::create_category(&db_o, &owner.uid, name, &[])
                .map_err(|e| format!("create_category: {e}"))
        };
        let first = open("ordem um")?;
        let second = open("ordem dois")?;
        let grouped = admin::create_category(
            &db_o,
            &owner.uid,
            "ordem do grupo",
            std::slice::from_ref(&role),
        )
        .map_err(|e| format!("create_category: {e}"))?;
        let mut made = Vec::new();
        for name in ["canal um", "canal dois", "canal três"] {
            made.push(
                admin::create_channel(&db_m, &moderator.uid, name, "", &first)
                    .map_err(|e| format!("create_channel: {e}"))?,
            );
        }
        admin::set_icon(&db_m, false, &made[0], "🎮").map_err(|e| format!("set_icon: {e}"))?;
        admin::set_icon(&db_m, true, &first, "🏆").map_err(|e| format!("set_icon: {e}"))?;
        denied(
            admin::set_icon(&db_x, false, &made[0], "🔥"),
            "membro escolher o emoji de um canal",
        )?;
        denied(
            admin::set_icon(&db_x, true, &first, "🔥"),
            "membro escolher o emoji de uma categoria",
        )?;
        denied(
            admin::set_icon(&db_m, false, "geral", "🔥"),
            "administrador escolher o emoji de um canal padrão",
        )?;
        denied(
            admin::set_icon(&db_m, true, "lives", "🔥"),
            "administrador escolher o emoji da categoria padrão",
        )?;
        admin::set_icon(&db_o, false, "geral", "⭐").map_err(|e| format!("set_icon: {e}"))?;
        admin::set_icon(&db_o, true, "lives", "🏠").map_err(|e| format!("set_icon: {e}"))?;
        if admin::set_icon(&db_o, false, &made[0], &"🎮".repeat(9)).is_ok() {
            return Err("o app aceitou um emoji comprido demais".into());
        }
        denied(
            db_o.set(
                &format!("community/channels/{}/icon", made[0]),
                json!("12345678901234567"),
            ),
            "emoji com mais de 16 unidades",
        )?;
        denied(
            db_o.set("community/systemIcons/outro", json!("⭐")),
            "emoji de um lugar fixo que não existe",
        )?;
        let shows = |data: &Snapshot, channel: &str, geral: &str, lives: &str| {
            let of_channel = |id: &str| data.channels.get(id).map(|item| item.icon.as_str());
            let of_category = |id: &str| data.categories.get(id).map(|item| item.icon.as_str());
            of_channel(&made[0]) == Some(channel)
                && of_category(&first) == Some("🏆")
                && of_channel("geral") == Some(geral)
                && of_category("lives") == Some(lives)
        };
        wait_until(
            "o membro vê os emojis do canal, da categoria e dos lugares fixos",
            || shows(&seen_by_member.snapshot(), "🎮", "⭐", "🏠"),
        )?;
        admin::set_icon(&db_m, false, &made[0], "").map_err(|e| format!("set_icon: {e}"))?;
        admin::set_icon(&db_o, false, "geral", "").map_err(|e| format!("set_icon: {e}"))?;
        admin::set_icon(&db_o, true, "lives", "").map_err(|e| format!("set_icon: {e}"))?;
        wait_until("os emojis tirados somem para o membro", || {
            shows(&seen_by_member.snapshot(), "", "", "")
        })?;
        if !admin_get("community/systemIcons")?.is_null() {
            return Err("tirar o emoji dos lugares fixos deixou sobra".into());
        }

        // Ordem dos canais: o que cada conta vê, na ordem da barra.
        let slots_in = |data: &Snapshot, category: &str| -> Vec<(String, f64)> {
            data.ordered_channels()
                .into_iter()
                .filter(|(_, channel)| channel.category_id == category)
                .map(|(id, channel)| (id.clone(), channel.slot()))
                .collect()
        };
        let neighbours = |category: &str, dragged: &str| -> Vec<(String, f64)> {
            slots_in(&seen_by_moderator.snapshot(), category)
                .into_iter()
                .filter(|(id, _)| id != dragged)
                .collect()
        };
        let everyone_sees = |category: &str, want: &[&String]| {
            [&seen_by_member, &seen_by_owner, &seen_by_moderator]
                .iter()
                .all(|seen| {
                    slots_in(&seen.snapshot(), category)
                        .iter()
                        .map(|(id, _)| id)
                        .eq(want.iter().copied())
                })
        };
        let position_of = |id: &str| admin_get(&format!("community/channels/{id}/order"));
        wait_until(
            "todos veem os três canais na ordem em que nasceram",
            || everyone_sees(&first, &[&made[0], &made[1], &made[2]]),
        )?;
        // O terceiro para o começo: só ele ganha posição.
        let others = neighbours(&first, &made[2]);
        denied(
            admin::place_channel(&db_x, &made[2], &first, &others, 0, Some((&first, false))),
            "membro arrastar canal",
        )?;
        admin::place_channel(&db_m, &made[2], &first, &others, 0, Some((&first, false)))
            .map_err(|e| format!("place_channel: {e}"))?;
        if position_of(&made[2])?.as_f64() != Some(others[0].1 - 1000.0)
            || !position_of(&made[0])?.is_null()
            || !position_of(&made[1])?.is_null()
        {
            return Err("arrastar para o começo não gravou só o canal arrastado".into());
        }
        wait_until("todos veem o terceiro canal em cima", || {
            everyone_sees(&first, &[&made[2], &made[0], &made[1]])
        })?;
        // O segundo para o meio: fica entre os dois vizinhos.
        let others = neighbours(&first, &made[1]);
        admin::place_channel(&db_m, &made[1], &first, &others, 1, Some((&first, false)))
            .map_err(|e| format!("place_channel: {e}"))?;
        if position_of(&made[1])?.as_f64() != Some((others[0].1 + others[1].1) / 2.0) {
            return Err("arrastar para o meio não pôs o canal entre os vizinhos".into());
        }
        wait_until("todos veem o segundo canal no meio", || {
            everyone_sees(&first, &[&made[2], &made[1], &made[0]])
        })?;
        // Sem espaço entre os vizinhos (posições iguais), a categoria inteira é renumerada.
        for id in [&made[2], &made[1]] {
            admin("PUT", &format!("community/channels/{id}/order"), &json!(5))?;
        }
        wait_until("a equipe vê os dois canais na mesma posição", || {
            let data = seen_by_moderator.snapshot();
            [&made[2], &made[1]].iter().all(|id| {
                data.channels
                    .get(*id)
                    .is_some_and(|item| item.order == Some(5.0))
            })
        })?;
        let others = neighbours(&first, &made[0]);
        admin::place_channel(&db_m, &made[0], &first, &others, 1, Some((&first, false)))
            .map_err(|e| format!("place_channel: {e}"))?;
        for (id, slot) in [
            (&others[0].0, 1000.0),
            (&made[0], 2000.0),
            (&others[1].0, 3000.0),
        ] {
            if position_of(id)?.as_f64() != Some(slot) {
                return Err("sem espaço entre os vizinhos, os canais não foram renumerados".into());
            }
        }
        // Soltar em outra categoria: muda de categoria, com o índice junto, e ganha posição nela.
        admin::place_channel(&db_m, &made[0], &second, &[], 0, Some((&first, false)))
            .map_err(|e| format!("place_channel: {e}"))?;
        if admin_get(&format!("community/channels/{}/categoryId", made[0]))? != second.as_str()
            || admin_get(&format!("community/categoryChannels/{second}/{}", made[0]))? != true
            || !admin_get(&format!("community/categoryChannels/{first}/{}", made[0]))?.is_null()
            || position_of(&made[0])?.as_f64() != Some(1000.0)
        {
            return Err(
                "soltar o canal em outra categoria não levou categoria, índice e posição".into(),
            );
        }
        if admin::place_channel(&db_o, "geral", "lives", &[], 0, None).is_ok() {
            return Err("um canal padrão foi arrastado".into());
        }
        wait_until("o membro vê o canal na outra categoria", || {
            everyone_sees(&second, &[&made[0]])
        })?;

        // Ordem das categorias: a aberta leva a posição também no índice; a de um grupo, nunca.
        let categories_of = |data: &Snapshot| -> Vec<(String, f64)> {
            data.ordered_categories()
                .into_iter()
                .filter(|(id, _)| [&first, &second, &grouped].contains(id))
                .map(|(id, category)| (id.clone(), category.order))
                .collect()
        };
        let others_of = |dragged: &str| -> Vec<(String, f64)> {
            categories_of(&seen_by_moderator.snapshot())
                .into_iter()
                .filter(|(id, _)| id != dragged)
                .collect()
        };
        let category_order = |id: &str| admin_get(&format!("community/categories/{id}/order"));
        let in_index = |id: &str| admin_get(&format!("community/categoryIds/{id}"));
        wait_until(
            "a equipe vê as três categorias na ordem em que nasceram",
            || {
                categories_of(&seen_by_moderator.snapshot())
                    .iter()
                    .map(|(id, _)| id)
                    .eq([&first, &second, &grouped])
            },
        )?;
        let others = others_of(&grouped);
        let known = seen_by_moderator.snapshot().category_roles;
        denied(
            admin::place_category(&db_x, &grouped, &others, 0, &known),
            "membro arrastar categoria",
        )?;
        admin::place_category(&db_m, &grouped, &others, 0, &known)
            .map_err(|e| format!("place_category (do grupo): {e}"))?;
        if category_order(&grouped)?.as_f64() != Some(others[0].1 - 1000.0)
            || !in_index(&grouped)?.is_null()
        {
            return Err("a categoria do grupo não foi para cima, ou entrou na lista aberta".into());
        }
        // Quem esquece que a categoria é de um grupo é recusado pelo servidor: ela não vaza no índice.
        denied(
            admin::place_category(&db_o, &grouped, &others, 0, &Default::default()),
            "pôr a categoria de um grupo na lista aberta",
        )?;
        wait_until("a equipe vê a categoria do grupo em cima", || {
            categories_of(&seen_by_moderator.snapshot())
                .iter()
                .map(|(id, _)| id)
                .eq([&grouped, &first, &second])
        })?;
        let others = others_of(&second);
        admin::place_category(&db_m, &second, &others, 1, &known)
            .map_err(|e| format!("place_category (aberta): {e}"))?;
        let middle = (others[0].1 + others[1].1) / 2.0;
        if category_order(&second)?.as_f64() != Some(middle)
            || in_index(&second)?.as_f64() != Some(middle)
            || in_index(&first)?.as_f64() != category_order(&first)?.as_f64()
        {
            return Err("a categoria aberta não levou a posição nova para o índice".into());
        }
        if admin::place_category(&db_o, "lives", &others, 0, &known).is_ok() {
            return Err("a categoria padrão foi arrastada".into());
        }
        wait_until("o membro vê as categorias abertas na ordem nova", || {
            categories_of(&seen_by_member.snapshot())
                .iter()
                .map(|(id, _)| id)
                .eq([&grouped, &second, &first])
        })?;
        drop(seen_by_moderator);
        admin::delete_channel(&db_o, &made[0], &second, &[])
            .map_err(|e| format!("delete_channel: {e}"))?;
        for id in &made[1..] {
            admin::delete_channel(&db_o, id, &first, &[])
                .map_err(|e| format!("delete_channel: {e}"))?;
        }
        for id in [&first, &second] {
            admin::delete_category(&db_o, id, &[]).map_err(|e| format!("delete_category: {e}"))?;
        }
        admin::delete_category(&db_o, &grouped, std::slice::from_ref(&role))
            .map_err(|e| format!("delete_category: {e}"))?;
        step(
            "emoji e ordem: a equipe escolhe o emoji e arrasta o que enxerga, nunca os lugares que vêm com o Nimbo (esses, só o proprietário); arrastar grava só o que foi arrastado, e a categoria de um grupo não entra na lista aberta",
        );

        // Aprovação já num cargo, revogação, sessão abandonada e exclusão do cargo.
        admin(
            "PUT",
            &format!("community/requests/{}", newcomer.uid),
            &json!({ "email": newcomer.email, "createdAt": 1 }),
        )?;
        denied(
            admin::approve_member(&db_m, &newcomer.uid, &[], ""),
            "administrador aprovar",
        )?;
        admin::approve_member(&db_o, &newcomer.uid, std::slice::from_ref(&role), "")
            .map_err(|e| format!("approve_member: {e}"))?;
        let state = owner_view(&db_o)?;
        if state["approved"][&newcomer.uid] != true
            || state["memberRoles"][&newcomer.uid][&role] != true
            || !state["requests"][&newcomer.uid].is_null()
        {
            return Err(
                format!("aprovação incompleta: {}", state["approved"][&newcomer.uid]).into(),
            );
        }
        admin::revoke_member(
            &db_o,
            &newcomer.uid,
            &std::collections::BTreeSet::from([role.clone()]),
        )
        .map_err(|e| format!("revoke_member: {e}"))?;
        let state = owner_view(&db_o)?;
        if !state["approved"][&newcomer.uid].is_null()
            || !state["roleMembers"][&role][&newcomer.uid].is_null()
        {
            return Err("revogar não tirou aprovação e cargo".into());
        }
        admin(
            "PUT",
            "rooms/geral/members/sessao-abandonada",
            &json!({ "joinedAt": 1, "app": "navegador" }),
        )?;
        admin::remove_room_session(&db_m, "geral", "sessao-abandonada")
            .map_err(|e| format!("remove_room_session: {e}"))?;
        let data = seen_by_owner.snapshot();
        admin::delete_role(&db_o, &role, &role_use(&data))
            .map_err(|e| format!("delete_role: {e}"))?;
        let state = owner_view(&db_o)?;
        if !state["roleDefs"][&role].is_null()
            || !state["memberRoles"][&member.uid][&role].is_null()
        {
            return Err("excluir o cargo deixou sobras".into());
        }
        drop((seen_by_member, seen_by_owner));
        step("aprovar já no cargo, revogar, limpar sessão abandonada e excluir cargo sem sobras");
        Ok(())
    })();
    for uid in people {
        for path in [
            "community/approved",
            "community/requests",
            "community/roles",
            "community/memberRoles",
            "community/managers",
        ] {
            let _ = admin("DELETE", &format!("{path}/{uid}"), &Json::Null);
        }
    }
    for db in [db_o, db_m, db_x, db_n] {
        db.close();
    }
    result
}

/// O que excluir um cargo precisa saber, tirado do que o proprietário lê.
fn role_use(data: &nimbo_core::community::Snapshot) -> nimbo_core::admin::RoleUse<'_> {
    nimbo_core::admin::RoleUse {
        member_roles: &data.member_roles,
        category_roles: &data.category_roles,
        channel_roles: &data.channel_roles,
        managers: &data.managers,
        categories: &data.categories,
        channels: &data.channels,
    }
}

/// Lê direto do emulador como administrador (sem passar pelas regras), para conferir o que ficou.
fn admin_get(path: &str) -> Result<Json, AnyError> {
    let project = Project::emulator();
    let url = format!(
        "http://{}/{path}.json?ns={}",
        project.db_host, project.db_namespace
    );
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let request = ureq::http::Request::builder()
        .method("GET")
        .uri(&url)
        .header("Authorization", "Bearer owner")
        .body(())?;
    let mut response = agent.run(request)?;
    Ok(response.body_mut().read_json()?)
}

/// Pessoas e grupos com as regras de verdade. Seis contas: o proprietário, quem cuida do grupo A, um
/// membro do grupo A, alguém só do grupo B, uma convidada (entra pelo convite do grupo A) e uma pessoa
/// que tem o pedido recusado.
fn group_checks(project: &Project, stamp: u128) -> Result<(), AnyError> {
    use std::cell::RefCell;
    use std::collections::BTreeSet;

    use std::sync::atomic::{AtomicBool, Ordering};

    use nimbo_core::admin;
    use nimbo_core::community::{Community, Level};
    use nimbo_core::group::{self, GroupWatch, ManagerPerms};
    use nimbo_core::presence::{self, AutoIdle, PersonStatus, Presence};

    let member_name = format!("grp-x{stamp}");
    let (owner, db_o) = account(project, &format!("grp-o{stamp}"))?;
    let (keeper, db_g) = account(project, &format!("grp-g{stamp}"))?;
    let (member, db_x) = account(project, &member_name)?;
    let (other, db_z) = account(project, &format!("grp-z{stamp}"))?;
    let (guest, db_n) = account(project, &format!("grp-n{stamp}"))?;
    let (refused, db_r) = account(project, &format!("grp-r{stamp}"))?;
    let named = [
        (&owner, "Dono"),
        (&keeper, "Guardiã"),
        (&member, "Membro"),
        (&other, "Outro"),
        (&guest, "Convidada"),
        (&refused, "Recusada"),
    ];
    for (person, name) in named {
        admin(
            "PUT",
            &format!("community/profiles/{}", person.uid),
            &json!({ "displayName": name, "createdAt": 1, "updatedAt": 1 }),
        )?;
    }
    for person in [&owner, &keeper, &member, &other] {
        admin(
            "PUT",
            &format!("community/approved/{}", person.uid),
            &json!(true),
        )?;
    }
    admin(
        "PUT",
        &format!("community/roles/{}", owner.uid),
        &json!("owner"),
    )?;
    // O que a rodada criou, para apagar no fim mesmo se algo falhar no meio.
    let made_roles: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let made_invites: RefCell<Vec<String>> = RefCell::new(Vec::new());
    // Categorias e canais criados (ids).
    let made_places: RefCell<Vec<String>> = RefCell::new(Vec::new());

    let result = (|| -> Result<(), AnyError> {
        let denied = |result: Result<(), DbError>, what: &str| -> Result<(), AnyError> {
            match result {
                Err(DbError::Denied) => Ok(()),
                other => Err(format!("{what} devia ser recusado, deu {other:?}").into()),
            }
        };
        let unreadable = |db: &Db, path: String, what: &str| -> Result<(), AnyError> {
            match db.get(&path) {
                Err(DbError::Denied) => Ok(()),
                other => Err(format!("{what} devia ser recusado, deu {other:?}").into()),
            }
        };
        let set = |people: &[&Session]| -> BTreeSet<String> {
            people.iter().map(|p| p.uid.clone()).collect()
        };
        let both = ManagerPerms {
            accept: true,
            members: true,
        };

        // Dois grupos: A (o da convidada) e B (o de fora). Só o proprietário escolhe quem cuida.
        let group_a = admin::create_role(&db_o, "Grupo A", "#4cc3f5")
            .map_err(|e| format!("create_role: {e}"))?;
        made_roles.borrow_mut().push(group_a.clone());
        let group_b = admin::create_role(&db_o, "Grupo B", "#ff7ac6")
            .map_err(|e| format!("create_role: {e}"))?;
        made_roles.borrow_mut().push(group_b.clone());
        admin::set_member_role(&db_o, &member.uid, &group_a, true)
            .map_err(|e| format!("set_member_role: {e}"))?;
        admin::set_member_role(&db_o, &other.uid, &group_b, true)
            .map_err(|e| format!("set_member_role: {e}"))?;
        denied(
            group::set_manager(&db_g, &keeper.uid, &group_a, Some(both)),
            "alguém se nomear para cuidar de um grupo",
        )?;
        group::set_manager(&db_o, &keeper.uid, &group_a, Some(both))
            .map_err(|e| format!("set_manager: {e}"))?;
        if admin_get(&format!("community/managers/{}/{group_a}", keeper.uid))?
            != json!({ "accept": true, "members": true })
            || admin_get(&format!("community/roleMembers/{group_a}/{}", keeper.uid))? != true
        {
            return Err("quem cuida do grupo não ficou gravado, ou ficou fora do grupo".into());
        }
        step("grupos: só o proprietário escolhe quem cuida, e quem cuida entra no grupo");

        // Presença: só conta aprovada marca, e só a própria; some com a conexão, com a hora da saída.
        denied(
            db_n.set(
                &format!("community/presence/{}/sessions/teste", guest.uid),
                json!(true),
            ),
            "conta não aprovada marcar presença",
        )?;
        denied(
            db_x.set(
                &format!("community/presence/{}/sessions/teste", keeper.uid),
                json!(true),
            ),
            "marcar presença por outra conta",
        )?;
        let seen_by_owner = Community::start(&db_o, &owner.uid, || {});
        let seen_by_keeper = Community::start(&db_g, &keeper.uid, || {});
        let online = |view: &Community, uid: &str| {
            view.snapshot()
                .presence_of
                .get(uid)
                .is_some_and(|presence| presence.online)
        };
        let (_, db_p) = account(project, &member_name)?;
        let presence = Presence::start(&db_p, &member.uid);
        let sid = presence.session().to_owned();
        wait_until("o proprietário vê o membro online", || {
            online(&seen_by_owner, &member.uid)
        })?;
        wait_until("quem cuida do grupo vê o membro online", || {
            online(&seen_by_keeper, &member.uid)
        })?;
        let marks = watch(&db_o, &format!("community/presence/{}", member.uid));
        expect(
            &marks,
            "a marca da sessão e a última vez",
            |e| matches!(e, Event::Value(v) if v["sessions"][&sid] == true && v["seen"].is_number()),
        )?;
        db_p.debug_drop_connection();
        expect(
            &marks,
            "a marca some quando a conexão cai",
            |e| matches!(e, Event::Value(v) if v["sessions"].is_null() && v["seen"].is_number()),
        )?;
        expect(
            &marks,
            "a marca volta quando a conexão volta",
            |e| matches!(e, Event::Value(v) if v["sessions"][&sid] == true),
        )?;
        db_p.close();
        let left = expect(
            &marks,
            "a marca some ao fechar o app",
            |e| matches!(e, Event::Value(v) if v["sessions"].is_null()),
        )?;
        let Event::Value(left) = left else {
            return Err("presença sem valor".into());
        };
        let late = (db_o.server_now_ms() as f64 - left["seen"].as_f64().unwrap_or(0.0)).abs();
        if late > 5_000.0 {
            return Err(
                format!("a última vez online ficou {late} ms fora da hora do servidor").into(),
            );
        }
        wait_until(
            "quem cuida do grupo vê o membro offline, com a última vez",
            || {
                seen_by_keeper
                    .snapshot()
                    .presence_of
                    .get(&member.uid)
                    .is_some_and(|p| !p.online && p.seen > 0.0)
            },
        )?;
        // Sair da conta com a conexão aberta: para de marcar, e uma queda depois não marca de novo.
        let presence = Presence::start(&db_x, &member.uid);
        wait_until("o membro volta a ficar online", || {
            online(&seen_by_keeper, &member.uid)
        })?;
        presence.stop();
        wait_until("parar tira a marca", || {
            !online(&seen_by_keeper, &member.uid)
        })?;
        db_x.debug_drop_connection();
        wait_until("a conexão do membro volta", || {
            db_x.get(&format!("community/approved/{}", member.uid))
                .is_ok()
        })?;
        std::thread::sleep(Duration::from_millis(400));
        if !admin_get(&format!("community/presence/{}/sessions", member.uid))?.is_null() {
            return Err("a presença parada voltou a marcar depois da reconexão".into());
        }
        drop(presence);
        step(
            "presença: só conta aprovada marca; some na queda e ao fechar, com a última vez; volta na reconexão",
        );

        // Status: a escolha fica em `prefs`, que só a própria conta lê e grava; ausente e não perturbe
        // viram a marca pública na presença, gravada junto.
        let prefs = format!("community/prefs/{}/status", member.uid);
        let mark = format!("community/presence/{}/status", member.uid);
        let seen = format!("community/presence/{}/seen", member.uid);
        denied(
            db_n.set(
                &format!("community/prefs/{}/status", guest.uid),
                json!("idle"),
            ),
            "conta não aprovada escolher status",
        )?;
        denied(
            db_g.set(&prefs, json!("idle")),
            "escolher o status de outra conta",
        )?;
        denied(
            db_g.set(&mark, json!("idle")),
            "pôr a marca de ausente em outra conta",
        )?;
        denied(
            db_x.set(&mark, json!("invisible")),
            "marca pública de invisível",
        )?;
        denied(db_x.set(&prefs, json!("ocupado")), "status que não existe")?;
        unreadable(
            &db_g,
            prefs.clone(),
            "ler o status que outra conta escolheu",
        )?;
        unreadable(
            &db_o,
            prefs.clone(),
            "o proprietário ler o status que outra conta escolheu",
        )?;
        let seen_by_member = Community::start(&db_x, &member.uid, || {});
        let own_status = |status: PersonStatus| {
            let view = &seen_by_member;
            move || view.snapshot().own_status == Some(status)
        };
        let shown_to_keeper = |pass: &dyn Fn(&nimbo_core::community::Person) -> bool| {
            seen_by_keeper
                .snapshot()
                .people()
                .iter()
                .any(|person| person.id == member.uid && pass(person))
        };
        wait_until(
            "a escolha chega antes de marcar (nada gravado é online)",
            own_status(PersonStatus::Online),
        )?;
        let presence = Presence::start(&db_x, &member.uid);
        wait_until("o membro fica online, sem marca", || {
            shown_to_keeper(&|p| p.online && p.status.is_none())
        })?;
        presence::set_status(&db_x, &member.uid, PersonStatus::Idle)
            .map_err(|e| format!("set_status: {e}"))?;
        if admin_get(&prefs)? != "idle" || admin_get(&mark)? != "idle" {
            return Err("ausente não gravou a escolha e a marca pública juntas".into());
        }
        wait_until("quem divide o grupo vê a marca de ausente", || {
            shown_to_keeper(&|p| p.online && p.status == Some(PersonStatus::Idle))
        })?;
        wait_until(
            "a própria conta recebe a escolha",
            own_status(PersonStatus::Idle),
        )?;
        presence::set_status(&db_x, &member.uid, PersonStatus::Dnd)
            .map_err(|e| format!("set_status: {e}"))?;
        wait_until("a marca troca para não perturbe", || {
            shown_to_keeper(&|p| p.online && p.status == Some(PersonStatus::Dnd))
        })?;

        // Invisível: só a escolha muda (a marca pública fica como estava, igual a fechar o Nimbo) e
        // quem segura a presença para de marcar, como o app faz ao receber a escolha.
        presence::set_status(&db_x, &member.uid, PersonStatus::Invisible)
            .map_err(|e| format!("set_status: {e}"))?;
        if admin_get(&prefs)? != "invisible" || admin_get(&mark)? != "dnd" {
            return Err("invisível mexeu na marca pública, ou não gravou a escolha".into());
        }
        wait_until(
            "a própria conta recebe invisível",
            own_status(PersonStatus::Invisible),
        )?;
        presence.stop();
        wait_until(
            "para os outros, invisível é offline com a última vez, sem marca",
            || shown_to_keeper(&|p| !p.online && p.seen > 0.0 && p.status.is_none()),
        )?;
        let me_hidden = seen_by_member
            .snapshot()
            .people()
            .iter()
            .any(|p| p.id == member.uid && !p.online && p.invisible);
        if !me_hidden {
            return Err("a conta invisível não se viu offline".into());
        }
        // Invisível de verdade: dentro de um canal a pessoa aparece no canal, para quem vê o canal,
        // e continua offline na barra de pessoas, sem "em <canal>".
        let in_geral = |view: &Community| {
            view.snapshot()
                .presence
                .get("geral")
                .is_some_and(|room| room.members.contains(&member.uid))
        };
        admin(
            "PUT",
            &format!("rooms/geral/members/{}", member.uid),
            &json!({ "joinedAt": 1, "app": "teste" }),
        )?;
        wait_until(
            "quem vê o canal vê nele o membro invisível, que continua offline na barra de pessoas",
            || {
                in_geral(&seen_by_keeper)
                    && shown_to_keeper(&|p| {
                        !p.online
                            && p.channel.is_none()
                            && !p.live
                            && p.room.as_deref() == Some("geral")
                    })
            },
        )?;
        wait_until(
            "o membro invisível não se vê online por estar num canal",
            || {
                in_geral(&seen_by_member)
                    && seen_by_member.snapshot().people().iter().any(|p| {
                        p.id == member.uid && !p.online && p.invisible && p.channel.is_none()
                    })
            },
        )?;
        admin(
            "DELETE",
            &format!("rooms/geral/members/{}", member.uid),
            &Json::Null,
        )?;
        wait_until("o membro invisível sai do canal", || {
            !in_geral(&seen_by_keeper)
        })?;
        // Fechar o Nimbo invisível não regrava a última vez: o combinado para a queda foi desfeito.
        let seen_before = admin_get(&seen)?;
        std::thread::sleep(Duration::from_millis(1200));
        db_x.debug_drop_connection();
        wait_until("a conexão do membro invisível volta", || {
            db_x.get(&format!("community/approved/{}", member.uid))
                .is_ok()
        })?;
        std::thread::sleep(Duration::from_millis(400));
        if admin_get(&seen)? != seen_before {
            return Err("a última vez foi regravada na queda de quem estava invisível".into());
        }
        if !admin_get(&format!("community/presence/{}/sessions", member.uid))?.is_null() {
            return Err("quem está invisível ficou com sessão marcada".into());
        }
        // Voltar a online apaga a escolha e a marca, e a presença volta a ser marcada.
        presence::set_status(&db_x, &member.uid, PersonStatus::Online)
            .map_err(|e| format!("set_status: {e}"))?;
        if !admin_get(&prefs)?.is_null() || !admin_get(&mark)?.is_null() {
            return Err("voltar a online deixou a escolha ou a marca gravada".into());
        }
        wait_until(
            "a própria conta volta a online",
            own_status(PersonStatus::Online),
        )?;
        let presence = Presence::start(&db_x, &member.uid);
        wait_until("o membro volta a aparecer online, sem marca", || {
            shown_to_keeper(&|p| p.online && p.status.is_none())
        })?;
        presence.stop();
        drop(presence);
        step(
            "status: só a própria conta escolhe e lê; ausente e não perturbe viram marca pública; invisível tira a sessão e não regrava a última vez",
        );

        // Ausente automático: quem está online e para de mexer ganha a marca de ausente, e perde ao
        // voltar. A escolha da pessoa continua "online".
        let presence = Presence::start(&db_x, &member.uid);
        let still = std::sync::Arc::new(AtomicBool::new(false));
        let source = std::sync::Arc::clone(&still);
        let auto = AutoIdle::start(&db_x, &member.uid, Duration::from_millis(300), move || {
            if source.load(Ordering::Relaxed) {
                Duration::from_secs(3600)
            } else {
                Duration::ZERO
            }
        });
        let pause = || std::thread::sleep(Duration::from_millis(900));
        let unmarked = || admin_get(&mark).is_ok_and(|value| value.is_null());
        pause();
        if !unmarked() {
            return Err("quem está mexendo foi marcado como ausente".into());
        }
        still.store(true, Ordering::Relaxed);
        wait_until(
            "quem para de mexer aparece como ausente para o grupo",
            || shown_to_keeper(&|p| p.online && p.status == Some(PersonStatus::Idle)),
        )?;
        if !admin_get(&prefs)?.is_null() {
            return Err("o ausente automático mexeu na escolha da pessoa".into());
        }
        still.store(false, Ordering::Relaxed);
        wait_until("quem volta a mexer deixa de aparecer ausente", || {
            shown_to_keeper(&|p| p.online && p.status.is_none())
        })?;
        // Transmitindo, ou com o ausente automático desligado, ninguém é marcado.
        auto.set(true, true);
        still.store(true, Ordering::Relaxed);
        pause();
        auto.set(false, false);
        pause();
        if !unmarked() {
            return Err(
                "marcou ausente quem transmitia, ou com o ausente automático desligado".into(),
            );
        }
        // Ligar de novo marca; desligar com a marca posta tira.
        auto.set(true, false);
        wait_until("ligado de novo, quem está parado é marcado", || {
            admin_get(&mark).is_ok_and(|value| value == "idle")
        })?;
        auto.set(false, false);
        wait_until("desligar tira a marca que ele pôs", unmarked)?;
        // Marca de ausente que ficou de outro lugar (outro aparelho parado, sessão que fechou ausente),
        // com a pessoa mexendo aqui: desfeita depois de um instante.
        still.store(false, Ordering::Relaxed);
        auto.set(true, false);
        pause();
        admin("PUT", &mark, &json!("idle"))?;
        wait_until("a marca que ficou de outro lugar é desfeita", unmarked)?;
        // "Não perturbe" não é do ausente automático: fica como está.
        admin("PUT", &mark, &json!("dnd"))?;
        std::thread::sleep(Duration::from_millis(2200));
        if admin_get(&mark)? != "dnd" {
            return Err("o ausente automático mexeu numa marca de não perturbe".into());
        }
        admin("DELETE", &mark, &Json::Null)?;
        // Depois de largado, não grava mais nada.
        drop(auto);
        still.store(true, Ordering::Relaxed);
        pause();
        if !unmarked() {
            return Err("o ausente automático gravou depois de largado".into());
        }
        if db_g.set(&mark, json!("idle")) != Err(DbError::Denied) {
            return Err("outra conta gravou a marca de ausente de alguém".into());
        }
        presence.stop();
        drop(presence);
        step(
            "ausente automático: quem para de mexer vira ausente e volta ao mexer, sem mudar a escolha; não marca transmitindo nem desligado; desfaz a marca que ficou de outro lugar",
        );

        // Perfil: nome, cor do cartão, "sobre mim" e status personalizado. Só a própria conta grava;
        // quem já lia o perfil recebe tudo junto.
        use nimbo_core::community::CustomStatus;
        use nimbo_core::profile;
        let own_profile = format!("community/profiles/{}", member.uid);
        let created = admin_get(&format!("{own_profile}/createdAt"))?;
        let shown_name = admin_get(&format!("{own_profile}/displayName"))?
            .as_str()
            .unwrap_or_default()
            .to_owned();
        profile::save_profile(
            &db_x,
            &member.uid,
            &shown_name,
            Some(("#3aa0ff", &format!("  {}  ", "sobre ".repeat(40)))),
        )
        .map_err(|e| format!("save_profile: {e}"))?;
        let saved = admin_get(&own_profile)?;
        if saved["accent"] != "#3aa0ff"
            || saved["about"]
                .as_str()
                .map(|about| about.encode_utf16().count())
                != Some(190)
            || saved["createdAt"] != created
            || saved["displayName"] != shown_name.as_str()
        {
            return Err(format!("o perfil não foi gravado como pedido: {saved}").into());
        }
        // Cor fora do formato e "sobre mim" vazio saem do perfil; o nome curto demais nem vai.
        profile::save_profile(&db_x, &member.uid, &shown_name, Some(("vermelho", "  ")))
            .map_err(|e| format!("save_profile: {e}"))?;
        let saved = admin_get(&own_profile)?;
        if !saved["accent"].is_null() || !saved["about"].is_null() {
            return Err("cor inválida ou 'sobre mim' vazio ficaram no perfil".into());
        }
        if profile::save_profile(&db_x, &member.uid, "ab", None).is_ok() {
            return Err("um nome curto demais foi aceito".into());
        }
        denied(
            db_x.set(&format!("{own_profile}/accent"), json!("#3AA0FF")),
            "cor fora do formato",
        )?;
        denied(
            db_x.set(&format!("{own_profile}/about"), json!("a".repeat(191))),
            "'sobre mim' comprido demais",
        )?;
        denied(
            db_x.set(&format!("{own_profile}/custom"), json!({ "until": 5 })),
            "status personalizado sem frase nem emoji",
        )?;
        denied(
            db_x.set(
                &format!("{own_profile}/custom"),
                json!({ "text": "a".repeat(61) }),
            ),
            "frase de status comprida demais",
        )?;
        denied(
            db_g.set(
                &format!("{own_profile}/custom"),
                json!({ "text": "de outra conta" }),
            ),
            "outra conta gravar o status personalizado de alguém",
        )?;
        denied(
            profile::save_profile(&db_g, &member.uid, "Outro nome", Some(("#3aa0ff", ""))),
            "outra conta editar o perfil de alguém",
        )?;
        profile::save_profile(
            &db_x,
            &member.uid,
            &shown_name,
            Some(("#e0489c", "Jogo à noite.")),
        )
        .map_err(|e| format!("save_profile: {e}"))?;
        let until = (db_x.server_now_ms() + 3_600_000) as f64;
        let custom = CustomStatus {
            text: format!("  {}  ", "No trabalho ".repeat(8)),
            emoji: "💼".into(),
            until,
        };
        profile::set_custom_status(&db_x, &member.uid, Some(&custom))
            .map_err(|e| format!("set_custom_status: {e}"))?;
        let stored = admin_get(&format!("{own_profile}/custom"))?;
        if stored["emoji"] != "💼"
            || stored["until"].as_f64() != Some(until)
            || stored["text"]
                .as_str()
                .map(|text| text.encode_utf16().count())
                != Some(60)
        {
            return Err(format!("status personalizado gravado errado: {stored}").into());
        }
        // Quem divide o grupo recebe a cor, o "sobre mim" e, com a pessoa online, a frase.
        let card_seen = || seen_by_keeper.snapshot().cards.get(&member.uid).cloned();
        wait_until("quem divide o grupo recebe o cartão da pessoa", || {
            card_seen().is_some_and(|card| {
                card.accent == "#e0489c"
                    && card.about == "Jogo à noite."
                    && card.created_at == created.as_f64().unwrap_or(-1.0)
                    && card
                        .custom
                        .is_some_and(|custom| custom.emoji == "💼" && custom.until == until)
            })
        })?;
        if shown_to_keeper(&|p| p.custom.is_some()) {
            return Err("a frase apareceu na lista com a pessoa offline".into());
        }
        let presence = Presence::start(&db_x, &member.uid);
        wait_until("online, a frase aparece na lista de pessoas", || {
            shown_to_keeper(&|p| p.online && p.custom.as_ref().is_some_and(|c| c.emoji == "💼"))
        })?;
        presence.stop();
        drop(presence);
        // Salvar o nome de novo não mexe no status personalizado; limpar apaga o nó.
        profile::save_profile(&db_x, &member.uid, &shown_name, None)
            .map_err(|e| format!("save_profile: {e}"))?;
        if admin_get(&format!("{own_profile}/custom/emoji"))? != "💼"
            || admin_get(&format!("{own_profile}/accent"))? != "#e0489c"
        {
            return Err("salvar só o nome apagou a cor ou o status personalizado".into());
        }
        profile::set_custom_status(&db_x, &member.uid, None)
            .map_err(|e| format!("set_custom_status: {e}"))?;
        if !admin_get(&format!("{own_profile}/custom"))?.is_null() {
            return Err("limpar o status personalizado deixou sobra".into());
        }
        wait_until("o cartão perde a frase limpa", || {
            card_seen().is_some_and(|card| card.custom.is_none())
        })?;
        // Prazo vencido: o app da própria pessoa apaga; o que ainda vale fica.
        let now = db_x.server_now_ms() as f64;
        for (until, stays) in [(now + 3_600_000.0, true), (now - 1_000.0, false)] {
            let custom = CustomStatus {
                text: "Com prazo".into(),
                emoji: String::new(),
                until,
            };
            profile::set_custom_status(&db_x, &member.uid, Some(&custom))
                .map_err(|e| format!("set_custom_status: {e}"))?;
            profile::clear_expired_custom(&db_x, &member.uid)
                .map_err(|e| format!("clear_expired_custom: {e}"))?;
            if admin_get(&format!("{own_profile}/custom"))?.is_null() == stays {
                return Err(
                    "a limpeza do status vencido apagou o que valia, ou deixou o vencido".into(),
                );
            }
        }
        step(
            "perfil: só a própria conta grava nome, cor, 'sobre mim' e status personalizado, dentro dos limites; quem já lia o perfil recebe o cartão, e a frase só aparece com a pessoa online; o prazo vencido é limpo",
        );

        // Quem enxerga quem: cada conta só conhece as pessoas dos grupos dela.
        let seen_by_other = Community::start(&db_z, &other.uid, || {});
        wait_until("o membro vê as pessoas do grupo dele", || {
            let data = seen_by_member.snapshot();
            data.loaded && data.directory == set(&[&member, &keeper]) && data.people().len() == 2
        })?;
        let data = seen_by_member.snapshot();
        if !data.role_defs.is_empty()
            || data.person_color(&keeper.uid).is_some()
            || !data.managed_roles().is_empty()
            || data.profiles.contains_key(&other.uid)
            || data.profiles.contains_key(&owner.uid)
        {
            return Err(
                "membro comum recebeu nome ou cor de cargo, ou gente de fora do grupo".into(),
            );
        }
        wait_until("quem é só de outro grupo vê só a si mesmo", || {
            let data = seen_by_other.snapshot();
            data.loaded && data.directory == set(&[&other]) && data.people().len() == 1
        })?;
        wait_until("quem cuida vê o grupo dele, com nome e cor", || {
            let data = seen_by_keeper.snapshot();
            let managed = data.managed_roles();
            managed.len() == 1
                && *managed[0].0 == group_a
                && managed[0].1.name == "Grupo A"
                && managed[0].2 == both
                && data.role_defs.len() == 1
                && data.directory == set(&[&member, &keeper])
                && data.person_color(&member.uid) == Some("#4cc3f5")
                && data.manageable_roles_of(&member.uid).len() == 1
        })?;
        wait_until("o proprietário vê todos os aprovados", || {
            let data = seen_by_owner.snapshot();
            data.directory == set(&[&owner, &keeper, &member, &other])
                && data.people().len() == 4
                && data
                    .managers
                    .get(&keeper.uid)
                    .is_some_and(|m| m.get(&group_a) == Some(&both))
        })?;
        for (db, path, what) in [
            (
                &db_x,
                format!("community/roleMembers/{group_b}"),
                "ler as pessoas de outro grupo",
            ),
            (
                &db_x,
                format!("community/roleDefs/{group_a}"),
                "membro comum ler nome e cor do cargo",
            ),
            (
                &db_x,
                format!("community/roleRequests/{group_a}"),
                "membro comum ler a fila do grupo",
            ),
            (
                &db_x,
                format!("community/roleInvites/{group_a}"),
                "membro comum ler o convite do grupo",
            ),
            (
                &db_x,
                format!("community/roleBans/{group_a}"),
                "membro comum ler os bloqueados do grupo",
            ),
            (
                &db_x,
                format!("community/managers/{}", keeper.uid),
                "ler quem cuida do quê",
            ),
            (
                &db_x,
                "community/presence".to_owned(),
                "listar a presença de todo mundo",
            ),
            (
                &db_x,
                "community/nicks".to_owned(),
                "listar os apelidos de todo mundo",
            ),
            (
                &db_g,
                format!("community/roleDefs/{group_b}"),
                "quem cuida ler o cargo de outro grupo",
            ),
            (
                &db_g,
                format!("community/roleMembers/{group_b}"),
                "quem cuida ler as pessoas de outro grupo",
            ),
            (
                &db_g,
                format!("community/roleRequests/{group_b}"),
                "quem cuida ler a fila de outro grupo",
            ),
            (
                &db_g,
                "community/requests".to_owned(),
                "quem cuida ler todos os pedidos",
            ),
            (
                &db_g,
                "community/banned".to_owned(),
                "quem cuida ler os banidos",
            ),
        ] {
            unreadable(db, path, what)?;
        }
        // Onde a pessoa está agora, e o apelido do proprietário no lugar do nome.
        admin(
            "PUT",
            &format!("rooms/geral/members/{}", member.uid),
            &json!({ "joinedAt": 1, "app": "teste" }),
        )?;
        // Estar num canal não conta como online: sem a marca de presença, a barra não mostra o canal
        // (a equipe ainda sabe onde a pessoa está, para mover ou desconectar).
        wait_until(
            "quem está num canal sem a marca de online continua offline na barra de pessoas",
            || {
                seen_by_keeper.snapshot().people().iter().any(|p| {
                    p.id == member.uid
                        && !p.online
                        && p.channel.is_none()
                        && p.room.as_deref() == Some("geral")
                })
            },
        )?;
        let presence = Presence::start(&db_x, &member.uid);
        wait_until(
            "a barra de pessoas mostra em que canal o membro está",
            || {
                seen_by_keeper.snapshot().people().first().is_some_and(|p| {
                    p.id == member.uid
                        && p.online
                        && p.channel.as_ref().is_some_and(|(id, _)| id == "geral")
                })
            },
        )?;
        presence.stop();
        drop(presence);
        admin(
            "DELETE",
            &format!("rooms/geral/members/{}", member.uid),
            &Json::Null,
        )?;
        denied(
            group::set_nick(&db_g, &member.uid, Some("Apelido")),
            "quem cuida dar apelido",
        )?;
        group::set_nick(&db_o, &member.uid, Some("Apelido da Casa"))
            .map_err(|e| format!("set_nick: {e}"))?;
        for (view, who) in [
            (&seen_by_keeper, "quem cuida"),
            (&seen_by_owner, "o proprietário"),
        ] {
            wait_until(&format!("{who} vê o apelido no lugar do nome"), || {
                let data = view.snapshot();
                data.profiles.get(&member.uid).map(String::as_str) == Some("Apelido da Casa")
                    && data.chosen_name(&member.uid) == Some("Membro")
            })?;
        }
        group::set_nick(&db_o, &member.uid, None).map_err(|e| format!("set_nick: {e}"))?;
        wait_until("sem apelido, volta o nome que a pessoa escolheu", || {
            seen_by_keeper
                .snapshot()
                .profiles
                .get(&member.uid)
                .map(String::as_str)
                == Some("Membro")
        })?;
        step(
            "pessoas: cada conta só enxerga os grupos dela; nome e cor do cargo só para quem cuida; apelido só o proprietário",
        );

        // Convite: quem aceita pedidos do grupo cria; o pedido vai para as duas filas numa gravação só.
        for (db, role, who, what) in [
            (&db_x, &group_a, &member, "membro comum criar convite"),
            (&db_g, &group_b, &keeper, "criar convite de outro grupo"),
        ] {
            match group::renew_invite(db, role, &who.uid, "") {
                Err(DbError::Denied) => {}
                other => return Err(format!("{what} devia ser recusado, deu {other:?}").into()),
            }
        }
        let code = group::renew_invite(&db_g, &group_a, &keeper.uid, "")
            .map_err(|e| format!("renew_invite: {e}"))?;
        made_invites.borrow_mut().push(code.clone());
        let panel = GroupWatch::start(&db_g, &group_a, both, || {});
        wait_until("o painel do grupo mostra o convite em vigor", || {
            panel.snapshot().invite == code
        })?;
        if group::invite_role(&db_n, &code) != group_a {
            return Err("quem tem o código não descobriu para qual grupo ele é".into());
        }
        denied(
            db_n.set(
                &format!("community/roleRequests/{group_a}/{}", guest.uid),
                json!({ "email": guest.email, "createdAt": 1 }),
            ),
            "entrar na fila do grupo sem o pedido ao proprietário",
        )?;
        let asked = group::request_access_with(
            &db_n,
            &guest.uid,
            &guest.email,
            "Convidada de Teste",
            &code,
            true,
        )
        .map_err(|e| format!("request_access_with: {e}"))?;
        let request = admin_get(&format!("community/requests/{}", guest.uid))?;
        if asked != group_a
            || request["roleId"] != group_a.as_str()
            || request["invite"] != code.as_str()
            || request["name"] != "Convidada de Teste"
            || request["email"] != guest.email.as_str()
        {
            return Err(format!("pedido com convite fora do esperado: {request}").into());
        }
        wait_until("o pedido aparece na fila do grupo, com nome", || {
            panel
                .snapshot()
                .requests
                .get(&guest.uid)
                .is_some_and(|r| r.name == "Convidada de Teste" && r.email == guest.email)
        })?;
        wait_until(
            "o proprietário vê o pedido com o grupo do convite",
            || {
                seen_by_owner
                    .snapshot()
                    .requests
                    .get(&guest.uid)
                    .is_some_and(|r| r.role_id == group_a && r.name == "Convidada de Teste")
            },
        )?;
        // Sem convite nesta sessão (a pessoa abriu o link em outro lugar), o pedido fica como está.
        let again = group::request_access_with(&db_n, &guest.uid, &guest.email, "", "", true)
            .map_err(|e| format!("request_access_with: {e}"))?;
        if again != group_a || admin_get(&format!("community/requests/{}", guest.uid))? != request {
            return Err("o pedido feito pelo convite foi regravado sem o convite".into());
        }
        step(
            "convite: só quem aceita pedidos do grupo cria; o pedido vai para as duas filas juntas e não é regravado sem convite",
        );

        // Aprovação por quem cuida: só quem pediu o grupo dele, e só para o grupo dele.
        denied(
            group::approve_into_role(&db_g, &refused.uid, &group_a),
            "aprovar quem não pediu o grupo",
        )?;
        denied(
            group::approve_into_role(&db_x, &guest.uid, &group_a),
            "membro comum aprovar pedido",
        )?;
        denied(
            group::approve_into_role(&db_g, &guest.uid, &group_b),
            "aprovar para outro grupo",
        )?;
        group::approve_into_role(&db_g, &guest.uid, &group_a)
            .map_err(|e| format!("approve_into_role: {e}"))?;
        if admin_get(&format!("community/approved/{}", guest.uid))? != true
            || admin_get(&format!("community/memberRoles/{}/{group_a}", guest.uid))? != true
            || admin_get(&format!("community/roleMembers/{group_a}/{}", guest.uid))? != true
            || !admin_get(&format!("community/requests/{}", guest.uid))?.is_null()
            || !admin_get(&format!("community/roleRequests/{group_a}/{}", guest.uid))?.is_null()
        {
            return Err("aprovação pelo grupo incompleta".into());
        }
        // A convidada, aprovada: enxerga o grupo dela e mais nada.
        let seen_by_guest = Community::start(&db_n, &guest.uid, || {});
        wait_until("a convidada vê só as pessoas do grupo dela", || {
            let data = seen_by_guest.snapshot();
            data.loaded
                && data.directory == set(&[&guest, &member, &keeper])
                && data.people().len() == 3
        })?;
        let data = seen_by_guest.snapshot();
        if !data.role_defs.is_empty()
            || !data.managed_roles().is_empty()
            || data.profiles.contains_key(&other.uid)
            || data.profiles.contains_key(&owner.uid)
            || data.role_members.contains_key(&group_b)
            || data.people().iter().any(|p| p.color.is_some())
        {
            return Err("a convidada recebeu algo de fora do grupo dela".into());
        }
        unreadable(
            &db_n,
            format!("community/roleMembers/{group_b}"),
            "a convidada ler as pessoas de outro grupo",
        )?;
        let guest_presence = Presence::start(&db_n, &guest.uid);
        wait_until("o membro do grupo vê a convidada online", || {
            online(&seen_by_member, &guest.uid)
        })?;
        let data = seen_by_other.snapshot();
        if data.directory.contains(&guest.uid) || data.presence_of.contains_key(&guest.uid) {
            return Err("quem é de outro grupo ficou sabendo da convidada".into());
        }
        step(
            "convidada: quem cuida aprova só quem pediu o grupo dele; ela entra e enxerga só o grupo dela",
        );

        // Índices de categorias e canais: cada conta descobre só o que enxerga, e nem os códigos do
        // que é de outro grupo aparecem para ela.
        let place = |made: Result<String, DbError>, what: &str| -> Result<String, AnyError> {
            let id = made.map_err(|e| format!("{what}: {e}"))?;
            made_places.borrow_mut().push(id.clone());
            Ok(id)
        };
        let only_a = std::slice::from_ref(&group_a);
        let only_b = std::slice::from_ref(&group_b);
        let room_a = place(
            admin::create_category(&db_o, &owner.uid, "Sala do grupo A", only_a),
            "categoria do grupo",
        )?;
        let open = place(
            admin::create_category(&db_o, &owner.uid, "Aberta", &[]),
            "categoria aberta",
        )?;
        let in_a = place(
            admin::create_channel(&db_o, &owner.uid, "canal do grupo A", "", &room_a),
            "canal na categoria do grupo",
        )?;
        let in_open = place(
            admin::create_channel(&db_o, &owner.uid, "canal aberto", "", &open),
            "canal na categoria aberta",
        )?;
        let own_b = place(
            admin::create_channel(&db_o, &owner.uid, "canal só do grupo B", "", "lives"),
            "canal na categoria padrão",
        )?;
        admin::set_channel_roles(&db_o, &own_b, only_b, &[], "lives")
            .map_err(|e| format!("set_channel_roles: {e}"))?;
        if !admin_get(&format!("community/categoryIds/{open}"))?.is_number()
            || !admin_get(&format!("community/categoryIds/{room_a}"))?.is_null()
            || admin_get(&format!("community/roleCategories/{group_a}/{room_a}"))? != true
            || admin_get(&format!("community/categoryChannels/{room_a}/{in_a}"))? != true
            || admin_get(&format!("community/categoryChannels/{open}/{in_open}"))? != true
            || admin_get(&format!("community/roleChannels/{group_b}/{own_b}"))? != true
            || !admin_get(&format!("community/categoryChannels/lives/{own_b}"))?.is_null()
        {
            return Err("os índices não ficaram como o site grava".into());
        }
        // O que a conta enxerga (categorias e canais que a barra lateral mostraria) e o que não.
        let sees = |who: &Community, yes: &[&str], no: &[&str]| -> bool {
            let data = who.snapshot();
            let known = |id: &str| {
                (data.categories.contains_key(id) && data.category_allowed(id, &data.uid))
                    || data.channel_allowed(id, &data.uid)
            };
            yes.iter().all(|id| known(id)) && !no.iter().any(|id| known(id))
        };
        wait_until(
            "quem é do grupo A descobre a categoria e o canal do grupo, e os abertos",
            || {
                sees(
                    &seen_by_member,
                    &[&room_a, &in_a, &open, &in_open, "lives", "geral"],
                    &[&own_b],
                ) && sees(&seen_by_guest, &[&room_a, &in_a, &in_open], &[&own_b])
                    && sees(&seen_by_keeper, &[&room_a, &in_a, &in_open], &[&own_b])
            },
        )?;
        wait_until(
            "quem é do grupo B descobre o canal do grupo dele e os abertos, e nada do grupo A",
            || {
                sees(
                    &seen_by_other,
                    &[&open, &in_open, &own_b, "lives", "geral", "competitivo"],
                    &[&room_a, &in_a],
                )
            },
        )?;
        wait_until("o proprietário vê tudo", || {
            sees(
                &seen_by_owner,
                &[&room_a, &in_a, &open, &in_open, &own_b, "lives", "geral"],
                &[],
            )
        })?;
        // Quem é de fora não lê índice, item nem lista: para ela, o que é do grupo A não existe.
        for (path, what) in [
            (
                format!("community/roleCategories/{group_a}"),
                "ler as categorias de outro grupo",
            ),
            (
                format!("community/roleChannels/{group_a}"),
                "ler os canais de outro grupo",
            ),
            (
                format!("community/categoryChannels/{room_a}"),
                "ler os canais de uma categoria que não enxerga",
            ),
            (
                format!("community/categories/{room_a}"),
                "ler a categoria de outro grupo",
            ),
            (
                format!("community/channels/{in_a}"),
                "ler o canal de outro grupo",
            ),
            (
                "community/categories".to_owned(),
                "ler a lista inteira de categorias",
            ),
            (
                "community/channels".to_owned(),
                "ler a lista inteira de canais",
            ),
            (
                "community/channelIds".to_owned(),
                "ler o índice antigo com todos os canais",
            ),
            (
                "community/roleCategories".to_owned(),
                "ler os índices de todos os cargos",
            ),
            (
                "community/categoryChannels".to_owned(),
                "ler os índices de todas as categorias",
            ),
            (
                "community/categoryRoles".to_owned(),
                "ler os cargos de cada categoria",
            ),
            (
                "community/channelRoles".to_owned(),
                "ler os cargos de cada canal",
            ),
            (
                "community/categoryAccess".to_owned(),
                "ler o nível de cada categoria",
            ),
            (
                format!("community/channelAccess/{in_open}"),
                "quem não é da equipe ler o nível de um canal",
            ),
        ] {
            unreadable(&db_z, path, what)?;
        }
        unreadable(
            &db_x,
            format!("community/roleChannels/{group_b}"),
            "quem é do grupo A ler os canais do grupo B",
        )?;
        unreadable(
            &db_x,
            format!("community/channels/{own_b}"),
            "quem é do grupo A ler o canal do grupo B",
        )?;
        if db_x.get(&format!("community/roleCategories/{group_a}"))?[&room_a] != true
            || !db_z.get("community/categoryIds")?[&room_a].is_null()
            || !db_z.get("community/categoryIds")?[&open].is_number()
        {
            return Err("os índices que a conta pode ler não trouxeram o que deviam".into());
        }
        // As regras recusam entrada falsa nos índices, até do proprietário.
        denied(
            db_o.set(&format!("community/categoryIds/{room_a}"), json!(1)),
            "pôr na lista aberta uma categoria que tem cargo",
        )?;
        denied(
            db_o.set(
                &format!("community/categoryChannels/{open}/{in_a}"),
                json!(true),
            ),
            "pôr no índice de uma categoria o canal de outra",
        )?;
        denied(
            db_o.set(
                &format!("community/categoryChannels/lives/{own_b}"),
                json!(true),
            ),
            "pôr no índice da categoria um canal com cargo próprio",
        )?;
        step(
            "índices: cada conta descobre só as categorias e os canais que enxerga; quem é de fora não lê nem os códigos",
        );

        // Nível: não mexe em índice nenhum; quem perde ou ganha o acesso fica sabendo pelo carimbo.
        admin::set_access(&db_o, false, &in_open, Level::Admin)
            .map_err(|e| format!("set_access: {e}"))?;
        wait_until(
            "o canal que virou só da equipe some para os membros",
            || {
                sees(&seen_by_member, &[&open, &in_a], &[&in_open])
                    && sees(&seen_by_other, &[&open, &own_b], &[&in_open])
            },
        )?;
        admin::set_access(&db_o, false, &in_open, Level::Member)
            .map_err(|e| format!("set_access: {e}"))?;
        wait_until("o canal reaberto volta para os membros", || {
            sees(&seen_by_member, &[&in_open], &[]) && sees(&seen_by_other, &[&in_open], &[])
        })?;
        // A equipe lê o nível só do que enxerga.
        admin::set_level(&db_o, &keeper.uid, Level::Admin)
            .map_err(|e| format!("set_level: {e}"))?;
        admin::set_access(&db_o, true, &open, Level::Admin)
            .map_err(|e| format!("set_access: {e}"))?;
        wait_until(
            "a administradora lê o nível da categoria; os membros a perdem",
            || {
                seen_by_keeper.snapshot().category_access.get(&open) == Some(&Level::Admin)
                    && sees(&seen_by_keeper, &[&open, &in_open], &[])
                    && sees(&seen_by_member, &[&in_a], &[&open, &in_open])
            },
        )?;
        unreadable(
            &db_g,
            format!("community/channelAccess/{own_b}"),
            "a administradora ler o nível de um canal que não enxerga",
        )?;
        unreadable(
            &db_g,
            "community/channelAccess".to_owned(),
            "a administradora ler o nível de todos os canais",
        )?;
        admin::set_access(&db_o, true, &open, Level::Member)
            .map_err(|e| format!("set_access: {e}"))?;
        admin::set_level(&db_o, &keeper.uid, Level::Member)
            .map_err(|e| format!("set_level: {e}"))?;
        wait_until("a categoria reaberta volta para os membros", || {
            sees(&seen_by_member, &[&open, &in_open], &[])
                && seen_by_keeper.snapshot().category_access.is_empty()
        })?;
        // A categoria padrão e os canais do sistema não ficam em índice: a conta pergunta direto, e o
        // carimbo avisa quando os cargos deles mudam.
        admin::set_category_roles(&db_o, "lives", only_a, &[], 0.0)
            .map_err(|e| format!("set_category_roles: {e}"))?;
        wait_until(
            "quem é de outro grupo perde a categoria padrão e o que está nela",
            || {
                sees(
                    &seen_by_other,
                    &[&open, &in_open],
                    &["lives", "geral", "competitivo", &own_b],
                ) && sees(&seen_by_member, &["lives", "geral", "competitivo"], &[])
            },
        )?;
        admin::set_category_roles(&db_o, "lives", &[], only_a, 0.0)
            .map_err(|e| format!("set_category_roles: {e}"))?;
        wait_until("a categoria padrão reaberta volta para todos", || {
            sees(
                &seen_by_other,
                &["lives", "geral", "competitivo", &own_b],
                &[],
            )
        })?;
        if !admin_get("community/categoryRoles/lives")?.is_null()
            || !admin_get(&format!("community/roleCategories/{group_a}/lives"))?.is_null()
        {
            return Err("reabrir a categoria padrão deixou sobra".into());
        }
        step(
            "carimbo de permissões: nível e cargos da categoria padrão mudam o que cada conta vê, nos dois sentidos",
        );

        // Trocar os cargos de um lugar não derruba quem continua com acesso: o lugar entra no índice
        // novo antes de sair do antigo. Um vigia confere, de 1 em 1 ms, que nada some para o grupo A.
        let order = seen_by_owner
            .snapshot()
            .categories
            .get(&open)
            .map_or(0.0, |category| category.order);
        let stop = AtomicBool::new(false);
        let vanished = std::thread::scope(|scope| -> Result<bool, AnyError> {
            let watcher = scope.spawn(|| {
                let mut gone = false;
                while !stop.load(Ordering::Relaxed) {
                    let data = seen_by_member.snapshot();
                    gone |= !data.categories.contains_key(&open)
                        || !data.channels.contains_key(&in_open);
                    std::thread::sleep(Duration::from_millis(1));
                }
                gone
            });
            let result = (|| -> Result<(), AnyError> {
                // O canal ganha cargo próprio (grupo A): sai do índice da categoria, entra no do cargo.
                admin::set_channel_roles(&db_o, &in_open, only_a, &[], &open)
                    .map_err(|e| format!("set_channel_roles: {e}"))?;
                wait_until(
                    "quem é de outro grupo perde o canal que ganhou cargo",
                    || {
                        sees(&seen_by_other, &[&open], &[&in_open])
                            && seen_by_member
                                .snapshot()
                                .channel_roles
                                .contains_key(&in_open)
                    },
                )?;
                admin::set_channel_roles(&db_o, &in_open, &[], only_a, &open)
                    .map_err(|e| format!("set_channel_roles: {e}"))?;
                wait_until("o canal sem cargo volta para todos", || {
                    sees(&seen_by_other, &[&in_open], &[])
                        && !seen_by_member
                            .snapshot()
                            .channel_roles
                            .contains_key(&in_open)
                })?;
                // A categoria aberta passa a ser do grupo A, e volta a ser aberta.
                admin::set_category_roles(&db_o, &open, only_a, &[], order)
                    .map_err(|e| format!("set_category_roles: {e}"))?;
                wait_until(
                    "quem é de outro grupo perde a categoria que ganhou cargo",
                    || {
                        sees(&seen_by_other, &[&own_b], &[&open, &in_open])
                            && seen_by_member.snapshot().category_roles.contains_key(&open)
                    },
                )?;
                if !admin_get(&format!("community/categoryIds/{open}"))?.is_null() {
                    return Err("a categoria com cargo continuou na lista aberta".into());
                }
                admin::set_category_roles(&db_o, &open, &[], only_a, order)
                    .map_err(|e| format!("set_category_roles: {e}"))?;
                wait_until("a categoria sem cargo volta para todos", || {
                    sees(&seen_by_other, &[&open, &in_open], &[])
                        && !seen_by_member.snapshot().category_roles.contains_key(&open)
                })?;
                Ok(())
            })();
            stop.store(true, Ordering::Relaxed);
            let gone = watcher.join().map_err(|_| "o vigia caiu")?;
            result.map(|()| gone)
        })?;
        if vanished {
            return Err(
                "trocar os cargos fez o lugar sumir por um instante para quem continua com acesso"
                    .into(),
            );
        }
        if admin_get(&format!("community/categoryIds/{open}"))? != json!(order as i64)
            || !admin_get(&format!("community/roleCategories/{group_a}/{open}"))?.is_null()
            || !admin_get(&format!("community/roleChannels/{group_a}/{in_open}"))?.is_null()
            || admin_get(&format!("community/categoryChannels/{open}/{in_open}"))? != true
        {
            return Err("depois de tirar os cargos, os índices não voltaram ao que eram".into());
        }
        // Fica para a exclusão do grupo, lá embaixo: um canal só do grupo A.
        admin::set_channel_roles(&db_o, &in_open, only_a, &[], &open)
            .map_err(|e| format!("set_channel_roles: {e}"))?;
        step(
            "troca de cargos: o lugar entra no índice novo antes de sair do antigo, e ninguém que continua com acesso o perde",
        );

        // Recusa, e convite trocado: o código velho deixa de valer.
        let asked =
            group::request_access_with(&db_r, &refused.uid, &refused.email, "", &code, true)
                .map_err(|e| format!("request_access_with: {e}"))?;
        if asked != group_a {
            return Err("o segundo pedido pelo convite não foi para o grupo".into());
        }
        wait_until("o segundo pedido aparece na fila", || {
            panel.snapshot().requests.contains_key(&refused.uid)
        })?;
        group::reject_role_request(&db_g, &refused.uid, &group_a)
            .map_err(|e| format!("reject_role_request: {e}"))?;
        if !admin_get(&format!("community/requests/{}", refused.uid))?.is_null()
            || !admin_get(&format!("community/roleRequests/{group_a}/{}", refused.uid))?.is_null()
            || !admin_get(&format!("community/approved/{}", refused.uid))?.is_null()
        {
            return Err("recusar deixou pedido em alguma fila, ou aprovou".into());
        }
        let newer = group::renew_invite(&db_g, &group_a, &keeper.uid, &code)
            .map_err(|e| format!("renew_invite: {e}"))?;
        made_invites.borrow_mut().push(newer.clone());
        if !group::invite_role(&db_r, &code).is_empty()
            || group::invite_role(&db_r, &newer) != group_a
        {
            return Err("gerar um convite novo não trocou o código que vale".into());
        }
        let asked =
            group::request_access_with(&db_r, &refused.uid, &refused.email, "", &code, false)
                .map_err(|e| format!("request_access_with: {e}"))?;
        if !asked.is_empty()
            || !admin_get(&format!("community/requests/{}", refused.uid))?.is_null()
        {
            return Err("um convite que não vale mais virou pedido".into());
        }
        step("fila do grupo: recusar limpa as duas filas; convite novo invalida o anterior");

        // Tirar do grupo e bloquear: só quem cuida das pessoas dele, só no grupo dele, nunca o dono.
        denied(
            admin::set_member_role(&db_g, &other.uid, &group_b, false),
            "tirar alguém de outro grupo",
        )?;
        denied(
            admin::set_member_role(&db_g, &other.uid, &group_a, true),
            "pôr no grupo quem não pediu",
        )?;
        denied(
            group::block_from_role(&db_x, &guest.uid, &group_a),
            "membro comum bloquear alguém",
        )?;
        denied(
            group::block_from_role(&db_g, &other.uid, &group_b),
            "bloquear em outro grupo",
        )?;
        denied(
            group::block_from_role(&db_g, &owner.uid, &group_a),
            "bloquear o proprietário",
        )?;
        denied(
            admin::revoke_member(&db_g, &member.uid, &BTreeSet::from([group_a.clone()])),
            "quem cuida do grupo expulsar da comunidade",
        )?;
        admin::set_member_role(&db_g, &member.uid, &group_a, false)
            .map_err(|e| format!("tirar do grupo: {e}"))?;
        wait_until("quem saiu do grupo deixa de ver as pessoas dele", || {
            let data = seen_by_member.snapshot();
            data.directory == set(&[&member]) && data.people().len() == 1
        })?;
        group::block_from_role(&db_g, &guest.uid, &group_a)
            .map_err(|e| format!("block_from_role: {e}"))?;
        wait_until("a bloqueada aparece no painel, com nome", || {
            let panel = panel.snapshot();
            panel.blocked.contains_key(&guest.uid)
                && panel.names.get(&guest.uid).map(String::as_str) == Some("Convidada")
        })?;
        wait_until("a bloqueada deixa de ver o grupo", || {
            seen_by_guest.snapshot().directory == set(&[&guest])
        })?;
        let asked = group::request_access_with(&db_n, &guest.uid, &guest.email, "", &newer, false)
            .map_err(|e| format!("request_access_with: {e}"))?;
        if !asked.is_empty() || !admin_get(&format!("community/requests/{}", guest.uid))?.is_null()
        {
            return Err("quem está bloqueado no grupo conseguiu pedir a volta".into());
        }
        group::unblock_from_role(&db_g, &guest.uid, &group_a)
            .map_err(|e| format!("unblock_from_role: {e}"))?;
        let asked = group::request_access_with(&db_n, &guest.uid, &guest.email, "", &newer, false)
            .map_err(|e| format!("request_access_with: {e}"))?;
        if asked != group_a {
            return Err("depois do desbloqueio, o convite não virou pedido".into());
        }
        // Quem já é membro e pediu outro grupo: o proprietário dá o cargo sem mexer no resto.
        admin::grant_requested_roles(&db_o, &guest.uid, std::slice::from_ref(&group_a), &group_a)
            .map_err(|e| format!("grant_requested_roles: {e}"))?;
        if admin_get(&format!("community/memberRoles/{}/{group_a}", guest.uid))? != true
            || admin_get(&format!("community/approved/{}", guest.uid))? != true
            || !admin_get(&format!("community/requests/{}", guest.uid))?.is_null()
            || !admin_get(&format!("community/roleRequests/{group_a}/{}", guest.uid))?.is_null()
        {
            return Err("o pedido de quem já é membro não foi atendido por inteiro".into());
        }
        step(
            "pessoas do grupo: quem cuida tira e bloqueia só no grupo dele; bloqueado não pede a volta até desbloquear",
        );

        // Banimento: só o proprietário; banido não pede acesso nem é aprovado.
        let roles_of_other = BTreeSet::from([group_b.clone()]);
        denied(
            group::ban_member(&db_g, &other.uid, "Outro", &roles_of_other),
            "quem cuida de grupo banir",
        )?;
        group::ban_member(&db_o, &other.uid, "Outro", &roles_of_other)
            .map_err(|e| format!("ban_member: {e}"))?;
        if !admin_get(&format!("community/approved/{}", other.uid))?.is_null()
            || !admin_get(&format!("community/roleMembers/{group_b}/{}", other.uid))?.is_null()
            || !db_z.get(&format!("community/banned/{}", other.uid))?["at"].is_number()
        {
            return Err("banir não tirou o acesso, ou o banido não consegue saber que foi".into());
        }
        match group::request_access_with(&db_z, &other.uid, &other.email, "", &newer, true) {
            Err(DbError::Denied) => {}
            other => {
                return Err(
                    format!("banido pedir acesso devia ser recusado, deu {other:?}").into(),
                );
            }
        }
        denied(
            db_o.set(&format!("community/approved/{}", other.uid), json!(true)),
            "aprovar um banido sem tirar o banimento",
        )?;
        wait_until("o proprietário vê o banido na lista, com o nome", || {
            seen_by_owner
                .snapshot()
                .banned
                .get(&other.uid)
                .is_some_and(|ban| ban.name == "Outro" && ban.at > 0.0)
        })?;
        group::unban_member(&db_o, &other.uid).map_err(|e| format!("unban_member: {e}"))?;
        group::request_access_with(&db_z, &other.uid, &other.email, "", "", true)
            .map_err(|e| format!("pedido depois do banimento: {e}"))?;
        step(
            "banimento: só o proprietário; banido não pede acesso nem é aprovado até sair da lista",
        );

        // Excluir o grupo leva junto convite, fila, bloqueados e quem cuidava dele.
        group::block_from_role(&db_g, &member.uid, &group_a)
            .map_err(|e| format!("block_from_role: {e}"))?;
        let asked =
            group::request_access_with(&db_r, &refused.uid, &refused.email, "", &newer, true)
                .map_err(|e| format!("request_access_with: {e}"))?;
        if asked != group_a {
            return Err("o pedido que ficaria na fila do grupo não foi feito".into());
        }
        wait_until(
            "o proprietário vê os lugares do grupo que vai excluir",
            || {
                let data = seen_by_owner.snapshot();
                data.category_roles
                    .get(&room_a)
                    .is_some_and(|l| l == only_a)
                    && data
                        .channel_roles
                        .get(&in_open)
                        .is_some_and(|l| l == only_a)
            },
        )?;
        let data = seen_by_owner.snapshot();
        admin::delete_role(&db_o, &group_a, &role_use(&data))
            .map_err(|e| format!("delete_role: {e}"))?;
        // O que era só do grupo volta a ficar aberto: entra nos índices abertos.
        if !admin_get(&format!("community/categoryIds/{room_a}"))?.is_number()
            || admin_get(&format!("community/categoryChannels/{open}/{in_open}"))? != true
        {
            return Err("o que era só do grupo excluído não voltou para os índices abertos".into());
        }
        wait_until(
            "quem estava fora do grupo passa a ver o que ficou aberto",
            || {
                sees(&seen_by_member, &[&room_a, &in_a, &in_open], &[])
                    && sees(&seen_by_keeper, &[&room_a, &in_a, &in_open], &[])
            },
        )?;
        for path in [
            format!("community/roleDefs/{group_a}"),
            format!("community/roleMembers/{group_a}"),
            format!("community/roleRequests/{group_a}"),
            format!("community/roleBans/{group_a}"),
            format!("community/roleInvites/{group_a}"),
            format!("community/roleCategories/{group_a}"),
            format!("community/roleChannels/{group_a}"),
            format!("community/categoryRoles/{room_a}"),
            format!("community/channelRoles/{in_open}"),
            format!("community/invites/{newer}"),
            format!("community/managers/{}", keeper.uid),
            format!("community/memberRoles/{}", guest.uid),
        ] {
            // (o pedido ao proprietário, em `requests`, fica: ele decide o que fazer com a pessoa)
            if !admin_get(&path)?.is_null() {
                return Err(format!("excluir o grupo deixou sobra em {path}").into());
            }
        }
        // Excluir canais e categorias leva os índices junto.
        let data = seen_by_owner.snapshot();
        let roles_of = |id: &String| data.channel_roles.get(id).cloned().unwrap_or_default();
        for (id, category) in [
            (&in_a, room_a.as_str()),
            (&in_open, open.as_str()),
            (&own_b, "lives"),
        ] {
            admin::delete_channel(&db_o, id, category, &roles_of(id))
                .map_err(|e| format!("delete_channel: {e}"))?;
        }
        for id in [&room_a, &open] {
            admin::delete_category(&db_o, id, &[]).map_err(|e| format!("delete_category: {e}"))?;
        }
        for path in [
            format!("community/categoryIds/{room_a}"),
            format!("community/categoryIds/{open}"),
            format!("community/categoryChannels/{room_a}"),
            format!("community/categoryChannels/{open}"),
            format!("community/roleChannels/{group_b}/{own_b}"),
            format!("community/channelRoles/{own_b}"),
            format!("community/channels/{in_a}"),
            format!("community/categories/{open}"),
        ] {
            if !admin_get(&path)?.is_null() {
                return Err(format!("excluir canais e categorias deixou sobra em {path}").into());
            }
        }
        drop((guest_presence, panel));
        drop((
            seen_by_owner,
            seen_by_keeper,
            seen_by_member,
            seen_by_other,
            seen_by_guest,
        ));
        step(
            "excluir o grupo: convite, fila, bloqueados, índices e quem cuidava saem junto; o que era só dele volta a ficar aberto",
        );
        Ok(())
    })();

    for db in [db_o, db_g, db_x, db_z, db_n, db_r] {
        db.close();
    }
    for (person, _) in named {
        for path in [
            "community/approved",
            "community/requests",
            "community/roles",
            "community/memberRoles",
            "community/managers",
            "community/profiles",
            "community/presence",
            "community/prefs",
            "community/nicks",
            "community/banned",
            "rooms/geral/members",
        ] {
            let _ = admin("DELETE", &format!("{path}/{}", person.uid), &Json::Null);
        }
    }
    for role in made_roles.into_inner() {
        for path in [
            "community/roleDefs",
            "community/roleMembers",
            "community/roleRequests",
            "community/roleBans",
            "community/roleInvites",
            "community/roleCategories",
            "community/roleChannels",
        ] {
            let _ = admin("DELETE", &format!("{path}/{role}"), &Json::Null);
        }
    }
    // Categorias e canais da rodada, com o que cada um deixa nos índices (nada disso sobra quando a
    // rodada termina bem). A categoria padrão volta a ficar aberta.
    for id in made_places.into_inner() {
        for path in [
            "community/categories",
            "community/categoryIds",
            "community/categoryChannels",
            "community/categoryRoles",
            "community/categoryAccess",
            "community/channels",
            "community/categoryChannels/lives",
            "community/channelRoles",
            "community/channelAccess",
            "rooms",
        ] {
            let _ = admin("DELETE", &format!("{path}/{id}"), &Json::Null);
        }
    }
    let _ = admin("DELETE", "community/categoryRoles/lives", &Json::Null);
    for code in made_invites.into_inner() {
        let _ = admin("DELETE", &format!("community/invites/{code}"), &Json::Null);
    }
    result
}

fn checks(
    project: &Project,
    a: &Session,
    db_a: &Db,
    b: &Session,
    db_b: &Db,
) -> Result<(), AnyError> {
    if a.uid.is_empty()
        || a.uid == b.uid
        || a.email != format!("{}@nimbo.test", a.email.split('@').next().unwrap_or(""))
    {
        return Err("contas de teste inesperadas".into());
    }
    step("login de duas contas de teste no emulador");

    let renewed = auth::refresh(project, a)?;
    if renewed.uid != a.uid || renewed.id_token.is_empty() {
        return Err("a renovação devolveu outra conta".into());
    }
    step("renovação do token devolve a mesma conta");

    let (tx, status) = channel();
    db_a.on_status(move |s| drop(tx.send(s.clone())));
    let until = Instant::now() + WAIT;
    while status.recv_timeout(until.saturating_duration_since(Instant::now()))?
        != Status::Connected(true)
    {}
    step("conexão pronta");
    let drift = (db_a.server_now_ms()
        - SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i64)
        .abs();
    if drift > 5_000 {
        return Err(format!("relógio do servidor fora: {drift} ms").into());
    }

    // Antes de aprovada, a conta lê só a própria aprovação.
    let approval = watch(db_a, &format!("community/approved/{}", a.uid));
    expect(&approval, "aprovação vazia", |e| {
        *e == Event::Value(Json::Null)
    })?;
    let members = watch(db_a, "rooms/geral/members");
    expect(&members, "sala recusada", |e| matches!(e, Event::Denied(_)))?;
    if db_a.get("community/profiles") != Err(DbError::Denied) {
        return Err("a lista de perfis deveria ser recusada".into());
    }
    step("leituras recusadas pelas regras chegam como recusa");

    db_a.set(
        &format!("community/requests/{}", a.uid),
        json!({ "email": a.email, "createdAt": db_a.server_now_ms() }),
    )?;
    if db_a.set(&format!("community/approved/{}", a.uid), json!(true)) != Err(DbError::Denied) {
        return Err("a conta não pode aprovar a si mesma".into());
    }
    step("gravação permitida passa e a proibida é recusada");

    // O proprietário aprova (por fora): a mudança chega sozinha e o que foi recusado volta a ser pedido.
    for uid in [&a.uid, &b.uid] {
        admin("PUT", &format!("community/approved/{uid}"), &json!(true))?;
    }
    expect(&approval, "aprovação", |e| {
        *e == Event::Value(json!(true))
    })?;
    db_a.retry_denied();
    expect(&members, "sala liberada", |e| matches!(e, Event::Value(_)))?;
    step("mudança feita por outra conexão chega; leitura recusada volta depois de liberada");

    // Presença: A entra na sala e pede ao servidor para tirá-la se a conexão cair.
    let me = format!("rooms/geral/members/{}", a.uid);
    db_a.on_disconnect_remove(&me)?;
    db_a.set(
        &me,
        json!({ "joinedAt": db_a.server_now_ms(), "app": "nimbo-core", "sid": "teste" }),
    )?;
    expect(
        &members,
        "a própria gravação de volta",
        |e| matches!(e, Event::Value(v) if v[&a.uid]["sid"] == "teste"),
    )?;
    let seen_by_b = watch(db_b, "rooms/geral/members");
    expect(
        &seen_by_b,
        "B vê A na sala",
        |e| matches!(e, Event::Value(v) if v[&a.uid]["app"] == "nimbo-core"),
    )?;
    step("a própria gravação volta do servidor e a outra conta vê");

    // Várias gravações de uma vez, e uma leitura única.
    db_a.update(&me, json!({ "app": "nimbo-core 2", "sid": null }))?;
    let now = db_a.get(&me)?;
    if now["app"] != "nimbo-core 2" || !now["sid"].is_null() || !now["joinedAt"].is_number() {
        return Err(format!("atualização parcial errada: {now}").into());
    }
    step("atualização de vários campos e leitura única");

    // Mensagem maior que um pedaço (16 KB), nos dois sentidos: uma foto de perfil.
    let photo = format!("data:image/webp;base64,{}", "A".repeat(15_900));
    let avatar = format!("community/avatars/{}", a.uid);
    db_a.set(&avatar, json!(photo))?;
    if db_b.get(&avatar)? != json!(photo) {
        return Err("a foto grande não voltou igual".into());
    }
    step("mensagem grande vai e volta em pedaços");

    // Queda da conexão: o servidor tira A da sala, e A volta sozinha a acompanhar o que acompanhava.
    db_a.debug_drop_connection();
    expect(
        &seen_by_b,
        "A some da sala",
        |e| matches!(e, Event::Value(v) if v[&a.uid].is_null()),
    )?;
    let until = Instant::now() + WAIT;
    while status.recv_timeout(until.saturating_duration_since(Instant::now()))?
        != Status::Connected(true)
    {}
    db_b.set(
        &format!("rooms/geral/members/{}", b.uid),
        json!({ "joinedAt": db_b.server_now_ms() }),
    )?;
    expect(
        &members,
        "A, reconectada, vê B",
        |e| matches!(e, Event::Value(v) if v[&b.uid].is_object()),
    )?;
    step("queda: o servidor remove a presença, a conexão volta e as escutas continuam");

    db_b.remove(&format!("rooms/geral/members/{}", b.uid))?;

    // Sala: entrar aparece para os outros com a versão do app; a mesma conta entrando em outro lugar
    // tira a sessão antiga; sair remove a presença.
    let room = Room::join(db_a, &a.uid, "competitivo", "teste (nativo)", || {})?;
    let in_room = watch(db_b, "rooms/competitivo/members");
    expect(
        &in_room,
        "B vê A no canal, com a versão do app",
        |e| matches!(e, Event::Value(v) if v[&a.uid]["app"] == "teste (nativo)" && v[&a.uid]["joinedAt"].is_number()),
    )?;
    if !room.snapshot().joined || room.snapshot().issue.is_some() {
        return Err("a sala deveria estar aberta e sem problema".into());
    }
    let (_, other) = account(project, a.email.split('@').next().unwrap_or(""))?;
    let second = Room::join(&other, &a.uid, "competitivo", "outra sessão", || {})?;
    let until = Instant::now() + WAIT;
    while !room.snapshot().issue.is_some_and(|issue| issue.fatal) {
        if Instant::now() > until {
            return Err("a sessão antiga não percebeu a nova".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    room.leave();
    expect(
        &in_room,
        "a presença continua sendo da sessão nova",
        |e| matches!(e, Event::Value(v) if v[&a.uid]["app"] == "outra sessão"),
    )?;
    second.leave();
    expect(
        &in_room,
        "A some do canal ao sair",
        |e| matches!(e, Event::Value(v) if v[&a.uid].is_null()),
    )?;
    other.close();
    step("sala: entrar, ser trocada por outra sessão da mesma conta e sair");

    // Sinalização de uma live nativa, dos dois lados: B anuncia a live, A manda a oferta, B responde
    // com o mesmo código, e cada mensagem é entregue uma vez e apagada do banco.
    let room_a = Room::join(db_a, &a.uid, "competitivo", "teste (nativo)", || {})?;
    let room_b = Room::join(db_b, &b.uid, "competitivo", "teste (nativo)", || {})?;
    room_b.publish_stream("screen", "tela-de-b", true, "")?;
    let live_of_b = || {
        room_a
            .snapshot()
            .broadcasts
            .get(&b.uid)
            .and_then(|kinds| kinds.get("screen"))
            .cloned()
    };
    wait_until("A vê a live nativa de B", || {
        live_of_b().is_some_and(|live| live.native && live.sound && live.stream_id == "tela-de-b")
    })?;
    let announced = db_a.get(&format!("rooms/competitivo/streams/{}/screen", b.uid))?;
    if !announced["startedAt"].is_number() || announced["native"] != true {
        return Err(format!("anúncio da live fora do formato do site: {announced}").into());
    }
    let (tx, sent) = channel();
    room_a.send_native_offer(
        &b.uid,
        "screen",
        "v=0 oferta de teste",
        "codigo-1",
        move |result| drop(tx.send(result)),
    );
    sent.recv_timeout(WAIT)??;
    let mut got = Vec::new();
    wait_until("a oferta chega na caixa de B", || {
        got = room_b.take_signals();
        !got.is_empty()
    })?;
    let offer = Signal::Native {
        from: a.uid.clone(),
        kind: "screen".into(),
        answer: false,
        sdp: "v=0 oferta de teste".into(),
        nonce: "codigo-1".into(),
    };
    if got != vec![offer] {
        return Err(format!("sinal inesperado: {got:?}").into());
    }
    wait_until("a mensagem entregue é apagada", || {
        db_b.get(&format!("rooms/competitivo/signals/{}", b.uid))
            .is_ok_and(|inbox| inbox.is_null())
    })?;
    if !room_b.take_signals().is_empty() {
        return Err("a mesma mensagem foi entregue duas vezes".into());
    }
    let (tx, sent) = channel();
    room_b.send_native_answer(
        &a.uid,
        "screen",
        "v=0 resposta de teste",
        "codigo-1",
        move |result| drop(tx.send(result)),
    );
    sent.recv_timeout(WAIT)??;
    wait_until("a resposta chega na caixa de A", || {
        got = room_a.take_signals();
        !got.is_empty()
    })?;
    let answer = Signal::Native {
        from: b.uid.clone(),
        kind: "screen".into(),
        answer: true,
        sdp: "v=0 resposta de teste".into(),
        nonce: "codigo-1".into(),
    };
    if got != vec![answer] {
        return Err(format!("resposta inesperada: {got:?}").into());
    }
    step("sinalização: live anunciada, oferta e resposta entregues uma vez e apagadas");

    // Plateia e prévia, no formato do site: A avisa o que assiste (a própria live não conta), B vê;
    // a prévia de B chega a A por leitura única e pela escuta dos cartões.
    let key_b = format!("{}:screen", b.uid);
    room_a.set_watching(&[key_b.clone(), format!("{}:screen", a.uid)]);
    wait_until("B vê A na plateia", || {
        room_b
            .snapshot()
            .watchers
            .get(&key_b)
            .is_some_and(|who| *who == vec![a.uid.clone()])
    })?;
    let raw = db_b.get(&format!("rooms/competitivo/watching/{}", a.uid))?;
    if raw != json!({ b.uid.clone(): { "screen": true } }) {
        return Err(format!("plateia fora do formato do site: {raw}").into());
    }
    let preview = "data:image/jpeg;base64,/9j/4AAQSkZJRgABAQ==";
    room_b.publish_preview("screen", preview)?;
    if nimbo_core::room::load_previews(db_a, "competitivo", &b.uid)
        .get("screen")
        .map(String::as_str)
        != Some(preview)
    {
        return Err("a prévia de B não chegou a A".into());
    }
    if room_b
        .publish_preview("screen", "data:image/svg+xml;base64,PHN2Zz4=")
        .is_ok()
    {
        return Err("prévia em formato não aceito foi gravada".into());
    }
    room_a.watch_previews(true);
    wait_until("os cartões de A recebem a prévia", || {
        room_a
            .snapshot()
            .previews
            .get(&key_b)
            .is_some_and(|data| data == preview)
    })?;
    room_a.watch_previews(false);
    wait_until("sem cartões, a prévia sai da memória", || {
        room_a.snapshot().previews.is_empty()
    })?;
    room_a.set_watching(&[]);
    wait_until("A sai da plateia", || {
        !room_b.snapshot().watchers.contains_key(&key_b)
    })?;
    step("plateia e prévia: gravadas no formato do site, lidas só quando pedidas");

    // Queda de quem transmite: o servidor tira a live, e ela é reanunciada quando a conexão volta.
    db_b.debug_drop_connection();
    wait_until("a live de B some na queda", || live_of_b().is_none())?;
    wait_until("a live de B volta, reanunciada", || {
        live_of_b().is_some_and(|live| live.stream_id == "tela-de-b")
    })?;
    wait_until("B conta a reconexão", || room_b.snapshot().reconnects == 1)?;
    room_b.unpublish_stream("screen");
    wait_until("a live de B some ao ser retirada", || live_of_b().is_none())?;
    let game = "Jogo de teste com um nome comprido demais para caber no limite do site";
    room_b.publish_stream("screen", "tela-de-b-2", false, game)?;
    wait_until("a live nova de B aparece, sem som", || {
        live_of_b().is_some_and(|live| live.stream_id == "tela-de-b-2" && !live.sound)
    })?;
    let live = live_of_b().ok_or("live de B sumiu")?;
    let late = (db_a.server_now_ms() - live.started_at).abs();
    if live.game.chars().count() != 48 || !game.starts_with(&live.game) || late > 5_000 {
        return Err(format!(
            "jogo ou início fora do esperado: {:?}, {late} ms",
            live.game
        )
        .into());
    }
    room_b.leave();
    wait_until("sair do canal tira a live", || live_of_b().is_none())?;
    room_a.leave();
    step("live própria: reanunciada depois da queda, retirada a pedido e ao sair do canal");

    db_a.close();
    db_b.close();
    Ok(())
}
