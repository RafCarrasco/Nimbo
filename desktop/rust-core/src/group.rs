//! Grupos: um cargo funciona como um ambiente fechado, com pessoas, canais e quem cuida dele. Aqui
//! ficam as gravações de quem cuida de um grupo, do convite, do pedido de entrada, do apelido e do
//! banimento, e a leitura do painel "Meu grupo". Espelha a parte "Pessoas, gerentes de cargo,
//! convites e banimento" de `src/community.ts` do site: os mesmos caminhos e, onde as regras exigem,
//! as mesmas gravações juntas (tudo ou nada).
//!
//! Quem pode o quê é decidido pelas regras do banco (`scripts/build-rules.mjs`). Nada aqui confere
//! permissão: a interface esconde o que a conta não pode fazer e o banco recusa o resto.
//!
//! As gravações bloqueiam até o servidor responder: chame fora da thread que desenha.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, Weak};

use serde_json::{Map, json};

use crate::Json;
use crate::rtdb::{Db, DbError, Event, ListenId};

/// O que quem cuida de um grupo pode fazer nele: aceitar pedidos de entrada (e cuidar do convite)
/// e/ou cuidar das pessoas (tirar do grupo e bloquear a volta).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ManagerPerms {
    pub accept: bool,
    pub members: bool,
}

impl ManagerPerms {
    pub fn any(self) -> bool {
        self.accept || self.members
    }

    pub(crate) fn parse(value: &Json) -> ManagerPerms {
        ManagerPerms {
            accept: value["accept"] == true,
            members: value["members"] == true,
        }
    }
}

/// Apelido (e nome de perfil): de 3 a 24 caracteres, como `nicknameError` no site.
pub fn nick_error(name: &str) -> Option<&'static str> {
    let length = name.trim().encode_utf16().count();
    (!(3..=24).contains(&length)).then_some("Use de 3 a 24 caracteres.")
}

/// Corta o texto no tamanho que as regras contam (unidades UTF-16, como o `.length` do site).
fn clip(text: &str, limit: usize) -> String {
    let mut used = 0;
    text.chars()
        .take_while(|c| {
            used += c.len_utf16();
            used <= limit
        })
        .collect()
}

/// Escolhe (ou tira, com `None`) quem cuida de um grupo. Só o proprietário consegue gravar. Quem
/// cuida de um grupo faz parte dele: sem o cargo, não veria os canais nem as pessoas que administra.
pub fn set_manager(
    db: &Db,
    uid: &str,
    role: &str,
    perms: Option<ManagerPerms>,
) -> Result<(), DbError> {
    let mut changes = Map::new();
    match perms.filter(|perms| perms.any()) {
        Some(perms) => {
            let mut value = Map::new();
            if perms.accept {
                value.insert("accept".into(), json!(true));
            }
            if perms.members {
                value.insert("members".into(), json!(true));
            }
            changes.insert(format!("managers/{uid}/{role}"), Json::Object(value));
            changes.insert(format!("memberRoles/{uid}/{role}"), json!(true));
            changes.insert(format!("roleMembers/{role}/{uid}"), json!(true));
        }
        None => drop(changes.insert(format!("managers/{uid}/{role}"), Json::Null)),
    }
    db.update("community", Json::Object(changes))
}

/// Apelido dado pelo proprietário: aparece no lugar do nome que a pessoa escolheu. `None` (ou vazio)
/// volta ao nome dela.
pub fn set_nick(db: &Db, uid: &str, name: Option<&str>) -> Result<(), DbError> {
    let path = format!("community/nicks/{uid}");
    match name.map(str::trim).filter(|name| !name.is_empty()) {
        Some(name) => db.set(&path, json!(name)),
        None => db.remove(&path),
    }
}

