//! Aviso de live (`src/lib/liveAlerts.ts` do site). Quem está conectado num canal é avisado quando
//! alguém começa uma live em outro canal da mesma categoria; sem estar conectado, o Nimbo não avisa
//! de nada (pedido do dono: "só para quando estou na categoria", confirmado como "só conectado
//! nela"). O sino de cada pessoa tira ou devolve os avisos das lives dela.
//!
//! Nada é gravado no banco e nenhuma regra muda: tudo sai dos `rooms/{canal}/streams` dos canais que
//! a conta já enxerga (os mesmos que a barra lateral acompanha).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::community::{DEFAULT_CATEGORY, Live, Snapshot};

/// Texto do sino de uma pessoa, no menu e no cartão dela.
pub const BELL_LABEL: &str = "Avisar das lives";

/// A mesma live avisada de novo antes disto conta uma vez só.
const GAP_MS: i64 = 30_000;

/// Uma live que começou: em que canal, de quem e de que tipo ("screen" ou "camera").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveStart {
    pub channel: String,
    pub uid: String,
    pub kind: &'static str,
}

/// As lives no ar em cada canal já visto: (pessoa, tipo).
pub type Seen = BTreeMap<String, BTreeSet<(String, &'static str)>>;

/// As lives que começaram desde a última olhada. `seen` guarda, por canal, as que já estavam no ar.
/// Na primeira vez que um canal aparece ele só é anotado (o que já estava no ar não é novidade).
/// Canal cuja lista ainda não chegou, ou deixou de chegar (`None`), recomeça do zero quando ela vier;
/// canal que saiu da lista (outra categoria, sem acesso) é esquecido.
pub fn started_lives(
    seen: &mut Seen,
    channels: &BTreeMap<String, Option<&BTreeMap<String, Live>>>,
) -> Vec<LiveStart> {
    let mut started = Vec::new();
    seen.retain(|id, _| channels.contains_key(id));
    for (channel, streams) in channels {
        let Some(streams) = streams else {
            seen.remove(channel);
            continue;
        };
        let now: BTreeSet<(String, &'static str)> = streams
            .iter()
            .flat_map(|(uid, live)| {
                [(live.screen, "screen"), (live.camera, "camera")]
                    .into_iter()
                    .filter(|(on, _)| *on)
                    .map(move |(_, kind)| (uid.clone(), kind))
            })
            .collect();
        let Some(before) = seen.insert(channel.clone(), now.clone()) else {
            continue;
        };
        started.extend(now.difference(&before).map(|(uid, kind)| LiveStart {
            channel: channel.clone(),
            uid: uid.clone(),
            kind,
        }));
    }
    started
}

/// A mesma live avisada de novo em seguida (a conexão de quem transmite caiu e voltou): uma vez só.
#[derive(Default)]
pub struct Recent(HashMap<String, i64>);

impl Recent {
    /// A contagem recomeça a cada tentativa: só depois de 30 s de sossego avisa de novo.
    pub fn first_in_a_while(&mut self, key: &str, now_ms: i64) -> bool {
        self.0
            .insert(key.to_owned(), now_ms)
            .is_none_or(|last| now_ms - last > GAP_MS)
    }
}

/// O texto do aviso. `elsewhere`: o nome do canal, quando a live é em outro canal que não o da conta.
pub fn text(name: &str, kind: &str, elsewhere: Option<&str>) -> String {
    let what = if kind == "camera" {
        format!("{name} ligou a webcam")
    } else {
        format!("{name} começou uma live")
    };
    match elsewhere {
        Some(channel) => format!("{what} em {channel}"),
        None => what,
    }
}

/// O que a conta escolheu neste aparelho.
pub struct Choices<'a> {
    /// "Aviso de live" ligado (Configurações > Avisos e status).
    pub enabled: bool,
    /// Pessoas com o sino desligado.
    pub muted: &'a BTreeSet<String>,
}

/// Um aviso a mostrar: o texto, e para onde o "Assistir" leva (o canal e a pessoa).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alert {
    pub channel: String,
    pub uid: String,
    pub kind: &'static str,
    pub text: String,
}

fn category_of<'a>(data: &'a Snapshot, channel: &str) -> &'a str {
    data.channels
        .get(channel)
        .map(|channel| channel.category_id.as_str())
        .filter(|category| !category.is_empty())
        .unwrap_or(DEFAULT_CATEGORY)
}

