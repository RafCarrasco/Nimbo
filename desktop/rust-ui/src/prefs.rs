//! Escolhas que ficam neste aparelho e não vão para o banco (o que o site guarda no navegador): o
//! ausente automático, a aparência, a transmissão, os atalhos e os avisos de live (com o sino de
//! cada pessoa). Um arquivo JSON ao lado da sessão guardada, um por ambiente.

use std::collections::{BTreeMap, BTreeSet};

use nimbo_media::engine::{AudioSource, Quality};
use serde_json::{Map, Value, json};

use crate::session_store;
use crate::shortcuts::{self, Shortcut};

/// Tamanhos da interface, em % (`ZOOMS` em `src/lib/appearance.ts` do site).
pub const ZOOMS: [u32; 6] = [80, 90, 100, 110, 125, 150];

/// O som que vai na live (`AudioMode` em `src/live/capture.ts` do site).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamAudio {
    /// Só o do jogo ou programa escolhido; na tela inteira, o do computador.
    Program,
    /// O do computador inteiro, menos o do próprio Nimbo e o dos apps de chamada de voz.
    Computer,
    Silent,
}

impl StreamAudio {
    /// As mesmas palavras que o site guarda.
    fn key(self) -> &'static str {
        match self {
            Self::Program => "window",
            Self::Computer => "system",
            Self::Silent => "none",
        }
    }

    fn parse(key: &str) -> Option<Self> {
        [Self::Program, Self::Computer, Self::Silent]
            .into_iter()
            .find(|audio| audio.key() == key)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    /// Ausente automático ligado (vem ligado).
    pub auto_idle: bool,
    /// Tamanho da interface, em %: um dos `ZOOMS`.
    pub zoom: u32,
    /// Linhas mais baixas nas listas de canais e de pessoas.
    pub compact: bool,
    /// Altura máxima da live: 720 ou 1080.
    pub height: u32,
    /// Quadros por segundo da live: 30 ou 60.
    pub fps: u32,
    pub audio: StreamAudio,
    /// Atalhos globais: ação → "Ctrl+Shift+F9". Nenhuma ação vem com atalho.
    pub shortcuts: BTreeMap<Shortcut, String>,
    /// Aviso de live dos outros canais da categoria em que a conta está conectada (vem ligado).
    pub live_alerts: bool,
    /// O aviso de live também como notificação do Windows, com o Nimbo fora da frente (vem
    /// desligada).
    pub system_alerts: bool,
    /// Sinos desligados, por conta: conta → pessoas. Quem não está na lista está com o sino ligado.
    pub muted: BTreeMap<String, BTreeSet<String>>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            auto_idle: true,
            zoom: 100,
            compact: false,
            height: 1080,
            fps: 60,
            audio: StreamAudio::Program,
            shortcuts: BTreeMap::new(),
            live_alerts: true,
            system_alerts: false,
            muted: BTreeMap::new(),
        }
    }
}

/// Um número guardado, se for um dos aceitos.
fn one_of(value: &Value, accepted: &[u32]) -> Option<u32> {
    let number = u32::try_from(value.as_u64()?).ok()?;
    accepted.contains(&number).then_some(number)
}