/// Banir tira tudo o que dava acesso, como revogar, e impede a pessoa de pedir a entrada de novo.
/// `roles` são os cargos dela (para o índice `roleMembers` sair junto).
pub fn ban_member(db: &Db, uid: &str, name: &str, roles: &BTreeSet<String>) -> Result<(), DbError> {
    let mut ban = json!({ "at": db.server_now_ms() });
    if !name.is_empty() {
        ban["name"] = json!(clip(name, 60));
    }
    let mut changes = Map::new();
    changes.insert(format!("banned/{uid}"), ban);
    for path in [
        "approved",
        "roles",
        "netAdmins",
        "managers",
        "memberRoles",
        "requests",
    ] {
        changes.insert(format!("{path}/{uid}"), Json::Null);
    }
    for role in roles {
        changes.insert(format!("roleMembers/{role}/{uid}"), Json::Null);
    }
    db.update("community", Json::Object(changes))
}

pub fn unban_member(db: &Db, uid: &str) -> Result<(), DbError> {
    db.remove(&format!("community/banned/{uid}"))
}

/// Tira a pessoa de um grupo e impede que ela peça para entrar nele de novo (quem cuida das pessoas
/// do grupo, ou o proprietário).
pub fn block_from_role(db: &Db, uid: &str, role: &str) -> Result<(), DbError> {
    db.update(
        "community",
        json!({
            format!("memberRoles/{uid}/{role}"): null,
            format!("roleMembers/{role}/{uid}"): null,
            format!("roleBans/{role}/{uid}"): db.server_now_ms(),
        }),
    )
}

pub fn unblock_from_role(db: &Db, uid: &str, role: &str) -> Result<(), DbError> {
    db.remove(&format!("community/roleBans/{role}/{uid}"))
}

/// Letras e números que não se confundem ao ler (sem `l`, `o`, `0`, `1`), como no site.
const INVITE_ALPHABET: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";

fn new_invite_code() -> Result<String, DbError> {
    let mut bytes = [0u8; 12];
    // O código é o segredo do convite: sem fonte de acaso de verdade, é melhor não criar.
    getrandom::fill(&mut bytes)
        .map_err(|_| DbError::Server("Não deu para gerar o código do convite".into()))?;
    Ok(bytes
        .iter()
        .map(|b| char::from(INVITE_ALPHABET[usize::from(b % 32)]))
        .collect())
}

/// Código de convite a partir do que a pessoa colou: o link inteiro (`.../?convite=CODIGO`) ou só o
/// código. `None` quando não tem o formato de um código (12 a 40 letras, números ou hífen).
pub fn invite_code(text: &str) -> Option<String> {
    let text = text.trim();
    let code = match text.split_once("convite=") {
        Some((_, rest)) => rest
            .split(|c: char| c == '&' || c == '#' || c.is_whitespace())
            .next()
            .unwrap_or(""),
        None => text,
    };
    let valid = (12..=40).contains(&code.len())
        && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    valid.then(|| code.to_owned())
}

/// Link do convite, no endereço do site (`inviteLink` no site).
pub fn invite_link(site: &str, code: &str) -> String {
    format!("{}/?convite={code}", site.trim_end_matches('/'))
}

/// Gera um convite novo para o grupo; o anterior (se houver) deixa de valer na mesma gravação.
pub fn renew_invite(db: &Db, role: &str, uid: &str, previous: &str) -> Result<String, DbError> {
    let code = new_invite_code()?;
    let mut changes = Map::new();
    changes.insert(
        format!("invites/{code}"),
        json!({ "roleId": role, "createdBy": uid, "createdAt": db.server_now_ms() }),
    );
    changes.insert(format!("roleInvites/{role}"), json!(code));
    if !previous.is_empty() {
        changes.insert(format!("invites/{previous}"), Json::Null);
    }
    db.update("community", Json::Object(changes))?;
    Ok(code)
}

pub fn revoke_invite(db: &Db, role: &str, code: &str) -> Result<(), DbError> {
    db.update(
        "community",
        json!({ format!("invites/{code}"): null, format!("roleInvites/{role}"): null }),
    )
}

