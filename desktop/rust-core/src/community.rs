//! Estado da comunidade para a interface: categorias, canais, níveis, cargos, perfis e quem está
//! em cada canal. Espelha `src/hooks/useCommunity.ts` e `src/community.ts` do site, com as mesmas
//! leituras: o proprietário lê as listas inteiras; os demais leem o que é deles e, uma a uma, as
//! pessoas que encontram nos canais que enxergam.
//!
//! Cargos são segredo do proprietário (pedido do dono em 17/11/2026: "senão o pessoal vai saber que
//! tem mais cargo"). Desde 03/12/2026 há duas aberturas, as duas presas a um cargo: quem **tem** o
//! cargo lê a lista de pessoas dele (`roleMembers/{id}`, só ids: é a barra de pessoas) e quem
//! **cuida** do cargo (`managers/{eu}/{id}`) lê também o nome e a cor (`roleDefs/{id}`). Ninguém lê
//! nada de um cargo que não é dele: um grupo não enumera o outro.
//!
//! Quem garante o acesso são as regras do banco. As contas daqui (`channel_allowed` etc.) só decidem
//! o que a interface mostra.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, Weak};

use crate::Json;
use crate::group::ManagerPerms;
use crate::presence::PersonStatus;
use crate::rtdb::{Db, Event, ListenId};

pub const DEFAULT_CATEGORY: &str = "lives";
/// Canais que existem sempre, sem registro no banco: (id, nome, descrição).
pub const SYSTEM_CHANNELS: [(&str, &str, &str); 2] = [
    ("geral", "Geral", "Jogos, lives e conversa"),
    (
        "competitivo",
        "Competitivo",
        "Partidas e comunicação de equipe",
    ),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    #[default]
    Member,
    Admin,
    Owner,
}

impl Level {
    fn parse(value: &Json) -> Option<Level> {
        match value.as_str()? {
            "owner" => Some(Level::Owner),
            "admin" => Some(Level::Admin),
            "member" => Some(Level::Member),
            _ => None,
        }
    }

    pub fn is_staff(self) -> bool {
        self != Level::Member
    }

    pub fn label(self) -> &'static str {
        match self {
            Level::Owner => "Proprietário",
            Level::Admin => "Administrador",
            Level::Member => "Membro",
        }
    }

    /// Uma restrição de nível `self` deixa passar quem tem o nível `mine`?
    fn admits(self, mine: Level) -> bool {
        self == Level::Member
            || mine == Level::Owner
            || (self == Level::Admin && mine == Level::Admin)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Category {
    pub name: String,
    pub order: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    pub name: String,
    pub description: String,
    pub category_id: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RoleDef {
    pub name: String,
    pub color: String,
    pub created_at: f64,
}

/// Pedido de acesso de quem ainda não foi aprovado (só o proprietário lê).
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub email: String,
    pub created_at: f64,
    /// Nome da conta Google de quem pediu (pode vir vazio).
    pub name: String,
    /// Grupo do convite pelo qual a pessoa pediu (vazio sem convite).
    pub role_id: String,
}

/// Presença de uma pessoa na comunidade: está com o Nimbo aberto agora, e quando esteve por último
/// (0 = nunca vista). Não é a presença num canal (`RoomPresence`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PersonPresence {
    pub online: bool,
    pub seen: f64,
    /// Marca pública de ausente ou não perturbe. Continua gravada depois que a pessoa fecha o Nimbo:
    /// só vale com `online`.
    pub status: Option<PersonStatus>,
}

/// Banido da comunidade (só o proprietário lê): quando, e o nome guardado na hora.
#[derive(Clone, Debug, PartialEq)]
pub struct Ban {
    pub at: f64,
    pub name: String,
}

/// Uma pessoa na barra da direita.
#[derive(Clone, Debug, PartialEq)]
pub struct Person {
    pub id: String,
    pub name: String,
    pub online: bool,
    /// Ausente ou não perturbe (só de quem está online).
    pub status: Option<PersonStatus>,
    /// Só na própria linha: a conta está invisível (os outros a veem offline).
    pub invisible: bool,
    /// Última vez online, em ms (0 = nunca vista), para quem está offline.
    pub seen: f64,
    /// Canal em que a pessoa está agora (só canais que quem olha enxerga): id e nome.
    pub channel: Option<(String, String)>,
    pub live: bool,
    /// Cor do cargo: só o proprietário e quem cuida do cargo recebem.
    pub color: Option<String>,
}

/// "há 5 min", "há 3 h", "há 2 dias": o bastante para saber se a pessoa anda por aqui (`ago` de
/// `MemberList.tsx`). Vazio para quem nunca foi visto.
pub fn seen_ago(at_ms: f64, now_ms: i64) -> String {
    if at_ms <= 0.0 {
        return String::new();
    }
    let minutes = ((now_ms as f64 - at_ms) / 60_000.0).round().max(1.0);
    if minutes < 60.0 {
        return format!("há {minutes} min");
    }
    let hours = (minutes / 60.0).round();
    if hours < 24.0 {
        return format!("há {hours} h");
    }
    match (hours / 24.0).round() {
        days if days <= 1.0 => "há 1 dia".to_owned(),
        days => format!("há {days} dias"),
    }
}

/// Chave de ordenação por nome: sem maiúsculas e sem os acentos do português, para "Álvaro" ficar
/// junto de "Ana" (o site usa `localeCompare` em pt-BR).
pub fn name_key(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            other => other,
        })
        .collect()
}

/// Lives que uma pessoa tem no ar num canal.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Live {
    pub screen: bool,
    pub camera: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoomPresence {
    pub members: Vec<String>,
    pub streams: BTreeMap<String, Live>,
}

