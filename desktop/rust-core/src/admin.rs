//! Gravações da administração da comunidade: as mesmas de `src/community.ts` do site, no mesmo
//! formato e com as mesmas gravações juntas (tudo ou nada). Quem pode o quê é decidido pelas regras
//! do banco (`scripts/build-rules.mjs`); a interface só esconde o que a conta não pode fazer.
//!
//! Categorias e canais têm índices só com ids, lidos só por quem enxerga o que eles listam (ver
//! `community.rs`). Toda função daqui que cria, move, apaga ou muda os cargos de um lugar grava o
//! índice junto, em duas gravações (`enter_then_leave`): primeiro o que entra, depois o que sai.
//! Mudança que não mexe em índice nenhum (nível de um lugar, cargos da categoria padrão e dos canais
//! do sistema) carimba `accessRev`, e os apps abertos conferem de novo o que podem ver.
//!
//! Todas bloqueiam até o servidor responder: chame fora da thread que desenha.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use serde_json::{Map, json};

use crate::Json;
use crate::community::{Category, Channel, DEFAULT_CATEGORY, Level, SYSTEM_CHANNELS};
use crate::group::ManagerPerms;
use crate::rtdb::{Db, DbError, push_id};

/// Quantos cargos uma categoria ou canal aceita (as regras só olham as posições "0".."4").
pub const ROLE_SLOTS: usize = 5;

fn invalid(message: &str) -> DbError {
    DbError::Server(message.to_owned())
}

/// Nome de canal ou categoria: de 2 a 32 caracteres (as regras conferem o mesmo).
pub fn name_error(name: &str) -> Option<&'static str> {
    let length = name.trim().chars().count();
    (!(2..=32).contains(&length)).then_some("Use de 2 a 32 caracteres.")
}

/// Nome de cargo: de 2 a 24 caracteres.
pub fn role_name_error(name: &str) -> Option<&'static str> {
    let length = name.trim().chars().count();
    (!(2..=24).contains(&length)).then_some("Use de 2 a 24 caracteres.")
}

/// Cor de cargo no formato `#rrggbb`.
pub fn valid_color(color: &str) -> bool {
    color.len() == 7 && color.starts_with('#') && color[1..].chars().all(|c| c.is_ascii_hexdigit())
}

pub fn is_system_channel(id: &str) -> bool {
    SYSTEM_CHANNELS.iter().any(|(known, ..)| *known == id)
}

/// Lista de cargos no formato que as regras leem: posições "0".."4".
fn slots(role_ids: &[String]) -> Json {
    if role_ids.is_empty() {
        return Json::Null;
    }
    Json::Object(
        role_ids
            .iter()
            .take(ROLE_SLOTS)
            .enumerate()
            .map(|(i, id)| (i.to_string(), json!(id)))
            .collect(),
    )
}

/// Carimbo de "alguma permissão mudou": a hora do servidor em `accessRev`. É só um número; não diz
/// o que mudou nem onde.
fn stamp(changes: &mut Map<String, Json>) {
    changes.insert("accessRev".into(), json!({ ".sv": "timestamp" }));
}

/// A ordem de uma categoria como o banco guarda (número inteiro quando é inteiro).
fn order_value(order: f64) -> Json {
    if order.fract() == 0.0 && order.abs() < 9e15 {
        json!(order as i64)
    } else {
        json!(order)
    }
}

/// Os índices mudam em duas gravações: primeiro o que entra, depois o que sai. Cada pessoa acompanha
/// um canal por um índice; se a saída chegasse antes da entrada, o canal sumiria por um instante e
/// quem estivesse nele seria tirado da live (`enterThenLeave` no site).
fn enter_then_leave(
    db: &Db,
    enter: Map<String, Json>,
    leave: Map<String, Json>,
) -> Result<(), DbError> {
    if !enter.is_empty() {
        db.update("community", Json::Object(enter))?;
    }
    if !leave.is_empty() {
        db.update("community", Json::Object(leave))?;
    }
    Ok(())
}