/// Para qual grupo é um convite (vazio se o código não vale mais).
pub fn invite_role(db: &Db, code: &str) -> String {
    db.get(&format!("community/invites/{code}/roleId"))
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Esta conta já tem o cargo? Lido direto do banco: é o que decide se um convite ainda vale um pedido.
pub fn has_role_now(db: &Db, uid: &str, role: &str) -> bool {
    db.get(&format!("community/memberRoles/{uid}/{role}"))
        .is_ok_and(|value| value == true)
}

/// Pede a entrada na comunidade. Devolve o grupo para o qual o pedido foi (vazio sem convite).
///
/// - Com convite válido: o pedido vai para o proprietário (`requests/{uid}`) e para a fila do grupo
///   (`roleRequests/{grupo}/{uid}`), numa gravação só (as regras recusam se forem separadas).
/// - `plain`: sem convite válido, o pedido vai só para o proprietário. Quem já é membro passa
///   `false`: um convite recusado (grupo que bloqueou a pessoa, código velho) não vira pedido solto
///   na fila do dono.
/// - Sem convite nesta sessão, um pedido que já existe fica como está. O convite pode ter sido
///   aberto em outro lugar (no navegador, e agora a pessoa entrou pelo app): regravar apagaria o
///   grupo pedido, e quem cuida dele não conseguiria mais aprovar.
pub fn request_access_with(
    db: &Db,
    uid: &str,
    email: &str,
    name: &str,
    invite: &str,
    plain: bool,
) -> Result<String, DbError> {
    let mut base = json!({ "email": email, "createdAt": db.server_now_ms() });
    if !name.is_empty() {
        base["name"] = json!(clip(name, 60));
    }
    if !invite.is_empty() {
        let role = invite_role(db, invite);
        if !role.is_empty() {
            let mut full = base.clone();
            full["invite"] = json!(invite);
            full["roleId"] = json!(role);
            let sent = db.update(
                "community",
                json!({
                    format!("requests/{uid}"): full,
                    format!("roleRequests/{role}/{uid}"): base.clone(),
                }),
            );
            if sent.is_ok() {
                return Ok(role);
            }
        }
    }
    if !plain {
        return Ok(String::new());
    }
    let path = format!("community/requests/{uid}");
    if let Ok(current) = db.get(&path)
        && !current.is_null()
    {
        return Ok(current["roleId"].as_str().unwrap_or("").to_owned());
    }
    db.set(&path, base)?;
    Ok(String::new())
}

/// Aprovação por quem aceita pedidos de um grupo: a pessoa é liberada e entra só naquele grupo, na
/// mesma gravação.
pub fn approve_into_role(db: &Db, uid: &str, role: &str) -> Result<(), DbError> {
    db.update(
        "community",
        json!({
            format!("approved/{uid}"): true,
            format!("memberRoles/{uid}/{role}"): true,
            format!("roleMembers/{role}/{uid}"): true,
            format!("roleRequests/{role}/{uid}"): null,
            format!("requests/{uid}"): null,
        }),
    )
}

pub fn reject_role_request(db: &Db, uid: &str, role: &str) -> Result<(), DbError> {
    db.update(
        "community",
        json!({ format!("roleRequests/{role}/{uid}"): null, format!("requests/{uid}"): null }),
    )
}

/// Pedido de entrada na fila de um grupo (veio pelo convite dele).
#[derive(Clone, Debug, PartialEq)]
pub struct RoleRequest {
    pub email: String,
    /// Nome da conta Google de quem pediu (pode vir vazio).
    pub name: String,
    pub created_at: f64,
}

/// O que o painel de um grupo mostra além das pessoas dele.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GroupSnapshot {
    /// Pedidos de entrada, por pessoa (só para quem aceita pedidos).
    pub requests: BTreeMap<String, RoleRequest>,
    /// Código do convite em vigor (vazio sem convite; só para quem aceita pedidos).
    pub invite: String,
    /// Bloqueados no grupo e quando foram (só para quem cuida das pessoas).
    pub blocked: BTreeMap<String, f64>,
    /// Nome e foto dos bloqueados: quem saiu do grupo não está mais na lista de pessoas, então são
    /// buscados pelo id.
    pub names: BTreeMap<String, String>,
    pub avatars: BTreeMap<String, String>,
}

#[derive(Default)]
struct WatchState {
    snapshot: GroupSnapshot,
    listens: Vec<ListenId>,
    people: HashMap<String, Vec<ListenId>>,
    /// Nome escolhido e apelido de cada bloqueado (o apelido ganha).
    chosen: BTreeMap<String, String>,
    nicks: BTreeMap<String, String>,
}