/// Retrato do que a conta enxerga agora. É o que a interface desenha.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub loaded: bool,
    pub uid: String,
    pub level: Level,
    pub owner: bool,
    pub categories: BTreeMap<String, Category>,
    pub channels: BTreeMap<String, Channel>,
    pub category_access: BTreeMap<String, Level>,
    pub channel_access: BTreeMap<String, Level>,
    pub category_roles: BTreeMap<String, Vec<String>>,
    pub channel_roles: BTreeMap<String, Vec<String>>,
    /// Nome de exibição por pessoa, já com o apelido dado pelo proprietário no lugar.
    pub profiles: BTreeMap<String, String>,
    /// Apelidos dados pelo proprietário, e o nome que a pessoa escolheu (só de quem tem apelido).
    pub nicks: BTreeMap<String, String>,
    pub chosen_names: BTreeMap<String, String>,
    pub avatars: BTreeMap<String, String>,
    pub roles: BTreeMap<String, Level>,
    pub role_defs: BTreeMap<String, RoleDef>,
    pub member_roles: BTreeMap<String, BTreeSet<String>>,
    pub net_admins: BTreeSet<String>,
    /// Pedidos de acesso e quem está aprovado (só o proprietário recebe).
    pub requests: BTreeMap<String, Request>,
    pub approved: BTreeSet<String>,
    /// Pessoas cujo perfil ainda está sendo buscado.
    pub resolving: BTreeSet<String>,
    pub presence: BTreeMap<String, RoomPresence>,
    /// Quem cuida de qual cargo. Proprietário: todos. Demais: só a própria entrada.
    pub managers: BTreeMap<String, BTreeMap<String, ManagerPerms>>,
    /// Cargo → pessoas, só dos cargos que esta conta consegue ler (os dela e os de que cuida).
    pub role_members: BTreeMap<String, BTreeSet<String>>,
    /// Quem aparece na barra de pessoas: todos os aprovados (proprietário) ou os colegas dos cargos
    /// desta conta.
    pub directory: BTreeSet<String>,
    pub presence_of: BTreeMap<String, PersonPresence>,
    /// Banidos da comunidade (só o proprietário recebe).
    pub banned: BTreeMap<String, Ban>,
    /// O status que esta conta escolheu. `None` até a escolha chegar do banco: até lá ninguém marca
    /// presença, para quem está invisível não aparecer por um instante ao abrir o Nimbo.
    pub own_status: Option<PersonStatus>,
}

impl Snapshot {
    pub fn level_of(&self, uid: &str) -> Level {
        self.roles.get(uid).copied().unwrap_or_default()
    }

    /// Só o proprietário passa por cima dos cargos; administrador segue os grupos como todo mundo.
    fn roles_ok(&self, required: Option<&Vec<String>>, uid: &str) -> bool {
        let Some(required) = required.filter(|list| !list.is_empty()) else {
            return true;
        };
        if self.level_of(uid) == Level::Owner {
            return true;
        }
        let mine = self.member_roles.get(uid);
        required
            .iter()
            .any(|role| mine.is_some_and(|set| set.contains(role)))
    }

    pub fn category_allowed(&self, category_id: &str, uid: &str) -> bool {
        self.category_access
            .get(category_id)
            .copied()
            .unwrap_or_default()
            .admits(self.level_of(uid))
            && self.roles_ok(self.category_roles.get(category_id), uid)
    }

    pub fn channel_allowed(&self, channel_id: &str, uid: &str) -> bool {
        let Some(channel) = self.channels.get(channel_id).filter(|c| c.enabled) else {
            return false;
        };
        self.channel_access
            .get(channel_id)
            .copied()
            .unwrap_or_default()
            .admits(self.level_of(uid))
            && self.roles_ok(self.channel_roles.get(channel_id), uid)
            && self.category_allowed(&channel.category_id, uid)
    }

    /// Texto do cadeado. Só o proprietário vê cadeados (e os nomes dos cargos); para os demais é
    /// sempre vazio, para a interface não contar que existe restrição nenhuma.
    pub fn restricted_label(&self, level: Option<Level>, role_ids: Option<&Vec<String>>) -> String {
        if !self.owner {
            return String::new();
        }
        let ids = role_ids.map(Vec::as_slice).unwrap_or_default();
        let names: Vec<&str> = ids
            .iter()
            .filter_map(|id| match self.role_defs.get(id) {
                Some(def) => Some(def.name.as_str()),
                None => self.owner.then_some("removido"),
            })
            .collect();
        let by_level = match level {
            Some(Level::Owner) => "Somente proprietário",
            Some(Level::Admin) => "Somente administradores",
            _ => "",
        };
        let by_role = if !names.is_empty() {
            format!("Cargos: {}", names.join(", "))
        } else if !ids.is_empty() {
            "Restrito por cargo".to_owned()
        } else {
            String::new()
        };
        [by_level.to_owned(), by_role]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    }

    /// Cor do primeiro cargo da pessoa (o mais antigo), como no Discord. Só o proprietário vê cores
    /// de cargo: para os demais, cargos não existem na interface.
    pub fn role_color(&self, uid: &str) -> Option<&str> {
        if !self.owner {
            return None;
        }
        self.roles_of(uid)
            .first()
            .map(|(_, def)| def.color.as_str())
    }

    /// Cargos de uma pessoa, do mais antigo ao mais novo (só o proprietário conhece).
    pub fn roles_of(&self, uid: &str) -> Vec<(&String, &RoleDef)> {
        let Some(mine) = self.member_roles.get(uid).filter(|_| self.owner) else {
            return Vec::new();
        };
        let mut list: Vec<_> = mine
            .iter()
            .filter_map(|id| Some((id, self.role_defs.get(id)?)))
            .collect();
        list.sort_by(|a, b| {
            a.1.created_at
                .total_cmp(&b.1.created_at)
                .then_with(|| a.0.cmp(b.0))
        });
        list
    }

    /// Cor de uma pessoa na barra de pessoas: a do primeiro cargo dela cujo nome e cor esta conta
    /// conhece (todos, para o proprietário; os de que cuida, para quem cuida de grupo; nenhum, para
    /// os demais).
    pub fn person_color(&self, uid: &str) -> Option<&str> {
        let mine = self.member_roles.get(uid)?;
        let mut known: Vec<_> = mine
            .iter()
            .filter_map(|id| Some((id, self.role_defs.get(id)?)))
            .collect();
        known.sort_by(|a, b| {
            a.1.created_at
                .total_cmp(&b.1.created_at)
                .then_with(|| a.0.cmp(b.0))
        });
        known.first().map(|(_, def)| def.color.as_str())
    }

    /// Grupos de que esta conta cuida sem ser o proprietário (com nome e cor já lidos), do mais
    /// antigo ao mais novo, e o que ela pode fazer em cada um.
    pub fn managed_roles(&self) -> Vec<(&String, &RoleDef, ManagerPerms)> {
        if self.owner {
            return Vec::new();
        }
        let mut list: Vec<_> = self
            .managers
            .get(&self.uid)
            .into_iter()
            .flatten()
            .filter_map(|(id, perms)| Some((id, self.role_defs.get(id)?, *perms)))
            .collect();
        list.sort_by(|a, b| {
            a.1.created_at
                .total_cmp(&b.1.created_at)
                .then_with(|| a.0.cmp(b.0))
        });
        list
    }

