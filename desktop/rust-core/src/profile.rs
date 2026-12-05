//! O perfil que a própria pessoa edita: nome, cor do topo do cartão, "sobre mim" e o status
//! personalizado (`saveProfile` e `setCustomStatus` de `src/community.ts`). As regras do banco só
//! deixam a própria conta gravar, e conferem os mesmos limites.

use serde_json::{Map, json};

use crate::Json;
use crate::community::CustomStatus;
use crate::rtdb::{Db, DbError};

pub const NICKNAME_MIN: usize = 3;
pub const NICKNAME_MAX: usize = 24;
pub const ABOUT_MAX: usize = 190;
pub const CUSTOM_MAX: usize = 60;
/// Cores do topo do cartão de perfil (a primeira é a do Nimbo, usada por quem não escolheu).
pub const ACCENTS: [&str; 7] = [
    "#6857f2", "#3aa0ff", "#2bb673", "#e0a21b", "#f0475a", "#e0489c", "#64748b",
];

/// O tamanho como as regras do banco contam (unidades UTF-16, o `length` do JavaScript).
fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Corta em até `max` unidades, sem partir um caractere ao meio.
pub fn clip(text: &str, max: usize) -> String {
    let mut used = 0;
    text.chars()
        .take_while(|c| {
            used += c.len_utf16();
            used <= max
        })
        .collect()
}

pub fn nickname_error(name: &str) -> Option<&'static str> {
    (!(NICKNAME_MIN..=NICKNAME_MAX).contains(&units(name.trim())))
        .then_some("Use de 3 a 24 caracteres.")
}

/// Cor no formato que as regras aceitam: `#rrggbb`, em minúsculas.
pub fn valid_accent(accent: &str) -> bool {
    accent.len() == 7
        && accent.starts_with('#')
        && accent[1..]
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Grava o nome e, quando `extra` vem, a cor e o "sobre mim" (vazio apaga). Só os campos citados
/// mudam: o status personalizado e o que mais houver no perfil ficam como estão.
pub fn save_profile(
    db: &Db,
    uid: &str,
    name: &str,
    extra: Option<(&str, &str)>,
) -> Result<(), DbError> {
    let name = name.trim();
    if let Some(error) = nickname_error(name) {
        return Err(DbError::Server(error.to_owned()));
    }
    let path = format!("community/profiles/{uid}");
    let now = db.server_now_ms();
    let created = match db.get(&path)?["createdAt"].clone() {
        at if at.as_f64().is_some_and(|at| at != 0.0) => at,
        _ => json!(now),
    };
    let mut fields = Map::new();
    fields.insert("displayName".into(), json!(name));
    fields.insert("createdAt".into(), created);
    fields.insert("updatedAt".into(), json!(now));
    if let Some((accent, about)) = extra {
        let about = clip(about.trim(), ABOUT_MAX);
        fields.insert(
            "accent".into(),
            if valid_accent(accent) {
                json!(accent)
            } else {
                Json::Null
            },
        );
        fields.insert(
            "about".into(),
            if about.is_empty() {
                Json::Null
            } else {
                json!(about)
            },
        );
    }
    db.update(&path, Json::Object(fields))
}

/// Define ou limpa (`None`) o status personalizado da própria conta.
pub fn set_custom_status(db: &Db, uid: &str, custom: Option<&CustomStatus>) -> Result<(), DbError> {
    let node = format!("community/profiles/{uid}/custom");
    let Some(custom) = custom else {
        return db.remove(&node);
    };
    let text = clip(custom.text.trim(), CUSTOM_MAX);
    if text.is_empty() && custom.emoji.is_empty() {
        return db.remove(&node);
    }
    let mut value = Map::new();
    if !text.is_empty() {
        value.insert("text".into(), json!(text));
    }
    if !custom.emoji.is_empty() {
        value.insert("emoji".into(), json!(custom.emoji));
    }
    if custom.until > 0.0 {
        value.insert("until".into(), json!(custom.until as i64));
    }
    db.set(&node, Json::Object(value))
}

/// O prazo venceu: o app da própria pessoa apaga o status (os dos outros já deixam de mostrar
/// sozinhos). Confere no banco antes, para não apagar um status novo posto em outro aparelho.
pub fn clear_expired_custom(db: &Db, uid: &str) -> Result<(), DbError> {
    let node = format!("community/profiles/{uid}/custom");
    let until = db.get(&node)?["until"].as_f64().unwrap_or(0.0);
    if until > 0.0 && until <= db.server_now_ms() as f64 {
        db.remove(&node)?;
    }
    Ok(())
}

/// Até quando o status personalizado vale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expiry {
    Never,
    /// O prazo que já estava gravado.
    Keep,
    Minutes30,
    Hour1,
    Hours4,
    /// Até a meia-noite daqui.
    Today,
}

impl Expiry {
    pub fn label(self) -> &'static str {
        match self {
            Expiry::Never => "Não limpar",
            Expiry::Keep => "Manter como está",
            Expiry::Minutes30 => "30 minutos",
            Expiry::Hour1 => "1 hora",
            Expiry::Hours4 => "4 horas",
            Expiry::Today => "Hoje",
        }
    }

    /// O instante em que o status deixa de valer, em ms (0 = não vence). `kept`: o prazo que estava
    /// gravado. `to_midnight_ms`: quanto falta para a meia-noite no relógio de quem escolhe.
    pub fn until(self, kept: f64, now_ms: f64, to_midnight_ms: f64) -> f64 {
        const MINUTE: f64 = 60_000.0;
        match self {
            Expiry::Never => 0.0,
            Expiry::Keep => kept,
            Expiry::Minutes30 => now_ms + 30.0 * MINUTE,
            Expiry::Hour1 => now_ms + 60.0 * MINUTE,
            Expiry::Hours4 => now_ms + 240.0 * MINUTE,
            Expiry::Today => now_ms + to_midnight_ms,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_match_the_rules() {
        assert!(nickname_error("Bia").is_none() && nickname_error("  Bia  ").is_none());
        assert!(nickname_error("Bi").is_some() && nickname_error(&"a".repeat(25)).is_some());
        assert!(valid_accent("#3aa0ff"));
        for bad in ["", "#3AA0FF", "3aa0ff", "#3aa0f", "#3aa0ffa", "#3aa0fg"] {
            assert!(!valid_accent(bad), "{bad}");
        }
        // Um emoji ocupa duas unidades: cabe inteiro ou fica de fora.
        assert_eq!(clip("ab🎮", 4), "ab🎮");
        assert_eq!(clip("ab🎮", 3), "ab");
        assert_eq!(clip("abc", 10), "abc");
    }

    #[test]
    fn expiry_is_an_instant() {
        let (now, midnight) = (1_000_000.0, 5_000.0);
        assert_eq!(Expiry::Never.until(77.0, now, midnight), 0.0);
        assert_eq!(Expiry::Keep.until(77.0, now, midnight), 77.0);
        assert_eq!(
            Expiry::Minutes30.until(0.0, now, midnight),
            now + 1_800_000.0
        );
        assert_eq!(Expiry::Hour1.until(0.0, now, midnight), now + 3_600_000.0);
        assert_eq!(Expiry::Hours4.until(0.0, now, midnight), now + 14_400_000.0);
        assert_eq!(Expiry::Today.until(0.0, now, midnight), now + midnight);
    }
}
