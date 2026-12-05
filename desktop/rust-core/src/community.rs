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
//! Categorias e canais (04/12/2026, "nem os códigos aparecem para quem está de fora"): só o
//! proprietário lê as listas inteiras. Os demais descobrem o que existe por índices só com ids, e
//! cada índice só é lido por quem enxerga o que ele lista:
//!
//! - `categoryIds/{categoria}`: categorias abertas (sem cargo); todo aprovado lê;
//! - `roleCategories/{cargo}/{categoria}`: categorias de um cargo; só quem tem ou cuida do cargo;
//! - `categoryChannels/{categoria}/{canal}`: canais sem cargo próprio; só quem enxerga a categoria;
//! - `roleChannels/{cargo}/{canal}`: canais com cargo próprio; só quem tem ou cuida do cargo.
//!
//! A categoria padrão e os canais do sistema não ficam em índice: o app pergunta por eles direto, e
//! leitura permitida quer dizer "enxerga". Para quem não é o proprietário, só existe o que o servidor
//! entregou (`Served`); uma recusa é resposta normal ("não existe para mim"), não erro. O servidor
//! não confere de novo uma leitura que já está no ar: quando o nível ou os cargos da conta mudam, ou
//! o carimbo `accessRev` anda, todos os pedidos são refeitos, e o que estava na tela fica até a
//! resposta nova chegar (sumir por um instante tiraria a pessoa da live).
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

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Category {
    pub name: String,
    pub order: f64,
    /// Emoji escolhido para a categoria (vazio: nenhum).
    pub icon: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Channel {
    pub name: String,
    pub description: String,
    pub category_id: String,
    pub enabled: bool,
    /// Emoji escolhido para o canal (vazio: o ícone de sempre).
    pub icon: String,
    /// Posição dentro da categoria, dada ao arrastar. Sem ela vale a data de criação.
    pub order: Option<f64>,
    pub created_at: f64,
}

impl Channel {
    /// Posição do canal na categoria (`channelSlot` do site).
    pub fn slot(&self) -> f64 {
        self.order.unwrap_or(self.created_at)
    }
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

/// Status personalizado: frase curta e/ou emoji, com prazo opcional (`CustomStatus` do site).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CustomStatus {
    pub text: String,
    pub emoji: String,
    /// Instante em que deixa de valer, em ms (0 = não vence).
    pub until: f64,
}

impl CustomStatus {
    /// Ainda vale? O prazo é conferido por quem mostra: ninguém precisa apagar (`activeCustom`).
    pub fn active(&self, now_ms: f64) -> bool {
        (!self.text.is_empty() || !self.emoji.is_empty())
            && (self.until <= 0.0 || self.until > now_ms)
    }
}

/// O que a própria pessoa escolhe para o cartão dela, além do nome: a cor do topo, o "sobre mim" e o
/// status personalizado. Chega junto com o perfil, para quem já lia o perfil.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProfileCard {
    /// "#rrggbb", ou vazio para a cor do Nimbo.
    pub accent: String,
    pub about: String,
    pub custom: Option<CustomStatus>,
    /// Quando o perfil foi criado, em ms (0 quando não há data de verdade).
    pub created_at: f64,
}

fn profile_card(value: &Json) -> ProfileCard {
    let custom = &value["custom"];
    let custom = CustomStatus {
        text: text(custom, "text"),
        emoji: text(custom, "emoji"),
        until: custom["until"].as_f64().unwrap_or(0.0),
    };
    ProfileCard {
        accent: text(value, "accent"),
        about: text(value, "about"),
        custom: (!custom.text.is_empty() || !custom.emoji.is_empty()).then_some(custom),
        created_at: value["createdAt"].as_f64().unwrap_or(0.0),
    }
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
    /// Canal que a barra e o cartão mostram (só canais que quem olha enxerga): id e nome. Só de
    /// quem está online: quem está invisível aparece no canal, para quem vê o canal, e continua
    /// offline aqui.
    pub channel: Option<(String, String)>,
    /// Ao vivo no canal mostrado (também só de quem está online).
    pub live: bool,
    /// Canal em que a pessoa está de fato, entre os que quem olha enxerga, mesmo aparecendo
    /// offline: é o que as ações da equipe usam (mover, desconectar), nunca o que se mostra.
    pub room: Option<String>,
    /// Cor do cargo: só o proprietário e quem cuida do cargo recebem.
    pub color: Option<String>,
    /// Status personalizado, só de quem está online (quem mostra confere o prazo).
    pub custom: Option<CustomStatus>,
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
    /// A lista de lives do canal já chegou do banco (antes disso, vazio não quer dizer "sem
    /// lives"; o aviso de live precisa saber a diferença).
    pub known: bool,
}