impl Prefs {
    /// O que não está no arquivo, ou não faz sentido, fica com o valor de fábrica.
    fn parse(text: &str) -> Prefs {
        let value: Value = serde_json::from_str(text).unwrap_or(Value::Null);
        let base = Prefs::default();
        let stream = &value["stream"];
        Prefs {
            auto_idle: value["autoIdle"].as_bool().unwrap_or(base.auto_idle),
            zoom: one_of(&value["zoom"], &ZOOMS).unwrap_or(base.zoom),
            compact: value["compact"].as_bool().unwrap_or(base.compact),
            height: one_of(&stream["quality"], &[720, 1080]).unwrap_or(base.height),
            fps: one_of(&stream["frameRate"], &[30, 60]).unwrap_or(base.fps),
            audio: stream["audio"]
                .as_str()
                .and_then(StreamAudio::parse)
                .unwrap_or(base.audio),
            // Só entra o que ainda serve de atalho, e uma combinação vale para uma ação só.
            shortcuts: Shortcut::ALL
                .into_iter()
                .filter_map(|action| {
                    let keys = value["shortcuts"][action.key()].as_str()?;
                    shortcuts::problem_with(keys)
                        .is_none()
                        .then(|| (action, keys.to_owned()))
                })
                .fold(BTreeMap::new(), |mut chosen, (action, keys)| {
                    if !chosen.values().any(|other| *other == keys) {
                        chosen.insert(action, keys);
                    }
                    chosen
                }),
            live_alerts: value["liveAlerts"].as_bool().unwrap_or(base.live_alerts),
            system_alerts: value["systemAlerts"]
                .as_bool()
                .unwrap_or(base.system_alerts),
            muted: value["mutedBells"]
                .as_object()
                .map(|accounts| {
                    accounts
                        .iter()
                        .filter_map(|(account, list)| {
                            let people: BTreeSet<String> = list
                                .as_array()?
                                .iter()
                                .filter_map(|id| id.as_str().map(str::to_owned))
                                .collect();
                            (!people.is_empty()).then(|| (account.clone(), people))
                        })
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    fn render(&self) -> String {
        let shortcuts: Map<String, Value> = self
            .shortcuts
            .iter()
            .map(|(action, keys)| (action.key().to_owned(), json!(keys)))
            .collect();
        json!({
            "autoIdle": self.auto_idle,
            "zoom": self.zoom,
            "compact": self.compact,
            "stream": {
                "quality": self.height,
                "frameRate": self.fps,
                "audio": self.audio.key(),
            },
            "shortcuts": shortcuts,
            "liveAlerts": self.live_alerts,
            "systemAlerts": self.system_alerts,
            "mutedBells": self.muted,
        })
        .to_string()
    }

    /// Dá (ou tira, com `None`) o atalho de uma ação. Uma combinação vale para uma ação só: se já
    /// era de outra, a outra fica sem atalho, e ela volta para quem chamou avisar.
    pub fn set_shortcut(&mut self, action: Shortcut, keys: Option<String>) -> Option<Shortcut> {
        let Some(keys) = keys else {
            self.shortcuts.remove(&action);
            return None;
        };
        let taken = self
            .shortcuts
            .iter()
            .find(|(other, used)| **other != action && **used == keys)
            .map(|(other, _)| *other);
        if let Some(other) = taken {
            self.shortcuts.remove(&other);
        }
        self.shortcuts.insert(action, keys);
        taken
    }

    /// O sino de uma pessoa, para uma conta: avisar ou não das lives dela. Vem ligado.
    pub fn bell_on(&self, account: &str, person: &str) -> bool {
        !self
            .muted
            .get(account)
            .is_some_and(|people| people.contains(person))
    }

    pub fn set_bell(&mut self, account: &str, person: &str, on: bool) {
        if !on {
            self.muted
                .entry(account.to_owned())
                .or_default()
                .insert(person.to_owned());
        } else if let Some(people) = self.muted.get_mut(account) {
            people.remove(person);
            if people.is_empty() {
                self.muted.remove(account);
            }
        }
    }

    /// A qualidade pedida ao motor. 1080p a 60 quadros é o teto de sempre do app nativo; as outras
    /// escolhas descem na mesma proporção do site (`maxBitrate` em `src/live/capture.ts`).
    pub fn quality(&self) -> Quality {
        let mut bitrate = f64::from(Quality::default().bitrate);
        if self.height < 1080 {
            bitrate *= 3.5 / 6.0;
        }
        if self.fps < 60 {
            bitrate *= 0.7;
        }
        Quality {
            fps: self.fps,
            bitrate: bitrate.round() as u32,
            max_height: self.height,
        }
    }

    /// O som da live. `picked`: o que o seletor escolheu para a fonte (o do programa; na tela
    /// inteira, o do computador).
    pub fn sound(&self, picked: Option<AudioSource>) -> Option<AudioSource> {
        match self.audio {
            StreamAudio::Program => picked,
            StreamAudio::Computer => Some(AudioSource::SystemExcept {
                own: std::process::id(),
            }),
            StreamAudio::Silent => None,
        }
    }
}

fn file(emulator: bool) -> Option<std::path::PathBuf> {
    Some(session_store::folder()?.join(if emulator {
        "preferencias-emulador.json"
    } else {
        "preferencias.json"
    }))
}

pub fn load(emulator: bool) -> Prefs {
    file(emulator)
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map_or_else(Prefs::default, |text| Prefs::parse(&text))
}

pub fn save(emulator: bool, prefs: &Prefs) {
    let Some(path) = file(emulator) else { return };
    if let Some(folder) = path.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let _ = std::fs::write(path, prefs.render());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_broken_values_fall_back_to_the_defaults() {
        assert_eq!(Prefs::parse(""), Prefs::default());
        assert_eq!(Prefs::parse("{\"autoIdle\":\"sim\"}"), Prefs::default());
        assert!(Prefs::default().auto_idle);
        // Arquivo de antes da aparência e da transmissão: o que já havia continua valendo.
        let old = Prefs::parse("{\"autoIdle\":false}");
        assert!(!old.auto_idle);
        assert_eq!(
            (old.zoom, old.compact, old.height, old.fps),
            (100, false, 1080, 60)
        );
        // Valores fora da lista não entram.
        let odd = Prefs::parse(
            "{\"zoom\":95,\"compact\":1,\"stream\":{\"quality\":4320,\"frameRate\":144,\"audio\":\"tudo\"}}",
        );
        assert_eq!(odd, Prefs::default());
        let chosen = Prefs {
            auto_idle: false,
            zoom: 125,
            compact: true,
            height: 720,
            fps: 30,
            audio: StreamAudio::Silent,
            shortcuts: BTreeMap::from([
                (Shortcut::Screen, "Ctrl+Shift+F9".to_owned()),
                (Shortcut::Show, "F13".to_owned()),
            ]),
            live_alerts: false,
            system_alerts: true,
            muted: BTreeMap::from([("eu".to_owned(), BTreeSet::from(["ana".to_owned()]))]),
        };
        assert_eq!(Prefs::parse(&chosen.render()), chosen);
    }

    #[test]
    fn the_bell_is_on_until_turned_off_and_is_kept_per_account() {
        // De fábrica: aviso de live ligado, notificação do Windows desligada, todos os sinos ligados.
        let mut prefs = Prefs::default();
        assert!(prefs.live_alerts && !prefs.system_alerts);
        assert!(prefs.bell_on("eu", "ana"));
        prefs.set_bell("eu", "ana", false);
        prefs.set_bell("eu", "bia", false);
        assert!(!prefs.bell_on("eu", "ana") && !prefs.bell_on("eu", "bia"));
        // Outra conta no mesmo aparelho tem os sinos dela.
        assert!(prefs.bell_on("outra", "ana"));
        // Guardado e lido de volta.
        let read = Prefs::parse(&prefs.render());
        assert_eq!(read, prefs);
        assert!(!read.bell_on("eu", "ana"));
        // Ligar de novo tira da lista; sem ninguém, a conta some do arquivo.
        prefs.set_bell("eu", "ana", true);
        prefs.set_bell("eu", "bia", true);
        prefs.set_bell("eu", "caio", true);
        assert!(prefs.bell_on("eu", "ana") && prefs.muted.is_empty());
        // Guardado ilegível: começa do zero.
        let odd = Prefs::parse(
            "{\"liveAlerts\":\"sim\",\"systemAlerts\":1,\"mutedBells\":{\"eu\":\"ana\",\"tu\":[1,\"bia\"]}}",
        );
        assert!(odd.live_alerts && !odd.system_alerts);
        assert!(odd.bell_on("eu", "ana") && !odd.bell_on("tu", "bia"));
    }

    #[test]
    fn shortcuts_are_one_per_action_and_only_usable_ones_are_kept() {
        assert!(Prefs::default().shortcuts.is_empty());
        // Uma ação que não existe aqui não entra, e a combinação repetida fica com a primeira ação.
        // A tecla sozinha entra: qualquer tecla serve de atalho.
        let read = Prefs::parse(
            "{\"shortcuts\":{\"screen\":\"Alt+F9\",\"leave\":\"Alt+F9\",\"show\":\"KeyA\",\"camera\":\"Alt+F8\"}}",
        );
        assert_eq!(
            read.shortcuts,
            BTreeMap::from([
                (Shortcut::Screen, "Alt+F9".to_owned()),
                (Shortcut::Show, "KeyA".to_owned())
            ])
        );
        // A combinação de copiar também: o app só escuta, sem tirá-la de ninguém.
        let copy = Prefs::parse("{\"shortcuts\":{\"leave\":\"Ctrl+KeyC\"}}");
        assert_eq!(
            copy.shortcuts,
            BTreeMap::from([(Shortcut::Leave, "Ctrl+KeyC".to_owned())])
        );
        // A tecla Windows e o que não é tecla não entram.
        let refused = Prefs::parse(
            "{\"shortcuts\":{\"screen\":\"Ctrl+Super+KeyC\",\"leave\":\"Ctrl+Nada\",\"show\":\"Ctrl\"}}",
        );
        assert!(refused.shortcuts.is_empty());

        let mut prefs = Prefs::default();
        assert_eq!(
            prefs.set_shortcut(Shortcut::Screen, Some("Alt+F9".into())),
            None
        );
        // A mesma combinação em outra ação: a primeira fica sem atalho.
        assert_eq!(
            prefs.set_shortcut(Shortcut::Leave, Some("Alt+F9".into())),
            Some(Shortcut::Screen)
        );
        assert_eq!(
            prefs.shortcuts,
            BTreeMap::from([(Shortcut::Leave, "Alt+F9".to_owned())])
        );
        assert_eq!(prefs.set_shortcut(Shortcut::Leave, None), None);
        assert!(prefs.shortcuts.is_empty());
    }

    #[test]
    fn the_stream_choices_reach_the_engine() {
        let top = Prefs::default().quality();
        let usual = Quality::default();
        assert_eq!(
            (top.fps, top.bitrate, top.max_height),
            (usual.fps, usual.bitrate, usual.max_height)
        );
        let light = Prefs {
            height: 720,
            fps: 30,
            ..Prefs::default()
        }
        .quality();
        assert_eq!((light.fps, light.max_height), (30, 720));
        // 720p pede 3,5/6 do teto e 30 quadros, 70% disso (como no site).
        assert_eq!(light.bitrate, 3_266_667);

        let program = Some(AudioSource::Include(42));
        assert!(matches!(
            Prefs::default().sound(program),
            Some(AudioSource::Include(42))
        ));
        let computer = Prefs {
            audio: StreamAudio::Computer,
            ..Prefs::default()
        };
        assert!(matches!(
            computer.sound(program),
            Some(AudioSource::SystemExcept { .. })
        ));
        let silent = Prefs {
            audio: StreamAudio::Silent,
            ..Prefs::default()
        };
        assert!(silent.sound(program).is_none());
    }
}