struct WatchInner {
    db: Db,
    state: Mutex<WatchState>,
    notify: Box<dyn Fn() + Send + Sync>,
}

/// Acompanha a fila de pedidos, o convite e os bloqueados de um grupo, enquanto o painel dele está
/// aberto. Lê só o que as permissões de quem olha deixam (o resto o servidor recusaria).
pub struct GroupWatch {
    role: String,
    inner: Arc<WatchInner>,
}

impl GroupWatch {
    pub fn start(
        db: &Db,
        role: &str,
        perms: ManagerPerms,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> GroupWatch {
        let inner = Arc::new(WatchInner {
            db: db.clone(),
            state: Mutex::new(WatchState::default()),
            notify: Box::new(notify),
        });
        let mut listens = Vec::new();
        if perms.accept {
            listens.push(
                inner.hook(format!("community/roleRequests/{role}"), |state, v| {
                    state.snapshot.requests = v
                        .and_then(Json::as_object)
                        .map(|map| {
                            map.iter()
                                .map(|(uid, r)| {
                                    let text = |key: &str| r[key].as_str().unwrap_or("").to_owned();
                                    let request = RoleRequest {
                                        email: text("email"),
                                        name: text("name"),
                                        created_at: r["createdAt"].as_f64().unwrap_or(0.0),
                                    };
                                    (uid.clone(), request)
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                }),
            );
            listens.push(
                inner.hook(format!("community/roleInvites/{role}"), |state, v| {
                    state.snapshot.invite = v.and_then(Json::as_str).unwrap_or_default().to_owned();
                }),
            );
        }
        if perms.members {
            let weak = Arc::downgrade(&inner);
            listens.push(
                inner.hook(format!("community/roleBans/{role}"), move |state, v| {
                    state.snapshot.blocked = v
                        .and_then(Json::as_object)
                        .map(|map| {
                            map.iter()
                                .map(|(uid, at)| (uid.clone(), at.as_f64().unwrap_or(0.0)))
                                .collect()
                        })
                        .unwrap_or_default();
                    if let Some(inner) = weak.upgrade() {
                        inner.follow_blocked(state);
                    }
                }),
            );
        }
        inner.state.lock().expect("estado do grupo").listens = listens;
        GroupWatch {
            role: role.to_owned(),
            inner,
        }
    }

    pub fn role(&self) -> &str {
        &self.role
    }

    pub fn snapshot(&self) -> GroupSnapshot {
        self.inner
            .state
            .lock()
            .expect("estado do grupo")
            .snapshot
            .clone()
    }
}

impl Drop for GroupWatch {
    fn drop(&mut self) {
        let mut state = self.inner.state.lock().expect("estado do grupo");
        let listens = std::mem::take(&mut state.listens);
        let people = std::mem::take(&mut state.people);
        for id in listens.into_iter().chain(people.into_values().flatten()) {
            self.inner.db.unlisten(id);
        }
    }
}

impl WatchInner {
    fn hook(
        self: &Arc<Self>,
        path: String,
        apply: impl Fn(&mut WatchState, Option<&Json>) + Send + 'static,
    ) -> ListenId {
        let weak: Weak<WatchInner> = Arc::downgrade(self);
        self.db.listen(&path, move |event| {
            let Some(inner) = weak.upgrade() else { return };
            let value = match event {
                Event::Value(value) => Some(value),
                Event::Denied(_) => None,
            };
            {
                let mut state = inner.state.lock().expect("estado do grupo");
                apply(&mut state, value);
                let WatchState {
                    snapshot,
                    chosen,
                    nicks,
                    ..
                } = &mut *state;
                snapshot.names = chosen.clone();
                snapshot.names.extend(nicks.clone());
            }
            (inner.notify)();
        })
    }

    /// Nome e foto de cada bloqueado, um pedido por pessoa (ninguém além do proprietário lista perfis).
    fn follow_blocked(self: &Arc<Self>, state: &mut WatchState) {
        let wanted: BTreeSet<String> = state.snapshot.blocked.keys().cloned().collect();
        let gone: Vec<String> = state
            .people
            .keys()
            .filter(|id| !wanted.contains(*id))
            .cloned()
            .collect();
        for id in gone {
            for listen in state.people.remove(&id).unwrap_or_default() {
                self.db.unlisten(listen);
            }
            state.chosen.remove(&id);
            state.nicks.remove(&id);
            state.snapshot.avatars.remove(&id);
        }
        for id in wanted {
            if state.people.contains_key(&id) {
                continue;
            }
            let (name_id, nick_id, photo_id) = (id.clone(), id.clone(), id.clone());
            let listens = vec![
                self.hook(format!("community/profiles/{id}"), move |state, v| match v
                    .and_then(|profile| profile["displayName"].as_str())
                {
                    Some(name) => drop(state.chosen.insert(name_id.clone(), name.to_owned())),
                    None => drop(state.chosen.remove(&name_id)),
                }),
                self.hook(format!("community/nicks/{id}"), move |state, v| {
                    match v.and_then(Json::as_str) {
                        Some(nick) => drop(state.nicks.insert(nick_id.clone(), nick.to_owned())),
                        None => drop(state.nicks.remove(&nick_id)),
                    }
                }),
                self.hook(format!("community/avatars/{id}"), move |state, v| {
                    match v.and_then(Json::as_str) {
                        Some(photo) => drop(
                            state
                                .snapshot
                                .avatars
                                .insert(photo_id.clone(), photo.to_owned()),
                        ),
                        None => drop(state.snapshot.avatars.remove(&photo_id)),
                    }
                }),
            ];
            state.people.insert(id, listens);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invite_codes_come_from_links_or_plain_text() {
        let code = "abcdefghjkmn";
        assert_eq!(invite_code(code).as_deref(), Some(code));
        assert_eq!(
            invite_code(&format!("  https://nimbo.example/?convite={code}  ")).as_deref(),
            Some(code)
        );
        assert_eq!(
            invite_code(&format!(
                "http://localhost:5173/?devUser=ana&convite={code}&x=1"
            ))
            .as_deref(),
            Some(code)
        );
        assert_eq!(
            invite_code(&format!("/?convite={code}#topo")).as_deref(),
            Some(code)
        );
        // Curto demais, comprido demais ou com caracteres que um código não tem.
        assert_eq!(invite_code("abc"), None);
        assert_eq!(invite_code(&"a".repeat(41)), None);
        assert_eq!(invite_code("abcdefgh/jkmn"), None);
        assert_eq!(invite_code("https://nimbo.example/"), None);
        assert_eq!(invite_code(""), None);
    }

    #[test]
    fn generated_codes_are_valid_invites() {
        let code = new_invite_code().expect("código");
        assert_eq!(code.len(), 12);
        assert_eq!(invite_code(&code), Some(code.clone()));
        assert!(code.bytes().all(|b| INVITE_ALPHABET.contains(&b)));
        assert_ne!(code, new_invite_code().expect("código"));
        assert_eq!(
            invite_link("https://nimbo.example/", &code),
            format!("https://nimbo.example/?convite={code}")
        );
    }

    #[test]
    fn nicknames_and_clipping_follow_the_rules() {
        assert!(nick_error("ab").is_some());
        assert!(nick_error("  abc  ").is_none());
        assert!(nick_error(&"x".repeat(24)).is_none());
        assert!(nick_error(&"x".repeat(25)).is_some());
        assert_eq!(clip("abcdef", 4), "abcd");
        // Um emoji conta dois no banco: não pode ser cortado ao meio nem passar do limite.
        assert_eq!(clip("ab😀cd", 3), "ab");
        assert_eq!(clip("ab😀cd", 4), "ab😀");
    }

    #[test]
    fn manager_permissions_are_read_from_flags() {
        let both = ManagerPerms::parse(&json!({ "accept": true, "members": true }));
        assert!(both.accept && both.members && both.any());
        let none = ManagerPerms::parse(&json!({ "accept": "yes" }));
        assert!(!none.any());
    }
}