/// Dá ou tira um cargo: `memberRoles` (o que as regras consultam) e `roleMembers` (o contrário)
/// gravados juntos, como `setMemberRole` no site.
pub fn set_member_role(db: &Db, uid: &str, role: &str, on: bool) -> Result<(), DbError> {
    let value = if on { json!(true) } else { Json::Null };
    db.update("community", json!({ format!("memberRoles/{uid}/{role}"): value, format!("roleMembers/{role}/{uid}"): value }))
}

/// Nível de administração (só o proprietário grava; ninguém vira proprietário por aqui).
pub fn set_level(db: &Db, uid: &str, level: Level) -> Result<(), DbError> {
    let value = match level {
        Level::Admin => "admin",
        Level::Member => "member",
        Level::Owner => return Err(invalid("Nível inválido")),
    };
    db.set(&format!("community/roles/{uid}"), json!(value))
}

/// Revogar tira tudo o que dava acesso: aprovação, nível, cargos e a permissão de rede. Nome e foto
/// ficam (`revokeMember` no site).
pub fn revoke_member(db: &Db, uid: &str, roles: &BTreeSet<String>) -> Result<(), DbError> {
    let mut changes = Map::new();
    for path in ["approved", "roles", "netAdmins", "managers", "memberRoles"] {
        changes.insert(format!("{path}/{uid}"), Json::Null);
    }
    for role in roles {
        changes.insert(format!("roleMembers/{role}/{uid}"), Json::Null);
    }
    db.update("community", Json::Object(changes))
}

/// Aprova já nos cargos escolhidos. Quem entra começa do zero: nível e cargos de uma passagem
/// anterior não voltam (`approveMember` no site). `requested` é o grupo do convite pelo qual a pessoa
/// pediu (vazio sem convite): o pedido sai da fila dele na mesma gravação.
pub fn approve_member(
    db: &Db,
    uid: &str,
    roles: &[String],
    requested: &str,
) -> Result<(), DbError> {
    let mut changes = Map::new();
    changes.insert(format!("approved/{uid}"), json!(true));
    changes.insert(format!("roles/{uid}"), Json::Null);
    let mine: Map<String, Json> = roles.iter().map(|id| (id.clone(), json!(true))).collect();
    changes.insert(
        format!("memberRoles/{uid}"),
        if mine.is_empty() {
            Json::Null
        } else {
            Json::Object(mine)
        },
    );
    for id in roles {
        changes.insert(format!("roleMembers/{id}/{uid}"), json!(true));
    }
    if !requested.is_empty() {
        changes.insert(format!("roleRequests/{requested}/{uid}"), Json::Null);
    }
    db.update("community", Json::Object(changes))?;
    let _ = db.remove(&format!("community/requests/{uid}"));
    Ok(())
}

/// Quem já é membro e pediu, por convite, a entrada em outro grupo: ganha os cargos marcados e o
/// pedido sai das duas filas, sem mexer no nível nem nos cargos que a pessoa já tinha.
pub fn grant_requested_roles(
    db: &Db,
    uid: &str,
    roles: &[String],
    requested: &str,
) -> Result<(), DbError> {
    let mut changes = Map::new();
    for id in roles {
        changes.insert(format!("memberRoles/{uid}/{id}"), json!(true));
        changes.insert(format!("roleMembers/{id}/{uid}"), json!(true));
    }
    if !requested.is_empty() {
        changes.insert(format!("roleRequests/{requested}/{uid}"), Json::Null);
    }
    changes.insert(format!("requests/{uid}"), Json::Null);
    db.update("community", Json::Object(changes))
}

