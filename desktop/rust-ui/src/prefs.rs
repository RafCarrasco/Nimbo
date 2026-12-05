//! Escolhas que ficam neste aparelho e não vão para o banco (o que o site guarda no navegador): o
//! ausente automático, a aparência e a transmissão. Um arquivo JSON ao lado da sessão guardada, um
//! por ambiente.

use nimbo_media::engine::{AudioSource, Quality};
use serde_json::{Value, json};

use crate::session_store;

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
        }
    }

    fn render(&self) -> String {
        json!({
            "autoIdle": self.auto_idle,
            "zoom": self.zoom,
            "compact": self.compact,
            "stream": {
                "quality": self.height,
                "frameRate": self.fps,
                "audio": self.audio.key(),
            },
        })
        .to_string()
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
        };
        assert_eq!(Prefs::parse(&chosen.render()), chosen);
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
