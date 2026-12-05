//! Escolhas que ficam neste aparelho e não vão para o banco (o que o site guarda no navegador):
//! por enquanto, o ausente automático. Um arquivo JSON ao lado da sessão guardada, um por ambiente.

use serde_json::{Value, json};

use crate::session_store;

#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    /// Ausente automático ligado (vem ligado).
    pub auto_idle: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self { auto_idle: true }
    }
}

impl Prefs {
    /// O que não está no arquivo, ou não faz sentido, fica com o valor de fábrica.
    fn parse(text: &str) -> Prefs {
        let value: Value = serde_json::from_str(text).unwrap_or(Value::Null);
        let base = Prefs::default();
        Prefs {
            auto_idle: value["autoIdle"].as_bool().unwrap_or(base.auto_idle),
        }
    }

    fn render(&self) -> String {
        json!({ "autoIdle": self.auto_idle }).to_string()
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
        let off = Prefs { auto_idle: false };
        assert_eq!(Prefs::parse(&off.render()), off);
    }
}