/// Recusa um pedido de entrada; o que veio por convite sai também da fila do grupo.
pub fn reject_request(db: &Db, uid: &str, requested: &str) -> Result<(), DbError> {
    let mut changes = Map::new();
    changes.insert(format!("requests/{uid}"), Json::Null);
    if !requested.is_empty() {
        changes.insert(format!("roleRequests/{requested}/{uid}"), Json::Null);
    }
    db.update("community", Json::Object(changes))
}

/// Cria um cargo e devolve o id.
pub fn create_role(db: &Db, name: &str, color: &str) -> Result<String, DbError> {
    if let Some(error) = role_name_error(name) {
        return Err(invalid(error));
    }
    if !valid_color(color) {
        return Err(invalid("Cor inválida"));
    }
    let id = push_id(db.server_now_ms());
    db.set(
        &format!("community/roleDefs/{id}"),
        json!({ "name": name.trim(), "color": color, "createdAt": db.server_now_ms() }),
    )?;
    Ok(id)
}

pub fn update_role(db: &Db, id: &str, name: &str, color: &str) -> Result<(), DbError> {
    if let Some(error) = role_name_error(name) {
        return Err(invalid(error));
    }
    if !valid_color(color) {
        return Err(invalid("Cor inválida"));
    }
    db.update(
        &format!("community/roleDefs/{id}"),
        json!({ "name": name.trim(), "color": color }),
    )
}

/// O que o proprietário lê da comunidade e que excluir um cargo precisa saber: quem tem e quem cuida
/// de cada cargo, os cargos de cada lugar e, para devolver aos índices abertos o que era só desse
/// cargo, as categorias (a ordem) e os canais (a categoria de cada um).
#[derive(Clone, Copy)]
pub struct RoleUse<'a> {
    pub member_roles: &'a BTreeMap<String, BTreeSet<String>>,
    pub category_roles: &'a BTreeMap<String, Vec<String>>,
    pub channel_roles: &'a BTreeMap<String, Vec<String>>,
    pub managers: &'a BTreeMap<String, BTreeMap<String, ManagerPerms>>,
    pub categories: &'a BTreeMap<String, Category>,
    pub channels: &'a BTreeMap<String, Channel>,
}

/// Excluir um cargo também o tira das pessoas e das categorias e canais. O convite do cargo, a fila
/// de pedidos, os bloqueados, os índices dele e quem cuidava dele saem junto. O que era só desse
/// cargo volta a ficar aberto, e por isso entra nos índices abertos antes de o cargo sair.
pub fn delete_role(db: &Db, id: &str, known: &RoleUse) -> Result<(), DbError> {
    let RoleUse {
        member_roles,
        category_roles,
        channel_roles,
        managers,
        categories,
        channels,
    } = *known;
    let mut enter = Map::new();
    let mut changes = Map::new();
    for path in [
        "roleDefs",
        "roleMembers",
        "roleRequests",
        "roleBans",
        "roleInvites",
        "roleCategories",
        "roleChannels",
    ] {
        changes.insert(format!("{path}/{id}"), Json::Null);
    }
    let invite = db
        .get(&format!("community/roleInvites/{id}"))
        .ok()
        .and_then(|code| code.as_str().map(str::to_owned))
        .unwrap_or_default();
    if !invite.is_empty() {
        changes.insert(format!("invites/{invite}"), Json::Null);
    }
    for (uid, roles) in managers {
        if roles.contains_key(id) {
            changes.insert(format!("managers/{uid}/{id}"), Json::Null);
        }
    }
    for (uid, roles) in member_roles {
        if roles.contains(id) {
            changes.insert(format!("memberRoles/{uid}/{id}"), Json::Null);
        }
    }
    let without = |list: &[String]| -> Vec<String> {
        list.iter().filter(|role| *role != id).cloned().collect()
    };
    for (target, list) in category_roles {
        if !list.iter().any(|role| role == id) {
            continue;
        }
        let rest = without(list);
        enter.insert(format!("categoryRoles/{target}"), slots(&rest));
        if target == DEFAULT_CATEGORY {
            stamp(&mut enter);
        } else if let Some(category) = categories.get(target).filter(|_| rest.is_empty()) {
            enter.insert(format!("categoryIds/{target}"), order_value(category.order));
        }
    }
    for (target, list) in channel_roles {
        if !list.iter().any(|role| role == id) {
            continue;
        }
        let rest = without(list);
        enter.insert(format!("channelRoles/{target}"), slots(&rest));
        if is_system_channel(target) {
            stamp(&mut enter);
        } else if let Some(channel) = channels.get(target).filter(|_| rest.is_empty()) {
            enter.insert(
                format!("categoryChannels/{}/{target}", channel.category_id),
                json!(true),
            );
        }
    }
    enter_then_leave(db, enter, changes)
}