    /// Grupos em que esta conta, cuidando das pessoas deles, pode tirar ou bloquear `uid`.
    pub fn manageable_roles_of(&self, uid: &str) -> Vec<(&String, &RoleDef)> {
        self.managed_roles()
            .into_iter()
            .filter(|(id, _, perms)| {
                perms.members
                    && self
                        .member_roles
                        .get(uid)
                        .is_some_and(|set| set.contains(*id))
            })
            .map(|(id, def, _)| (id, def))
            .collect()
    }

    /// Pedidos que esperam o proprietário: quem ainda não entrou, e quem já é membro mas pediu, por
    /// convite, um grupo que ainda não tem (`pending` em `AdminPanel.tsx`).
    pub fn pending_requests(&self) -> Vec<(&String, &Request)> {
        self.requests
            .iter()
            .filter(|(uid, request)| {
                !self.approved.contains(*uid)
                    || (!request.role_id.is_empty()
                        && !self
                            .member_roles
                            .get(*uid)
                            .is_some_and(|set| set.contains(&request.role_id)))
            })
            .collect()
    }

    /// Nome que a pessoa escolheu, mesmo quando um apelido aparece no lugar.
    pub fn chosen_name(&self, uid: &str) -> Option<&str> {
        self.chosen_names
            .get(uid)
            .or_else(|| self.profiles.get(uid))
            .map(String::as_str)
    }

    /// A barra de pessoas (`persons` em `App.tsx` + `sortPeople` em `MemberList.tsx`): quem esta
    /// conta pode ver, com onde está agora. Ordem: quem está ao vivo, quem está num canal, o resto
    /// dos online; depois os offline. Dentro de cada grupo, por nome.
    pub fn people(&self) -> Vec<Person> {
        // Em que canal cada pessoa está agora, entre os canais que esta conta enxerga.
        let mut place: BTreeMap<&str, (&String, bool)> = BTreeMap::new();
        for (channel, room) in &self.presence {
            if !self.channel_allowed(channel, &self.uid) {
                continue;
            }
            for member in &room.members {
                place.entry(member.as_str()).or_insert((channel, false));
            }
            for member in room.streams.keys() {
                place.insert(member.as_str(), (channel, true));
            }
        }
        let mut people: Vec<Person> = self
            .directory
            .iter()
            .filter_map(|id| {
                let name = self.profiles.get(id)?;
                let at = place.get(id.as_str());
                let presence = self.presence_of.get(id).copied().unwrap_or_default();
                let own = *id == self.uid;
                // A própria conta se vê como os outros a veem: invisível aparece entre os offline.
                let hidden = own && self.own_status == Some(PersonStatus::Invisible);
                Some(Person {
                    id: id.clone(),
                    name: name.clone(),
                    // Quem está num canal está online, mesmo que a marca de presença ainda não tenha
                    // chegado (e mesmo invisível: quem enxerga o canal vê a pessoa nele).
                    online: (own && !hidden) || presence.online || at.is_some(),
                    // A marca de ausente / não perturbe só vale com o Nimbo aberto.
                    status: if own {
                        self.own_status.filter(|status| {
                            matches!(status, PersonStatus::Idle | PersonStatus::Dnd)
                        })
                    } else if presence.online {
                        presence.status
                    } else {
                        None
                    },
                    invisible: hidden,
                    seen: presence.seen,
                    channel: at.map(|(channel, _)| {
                        let name = self
                            .channels
                            .get(*channel)
                            .map_or_else(|| (*channel).clone(), |c| c.name.clone());
                        ((*channel).clone(), name)
                    }),
                    live: at.is_some_and(|(_, live)| *live),
                    color: self.person_color(id).map(str::to_owned),
                })
            })
            .collect();
        let rank = |p: &Person| match (p.online, p.live, p.channel.is_some()) {
            (false, ..) => 3,
            (true, true, _) => 0,
            (true, false, true) => 1,
            (true, false, false) => 2,
        };
        people.sort_by_cached_key(|p| (rank(p), name_key(&p.name), p.id.clone()));
        people
    }

    /// Todos os cargos, do mais antigo ao mais novo (vazio para quem não é proprietário: os cargos
    /// de que alguém cuida ficam em `managed_roles`).
    pub fn ordered_roles(&self) -> Vec<(&String, &RoleDef)> {
        if !self.owner {
            return Vec::new();
        }
        let mut list: Vec<_> = self.role_defs.iter().collect();
        list.sort_by(|a, b| {
            a.1.created_at
                .total_cmp(&b.1.created_at)
                .then_with(|| a.0.cmp(b.0))
        });
        list
    }

    /// Quantas pessoas têm o cargo.
    pub fn role_count(&self, role: &str) -> usize {
        self.member_roles
            .values()
            .filter(|set| set.contains(role))
            .count()
    }

    /// Nomes dos canais que uma pessoa enxerga, para o proprietário conferir os grupos de relance.
    pub fn visible_channel_names(&self, uid: &str) -> Vec<String> {
        let mut names: Vec<String> = self
            .channels
            .iter()
            .filter(|(id, _)| self.channel_allowed(id, uid))
            .map(|(_, channel)| channel.name.clone())
            .collect();
        names.sort_by_key(|name| name.to_lowercase());
        names
    }

    /// Canais na ordem do site: os padrão primeiro, depois os criados (o id cresce com a data de criação).
    pub fn ordered_channels(&self) -> Vec<(&String, &Channel)> {
        let system = |id: &str| SYSTEM_CHANNELS.iter().position(|(known, ..)| *known == id);
        let mut list: Vec<_> = self.channels.iter().collect();
        list.sort_by_key(|(id, _)| (system(id).unwrap_or(usize::MAX), (*id).clone()));
        list
    }

    /// Categorias na ordem da barra lateral.
    pub fn ordered_categories(&self) -> Vec<(&String, &Category)> {
        let mut list: Vec<_> = self.categories.iter().collect();
        list.sort_by(|a, b| a.1.order.total_cmp(&b.1.order));
        list
    }
}

fn text(value: &Json, key: &str) -> String {
    value[key].as_str().unwrap_or("").to_owned()
}

fn keys(value: &Json) -> BTreeSet<String> {
    value
        .as_object()
        .map(|map| map.keys().cloned().collect())
        .unwrap_or_default()
}

fn levels(value: &Json) -> BTreeMap<String, Level> {
    value
        .as_object()
        .map(|map| {
            map.iter()
                .filter_map(|(k, v)| Some((k.clone(), Level::parse(v)?)))
                .collect()
        })
        .unwrap_or_default()
}