/// Retrato do que a conta enxerga agora. É o que a interface desenha.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub loaded: bool,
    pub uid: String,
    pub level: Level,
    pub owner: bool,
    /// Proprietário: tudo o que existe. Demais: só o que o servidor entregou a esta conta.
    pub categories: BTreeMap<String, Category>,
    pub channels: BTreeMap<String, Channel>,
    /// Nível exigido por lugar. Proprietário: todos. Administrador: só dos lugares que enxerga.
    /// Membro: nada (as regras não deixam ler).
    pub category_access: BTreeMap<String, Level>,
    pub channel_access: BTreeMap<String, Level>,
    /// Cargos que veem cada lugar. Proprietário: as listas inteiras. Demais: só os cargos que a conta
    /// tem ou de que cuida, tirados dos índices deles (nada dos cargos alheios).
    pub category_roles: BTreeMap<String, Vec<String>>,
    pub channel_roles: BTreeMap<String, Vec<String>>,
    /// Nome de exibição por pessoa, já com o apelido dado pelo proprietário no lugar.
    pub profiles: BTreeMap<String, String>,
    /// Apelidos dados pelo proprietário, e o nome que a pessoa escolheu (só de quem tem apelido).
    pub nicks: BTreeMap<String, String>,
    pub chosen_names: BTreeMap<String, String>,
    pub avatars: BTreeMap<String, String>,
    /// Cor, "sobre mim" e status personalizado de cada pessoa cujo perfil esta conta lê.
    pub cards: BTreeMap<String, ProfileCard>,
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

    /// Cargos de `uid` que esta conta pode mostrar no cartão dele: todos, para o proprietário; os de
    /// que cuida, para quem cuida de grupo; nenhum, para os demais. Do mais antigo ao mais novo.
    pub fn shown_roles_of(&self, uid: &str) -> Vec<(&String, &RoleDef)> {
        let mine = self.managers.get(&self.uid);
        let mut list: Vec<_> = self
            .member_roles
            .get(uid)
            .into_iter()
            .flatten()
            .filter(|id| self.owner || mine.is_some_and(|roles| roles.contains_key(*id)))
            .filter_map(|id| Some((id, self.role_defs.get(id)?)))
            .collect();
        list.sort_by(|a, b| {
            a.1.created_at
                .total_cmp(&b.1.created_at)
                .then_with(|| a.0.cmp(b.0))
        });
        list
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
                // Online é quem está com o Nimbo aberto e não está invisível. Estar num canal não
                // conta: quem está invisível aparece no canal, para quem vê o canal, e continua
                // offline aqui (antes, estar num canal entregava quem estava invisível).
                let online = if own { !hidden } else { presence.online };
                // O canal e o "ao vivo" só aparecem para quem está online.
                let shown = at.filter(|_| online);
                Some(Person {
                    id: id.clone(),
                    name: name.clone(),
                    online,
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
                    channel: shown.map(|(channel, _)| {
                        let name = self
                            .channels
                            .get(*channel)
                            .map_or_else(|| (*channel).clone(), |c| c.name.clone());
                        ((*channel).clone(), name)
                    }),
                    live: shown.is_some_and(|(_, live)| *live),
                    room: at.map(|(channel, _)| (*channel).clone()),
                    color: self.person_color(id).map(str::to_owned),
                    // A frase só aparece para quem está online, como a marca de ausente.
                    custom: self
                        .cards
                        .get(id)
                        .filter(|_| online)
                        .and_then(|card| card.custom.clone()),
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

    /// Canais na ordem da barra (`sortChannels` do site): os que vêm com o Nimbo primeiro, depois
    /// pela posição dada ao arrastar ou, sem ela, pela data de criação.
    pub fn ordered_channels(&self) -> Vec<(&String, &Channel)> {
        let system = |id: &str| SYSTEM_CHANNELS.iter().position(|(known, ..)| *known == id);
        let mut list: Vec<_> = self.channels.iter().collect();
        list.sort_by(|a, b| {
            system(a.0)
                .unwrap_or(usize::MAX)
                .cmp(&system(b.0).unwrap_or(usize::MAX))
                .then(a.1.slot().total_cmp(&b.1.slot()))
                .then(a.0.cmp(b.0))
        });
        list
    }

    /// Categorias na ordem da barra (`sortCategories` do site): a padrão em cima, depois pela posição.
    pub fn ordered_categories(&self) -> Vec<(&String, &Category)> {
        let mut list: Vec<_> = self.categories.iter().collect();
        list.sort_by(|a, b| {
            (a.0 != DEFAULT_CATEGORY)
                .cmp(&(b.0 != DEFAULT_CATEGORY))
                .then(a.1.order.total_cmp(&b.1.order))
                .then(a.0.cmp(b.0))
        });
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

fn id_set(value: &Json) -> Option<BTreeSet<String>> {
    Some(keys(value))
}

fn category(value: &Json) -> Option<Category> {
    value.is_object().then(|| Category {
        name: text(value, "name"),
        order: value["order"].as_f64().unwrap_or(0.0),
        icon: text(value, "icon"),
    })
}

fn channel(value: &Json) -> Option<Channel> {
    value.is_object().then(|| Channel {
        name: text(value, "name"),
        description: text(value, "description"),
        category_id: value["categoryId"]
            .as_str()
            .unwrap_or(DEFAULT_CATEGORY)
            .to_owned(),
        enabled: value["enabled"].as_bool().unwrap_or(false),
        icon: text(value, "icon"),
        order: value["order"].as_f64(),
        created_at: value["createdAt"].as_f64().unwrap_or(0.0),
    })
}

fn collection<T>(value: &Json, item: fn(&Json) -> Option<T>) -> BTreeMap<String, T> {
    value
        .as_object()
        .map(|map| {
            map.iter()
                .filter_map(|(k, v)| Some((k.clone(), item(v)?)))
                .collect()
        })
        .unwrap_or_default()
}

fn default_category() -> Category {
    Category {
        name: "Lives".into(),
        order: 0.0,
        icon: String::new(),
    }
}

fn system_channel(id: &str) -> Option<Channel> {
    SYSTEM_CHANNELS
        .iter()
        .find(|(known, ..)| *known == id)
        .map(|(_, name, description)| Channel {
            name: (*name).into(),
            description: (*description).into(),
            category_id: DEFAULT_CATEGORY.into(),
            enabled: true,
            ..Channel::default()
        })
}

/// O que o servidor respondeu a um pedido: o valor (`None` quando não existe) ou a recusa. Um pedido
/// ainda sem resposta não aparece no mapa (`Served` de `useCommunity.ts`).
#[derive(Clone, Debug, PartialEq)]
enum Served<T> {
    Value(Option<T>),
    Denied,
}

/// Leituras feitas uma a uma, por chave, com o que o servidor respondeu a cada uma.
struct Watch<T> {
    subs: HashMap<String, ListenId>,
    served: BTreeMap<String, Served<T>>,
}

impl<T> Default for Watch<T> {
    fn default() -> Self {
        Self {
            subs: HashMap::new(),
            served: BTreeMap::new(),
        }
    }
}

impl<T> Watch<T> {
    /// O valor entregue (nada quando foi recusado, não existe ou ainda não chegou).
    fn value(&self, key: &str) -> Option<&T> {
        match self.served.get(key) {
            Some(Served::Value(value)) => value.as_ref(),
            _ => None,
        }
    }

    /// O servidor deixou ler (mesmo que não haja nada gravado).
    fn allowed(&self, key: &str) -> bool {
        matches!(self.served.get(key), Some(Served::Value(_)))
    }

    /// Todos os pedidos já tiveram resposta (entrega ou recusa).
    fn answered(&self, wanted: &BTreeSet<String>) -> bool {
        wanted.iter().all(|key| self.served.contains_key(key))
    }

    /// Esquece tudo e devolve as escutas, para quem chama soltá-las.
    fn clear(&mut self) -> Vec<ListenId> {
        self.served.clear();
        self.subs.drain().map(|(_, id)| id).collect()
    }
}

/// A descoberta de categorias e canais de quem não é o proprietário: os índices que a conta lê e,
/// de cada id encontrado, o item (e o nível, para a equipe).
#[derive(Default)]
struct Found {
    /// `categoryIds`, a lista aberta a todos (uma chave só, `OPEN`).
    open: Watch<BTreeSet<String>>,
    /// `roleCategories/{cargo}` e `roleChannels/{cargo}` de cada cargo que a conta tem ou de que cuida.
    role_categories: Watch<BTreeSet<String>>,
    role_channels: Watch<BTreeSet<String>>,
    categories: Watch<Category>,
    /// `categoryChannels/{categoria}` de cada categoria que a conta enxerga.
    category_channels: Watch<BTreeSet<String>>,
    channels: Watch<Channel>,
    category_levels: Watch<Level>,
    channel_levels: Watch<Level>,
}

impl Found {
    fn clear(&mut self) -> Vec<ListenId> {
        let mut ids = self.open.clear();
        ids.extend(self.role_categories.clear());
        ids.extend(self.role_channels.clear());
        ids.extend(self.categories.clear());
        ids.extend(self.category_channels.clear());
        ids.extend(self.channels.clear());
        ids.extend(self.category_levels.clear());
        ids.extend(self.channel_levels.clear());
        ids
    }
}

const OPEN: &str = "open";

/// Índices cargo → lugares, virados para lugar → cargos (só dos cargos da conta).
fn places_of(
    circle: &BTreeSet<String>,
    index: &Watch<BTreeSet<String>>,
) -> BTreeMap<String, Vec<String>> {
    let mut lists: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for role in circle {
        for place in index.value(role).into_iter().flatten() {
            lists.entry(place.clone()).or_default().push(role.clone());
        }
    }
    lists
}

/// Níveis entregues pelo servidor, só dos lugares que a conta enxerga.
fn levels_of(places: &BTreeSet<String>, served: &Watch<Level>) -> BTreeMap<String, Level> {
    places
        .iter()
        .filter_map(|id| Some((id.clone(), *served.value(id)?)))
        .collect()
}

/// O que chegou do banco, ainda cru, e o que é derivado disso.
#[derive(Default)]
struct Raw {
    level: Option<Level>,
    /// `None` até a primeira resposta. Leitura recusada vale como online, como no site.
    own_status: Option<PersonStatus>,
    /// Carimbo de "alguma permissão mudou" (`None` até a primeira resposta; recusa vale 0).
    access_rev: Option<f64>,
    /// Emoji da categoria padrão e dos canais do sistema (`systemIcons`), que não têm nó próprio.
    system_icons: BTreeMap<String, String>,
    /// Só o proprietário: as listas inteiras de categorias, canais, níveis e cargos de cada lugar
    /// (`None` até a primeira resposta; uma recusa não vira "lista vazia").
    all_categories: Option<BTreeMap<String, Category>>,
    all_channels: Option<BTreeMap<String, Channel>>,
    all_channel_access: BTreeMap<String, Level>,
    all_category_access: BTreeMap<String, Level>,
    all_channel_roles: BTreeMap<String, Vec<String>>,
    all_category_roles: BTreeMap<String, Vec<String>>,
    /// `None` até a primeira resposta (lista inteira para o proprietário, o próprio para os demais).
    profiles: Option<BTreeMap<String, String>>,
    /// O resto do perfil das mesmas pessoas (lista inteira para o proprietário, o próprio para os
    /// demais).
    cards: BTreeMap<String, ProfileCard>,
    avatars: BTreeMap<String, String>,
    net_admins: BTreeSet<String>,
    all_roles: BTreeMap<String, Level>,
    all_defs: BTreeMap<String, RoleDef>,
    all_member_roles: BTreeMap<String, BTreeSet<String>>,
    /// Os demais: os próprios cargos (`None` até a primeira resposta).
    own_roles: Option<BTreeSet<String>>,
    requests: BTreeMap<String, Request>,
    approved: BTreeSet<String>,
    /// Só o proprietário: as listas inteiras.
    all_managers: BTreeMap<String, BTreeMap<String, ManagerPerms>>,
    all_role_members: BTreeMap<String, BTreeSet<String>>,
    all_nicks: BTreeMap<String, String>,
    all_presence: BTreeMap<String, PersonPresence>,
    banned: BTreeMap<String, Ban>,
    /// Os demais: de que cargos esta conta cuida (`None` até a primeira resposta), e, um a um, as
    /// pessoas dos cargos que ela tem ou de que cuida e o nome e a cor só dos cargos de que cuida.
    own_managers: Option<BTreeMap<String, ManagerPerms>>,
    circle: BTreeMap<String, BTreeSet<String>>,
    managed_defs: BTreeMap<String, RoleDef>,
    /// Os demais: categorias e canais, descobertos pelos índices que a conta consegue ler.
    found: Found,
    /// Perfil de quem aparece nos canais: `Some(None)` é "perguntei e não tem".
    people: BTreeMap<String, Option<String>>,
    people_cards: BTreeMap<String, ProfileCard>,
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
    people: HashMap<String, Vec<ListenId>>,
    rooms: HashMap<String, Vec<ListenId>>,
    /// Pessoas de cada cargo que a conta tem ou de que cuida, e nome e cor dos cargos de que cuida.
    circle: HashMap<String, ListenId>,
    managed_defs: HashMap<String, ListenId>,
    /// Nível, cargos e carimbo com que a descoberta foi pedida: mudou, pede tudo de novo.
    again: String,
    /// A primeira descoberta fechou (cada pedido teve resposta). Dali em diante fica pronto, mesmo
    /// enquanto um canal novo ainda está sendo buscado.
    loaded: bool,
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
            inner.hook("community/accessRev".into(), |raw, v| {
                raw.access_rev = Some(v.and_then(Json::as_f64).unwrap_or(0.0));
            }),
            inner.hook(format!("community/prefs/{uid}/status"), |raw, v| {
                raw.own_status = Some(v.map(PersonStatus::parse).unwrap_or_default());
            }),
            inner.hook("community/systemIcons".into(), |raw, v| {
                raw.system_icons = v.map(texts).unwrap_or_default();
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
            .chain(state.raw.found.clear())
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

    /// Mantém uma leitura por chave de `wanted`, guardando o que o servidor entrega e o que ele recusa
    /// (`useServed` do site). Com `redo`, todas são pedidas de novo: o que tinha sido recusado pode
    /// ter sido liberado, e o que era entregue pode ter sido fechado. O valor antigo fica até chegar a
    /// resposta nova, para nada sumir por um instante.
    fn serve<T: 'static>(
        self: &Arc<Self>,
        watch: &mut Watch<T>,
        wanted: &BTreeSet<String>,
        redo: bool,
        path: impl Fn(&str) -> String,
        field: fn(&mut Raw) -> &mut Watch<T>,
        parse: fn(&Json) -> Option<T>,
    ) {
        let stale: Vec<String> = watch
            .subs
            .keys()
            .filter(|key| redo || !wanted.contains(*key))
            .cloned()
            .collect();
        for key in stale {
            self.drop_all(watch.subs.remove(&key));
        }
        watch.served.retain(|key, _| wanted.contains(key));
        for key in wanted {
            if watch.subs.contains_key(key) {
                continue;
            }
            let id = key.clone();
            let listen = self.hook(path(key), move |raw, v| {
                let answer = match v {
                    Some(value) => Served::Value(parse(value)),
                    None => Served::Denied,
                };
                field(raw).served.insert(id.clone(), answer);
            });
            watch.subs.insert(key.clone(), listen);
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
            self.drop_all(raw.found.clear());
            subs.again.clear();
            raw.all_categories = None;
            raw.all_channels = None;
            raw.all_channel_access.clear();
            raw.all_category_access.clear();
            raw.all_channel_roles.clear();
            raw.all_category_roles.clear();
            raw.own_roles = None;
            raw.own_managers = None;
            raw.all_managers.clear();
            raw.all_role_members.clear();
            raw.all_nicks.clear();
            raw.all_presence.clear();
            raw.banned.clear();
            raw.circle.clear();
            raw.managed_defs.clear();
            raw.people_nicks.clear();
            raw.people_presence.clear();
            raw.profiles = None;
            raw.cards.clear();
            raw.avatars.clear();
            raw.net_admins.clear();
            raw.all_roles.clear();
            raw.all_defs.clear();
            raw.all_member_roles.clear();
            raw.requests.clear();
            raw.approved.clear();
            raw.people.clear();
            raw.people_cards.clear();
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
                        raw.cards = all
                            .map(|map| {
                                map.iter()
                                    .map(|(k, p)| (k.clone(), profile_card(p)))
                                    .collect()
                            })
                            .unwrap_or_default();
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
                    // Categorias e canais: as listas inteiras, que só o proprietário lê. Uma recusa
                    // não vira "lista vazia" (o que já estava na tela fica).
                    self.hook("community/categories".into(), |raw, v| {
                        if let Some(all) = v {
                            raw.all_categories = Some(collection(all, category));
                        }
                    }),
                    self.hook("community/channels".into(), |raw, v| {
                        if let Some(all) = v {
                            raw.all_channels = Some(collection(all, channel));
                        }
                    }),
                    self.hook("community/channelAccess".into(), |raw, v| {
                        raw.all_channel_access = v.map(levels).unwrap_or_default()
                    }),
                    self.hook("community/categoryAccess".into(), |raw, v| {
                        raw.all_category_access = v.map(levels).unwrap_or_default()
                    }),
                    self.hook("community/categoryRoles".into(), |raw, v| {
                        raw.all_category_roles = v.map(role_lists).unwrap_or_default()
                    }),
                    self.hook("community/channelRoles".into(), |raw, v| {
                        raw.all_channel_roles = v.map(role_lists).unwrap_or_default()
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
                        raw.cards = v
                            .map(|profile| (me_profile.clone(), profile_card(profile)))
                            .into_iter()
                            .collect();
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
                        raw.own_roles = Some(v.map(keys).unwrap_or_default())
                    }),
                    self.hook(format!("community/managers/{uid}"), |raw, v| {
                        raw.own_managers = Some(v.map(manager_perms).unwrap_or_default())
                    }),
                ]
            };
        }

        // Quem não é proprietário lê, um a um: a lista de pessoas dos cargos que tem ou de que cuida
        // (é a barra de pessoas) e o nome e a cor só dos cargos de que cuida. O resto o servidor recusa.
        let own_roles = raw.own_roles.clone().unwrap_or_default();
        let own_managers = raw.own_managers.clone().unwrap_or_default();
        let managed: BTreeSet<String> = own_managers.keys().cloned().collect();
        // Os cargos que a conta tem ou de que cuida (vazio para o proprietário, que lê tudo em lista).
        let circle: BTreeSet<String> = own_roles.union(&managed).cloned().collect();
        if !owner {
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
            if own_roles.is_empty() {
                known.remove(uid);
            } else {
                known.insert(uid.to_owned(), own_roles.clone());
            }
            known
        };
        let managers = if owner {
            raw.all_managers.clone()
        } else if own_managers.is_empty() {
            BTreeMap::new()
        } else {
            BTreeMap::from([(uid.to_owned(), own_managers)])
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

        // Categorias e canais. O proprietário recebe as listas inteiras; os demais descobrem o que
        // existe pelos índices que conseguem ler: a lista aberta a todos, os índices dos cargos que têm
        // (ou de que cuidam) e, de cada categoria que enxergam, a lista de canais dela. A categoria
        // padrão e os canais do sistema não ficam em índice: a conta pergunta por eles direto.
        let others = !owner
            && raw.own_roles.is_some()
            && raw.own_managers.is_some()
            && raw.access_rev.is_some();
        // O servidor não confere de novo uma leitura que já está no ar: quando o nível, os cargos ou
        // o carimbo de permissões mudam, pede tudo de novo.
        let again = format!("{level:?}|{own_roles:?}|{managed:?}|{:?}", raw.access_rev);
        let redo = others && subs.again != again;
        if others {
            subs.again = again;
        }
        let none = BTreeSet::new();
        let wanted = |keys: &BTreeSet<String>| if others { keys.clone() } else { none.clone() };
        let found = &mut raw.found;
        let open_keys = wanted(&BTreeSet::from([OPEN.to_owned()]));
        self.serve(
            &mut found.open,
            &open_keys,
            redo,
            |_| "community/categoryIds".to_owned(),
            |raw| &mut raw.found.open,
            id_set,
        );
        let circle_keys = wanted(&circle);
        self.serve(
            &mut found.role_categories,
            &circle_keys,
            redo,
            |id| format!("community/roleCategories/{id}"),
            |raw| &mut raw.found.role_categories,
            id_set,
        );
        self.serve(
            &mut found.role_channels,
            &circle_keys,
            redo,
            |id| format!("community/roleChannels/{id}"),
            |raw| &mut raw.found.role_channels,
            id_set,
        );
        let category_keys: BTreeSet<String> = if others {
            let from_roles = circle_keys
                .iter()
                .filter_map(|role| found.role_categories.value(role))
                .flatten();
            found
                .open
                .value(OPEN)
                .into_iter()
                .flatten()
                .chain(from_roles)
                .cloned()
                .chain([DEFAULT_CATEGORY.to_owned()])
                .collect()
        } else {
            BTreeSet::new()
        };
        self.serve(
            &mut found.categories,
            &category_keys,
            redo,
            |id| format!("community/categories/{id}"),
            |raw| &mut raw.found.categories,
            category,
        );
        // Só existe para a conta o que o servidor entregou. A categoria padrão não tem registro no
        // banco: leitura permitida já quer dizer "enxerga".
        let seen_categories: BTreeMap<String, Category> = category_keys
            .iter()
            .filter_map(|id| {
                if id == DEFAULT_CATEGORY {
                    return found
                        .categories
                        .allowed(id)
                        .then(|| (id.clone(), default_category()));
                }
                Some((id.clone(), found.categories.value(id)?.clone()))
            })
            .collect();
        let seen_category_ids: BTreeSet<String> = seen_categories.keys().cloned().collect();
        self.serve(
            &mut found.category_channels,
            &seen_category_ids,
            redo,
            |id| format!("community/categoryChannels/{id}"),
            |raw| &mut raw.found.category_channels,
            id_set,
        );
        let channel_keys: BTreeSet<String> = if others {
            let from_categories = seen_category_ids
                .iter()
                .filter_map(|id| found.category_channels.value(id))
                .flatten();
            let from_roles = circle_keys
                .iter()
                .filter_map(|role| found.role_channels.value(role))
                .flatten();
            from_categories
                .chain(from_roles)
                .cloned()
                .chain(SYSTEM_CHANNELS.iter().map(|(id, ..)| (*id).to_owned()))
                .collect()
        } else {
            BTreeSet::new()
        };
        self.serve(
            &mut found.channels,
            &channel_keys,
            redo,
            |id| format!("community/channels/{id}"),
            |raw| &mut raw.found.channels,
            channel,
        );
        let seen_channels: BTreeMap<String, Channel> = channel_keys
            .iter()
            .filter_map(|id| {
                if let Some(system) = system_channel(id) {
                    return found.channels.allowed(id).then(|| (id.clone(), system));
                }
                Some((id.clone(), found.channels.value(id)?.clone()))
            })
            .collect();
        let seen_channel_ids: BTreeSet<String> = seen_channels.keys().cloned().collect();
        // Nível de cada lugar: só a equipe lê (é o que aparece nas configurações do canal).
        let staff = others && level == Level::Admin;
        self.serve(
            &mut found.category_levels,
            if staff { &seen_category_ids } else { &none },
            redo,
            |id| format!("community/categoryAccess/{id}"),
            |raw| &mut raw.found.category_levels,
            Level::parse,
        );
        self.serve(
            &mut found.channel_levels,
            if staff { &seen_channel_ids } else { &none },
            redo,
            |id| format!("community/channelAccess/{id}"),
            |raw| &mut raw.found.channel_levels,
            Level::parse,
        );

        // Pronto quando a primeira descoberta fechou: cada pedido teve resposta.
        let settled = raw.profiles.is_some()
            && if owner {
                raw.all_categories.is_some() && raw.all_channels.is_some()
            } else {
                others
                    && found.open.answered(&open_keys)
                    && found.role_categories.answered(&circle_keys)
                    && found.role_channels.answered(&circle_keys)
                    && found.categories.answered(&category_keys)
                    && found.category_channels.answered(&seen_category_ids)
                    && found.channels.answered(&channel_keys)
            };
        subs.loaded |= settled;

        let (mut categories, mut channels) = if owner {
            let mut categories = raw.all_categories.clone().unwrap_or_default();
            categories.insert(DEFAULT_CATEGORY.into(), default_category());
            let mut channels = raw.all_channels.clone().unwrap_or_default();
            for (id, ..) in SYSTEM_CHANNELS {
                channels.extend(system_channel(id).map(|channel| (id.to_owned(), channel)));
            }
            (categories, channels)
        } else {
            (seen_categories, seen_channels)
        };
        // Os lugares que vêm com o Nimbo não têm nó no banco: o emoji deles vem de `systemIcons`.
        for (id, emoji) in &raw.system_icons {
            if let Some(category) = categories.get_mut(id).filter(|_| id == DEFAULT_CATEGORY) {
                category.icon = emoji.clone();
            }
            if let Some(channel) = channels
                .get_mut(id)
                .filter(|_| system_channel(id).is_some())
            {
                channel.icon = emoji.clone();
            }
        }
        let (category_access, channel_access) = if owner {
            (
                raw.all_category_access.clone(),
                raw.all_channel_access.clone(),
            )
        } else {
            (
                levels_of(&seen_category_ids, &found.category_levels),
                levels_of(&seen_channel_ids, &found.channel_levels),
            )
        };
        // Quais cargos veem cada lugar: só o proprietário lê as listas. Os demais sabem, pelos índices
        // dos próprios cargos, quais lugares são de cada um deles, e nada dos cargos que não têm.
        let (category_roles, channel_roles) = if owner {
            (
                raw.all_category_roles.clone(),
                raw.all_channel_roles.clone(),
            )
        } else {
            (
                places_of(&circle_keys, &found.role_categories),
                places_of(&circle_keys, &found.role_channels),
            )
        };

        let mut next = Snapshot {
            loaded: subs.loaded,
            uid: uid.to_owned(),
            level,
            owner,
            categories,
            channels,
            category_access,
            channel_access,
            category_roles,
            channel_roles,
            profiles: raw.profiles.clone().unwrap_or_default(),
            avatars: raw.avatars.clone(),
            cards: raw.cards.clone(),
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
                        let room = raw.rooms.entry(streams_room.clone()).or_default();
                        room.streams = v.map(streams).unwrap_or_default();
                        // Leitura recusada (acesso retirado): se o canal voltar, o que estiver no
                        // ar não é novidade.
                        room.known = v.is_some();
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
                raw.people_cards.remove(&id);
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
                            match v {
                                Some(profile) => drop(
                                    raw.people_cards
                                        .insert(profile_id.clone(), profile_card(profile)),
                                ),
                                None => drop(raw.people_cards.remove(&profile_id)),
                            }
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
                if let Some(card) = raw.people_cards.get(id) {
                    next.cards.entry(id.clone()).or_insert_with(|| card.clone());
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

    /// No cartão de alguém: o proprietário vê todos os cargos da pessoa; quem cuida de um grupo, só
    /// os de que cuida; os demais, nenhum.
    #[test]
    fn the_card_shows_only_the_roles_the_viewer_may_know() {
        let def = |name: &str, at: f64| RoleDef {
            name: name.into(),
            color: "#4cc3f5".into(),
            created_at: at,
        };
        let mut data = Snapshot {
            uid: "eu".into(),
            ..Snapshot::default()
        };
        data.role_defs.insert("b".into(), def("Trabalho", 2.0));
        data.role_defs.insert("a".into(), def("Amigos", 1.0));
        data.member_roles.insert(
            "ana".into(),
            ["a", "b", "sem-nome"].map(str::to_owned).into(),
        );
        let names = |data: &Snapshot| -> Vec<String> {
            data.shown_roles_of("ana")
                .into_iter()
                .map(|(_, def)| def.name.clone())
                .collect()
        };
        // Membro comum: mesmo que um nome de cargo chegasse, nada aparece.
        assert!(names(&data).is_empty());
        // Quem cuida de um grupo: só ele.
        let perms = ManagerPerms {
            accept: true,
            members: false,
        };
        data.managers
            .insert("eu".into(), [("b".to_owned(), perms)].into());
        assert_eq!(names(&data), ["Trabalho"]);
        // O proprietário: todos os que têm nome, do mais antigo ao mais novo.
        data.owner = true;
        assert_eq!(names(&data), ["Amigos", "Trabalho"]);
        assert!(data.shown_roles_of("outra").is_empty());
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
                ..Channel::default()
            },
        );
        data.categories.insert(
            "lives".into(),
            Category {
                name: "Lives".into(),
                order: 1.0,
                icon: String::new(),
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

        // Bia e Caio estão no canal com o Nimbo aberto.
        for id in ["bia", "caio"] {
            data.presence_of.insert(
                id.into(),
                PersonPresence {
                    online: true,
                    seen: 1.0,
                    status: None,
                },
            );
        }

        let people = data.people();
        let order: Vec<&str> = people.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(order, ["caio", "bia", "ana", "eu", "dudu"]);
        let by_id = |id: &str| people.iter().find(|p| p.id == id).expect("pessoa");
        assert!(by_id("caio").live && by_id("caio").online);
        assert_eq!(by_id("caio").room.as_deref(), Some("geral"));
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

    /// Invisível de verdade: estar num canal não conta como online na barra de pessoas. Quem vê
    /// o canal vê a pessoa nele (é outro dado); aqui ela fica offline, sem canal e sem "ao vivo".
    #[test]
    fn someone_in_a_channel_without_the_online_mark_stays_offline() {
        let mut data = Snapshot {
            loaded: true,
            uid: "eu".into(),
            ..Snapshot::default()
        };
        data.channels.insert(
            "geral".into(),
            Channel {
                name: "Geral".into(),
                category_id: "lives".into(),
                enabled: true,
                ..Channel::default()
            },
        );
        data.categories.insert(
            "lives".into(),
            Category {
                name: "Lives".into(),
                order: 1.0,
                icon: String::new(),
            },
        );
        for (id, name) in [("eu", "Zeca"), ("ana", "Ana"), ("bia", "Bia")] {
            data.profiles.insert(id.into(), name.into());
            data.directory.insert(id.into());
        }
        // Ana está invisível (sem marca, só a última vez) e transmite no canal; Bia está no
        // canal com o Nimbo aberto.
        data.presence_of.insert(
            "ana".into(),
            PersonPresence {
                online: false,
                seen: 9.0,
                status: None,
            },
        );
        data.presence_of.insert(
            "bia".into(),
            PersonPresence {
                online: true,
                seen: 1.0,
                status: None,
            },
        );
        let mut room = RoomPresence {
            members: vec!["ana".into(), "bia".into(), "eu".into()],
            ..RoomPresence::default()
        };
        room.streams.insert(
            "ana".into(),
            Live {
                screen: true,
                camera: false,
            },
        );
        data.presence.insert("geral".into(), room);

        let people = data.people();
        let order: Vec<&str> = people.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(order, ["bia", "eu", "ana"]);
        let ana = &people[2];
        assert!(!ana.online && !ana.live && ana.channel.is_none());
        assert_eq!(ana.seen, 9.0);
        // A equipe ainda sabe onde ela está, para mover ou desconectar.
        assert_eq!(ana.room.as_deref(), Some("geral"));
        assert_eq!(
            people[0].channel,
            Some(("geral".to_owned(), "Geral".to_owned()))
        );

        // A própria conta, invisível dentro do canal: offline, sem canal, com o aviso.
        data.own_status = Some(PersonStatus::Invisible);
        let people = data.people();
        let me = people.iter().find(|p| p.id == "eu").expect("eu");
        assert!(!me.online && me.invisible && me.channel.is_none());
        assert_eq!(me.room.as_deref(), Some("geral"));
        // De volta a online, o canal aparece na própria linha.
        data.own_status = None;
        let people = data.people();
        let me = people.iter().find(|p| p.id == "eu").expect("eu");
        assert!(me.online && me.channel.is_some());
    }

    fn ids(list: &[&str]) -> BTreeSet<String> {
        list.iter().map(|id| (*id).to_owned()).collect()
    }

    /// Uma leitura recusada é resposta ("não existe para mim"): conta como respondida, mas nunca
    /// como valor nem como lugar que a conta enxerga. Pedido sem resposta é outra coisa.
    #[test]
    fn a_refusal_is_an_answer_but_never_a_value() {
        let mut watch: Watch<Level> = Watch::default();
        let wanted = ids(&["a", "b", "c"]);
        assert!(!watch.answered(&wanted));
        watch
            .served
            .insert("a".into(), Served::Value(Some(Level::Admin)));
        watch.served.insert("b".into(), Served::Value(None));
        assert!(!watch.answered(&wanted));
        watch.served.insert("c".into(), Served::Denied);
        assert!(watch.answered(&wanted));

        assert_eq!(watch.value("a"), Some(&Level::Admin));
        assert!(watch.allowed("a"));
        // Leitura permitida sem nada gravado: a conta enxerga o lugar, só não há valor.
        assert!(watch.allowed("b") && watch.value("b").is_none());
        assert!(!watch.allowed("c") && watch.value("c").is_none());
        assert!(!watch.allowed("nunca-pedido") && watch.value("nunca-pedido").is_none());

        assert!(watch.clear().is_empty());
        assert!(!watch.answered(&wanted));
        assert!(watch.answered(&BTreeSet::new()));
    }

    /// Os índices `roleCategories` e `roleChannels` chegam por cargo; a tela quer, de cada lugar, os
    /// cargos da conta que o liberam.
    #[test]
    fn role_indexes_become_places_with_the_roles_that_open_them() {
        let mut index: Watch<BTreeSet<String>> = Watch::default();
        let mut put = |role: &str, served| index.served.insert(role.to_owned(), served);
        put("amigos", Served::Value(Some(ids(&["lives", "catAmigos"]))));
        put(
            "trabalho",
            Served::Value(Some(ids(&["catAmigos", "catTrabalho"]))),
        );
        put("vazio", Served::Value(None));
        put("negado", Served::Denied);
        // Resposta que sobrou de um cargo que a conta não tem mais: não entra.
        put("alheio", Served::Value(Some(ids(&["catAlheia"]))));

        let circle = ids(&["amigos", "trabalho", "vazio", "negado", "sem-resposta"]);
        let places = places_of(&circle, &index);
        assert_eq!(
            places.keys().map(String::as_str).collect::<Vec<_>>(),
            ["catAmigos", "catTrabalho", "lives"]
        );
        assert_eq!(places["catAmigos"], ["amigos", "trabalho"]);
        assert_eq!(places["catTrabalho"], ["trabalho"]);
        assert_eq!(places["lives"], ["amigos"]);
        assert!(places_of(&BTreeSet::new(), &index).is_empty());
    }

    /// O nível só vale para o lugar que a conta enxerga agora, e só quando o servidor o entregou.
    #[test]
    fn levels_only_count_for_places_the_account_sees() {
        let mut served: Watch<Level> = Watch::default();
        let mut put = |id: &str, value| served.served.insert(id.to_owned(), value);
        put("visto", Served::Value(Some(Level::Admin)));
        put("sem-nivel", Served::Value(None));
        put("negado", Served::Denied);
        put("deixou-de-ver", Served::Value(Some(Level::Admin)));

        let levels = levels_of(
            &ids(&["visto", "sem-nivel", "negado", "sem-resposta"]),
            &served,
        );
        assert_eq!(levels.len(), 1);
        assert_eq!(levels.get("visto"), Some(&Level::Admin));
    }

    /// A ordem da barra: os lugares do Nimbo em cima; canal pela posição dada ao arrastar ou, sem
    /// ela, pela criação; categoria pela posição.
    #[test]
    fn places_are_ordered_like_the_site() {
        let mut data = Snapshot::default();
        let channel = |order: Option<f64>, created_at: f64| Channel {
            enabled: true,
            order,
            created_at,
            ..Channel::default()
        };
        for (id, item) in [
            ("novo", channel(None, 300.0)),
            ("antigo", channel(None, 100.0)),
            ("arrastado", channel(Some(50.0), 900.0)),
            ("empate-b", channel(Some(200.0), 1.0)),
            ("empate-a", channel(None, 200.0)),
            ("competitivo", channel(None, 0.0)),
            ("geral", channel(None, 0.0)),
        ] {
            data.channels.insert(id.into(), item);
        }
        let order: Vec<&str> = data
            .ordered_channels()
            .into_iter()
            .map(|(id, _)| id.as_str())
            .collect();
        assert_eq!(
            order,
            [
                "geral",
                "competitivo",
                "arrastado",
                "antigo",
                "empate-a",
                "empate-b",
                "novo"
            ]
        );

        for (id, order) in [("b", 20.0), ("lives", 999.0), ("a", 10.0), ("c", -5.0)] {
            data.categories.insert(
                id.into(),
                Category {
                    order,
                    ..Category::default()
                },
            );
        }
        let order: Vec<&str> = data
            .ordered_categories()
            .into_iter()
            .map(|(id, _)| id.as_str())
            .collect();
        assert_eq!(order, ["lives", "c", "a", "b"]);
    }

    /// Categoria e canal lidos item por item, e a lista inteira que só o proprietário lê.
    #[test]
    fn items_are_read_one_by_one() {
        use serde_json::json;

        assert!(category(&Json::Null).is_none());
        assert!(category(&json!(true)).is_none());
        let read = category(&json!({ "name": "Amigos", "order": 7 })).expect("categoria");
        assert_eq!((read.name.as_str(), read.order), ("Amigos", 7.0));

        assert!(channel(&Json::Null).is_none());
        // Canal antigo, sem categoria gravada: fica na padrão.
        let read = channel(&json!({ "name": "Resenha", "enabled": true })).expect("canal");
        assert_eq!(read.category_id, DEFAULT_CATEGORY);
        assert!(read.enabled && read.description.is_empty());
        let read =
            channel(&json!({ "name": "Reunião", "categoryId": "catTrabalho" })).expect("canal");
        assert_eq!(read.category_id, "catTrabalho");
        assert!(!read.enabled);
        // Emoji e posição são opcionais; sem posição vale a data de criação.
        assert!(read.icon.is_empty() && read.order.is_none());
        let read =
            channel(&json!({ "name": "Jogos", "icon": "🎮", "createdAt": 40, "order": 7.5 }))
                .expect("canal");
        assert_eq!((read.icon.as_str(), read.slot()), ("🎮", 7.5));
        let read = channel(&json!({ "name": "Jogos", "createdAt": 40 })).expect("canal");
        assert_eq!(read.slot(), 40.0);
        let read =
            category(&json!({ "name": "Amigos", "order": 3, "icon": "⭐" })).expect("categoria");
        assert_eq!(read.icon, "⭐");

        // Perfil: cor, "sobre mim" e status personalizado são opcionais.
        let plain = profile_card(&json!({ "displayName": "Ana", "createdAt": 5 }));
        assert_eq!(
            plain,
            ProfileCard {
                created_at: 5.0,
                ..ProfileCard::default()
            }
        );
        let full = profile_card(&json!({
            "displayName": "Ana", "accent": "#3aa0ff", "about": "Jogo à noite.",
            "custom": { "text": "No trabalho", "emoji": "💼", "until": 2000 }
        }));
        assert_eq!(
            (full.accent.as_str(), full.about.as_str()),
            ("#3aa0ff", "Jogo à noite.")
        );
        let custom = full.custom.expect("status personalizado");
        assert_eq!(
            (custom.text.as_str(), custom.emoji.as_str()),
            ("No trabalho", "💼")
        );
        // Vale até o prazo; sem prazo, sempre; vazio, nunca.
        assert!(custom.active(1999.0) && !custom.active(2000.0));
        let forever = CustomStatus {
            emoji: "🎮".into(),
            ..CustomStatus::default()
        };
        assert!(forever.active(9e15) && !CustomStatus::default().active(0.0));
        assert!(
            profile_card(&json!({ "custom": { "until": 5 } }))
                .custom
                .is_none()
        );

        let all = collection(&json!({ "a": { "name": "A" }, "b": true }), category);
        assert_eq!(all.keys().map(String::as_str).collect::<Vec<_>>(), ["a"]);
        assert!(collection(&Json::Null, category).is_empty());

        // Índice vazio ou apagado é resposta vazia, não falta de resposta.
        assert_eq!(id_set(&Json::Null), Some(BTreeSet::new()));
        assert_eq!(
            id_set(&json!({ "catAberta": 12, "catOutra": true })),
            Some(ids(&["catAberta", "catOutra"]))
        );

        // Os fixos não têm registro no banco: o app os monta quando a leitura direta é permitida.
        assert_eq!(default_category().order, 0.0);
        let geral = system_channel("geral").expect("canal do sistema");
        assert!(geral.enabled && geral.category_id == DEFAULT_CATEGORY);
        assert!(system_channel("chAmigos").is_none());
    }
}