/// Nível mínimo de uma categoria ou canal (`categoryAccess`/`channelAccess`). O nível não mexe em
/// índice nenhum: quem perde ou ganha o acesso só fica sabendo pelo carimbo.
pub fn set_access(db: &Db, category: bool, id: &str, level: Level) -> Result<(), DbError> {
    let value = match level {
        Level::Owner => "owner",
        Level::Admin => "admin",
        Level::Member => "member",
    };
    let node = if category {
        "categoryAccess"
    } else {
        "channelAccess"
    };
    let mut changes = Map::new();
    changes.insert(format!("{node}/{id}"), json!(value));
    stamp(&mut changes);
    db.update("community", Json::Object(changes))
}

/// Cargos que veem uma categoria (só o proprietário grava; no máximo 5; vazio = todos que passam
/// pelo nível). `previous`: os cargos de antes; `order`: a ordem da categoria, para ela voltar à lista
/// aberta quando ficar sem cargo. O índice acompanha: com cargo, a categoria fica só no índice de
/// cada cargo; sem cargo, na lista aberta a todos.
pub fn set_category_roles(
    db: &Db,
    id: &str,
    role_ids: &[String],
    previous: &[String],
    order: f64,
) -> Result<(), DbError> {
    let next: Vec<String> = role_ids.iter().take(ROLE_SLOTS).cloned().collect();
    let mut enter = Map::new();
    let mut leave = Map::new();
    enter.insert(format!("categoryRoles/{id}"), slots(&next));
    for role in &next {
        enter.insert(format!("roleCategories/{role}/{id}"), json!(true));
    }
    for role in previous.iter().filter(|role| !next.contains(role)) {
        leave.insert(format!("roleCategories/{role}/{id}"), Json::Null);
    }
    // A categoria padrão não fica na lista aberta: o app pergunta por ela direto, então avisa pelo carimbo.
    if id == DEFAULT_CATEGORY {
        stamp(&mut enter);
    } else if next.is_empty() {
        enter.insert(format!("categoryIds/{id}"), order_value(order));
    } else {
        leave.insert(format!("categoryIds/{id}"), Json::Null);
    }
    enter_then_leave(db, enter, leave)
}

/// Cargos próprios de um canal (só o proprietário grava). `category`: a categoria dele, de cujo índice
/// ele sai ao ganhar um cargo (e para o qual volta ao ficar sem nenhum).
pub fn set_channel_roles(
    db: &Db,
    id: &str,
    role_ids: &[String],
    previous: &[String],
    category: &str,
) -> Result<(), DbError> {
    let next: Vec<String> = role_ids.iter().take(ROLE_SLOTS).cloned().collect();
    let mut enter = Map::new();
    let mut leave = Map::new();
    enter.insert(format!("channelRoles/{id}"), slots(&next));
    for role in &next {
        enter.insert(format!("roleChannels/{role}/{id}"), json!(true));
    }
    for role in previous.iter().filter(|role| !next.contains(role)) {
        leave.insert(format!("roleChannels/{role}/{id}"), Json::Null);
    }
    if is_system_channel(id) {
        stamp(&mut enter);
    } else if next.is_empty() {
        enter.insert(format!("categoryChannels/{category}/{id}"), json!(true));
    } else {
        leave.insert(format!("categoryChannels/{category}/{id}"), Json::Null);
    }
    enter_then_leave(db, enter, leave)
}