fn texts(value: &Json) -> BTreeMap<String, String> {
    value
        .as_object()
        .map(|map| {
            map.iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default()
}

fn display_name(value: &Json) -> Option<String> {
    value["displayName"]
        .as_str()
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}

fn role_def(value: &Json) -> Option<RoleDef> {
    Some(RoleDef {
        name: value["name"].as_str()?.to_owned(),
        color: text(value, "color"),
        created_at: value["createdAt"].as_f64().unwrap_or(0.0),
    })
}

/// Listas de cargos por categoria ou canal: as posições "0".."4" viram uma lista na ordem.
fn role_lists(value: &Json) -> BTreeMap<String, Vec<String>> {
    let list = |slots: &Json| -> Vec<String> {
        let mut pairs: Vec<(u32, String)> = slots
            .as_object()
            .map(|map| {
                map.iter()
                    .filter_map(|(k, v)| {
                        Some((
                            k.parse().ok()?,
                            v.as_str().filter(|s| !s.is_empty())?.to_owned(),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        pairs.sort();
        pairs.into_iter().map(|(_, id)| id).collect()
    };
    value
        .as_object()
        .map(|map| map.iter().map(|(k, v)| (k.clone(), list(v))).collect())
        .unwrap_or_default()
}

fn sets(value: &Json) -> BTreeMap<String, BTreeSet<String>> {
    value
        .as_object()
        .map(|map| map.iter().map(|(k, v)| (k.clone(), keys(v))).collect())
        .unwrap_or_default()
}

fn person_presence(value: &Json) -> PersonPresence {
    PersonPresence {
        online: value["sessions"]
            .as_object()
            .is_some_and(|sessions| !sessions.is_empty()),
        seen: value["seen"].as_f64().unwrap_or(0.0),
        status: PersonStatus::mark(&value["status"]),
    }
}

fn manager_perms(value: &Json) -> BTreeMap<String, ManagerPerms> {
    value
        .as_object()
        .map(|map| {
            map.iter()
                .map(|(role, perms)| (role.clone(), ManagerPerms::parse(perms)))
                .filter(|(_, perms)| perms.any())
                .collect()
        })
        .unwrap_or_default()
}

fn streams(value: &Json) -> BTreeMap<String, Live> {
    let on = |live: &Json| live["streamId"].as_str().is_some_and(|id| !id.is_empty());
    value
        .as_object()
        .map(|map| {
            map.iter()
                .map(|(uid, kinds)| {
                    (
                        uid.clone(),
                        Live {
                            screen: on(&kinds["screen"]),
                            camera: on(&kinds["camera"]),
                        },
                    )
                })
                .filter(|(_, live)| live.screen || live.camera)
                .collect()
        })
        .unwrap_or_default()
}

/// O que chegou do banco, ainda cru, e o que é derivado disso.
#[derive(Default)]
struct Raw {
    level: Option<Level>,
    /// `None` até a primeira resposta. Leitura recusada vale como online, como no site.
    own_status: Option<PersonStatus>,
    channel_access: BTreeMap<String, Level>,
    category_access: BTreeMap<String, Level>,
    channel_roles: BTreeMap<String, Vec<String>>,
    category_roles: BTreeMap<String, Vec<String>>,
    /// `None` até a primeira resposta (lista inteira para o proprietário, o próprio para os demais).
    profiles: Option<BTreeMap<String, String>>,
    avatars: BTreeMap<String, String>,
    net_admins: BTreeSet<String>,
    all_roles: BTreeMap<String, Level>,
    all_defs: BTreeMap<String, RoleDef>,
    all_member_roles: BTreeMap<String, BTreeSet<String>>,
    own_roles: BTreeSet<String>,
    requests: BTreeMap<String, Request>,
    approved: BTreeSet<String>,
    /// Só o proprietário: as listas inteiras.
    all_managers: BTreeMap<String, BTreeMap<String, ManagerPerms>>,
    all_role_members: BTreeMap<String, BTreeSet<String>>,
    all_nicks: BTreeMap<String, String>,
    all_presence: BTreeMap<String, PersonPresence>,
    banned: BTreeMap<String, Ban>,
    /// Os demais: de que cargos esta conta cuida, e, um a um, as pessoas dos cargos que ela tem ou
    /// de que cuida (`None` enquanto a lista ainda não chegou ou foi recusada) e o nome e a cor só
    /// dos cargos de que cuida.
    own_managers: BTreeMap<String, ManagerPerms>,
    circle: BTreeMap<String, BTreeSet<String>>,
    managed_defs: BTreeMap<String, RoleDef>,
    category_ids: BTreeSet<String>,
    channel_ids: BTreeSet<String>,
    categories: BTreeMap<String, Category>,
    channels: BTreeMap<String, Channel>,
    /// Perfil de quem aparece nos canais: `Some(None)` é "perguntei e não tem".
    people: BTreeMap<String, Option<String>>,
    people_avatars: BTreeMap<String, String>,
    people_nicks: BTreeMap<String, String>,
    people_presence: BTreeMap<String, PersonPresence>,
    rooms: BTreeMap<String, RoomPresence>,
}

#[derive(Default)]
struct Subs {
    base: Vec<ListenId>,
    /// `Some(true)` com as leituras de proprietário no ar, `Some(false)` com as de quem não é.
    mode: Option<bool>,
    mode_subs: Vec<ListenId>,
    index: Vec<ListenId>,
    categories: HashMap<String, ListenId>,
    channels: HashMap<String, ListenId>,
    people: HashMap<String, Vec<ListenId>>,
    rooms: HashMap<String, Vec<ListenId>>,
    /// Pessoas de cada cargo que a conta tem ou de que cuida, e nome e cor dos cargos de que cuida.
    circle: HashMap<String, ListenId>,
    managed_defs: HashMap<String, ListenId>,
    permissions: String,
}

struct State {
    raw: Raw,
    subs: Subs,
    snapshot: Snapshot,
}

struct Inner {
    db: Db,
    uid: String,
    state: Mutex<State>,
    notify: Box<dyn Fn() + Send + Sync>,
}

/// Acompanha a comunidade para uma conta. `notify` é chamado (na thread da conexão) a cada mudança;
/// a interface pega o retrato novo com `snapshot()`.
pub struct Community {
    inner: Arc<Inner>,
}

impl Community {
    pub fn start(db: &Db, uid: &str, notify: impl Fn() + Send + Sync + 'static) -> Community {
        let inner = Arc::new(Inner {
            db: db.clone(),
            uid: uid.to_owned(),
            state: Mutex::new(State {
                raw: Raw::default(),
                subs: Subs::default(),
                snapshot: Snapshot {
                    uid: uid.to_owned(),
                    ..Snapshot::default()
                },
            }),
            notify: Box::new(notify),
        });
        let base = vec![
            inner.hook(format!("community/roles/{uid}"), |raw, v| {
                raw.level = Some(v.and_then(Level::parse).unwrap_or_default());
            }),
            inner.hook("community/channelAccess".into(), |raw, v| {
                raw.channel_access = v.map(levels).unwrap_or_default()
            }),
            inner.hook("community/categoryAccess".into(), |raw, v| {
                raw.category_access = v.map(levels).unwrap_or_default()
            }),
            inner.hook("community/categoryRoles".into(), |raw, v| {
                raw.category_roles = v.map(role_lists).unwrap_or_default()
            }),
            inner.hook("community/channelRoles".into(), |raw, v| {
                raw.channel_roles = v.map(role_lists).unwrap_or_default()
            }),
            inner.hook(format!("community/prefs/{uid}/status"), |raw, v| {
                raw.own_status = Some(v.map(PersonStatus::parse).unwrap_or_default());
            }),
        ];
        inner.state.lock().expect("estado da comunidade").subs.base = base;
        Community { inner }
    }

    /// O status que a conta escolheu, assim que chega do banco (`None` até lá). Quem marca a presença
    /// espera por ele: quem está invisível não pode aparecer online nem por um instante.
    pub fn own_status(&self) -> Option<PersonStatus> {
        self.inner
            .state
            .lock()
            .expect("estado da comunidade")
            .raw
            .own_status
    }

    pub fn snapshot(&self) -> Snapshot {
        self.inner
            .state
            .lock()
            .expect("estado da comunidade")
            .snapshot
            .clone()
    }
}

impl Drop for Community {
    fn drop(&mut self) {
        let mut state = self.inner.state.lock().expect("estado da comunidade");
        let subs = std::mem::take(&mut state.subs);
        let ids = subs
            .base
            .into_iter()
            .chain(subs.mode_subs)
            .chain(subs.index)
            .chain(subs.categories.into_values())
            .chain(subs.channels.into_values())
            .chain(subs.people.into_values().flatten())
            .chain(subs.rooms.into_values().flatten())
            .chain(subs.circle.into_values())
            .chain(subs.managed_defs.into_values());
        for id in ids {
            self.inner.db.unlisten(id);
        }
    }
}

impl Inner {
    /// Acompanha um caminho; `apply` recebe o valor (ou `None` quando a leitura foi recusada).
    fn hook(
        self: &Arc<Self>,
        path: String,
        apply: impl Fn(&mut Raw, Option<&Json>) + Send + 'static,
    ) -> ListenId {
        let weak: Weak<Inner> = Arc::downgrade(self);
        self.db.listen(&path, move |event| {
            let Some(inner) = weak.upgrade() else { return };
            let value = match event {
                Event::Value(value) => Some(value),
                Event::Denied(_) => None,
            };
            {
                let mut state = inner.state.lock().expect("estado da comunidade");
                apply(&mut state.raw, value);
                inner.reconcile(&mut state);
            }
            (inner.notify)();
        })
    }

    fn drop_all(&self, ids: impl IntoIterator<Item = ListenId>) {
        for id in ids {
            self.db.unlisten(id);
        }
    }

    /// Depois de cada mudança: ajusta o que precisa ser acompanhado e refaz o retrato.
    fn reconcile(self: &Arc<Self>, state: &mut State) {
        let State {
            raw,
            subs,
            snapshot,
        } = state;
        let uid = self.uid.as_str();
        let Some(level) = raw.level else { return };
        let owner = level == Level::Owner;

        // Proprietário lê as listas inteiras; os demais, só o que é deles.
        if subs.mode != Some(owner) {
            self.drop_all(subs.mode_subs.drain(..));
            self.drop_all(subs.people.drain().flat_map(|(_, ids)| ids));
            self.drop_all(subs.circle.drain().map(|(_, id)| id));
            self.drop_all(subs.managed_defs.drain().map(|(_, id)| id));
            raw.all_managers.clear();
            raw.all_role_members.clear();
            raw.all_nicks.clear();
            raw.all_presence.clear();
            raw.banned.clear();
            raw.own_managers.clear();
            raw.circle.clear();
            raw.managed_defs.clear();
            raw.people_nicks.clear();
            raw.people_presence.clear();
            raw.profiles = None;
            raw.avatars.clear();
            raw.net_admins.clear();
            raw.all_roles.clear();
            raw.all_defs.clear();
            raw.all_member_roles.clear();
            raw.requests.clear();
            raw.approved.clear();
            raw.people.clear();
            raw.people_avatars.clear();
            subs.mode = Some(owner);
            subs.mode_subs = if owner {
                vec![
                    self.hook("community/profiles".into(), |raw, v| {
                        let all = v.and_then(Json::as_object);
                        raw.profiles = Some(
                            all.map(|map| {
                                map.iter()
                                    .filter_map(|(k, p)| Some((k.clone(), display_name(p)?)))
                                    .collect()
                            })
                            .unwrap_or_default(),
                        );
                    }),
                    self.hook("community/roles".into(), |raw, v| {
                        raw.all_roles = v.map(levels).unwrap_or_default()
                    }),
                    self.hook("community/avatars".into(), |raw, v| {
                        raw.avatars = v.map(texts).unwrap_or_default()
                    }),
                    self.hook("community/netAdmins".into(), |raw, v| {
                        raw.net_admins = v.map(keys).unwrap_or_default()
                    }),
                    self.hook("community/roleDefs".into(), |raw, v| {
                        raw.all_defs = v
                            .and_then(Json::as_object)
                            .map(|map| {
                                map.iter()
                                    .filter_map(|(k, d)| Some((k.clone(), role_def(d)?)))
                                    .collect()
                            })
                            .unwrap_or_default();
                    }),
                    self.hook("community/memberRoles".into(), |raw, v| {
                        raw.all_member_roles = v.map(sets).unwrap_or_default();
                    }),
                    self.hook("community/requests".into(), |raw, v| {
                        raw.requests = v
                            .and_then(Json::as_object)
                            .map(|map| {
                                map.iter()
                                    .map(|(k, r)| {
                                        (
                                            k.clone(),
                                            Request {
                                                email: text(r, "email"),
                                                created_at: r["createdAt"].as_f64().unwrap_or(0.0),
                                                name: text(r, "name"),
                                                role_id: text(r, "roleId"),
                                            },
                                        )
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                    }),
                    self.hook("community/approved".into(), |raw, v| {
                        raw.approved = v
                            .and_then(Json::as_object)
                            .map(|map| {
                                map.iter()
                                    .filter(|(_, on)| on.as_bool() == Some(true))
                                    .map(|(k, _)| k.clone())
                                    .collect()
                            })
                            .unwrap_or_default();
                    }),
                    self.hook("community/managers".into(), |raw, v| {
                        raw.all_managers = v
                            .and_then(Json::as_object)
                            .map(|map| {
                                map.iter()
                                    .map(|(uid, roles)| (uid.clone(), manager_perms(roles)))
                                    .filter(|(_, roles)| !roles.is_empty())
                                    .collect()
                            })
                            .unwrap_or_default();
                    }),
                    self.hook("community/roleMembers".into(), |raw, v| {
                        raw.all_role_members = v.map(sets).unwrap_or_default();
                    }),
                    self.hook("community/nicks".into(), |raw, v| {
                        raw.all_nicks = v.map(texts).unwrap_or_default();
                    }),
                    self.hook("community/presence".into(), |raw, v| {
                        raw.all_presence = v
                            .and_then(Json::as_object)
                            .map(|map| {
                                map.iter()
                                    .map(|(uid, node)| (uid.clone(), person_presence(node)))
                                    .collect()
                            })
                            .unwrap_or_default();
                    }),
                    self.hook("community/banned".into(), |raw, v| {
                        raw.banned = v
                            .and_then(Json::as_object)
                            .map(|map| {
                                map.iter()
                                    .map(|(uid, ban)| {
                                        let ban = Ban {
                                            at: ban["at"].as_f64().unwrap_or(0.0),
                                            name: text(ban, "name"),
                                        };
                                        (uid.clone(), ban)
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                    }),
                ]
            } else {
                let me = uid.to_owned();
                let (me_profile, me_avatar, me_net) = (me.clone(), me.clone(), me.clone());
                vec![
                    self.hook(format!("community/profiles/{uid}"), move |raw, v| {
                        raw.profiles = Some(
                            v.and_then(display_name)
                                .map(|name| (me_profile.clone(), name))
                                .into_iter()
                                .collect(),
                        );
                    }),
                    self.hook(format!("community/avatars/{uid}"), move |raw, v| {
                        raw.avatars = v
                            .and_then(Json::as_str)
                            .map(|photo| (me_avatar.clone(), photo.to_owned()))
                            .into_iter()
                            .collect();
                    }),
                    self.hook(format!("community/netAdmins/{uid}"), move |raw, v| {
                        raw.net_admins = v
                            .filter(|flag| flag.as_bool() == Some(true))
                            .map(|_| me_net.clone())
                            .into_iter()
                            .collect();
                    }),
                    self.hook(format!("community/memberRoles/{uid}"), |raw, v| {
                        raw.own_roles = v.map(keys).unwrap_or_default()
                    }),
                    self.hook(format!("community/managers/{uid}"), |raw, v| {
                        raw.own_managers = v.map(manager_perms).unwrap_or_default()
                    }),
                ]
            };
        }

        // Quem não é proprietário lê, um a um: a lista de pessoas dos cargos que tem ou de que cuida
        // (é a barra de pessoas) e o nome e a cor só dos cargos de que cuida. O resto o servidor recusa.
        if !owner {
            let managed: BTreeSet<String> = raw.own_managers.keys().cloned().collect();
            let circle: BTreeSet<String> = raw.own_roles.union(&managed).cloned().collect();
            let gone: Vec<String> = subs
                .circle
                .keys()
                .filter(|id| !circle.contains(*id))
                .cloned()
                .collect();
            for id in gone {
                self.drop_all(subs.circle.remove(&id));
                raw.circle.remove(&id);
            }
            for id in &circle {
                if subs.circle.contains_key(id) {
                    continue;
                }
                let key = id.clone();
                let listen = self.hook(
                    format!("community/roleMembers/{id}"),
                    move |raw, v| match v {
                        Some(members) => drop(raw.circle.insert(key.clone(), keys(members))),
                        None => drop(raw.circle.remove(&key)),
                    },
                );
                subs.circle.insert(id.clone(), listen);
            }
            let gone: Vec<String> = subs
                .managed_defs
                .keys()
                .filter(|id| !managed.contains(*id))
                .cloned()
                .collect();
            for id in gone {
                self.drop_all(subs.managed_defs.remove(&id));
                raw.managed_defs.remove(&id);
            }
            for id in &managed {
                if subs.managed_defs.contains_key(id) {
                    continue;
                }
                let key = id.clone();
                let listen = self.hook(format!("community/roleDefs/{id}"), move |raw, v| {
                    match v.and_then(role_def) {
                        Some(def) => drop(raw.managed_defs.insert(key.clone(), def)),
                        None => drop(raw.managed_defs.remove(&key)),
                    }
                });
                subs.managed_defs.insert(id.clone(), listen);
            }
        }

        let roles = if owner {
            raw.all_roles.clone()
        } else {
            BTreeMap::from([(uid.to_owned(), level)])
        };
        let role_defs = if owner {
            raw.all_defs.clone()
        } else {
            raw.managed_defs.clone()
        };
        let role_members = if owner {
            raw.all_role_members.clone()
        } else {
            raw.circle.clone()
        };
        let member_roles = if owner {
            raw.all_member_roles.clone()
        } else {
            // O que dá para saber dos outros: quem está nos cargos que esta conta lê.
            let mut known: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
            for (role, members) in &role_members {
                for member in members {
                    known
                        .entry(member.clone())
                        .or_default()
                        .insert(role.clone());
                }
            }
            if raw.own_roles.is_empty() {
                known.remove(uid);
            } else {
                known.insert(uid.to_owned(), raw.own_roles.clone());
            }
            known
        };
        let managers = if owner {
            raw.all_managers.clone()
        } else if raw.own_managers.is_empty() {
            BTreeMap::new()
        } else {
            BTreeMap::from([(uid.to_owned(), raw.own_managers.clone())])
        };
        let directory: BTreeSet<String> = if owner {
            raw.approved.clone()
        } else {
            role_members
                .values()
                .flatten()
                .cloned()
                .chain([uid.to_owned()])
                .collect()
        };

        // O servidor só entrega as categorias e canais que a conta pode ver, e uma leitura recusada
        // não é refeita sozinha: quando nível, cargos ou permissões mudam, pede tudo de novo.
        let permissions = format!(
            "{level:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
            member_roles.get(uid),
            raw.channel_access,
            raw.category_access,
            raw.channel_roles,
            raw.category_roles
        );
        if subs.permissions != permissions {
            subs.permissions = permissions;
            self.drop_all(subs.categories.drain().map(|(_, id)| id));
            self.drop_all(subs.channels.drain().map(|(_, id)| id));
            // O que já estava na tela fica até a resposta nova chegar; o que for recusado sai sozinho.
            if subs.index.is_empty() {
                subs.index = vec![
                    self.hook("community/categoryIds".into(), |raw, v| {
                        raw.category_ids = v.map(keys).unwrap_or_default()
                    }),
                    self.hook("community/channelIds".into(), |raw, v| {
                        raw.channel_ids = v.map(keys).unwrap_or_default()
                    }),
                ];
            }
        }
        let gone: Vec<String> = subs
            .categories
            .keys()
            .filter(|id| !raw.category_ids.contains(*id))
            .cloned()
            .collect();
        for id in gone {
            self.drop_all(subs.categories.remove(&id));
            raw.categories.remove(&id);
        }
        for id in &raw.category_ids {
            if subs.categories.contains_key(id) {
                continue;
            }
            let key = id.clone();
            let listen = self.hook(format!("community/categories/{id}"), move |raw, v| match v
                .filter(|item| item.is_object())
            {
                Some(item) => drop(raw.categories.insert(
                    key.clone(),
                    Category {
                        name: text(item, "name"),
                        order: item["order"].as_f64().unwrap_or(0.0),
                    },
                )),
                None => drop(raw.categories.remove(&key)),
            });
            subs.categories.insert(id.clone(), listen);
        }
        let gone: Vec<String> = subs
            .channels
            .keys()
            .filter(|id| !raw.channel_ids.contains(*id))
            .cloned()
            .collect();
        for id in gone {
            self.drop_all(subs.channels.remove(&id));
            raw.channels.remove(&id);
        }
        for id in &raw.channel_ids {
            if subs.channels.contains_key(id) {
                continue;
            }
            let key = id.clone();
            let listen = self.hook(format!("community/channels/{id}"), move |raw, v| {
                match v.filter(|item| item.is_object()) {
                    Some(item) => drop(
                        raw.channels.insert(
                            key.clone(),
                            Channel {
                                name: text(item, "name"),
                                description: text(item, "description"),
                                category_id: item["categoryId"]
                                    .as_str()
                                    .unwrap_or(DEFAULT_CATEGORY)
                                    .to_owned(),
                                enabled: item["enabled"].as_bool().unwrap_or(false),
                            },
                        ),
                    ),
                    None => drop(raw.channels.remove(&key)),
                }
            });
            subs.channels.insert(id.clone(), listen);
        }

        let mut next = Snapshot {
            loaded: raw.profiles.is_some(),
            uid: uid.to_owned(),
            level,
            owner,
            categories: raw.categories.clone(),
            channels: raw.channels.clone(),
            category_access: raw.category_access.clone(),
            channel_access: raw.channel_access.clone(),
            category_roles: raw.category_roles.clone(),
            channel_roles: raw.channel_roles.clone(),
            profiles: raw.profiles.clone().unwrap_or_default(),
            avatars: raw.avatars.clone(),
            roles,
            role_defs,
            member_roles,
            net_admins: raw.net_admins.clone(),
            requests: raw.requests.clone(),
            approved: raw.approved.clone(),
            resolving: BTreeSet::new(),
            presence: BTreeMap::new(),
            nicks: raw.all_nicks.clone(),
            chosen_names: BTreeMap::new(),
            managers,
            role_members,
            directory,
            presence_of: raw.all_presence.clone(),
            banned: raw.banned.clone(),
            own_status: raw.own_status,
        };
        next.categories.insert(
            DEFAULT_CATEGORY.into(),
            Category {
                name: "Lives".into(),
                order: 0.0,
            },
        );
        for (id, name, description) in SYSTEM_CHANNELS {
            next.channels.insert(
                id.into(),
                Channel {
                    name: name.into(),
                    description: description.into(),
                    category_id: DEFAULT_CATEGORY.into(),
                    enabled: true,
                },
            );
        }

        // Presença: só dos canais que a conta pode ver (os outros o servidor recusaria).
        let allowed: BTreeSet<String> = if next.loaded {
            next.channels
                .keys()
                .filter(|id| next.channel_allowed(id, uid))
                .cloned()
                .collect()
        } else {
            BTreeSet::new()
        };
        let gone: Vec<String> = subs
            .rooms
            .keys()
            .filter(|id| !allowed.contains(*id))
            .cloned()
            .collect();
        for id in gone {
            self.drop_all(subs.rooms.remove(&id).unwrap_or_default());
            raw.rooms.remove(&id);
        }
        for id in &allowed {
            if subs.rooms.contains_key(id) {
                continue;
            }
            let (members_room, streams_room) = (id.clone(), id.clone());
            subs.rooms.insert(
                id.clone(),
                vec![
                    self.hook(format!("rooms/{id}/members"), move |raw, v| {
                        raw.rooms.entry(members_room.clone()).or_default().members =
                            v.map(keys).unwrap_or_default().into_iter().collect();
                    }),
                    self.hook(format!("rooms/{id}/streams"), move |raw, v| {
                        raw.rooms.entry(streams_room.clone()).or_default().streams =
                            v.map(streams).unwrap_or_default();
                    }),
                ],
            );
        }
        next.presence = raw.rooms.clone();

        // Fora o proprietário, ninguém lista a comunidade: lê, uma a uma, as pessoas que aparecem
        // nos canais visíveis e os colegas dos cargos desta conta (a barra de pessoas).
        if !owner {
            let seen: BTreeSet<String> = if next.loaded {
                raw.rooms
                    .values()
                    .flat_map(|room| room.members.iter().chain(room.streams.keys()))
                    .chain(next.directory.iter())
                    .cloned()
                    .collect()
            } else {
                BTreeSet::new()
            };
            let gone: Vec<String> = subs
                .people
                .keys()
                .filter(|id| !seen.contains(*id))
                .cloned()
                .collect();
            for id in gone {
                self.drop_all(subs.people.remove(&id).unwrap_or_default());
                raw.people.remove(&id);
                raw.people_avatars.remove(&id);
                raw.people_nicks.remove(&id);
                raw.people_presence.remove(&id);
            }
            for id in &seen {
                if subs.people.contains_key(id) {
                    continue;
                }
                let (profile_id, avatar_id) = (id.clone(), id.clone());
                let (nick_id, presence_id) = (id.clone(), id.clone());
                subs.people.insert(
                    id.clone(),
                    vec![
                        self.hook(format!("community/profiles/{id}"), move |raw, v| {
                            raw.people
                                .insert(profile_id.clone(), v.and_then(display_name));
                        }),
                        self.hook(format!("community/avatars/{id}"), move |raw, v| {
                            match v.and_then(Json::as_str) {
                                Some(photo) => drop(
                                    raw.people_avatars
                                        .insert(avatar_id.clone(), photo.to_owned()),
                                ),
                                None => drop(raw.people_avatars.remove(&avatar_id)),
                            }
                        }),
                        self.hook(format!("community/nicks/{id}"), move |raw, v| {
                            match v.and_then(Json::as_str) {
                                Some(nick) => {
                                    drop(raw.people_nicks.insert(nick_id.clone(), nick.to_owned()))
                                }
                                None => drop(raw.people_nicks.remove(&nick_id)),
                            }
                        }),
                        self.hook(format!("community/presence/{id}"), move |raw, v| match v {
                            Some(node) => drop(
                                raw.people_presence
                                    .insert(presence_id.clone(), person_presence(node)),
                            ),
                            None => drop(raw.people_presence.remove(&presence_id)),
                        }),
                    ],
                );
            }
            for id in &seen {
                match raw.people.get(id) {
                    Some(Some(name)) => drop(
                        next.profiles
                            .entry(id.clone())
                            .or_insert_with(|| name.clone()),
                    ),
                    Some(None) => {}
                    None => drop(next.resolving.insert(id.clone())),
                }
                if let Some(photo) = raw.people_avatars.get(id) {
                    next.avatars
                        .entry(id.clone())
                        .or_insert_with(|| photo.clone());
                }
                if let Some(nick) = raw.people_nicks.get(id) {
                    next.nicks.insert(id.clone(), nick.clone());
                }
                if let Some(presence) = raw.people_presence.get(id) {
                    next.presence_of.insert(id.clone(), *presence);
                }
            }
        }
        // Apelido dado pelo proprietário: aparece no lugar do nome, em toda a interface.
        for (id, nick) in &next.nicks {
            if let Some(name) = next.profiles.get_mut(id) {
                let chosen = std::mem::replace(name, nick.clone());
                next.chosen_names.insert(id.clone(), chosen);
            }
        }
        *snapshot = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seen_ago_matches_the_site() {
        let now = 1_000_000_000_000;
        let ago = |minutes: f64| seen_ago(now as f64 - minutes * 60_000.0, now);
        assert_eq!(seen_ago(0.0, now), "");
        assert_eq!(ago(0.0), "há 1 min");
        assert_eq!(ago(5.0), "há 5 min");
        assert_eq!(ago(59.0), "há 59 min");
        assert_eq!(ago(60.0), "há 1 h");
        assert_eq!(ago(23.0 * 60.0), "há 23 h");
        assert_eq!(ago(24.0 * 60.0), "há 1 dia");
        assert_eq!(ago(3.0 * 24.0 * 60.0), "há 3 dias");
    }

    #[test]
    fn name_key_ignores_case_and_accents() {
        assert_eq!(name_key("Álvaro"), "alvaro");
        assert_eq!(name_key("João Conceição"), "joao conceicao");
        assert!(name_key("Álvaro") < name_key("Ana"));
    }

    /// Quem está ao vivo, quem está num canal, o resto dos online e os offline, cada grupo por nome;
    /// só entra quem está no diretório desta conta.
    #[test]
    fn people_are_ordered_like_the_site() {
        let me = "eu".to_owned();
        let mut data = Snapshot {
            loaded: true,
            uid: me.clone(),
            ..Snapshot::default()
        };
        data.channels.insert(
            "geral".into(),
            Channel {
                name: "Geral".into(),
                description: String::new(),
                category_id: "lives".into(),
                enabled: true,
            },
        );
        data.categories.insert(
            "lives".into(),
            Category {
                name: "Lives".into(),
                order: 1.0,
            },
        );
        for (id, name) in [
            ("eu", "Zeca"),
            ("ana", "Ana"),
            ("bia", "Bia"),
            ("caio", "Caio"),
            ("dudu", "Dudu"),
            ("fora", "Fora do grupo"),
        ] {
            data.profiles.insert(id.into(), name.into());
            if id != "fora" {
                data.directory.insert(id.into());
            }
        }
        // Sem perfil: está no diretório mas não aparece.
        data.directory.insert("sem-perfil".into());
        data.presence_of.insert(
            "ana".into(),
            PersonPresence {
                online: true,
                seen: 5.0,
                status: Some(PersonStatus::Dnd),
            },
        );
        data.presence_of.insert(
            "dudu".into(),
            PersonPresence {
                online: false,
                seen: 7.0,
                // A marca fica gravada depois que a pessoa fecha o Nimbo: offline, ela não vale.
                status: Some(PersonStatus::Idle),
            },
        );
        let mut room = RoomPresence {
            members: vec!["bia".into(), "caio".into(), "fora".into()],
            ..RoomPresence::default()
        };
        room.streams.insert(
            "caio".into(),
            Live {
                screen: true,
                camera: false,
            },
        );
        data.presence.insert("geral".into(), room);

        let people = data.people();
        let order: Vec<&str> = people.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(order, ["caio", "bia", "ana", "eu", "dudu"]);
        let by_id = |id: &str| people.iter().find(|p| p.id == id).expect("pessoa");
        assert!(by_id("caio").live && by_id("caio").online);
        assert_eq!(
            by_id("bia").channel,
            Some(("geral".to_owned(), "Geral".to_owned()))
        );
        assert!(by_id("bia").online && !by_id("bia").live);
        assert!(by_id("eu").online && by_id("eu").channel.is_none());
        assert!(!by_id("dudu").online);
        assert_eq!(by_id("dudu").seen, 7.0);
        // A marca de não perturbe vale para quem está online; a de quem fechou o Nimbo, não.
        assert_eq!(by_id("ana").status, Some(PersonStatus::Dnd));
        assert_eq!(by_id("dudu").status, None);
        assert!(!by_id("eu").invisible && by_id("eu").status.is_none());

        // A própria conta: ausente aparece com a marca; invisível, entre os offline.
        data.own_status = Some(PersonStatus::Idle);
        let people = data.people();
        let me = people.iter().find(|p| p.id == "eu").expect("eu");
        assert!(me.online && me.status == Some(PersonStatus::Idle) && !me.invisible);
        data.own_status = Some(PersonStatus::Invisible);
        let people = data.people();
        let me = people.iter().find(|p| p.id == "eu").expect("eu");
        assert!(!me.online && me.invisible && me.status.is_none());
        let order: Vec<&str> = people.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(order, ["caio", "bia", "ana", "dudu", "eu"]);
    }
}