/// Os avisos das lives dos outros canais da categoria em que a conta está conectada.
#[derive(Default)]
pub struct Nearby {
    /// O canal em que a conta está: ao trocar de canal a contagem recomeça.
    room: String,
    seen: Seen,
    recent: Recent,
}

impl Nearby {
    /// A conta saiu do canal (ou da conta): a contagem recomeça na próxima entrada.
    pub fn leave(&mut self) {
        self.room.clear();
        self.seen.clear();
    }

    /// Chamado a cada mudança do retrato. `room`: o canal em que a conta está conectada (`None` fora
    /// de um canal: aí não há aviso, e o que estiver no ar ao entrar não é novidade). Devolve os
    /// avisos novos, uma vez cada.
    pub fn check(
        &mut self,
        data: &Snapshot,
        room: Option<&str>,
        choices: &Choices,
        now_ms: i64,
    ) -> Vec<Alert> {
        let Some(room) = room.filter(|_| data.loaded) else {
            self.leave();
            return Vec::new();
        };
        if self.room != room {
            self.room = room.to_owned();
            self.seen.clear();
        }
        let category = category_of(data, room);
        let nearby: BTreeMap<String, Option<&BTreeMap<String, Live>>> = data
            .channels
            .keys()
            .filter(|id| {
                id.as_str() != room
                    && data.channel_allowed(id, &data.uid)
                    && category_of(data, id) == category
            })
            .map(|id| {
                let streams = data
                    .presence
                    .get(id)
                    .filter(|presence| presence.known)
                    .map(|presence| &presence.streams);
                (id.clone(), streams)
            })
            .collect();
        // A lista anda mesmo com o aviso desligado: ao ligar, o que já estava no ar não é novidade.
        let started = started_lives(&mut self.seen, &nearby);
        if !choices.enabled {
            return Vec::new();
        }
        started
            .into_iter()
            .filter(|start| {
                // A própria live nunca avisa.
                start.uid != data.uid
                    && self.recent.first_in_a_while(
                        &format!("{}/{}:{}", start.channel, start.uid, start.kind),
                        now_ms,
                    )
                    && !choices.muted.contains(&start.uid)
            })
            .map(|start| {
                let name = data
                    .profiles
                    .get(&start.uid)
                    .map_or("Participante", String::as_str);
                let channel = data
                    .channels
                    .get(&start.channel)
                    .map(|channel| channel.name.as_str())
                    .filter(|name| !name.is_empty())
                    .unwrap_or("outro canal");
                Alert {
                    text: text(name, start.kind, Some(channel)),
                    channel: start.channel,
                    uid: start.uid,
                    kind: start.kind,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::community::{Channel, RoomPresence};

    const SCREEN: Live = Live {
        screen: true,
        camera: false,
    };
    const BOTH: Live = Live {
        screen: true,
        camera: true,
    };
    const CAMERA: Live = Live {
        screen: false,
        camera: true,
    };

    type Lists = BTreeMap<String, Option<BTreeMap<String, Live>>>;
    /// Quem está ao vivo num canal; `None`: a lista do canal não chegou.
    type OnAir<'a> = Option<&'a [(&'a str, Live)]>;

    /// Os canais e quem está ao vivo em cada um.
    fn lists(channels: &[(&str, OnAir)]) -> Lists {
        channels
            .iter()
            .map(|(id, streams)| {
                let streams = streams.map(|streams| {
                    streams
                        .iter()
                        .map(|(uid, live)| ((*uid).to_owned(), *live))
                        .collect()
                });
                ((*id).to_owned(), streams)
            })
            .collect()
    }

    fn look(seen: &mut Seen, lists: &Lists) -> Vec<(String, String, &'static str)> {
        let channels = lists
            .iter()
            .map(|(id, streams)| (id.clone(), streams.as_ref()))
            .collect();
        started_lives(seen, &channels)
            .into_iter()
            .map(|start| (start.channel, start.uid, start.kind))
            .collect()
    }

    fn start(channel: &str, uid: &str, kind: &'static str) -> (String, String, &'static str) {
        (channel.to_owned(), uid.to_owned(), kind)
    }

    // Os mesmos casos de `tests/live-alerts.test.mjs` do site.

    #[test]
    fn what_was_on_air_when_the_channel_shows_up_is_not_news() {
        let mut seen = Seen::new();
        let now = lists(&[("comp", Some(&[("ana", SCREEN)]))]);
        assert_eq!(look(&mut seen, &now), []);
        assert_eq!(look(&mut seen, &now), []);
    }

    #[test]
    fn a_new_live_in_a_known_channel_is_told_once_with_channel_person_and_kind() {
        let mut seen = Seen::new();
        look(
            &mut seen,
            &lists(&[("comp", Some(&[])), ("treino", Some(&[("bia", SCREEN)]))]),
        );
        let now = lists(&[
            ("comp", Some(&[("ana", SCREEN)])),
            ("treino", Some(&[("bia", BOTH)])),
        ]);
        assert_eq!(
            look(&mut seen, &now),
            [
                start("comp", "ana", "screen"),
                start("treino", "bia", "camera")
            ]
        );
        assert_eq!(look(&mut seen, &now), []);
    }

    #[test]
    fn a_live_that_ends_and_starts_again_is_news_again() {
        let mut seen = Seen::new();
        let on = lists(&[("comp", Some(&[("ana", SCREEN)]))]);
        look(&mut seen, &on);
        assert_eq!(look(&mut seen, &lists(&[("comp", Some(&[]))])), []);
        assert_eq!(look(&mut seen, &on), [start("comp", "ana", "screen")]);
    }

    #[test]
    fn a_channel_whose_list_has_not_arrived_or_stopped_arriving_starts_over() {
        let mut seen = Seen::new();
        assert_eq!(look(&mut seen, &lists(&[("comp", None)])), []);
        // A lista chega já com uma live: ela estava no ar antes, não começou agora.
        assert_eq!(
            look(&mut seen, &lists(&[("comp", Some(&[("ana", SCREEN)]))])),
            []
        );
        // Acesso retirado e devolvido com outra live no ar: também não é novidade.
        look(&mut seen, &lists(&[("comp", None)]));
        let back = lists(&[("comp", Some(&[("ana", SCREEN), ("bia", SCREEN)]))]);
        assert_eq!(look(&mut seen, &back), []);
    }

    #[test]
    fn a_channel_that_left_the_list_is_forgotten() {
        let mut seen = Seen::new();
        look(&mut seen, &lists(&[("comp", Some(&[]))]));
        look(&mut seen, &lists(&[]));
        assert!(seen.is_empty());
        // De volta à lista com uma live no ar: é o primeiro contato de novo.
        assert_eq!(
            look(&mut seen, &lists(&[("comp", Some(&[("ana", SCREEN)]))])),
            []
        );
    }

    #[test]
    fn a_colon_in_the_id_does_not_confuse_the_kind_of_the_live() {
        let mut seen = Seen::new();
        look(&mut seen, &lists(&[("comp", Some(&[]))]));
        assert_eq!(
            look(&mut seen, &lists(&[("comp", Some(&[("a:b", CAMERA)]))])),
            [start("comp", "a:b", "camera")]
        );
    }

    #[test]
    fn the_same_live_told_again_right_after_counts_once() {
        let mut recent = Recent::default();
        assert!(recent.first_in_a_while("comp/ana:screen", 1_000_000));
        assert!(!recent.first_in_a_while("comp/ana:screen", 1_010_000));
        // A contagem recomeça a cada tentativa: só depois de 30 s de sossego avisa de novo.
        assert!(!recent.first_in_a_while("comp/ana:screen", 1_035_000));
        assert!(recent.first_in_a_while("comp/ana:screen", 1_070_000));
        assert!(recent.first_in_a_while("comp/bia:screen", 1_070_000));
    }

    // O aviso da categoria, com o retrato que a conta enxerga.

    /// "eu" enxerga Geral e Competitivo (categoria padrão) e Treino (outra categoria); `secreto`
    /// existe na categoria padrão, mas está desligado (a conta não o enxerga).
    fn community() -> Snapshot {
        let mut data = Snapshot {
            loaded: true,
            uid: "eu".into(),
            ..Snapshot::default()
        };
        for (id, name, category, enabled) in [
            ("geral", "Geral", DEFAULT_CATEGORY, true),
            ("competitivo", "Competitivo", "", true),
            ("treino", "Treino", "outra", true),
            ("secreto", "Secreto", DEFAULT_CATEGORY, false),
        ] {
            data.channels.insert(
                id.into(),
                Channel {
                    name: name.into(),
                    category_id: category.into(),
                    enabled,
                    ..Channel::default()
                },
            );
            data.presence.insert(
                id.into(),
                RoomPresence {
                    known: true,
                    ..RoomPresence::default()
                },
            );
        }
        for (uid, name) in [("ana", "Ana"), ("bia", "Bia"), ("eu", "Eu")] {
            data.profiles.insert(uid.into(), name.into());
        }
        data
    }

    fn go_live(data: &mut Snapshot, channel: &str, uid: &str, live: Live) {
        data.presence
            .get_mut(channel)
            .expect("canal")
            .streams
            .insert(uid.into(), live);
    }

    fn end_live(data: &mut Snapshot, channel: &str, uid: &str) {
        data.presence
            .get_mut(channel)
            .expect("canal")
            .streams
            .remove(uid);
    }

    static NOBODY: BTreeSet<String> = BTreeSet::new();
    const ON: Choices<'static> = Choices {
        enabled: true,
        muted: &NOBODY,
    };

    fn texts(alerts: Vec<Alert>) -> Vec<String> {
        alerts.into_iter().map(|alert| alert.text).collect()
    }

    #[test]
    fn connected_in_a_channel_the_account_hears_of_lives_in_the_same_category() {
        let mut data = community();
        let mut nearby = Nearby::default();
        assert_eq!(nearby.check(&data, Some("geral"), &ON, 0), []);
        go_live(&mut data, "competitivo", "ana", SCREEN);
        let alerts = nearby.check(&data, Some("geral"), &ON, 1_000);
        assert_eq!(
            alerts,
            [Alert {
                channel: "competitivo".into(),
                uid: "ana".into(),
                kind: "screen",
                text: "Ana começou uma live em Competitivo".into(),
            }]
        );
        // Uma vez só; a webcam da mesma pessoa é outro aviso.
        assert_eq!(nearby.check(&data, Some("geral"), &ON, 2_000), []);
        go_live(&mut data, "competitivo", "ana", BOTH);
        assert_eq!(
            texts(nearby.check(&data, Some("geral"), &ON, 3_000)),
            ["Ana ligou a webcam em Competitivo"]
        );
        // Quem ainda não tem perfil lido aparece sem nome.
        go_live(&mut data, "competitivo", "novo", SCREEN);
        assert_eq!(
            texts(nearby.check(&data, Some("geral"), &ON, 4_000)),
            ["Participante começou uma live em Competitivo"]
        );
    }

    #[test]
    fn out_of_a_channel_or_in_another_category_nothing_is_told() {
        let mut data = community();
        let mut nearby = Nearby::default();
        // Fora de um canal: nada, nem depois.
        nearby.check(&data, None, &ON, 0);
        go_live(&mut data, "competitivo", "ana", SCREEN);
        assert_eq!(nearby.check(&data, None, &ON, 1_000), []);
        // Entra em Geral com a live já no ar: não é novidade.
        assert_eq!(nearby.check(&data, Some("geral"), &ON, 2_000), []);
        // Conectada em outra categoria: as lives da categoria padrão não avisam, nem as de lá
        // avisam quem está na padrão.
        let mut other = Nearby::default();
        other.check(&data, Some("treino"), &ON, 0);
        go_live(&mut data, "geral", "bia", SCREEN);
        assert_eq!(other.check(&data, Some("treino"), &ON, 1_000), []);
        go_live(&mut data, "treino", "bia", SCREEN);
        assert_eq!(nearby.check(&data, Some("geral"), &ON, 3_000), []);
    }

    #[test]
    fn the_own_channel_the_own_live_and_unseen_channels_do_not_alert() {
        let mut data = community();
        let mut nearby = Nearby::default();
        nearby.check(&data, Some("geral"), &ON, 0);
        // No próprio canal o aviso é outro (o do palco); a própria live nunca avisa; canal que a
        // conta não enxerga não entra.
        go_live(&mut data, "geral", "ana", SCREEN);
        go_live(&mut data, "competitivo", "eu", SCREEN);
        go_live(&mut data, "secreto", "bia", SCREEN);
        assert_eq!(nearby.check(&data, Some("geral"), &ON, 1_000), []);
    }

    #[test]
    fn the_bell_and_the_switch_silence_the_alert() {
        let mut data = community();
        let muted = BTreeSet::from(["ana".to_owned()]);
        let bell_off = Choices {
            enabled: true,
            muted: &muted,
        };
        let mut nearby = Nearby::default();
        nearby.check(&data, Some("geral"), &bell_off, 0);
        go_live(&mut data, "competitivo", "ana", SCREEN);
        go_live(&mut data, "competitivo", "bia", SCREEN);
        // Sino da Ana desligado: só a Bia avisa.
        assert_eq!(
            texts(nearby.check(&data, Some("geral"), &bell_off, 1_000)),
            ["Bia começou uma live em Competitivo"]
        );
        // Interruptor desligado: nada; ao ligar de novo, o que já estava no ar não é novidade.
        let off = Choices {
            enabled: false,
            muted: &NOBODY,
        };
        let mut silent = Nearby::default();
        let mut data = community();
        silent.check(&data, Some("geral"), &off, 0);
        go_live(&mut data, "competitivo", "ana", SCREEN);
        assert_eq!(silent.check(&data, Some("geral"), &off, 1_000), []);
        assert_eq!(silent.check(&data, Some("geral"), &ON, 2_000), []);
    }

    #[test]
    fn a_live_that_drops_and_comes_back_within_30_s_is_told_once() {
        let mut data = community();
        let mut nearby = Nearby::default();
        nearby.check(&data, Some("geral"), &ON, 0);
        go_live(&mut data, "competitivo", "ana", SCREEN);
        assert_eq!(nearby.check(&data, Some("geral"), &ON, 1_000).len(), 1);
        end_live(&mut data, "competitivo", "ana");
        nearby.check(&data, Some("geral"), &ON, 5_000);
        go_live(&mut data, "competitivo", "ana", SCREEN);
        assert_eq!(nearby.check(&data, Some("geral"), &ON, 10_000), []);
        // Depois de 30 s de sossego, é novidade de novo.
        end_live(&mut data, "competitivo", "ana");
        nearby.check(&data, Some("geral"), &ON, 20_000);
        go_live(&mut data, "competitivo", "ana", SCREEN);
        assert_eq!(nearby.check(&data, Some("geral"), &ON, 45_000).len(), 1);
    }

    #[test]
    fn changing_channel_or_losing_the_list_starts_the_count_over() {
        let mut data = community();
        let mut nearby = Nearby::default();
        nearby.check(&data, Some("geral"), &ON, 0);
        // A lista de Competitivo deixa de chegar (acesso retirado) e volta com uma live no ar.
        data.presence.get_mut("competitivo").expect("canal").known = false;
        nearby.check(&data, Some("geral"), &ON, 1_000);
        go_live(&mut data, "competitivo", "ana", SCREEN);
        data.presence.get_mut("competitivo").expect("canal").known = true;
        assert_eq!(nearby.check(&data, Some("geral"), &ON, 2_000), []);
        // Troca para Competitivo: a contagem recomeça, e a Bia, que entra no ar em Geral depois
        // disso, é novidade. De volta a Geral, a Ana (no ar em Competitivo desde antes) não é.
        nearby.check(&data, Some("competitivo"), &ON, 3_000);
        go_live(&mut data, "geral", "bia", SCREEN);
        assert_eq!(
            texts(nearby.check(&data, Some("competitivo"), &ON, 4_000)),
            ["Bia começou uma live em Geral"]
        );
        assert_eq!(nearby.check(&data, Some("geral"), &ON, 5_000), []);
    }

    #[test]
    fn the_text_says_what_started_and_where() {
        assert_eq!(text("Ana", "screen", None), "Ana começou uma live");
        assert_eq!(text("Ana", "camera", None), "Ana ligou a webcam");
        assert_eq!(
            text("Ana", "screen", Some("Competitivo")),
            "Ana começou uma live em Competitivo"
        );
        assert_eq!(
            text("Ana", "camera", Some("Competitivo")),
            "Ana ligou a webcam em Competitivo"
        );
    }
}