pub fn create_channel(
    db: &Db,
    uid: &str,
    name: &str,
    description: &str,
    category: &str,
) -> Result<String, DbError> {
    if let Some(error) = name_error(name) {
        return Err(invalid(error));
    }
    let id = push_id(db.server_now_ms());
    let description: String = description.trim().chars().take(160).collect();
    db.update(
        "community",
        json!({
            format!("channels/{id}"): {
                "name": name.trim(),
                "categoryId": category,
                "description": description,
                "createdBy": uid,
                "createdAt": db.server_now_ms(),
                "visibility": "public",
                "enabled": true,
            },
            // Canal novo não tem cargo próprio: entra no índice da categoria dele.
            format!("categoryChannels/{category}/{id}"): true,
        }),
    )?;
    Ok(id)
}

/// Nome e descrição de um canal (os padrão não mudam). A categoria muda em `move_channel`.
pub fn edit_channel(db: &Db, id: &str, name: &str, description: &str) -> Result<(), DbError> {
    if is_system_channel(id) {
        return Err(invalid("Canais padrão não podem ser editados"));
    }
    if let Some(error) = name_error(name) {
        return Err(invalid(error));
    }
    let description: String = description.trim().chars().take(160).collect();
    db.update(
        &format!("community/channels/{id}"),
        json!({ "name": name.trim(), "description": description }),
    )
}

/// Leva o canal para outra categoria. `own_roles`: o canal tem cargo próprio (fica no índice do
/// cargo, não no da categoria, e por isso só o campo muda).
pub fn move_channel(
    db: &Db,
    id: &str,
    from: &str,
    to: &str,
    own_roles: bool,
) -> Result<(), DbError> {
    if is_system_channel(id) {
        return Err(invalid("Canais padrão não podem ser editados"));
    }
    if from == to {
        return Ok(());
    }
    let field = format!("channels/{id}/categoryId");
    if own_roles {
        return db.update("community", json!({ field: to }));
    }
    let entered = db.update(
        "community",
        json!({ field.clone(): to, format!("categoryChannels/{to}/{id}"): true }),
    );
    match entered {
        Ok(()) => {}
        // Índice fora do lugar (o app do proprietário, no site, acerta sozinho): muda só o canal.
        Err(DbError::Denied) => return db.update("community", json!({ field: to })),
        Err(other) => return Err(other),
    }
    let _ = db.remove(&format!("community/categoryChannels/{from}/{id}"));
    Ok(())
}

/// Um emoji cabe em até 16 unidades (um emoji pode ocupar várias), como as regras conferem.
pub fn valid_icon(icon: &str) -> bool {
    (1..=16).contains(&icon.encode_utf16().count())
}

/// Emoji de um canal ou de uma categoria (vazio tira). Os lugares que vêm com o Nimbo não têm nó
/// próprio: o emoji deles fica em `systemIcons`, que só o proprietário grava (`setIcon` do site).
pub fn set_icon(db: &Db, category: bool, id: &str, icon: &str) -> Result<(), DbError> {
    if !icon.is_empty() && !valid_icon(icon) {
        return Err(invalid("Emoji inválido"));
    }
    let fixed = if category {
        id == DEFAULT_CATEGORY
    } else {
        is_system_channel(id)
    };
    let path = if fixed {
        format!("community/systemIcons/{id}")
    } else if category {
        format!("community/categories/{id}/icon")
    } else {
        format!("community/channels/{id}/icon")
    };
    if icon.is_empty() {
        db.remove(&path)
    } else {
        db.set(&path, json!(icon))
    }
}

/// Depois de arrastar: `others` são os vizinhos (sem quem foi arrastado), já na ordem, e `index` é
/// onde o item caiu entre eles. Só ele muda de posição, para um valor entre os dois vizinhos: assim
/// o que esta conta não enxerga (canal ou categoria de um cargo que ela não tem) fica onde estava.
/// Sem espaço entre os vizinhos, todos são renumerados (`placed` do site).
pub fn placed(others: &[(String, f64)], id: &str, index: usize) -> Vec<(String, f64)> {
    let index = index.min(others.len());
    let before = index.checked_sub(1).map(|i| others[i].1);
    let after = others.get(index).map(|(_, slot)| *slot);
    let slot = match (before, after) {
        (None, None) => 1000.0,
        (None, Some(after)) => after - 1000.0,
        (Some(before), None) => before + 1000.0,
        (Some(before), Some(after)) => (before + after) / 2.0,
    };
    if before.is_none_or(|before| slot > before) && after.is_none_or(|after| slot < after) {
        return vec![(id.to_owned(), slot)];
    }
    let mut ids: Vec<&str> = others.iter().map(|(other, _)| other.as_str()).collect();
    ids.insert(index, id);
    ids.into_iter()
        .enumerate()
        .map(|(i, other)| (other.to_owned(), (i + 1) as f64 * 1000.0))
        .collect()
}

/// Põe o canal na posição `index` da categoria. `from`: a categoria de antes e se o canal tem cargo
/// próprio; quando ele vem de outra categoria, muda de categoria antes (`placeChannel` do site).
pub fn place_channel(
    db: &Db,
    id: &str,
    category: &str,
    others: &[(String, f64)],
    index: usize,
    from: Option<(&str, bool)>,
) -> Result<(), DbError> {
    if is_system_channel(id) {
        return Err(invalid("Canais padrão ficam sempre em cima"));
    }
    if let Some((previous, own_roles)) = from {
        move_channel(db, id, previous, category, own_roles)?;
    }
    let mut changes = Map::new();
    for (channel, slot) in placed(others, id, index) {
        changes.insert(format!("channels/{channel}/order"), order_value(slot));
    }
    db.update("community", Json::Object(changes))
}

/// Põe a categoria na posição `index` (a padrão fica sempre em cima). As abertas levam a ordem
/// também no índice `categoryIds`. `category_roles`: os cargos de cada categoria, até onde esta conta
/// sabe (`placeCategory` do site).
pub fn place_category(
    db: &Db,
    id: &str,
    others: &[(String, f64)],
    index: usize,
    category_roles: &BTreeMap<String, Vec<String>>,
) -> Result<(), DbError> {
    if id == DEFAULT_CATEGORY {
        return Err(invalid("A categoria padrão fica sempre em cima"));
    }
    let mut changes = Map::new();
    for (category, slot) in placed(others, id, index) {
        changes.insert(format!("categories/{category}/order"), order_value(slot));
        if category_roles.get(&category).is_none_or(Vec::is_empty) {
            changes.insert(format!("categoryIds/{category}"), order_value(slot));
        }
    }
    db.update("community", Json::Object(changes))
}

/// `category` e `role_ids`: onde o canal está nos índices (a categoria dele e os cargos próprios, até
/// onde esta conta sabe).
pub fn delete_channel(
    db: &Db,
    id: &str,
    category: &str,
    role_ids: &[String],
) -> Result<(), DbError> {
    if is_system_channel(id) {
        return Err(invalid("Canais padrão não podem ser excluídos"));
    }
    let mut changes = Map::new();
    changes.insert(format!("channels/{id}"), Json::Null);
    changes.insert(format!("categoryChannels/{category}/{id}"), Json::Null);
    for role in role_ids {
        changes.insert(format!("roleChannels/{role}/{id}"), Json::Null);
    }
    db.update("community", Json::Object(changes))?;
    let _ = db.remove(&format!("community/channelAccess/{id}"));
    let _ = db.remove(&format!("community/channelRoles/{id}"));
    // A sala do canal (presença, lives, sinalização) não tem mais dono: sem isso as sessões ficam presas.
    let _ = db.remove(&format!("rooms/{id}"));
    Ok(())
}

/// Cria uma categoria e devolve o id. `roles` são os grupos que vão enxergá-la, gravados junto: o
/// proprietário pode criar uma categoria aberta (sem grupo); o administrador só cria já presa a um
/// grupo de que ele cuida, senão ela nasceria aberta a todos os grupos (as regras recusam).
pub fn create_category(
    db: &Db,
    uid: &str,
    name: &str,
    roles: &[String],
) -> Result<String, DbError> {
    if let Some(error) = name_error(name) {
        return Err(invalid(error));
    }
    let id = push_id(db.server_now_ms());
    let order = db.server_now_ms();
    let mut changes = Map::new();
    changes.insert(
        format!("categories/{id}"),
        json!({ "name": name.trim(), "createdAt": order, "createdBy": uid, "order": order }),
    );
    // Com cargo, a categoria entra só no índice do cargo; sem cargo, na lista aberta a todos.
    if roles.is_empty() {
        changes.insert(format!("categoryIds/{id}"), json!(order));
    } else {
        changes.insert(format!("categoryRoles/{id}"), slots(roles));
        for role in roles.iter().take(ROLE_SLOTS) {
            changes.insert(format!("roleCategories/{role}/{id}"), json!(true));
        }
    }
    db.update("community", Json::Object(changes))?;
    Ok(id)
}

pub fn rename_category(db: &Db, id: &str, name: &str) -> Result<(), DbError> {
    if id == DEFAULT_CATEGORY {
        return Err(invalid("Categoria padrão não pode ser renomeada"));
    }
    if let Some(error) = name_error(name) {
        return Err(invalid(error));
    }
    db.update(
        &format!("community/categories/{id}"),
        json!({ "name": name.trim() }),
    )
}

/// `role_ids`: os cargos em cujo índice a categoria está, até onde esta conta sabe.
pub fn delete_category(db: &Db, id: &str, role_ids: &[String]) -> Result<(), DbError> {
    if id == DEFAULT_CATEGORY {
        return Err(invalid("Categoria padrão não pode ser excluída"));
    }
    let mut changes = Map::new();
    changes.insert(format!("categories/{id}"), Json::Null);
    changes.insert(format!("categoryIds/{id}"), Json::Null);
    changes.insert(format!("categoryChannels/{id}"), Json::Null);
    for role in role_ids {
        changes.insert(format!("roleCategories/{role}/{id}"), Json::Null);
    }
    db.update("community", Json::Object(changes))?;
    let _ = db.remove(&format!("community/categoryAccess/{id}"));
    let _ = db.remove(&format!("community/categoryRoles/{id}"));
    Ok(())
}

/// Ordem para quem está num canal: sair dele (sem `to`) ou ir para outro (`orderMember` do site).
/// Quem cumpre é o app da própria pessoa, que só entra no destino se ela mesma tiver acesso. As
/// regras só deixam ordenar a equipe que enxerga o canal, a quem está nele, e nunca ao proprietário.
pub fn order_member(
    db: &Db,
    room: &str,
    uid: &str,
    by: &str,
    to: Option<&str>,
) -> Result<(), DbError> {
    let mut order = json!({ "by": by, "at": { ".sv": "timestamp" } });
    if let Some(to) = to {
        order["to"] = json!(to);
    }
    db.set(&format!("rooms/{room}/orders/{uid}"), order)
}

/// Quanto o app da pessoa tem para obedecer antes de a sessão dela ser removida.
const DISCONNECT_WAIT: Duration = Duration::from_secs(3);

/// Desconecta alguém do canal. Se o app da pessoa não sair em 3 s (sessão travada, ou app que ainda
/// não conhece as ordens), a sessão é removida. Bloqueia esse tempo: chame fora da thread que desenha.
pub fn disconnect_member(db: &Db, room: &str, uid: &str, by: &str) -> Result<(), DbError> {
    order_member(db, room, uid, by, None)?;
    std::thread::sleep(DISCONNECT_WAIT);
    let still = db
        .get(&format!("rooms/{room}/members/{uid}"))
        .is_ok_and(|entry| !entry.is_null());
    let done = if still {
        remove_room_session(db, room, uid)
    } else {
        Ok(())
    };
    let _ = db.remove(&format!("rooms/{room}/orders/{uid}"));
    done
}

/// Limpa uma sessão abandonada num canal (navegador fechado antes do "ao desconectar" ser gravado).
pub fn remove_room_session(db: &Db, room: &str, uid: &str) -> Result<(), DbError> {
    db.remove(&format!("rooms/{room}/streams/{uid}"))?;
    let _ = db.remove(&format!("rooms/{room}/watching/{uid}"));
    let _ = db.remove(&format!("rooms/{room}/previews/{uid}"));
    db.remove(&format!("rooms/{room}/members/{uid}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_lists_use_fixed_slots() {
        assert_eq!(slots(&[]), Json::Null);
        let ids: Vec<String> = (0..7).map(|i| format!("r{i}")).collect();
        let value = slots(&ids);
        assert_eq!(value.as_object().map(Map::len), Some(ROLE_SLOTS));
        assert_eq!(value["0"], json!("r0"));
        assert_eq!(value["4"], json!("r4"));
    }

    /// Arrastar muda só quem foi arrastado, para um valor entre os vizinhos; sem espaço entre eles,
    /// todos são renumerados.
    #[test]
    fn dragging_moves_only_what_was_dragged() {
        let slots = |list: &[(&str, f64)]| -> Vec<(String, f64)> {
            list.iter()
                .map(|(id, slot)| ((*id).to_owned(), *slot))
                .collect()
        };
        let others = slots(&[("a", 100.0), ("b", 200.0), ("c", 300.0)]);
        assert_eq!(placed(&[], "x", 0), slots(&[("x", 1000.0)]));
        assert_eq!(placed(&others, "x", 0), slots(&[("x", -900.0)]));
        assert_eq!(placed(&others, "x", 1), slots(&[("x", 150.0)]));
        assert_eq!(placed(&others, "x", 3), slots(&[("x", 1300.0)]));
        // Índice além do fim vale como o fim.
        assert_eq!(placed(&others, "x", 9), slots(&[("x", 1300.0)]));
        // Vizinhos na mesma posição (dois canais criados no mesmo instante): renumera todos.
        let tied = slots(&[("a", 100.0), ("b", 100.0)]);
        assert_eq!(
            placed(&tied, "x", 1),
            slots(&[("a", 1000.0), ("x", 2000.0), ("b", 3000.0)])
        );
        // Sem casas decimais sobrando entre os dois: também renumera.
        let tight = slots(&[("a", 1.0), ("b", f64::from_bits(1.0f64.to_bits() + 1))]);
        assert_eq!(placed(&tight, "x", 1).len(), 3);
    }

    #[test]
    fn icons_fit_the_rules() {
        assert!(!valid_icon(""));
        assert!(valid_icon("🎮"));
        // Emoji composto (várias unidades) ainda cabe; texto longo, não.
        assert!(valid_icon("🕹️") && valid_icon("👨‍👩‍👧"));
        assert!(!valid_icon(&"🎮".repeat(9)));
    }

    #[test]
    fn names_and_colors_follow_the_rules() {
        assert!(name_error("a").is_some());
        assert!(name_error(" ab ").is_none());
        assert!(name_error(&"x".repeat(33)).is_some());
        assert!(role_name_error(&"x".repeat(25)).is_some());
        assert!(valid_color("#7c6cFF"));
        assert!(!valid_color("7c6cff"));
        assert!(!valid_color("#7c6cfg"));
    }
}
