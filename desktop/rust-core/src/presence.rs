//! Presença da conta na comunidade: "está com o Nimbo aberto agora" e "quando esteve por último".
//! É o que a barra de pessoas mostra. Igual a `startPresence` de `src/community.ts` do site:
//! `community/presence/{uid}/sessions/{sid}` existe enquanto a conexão durar e `seen` é gravado na
//! saída, com a hora do servidor.
//!
//! As regras do banco só deixam conta aprovada marcar presença: quem usa este módulo só deve
//! começá-lo depois da aprovação.
//!
//! Também o status que a pessoa escolhe (`PersonStatus`): online, ausente, não perturbe ou invisível.
//! A escolha fica em `community/prefs/{uid}/status`, que só a própria conta lê; ausente e não perturbe
//! viram a marca pública `community/presence/{uid}/status`. Quem está invisível não marca presença
//! nenhuma: o app lê a escolha ANTES de começar `Presence` e chama `stop` quando a pessoa fica
//! invisível com ele aberto.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::json;

use crate::Json;
use crate::rtdb::{Db, DbError, Status};

struct Inner {
    db: Db,
    uid: String,
    /// Identifica esta sessão: a mesma conta aberta em dois lugares fica online até a última fechar.
    sid: String,
    stopped: AtomicBool,
    /// Uma conversa com o servidor por vez (marcar ao conectar e desmarcar ao parar não se cruzam).
    turn: Mutex<()>,
}

/// Marca esta sessão como online enquanto a conexão durar. Ao sumir (ou em `stop`), para de marcar.
pub struct Presence {
    inner: Arc<Inner>,
}

fn server_time() -> Json {
    json!({ ".sv": "timestamp" })
}

/// Status que a pessoa escolhe para si (`Status` de `src/community.ts`). Online é não ter nada
/// gravado.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PersonStatus {
    #[default]
    Online,
    Idle,
    Dnd,
    Invisible,
}

impl PersonStatus {
    pub const ALL: [PersonStatus; 4] = [
        PersonStatus::Online,
        PersonStatus::Idle,
        PersonStatus::Dnd,
        PersonStatus::Invisible,
    ];

    /// A escolha em `community/prefs/{uid}/status`. Nada gravado, ou um valor que este app não
    /// conhece, é online.
    pub fn parse(value: &Json) -> PersonStatus {
        match value.as_str() {
            Some("idle") => PersonStatus::Idle,
            Some("dnd") => PersonStatus::Dnd,
            Some("invisible") => PersonStatus::Invisible,
            _ => PersonStatus::Online,
        }
    }

    /// A marca pública em `community/presence/{uid}/status`: só ausente ou não perturbe. "Invisível"
    /// nunca chega ali, e online é a ausência da marca.
    pub fn mark(value: &Json) -> Option<PersonStatus> {
        match value.as_str() {
            Some("idle") => Some(PersonStatus::Idle),
            Some("dnd") => Some(PersonStatus::Dnd),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PersonStatus::Online => "Online",
            PersonStatus::Idle => "Ausente",
            PersonStatus::Dnd => "Não perturbe",
            PersonStatus::Invisible => "Invisível",
        }
    }

    /// Quem está invisível não grava sessão: para os outros é igual a estar com o Nimbo fechado.
    pub fn shows_presence(self) -> bool {
        self != PersonStatus::Invisible
    }

    fn stored(self) -> Json {
        match self {
            PersonStatus::Online => Json::Null,
            PersonStatus::Idle => json!("idle"),
            PersonStatus::Dnd => json!("dnd"),
            PersonStatus::Invisible => json!("invisible"),
        }
    }
}

/// Grava a escolha e a marca pública de uma vez (`setStatus` do site). Ficar invisível não mexe na
/// marca pública: ela fica como estava, igual a quando a pessoa fecha o Nimbo (apagá-la junto com a
/// sessão denunciaria a troca). Tirar a sessão é com quem segura a `Presence`: `stop`.
pub fn set_status(db: &Db, uid: &str, status: PersonStatus) -> Result<(), DbError> {
    let mut changes = serde_json::Map::new();
    changes.insert(format!("prefs/{uid}/status"), status.stored());
    if status.shows_presence() {
        changes.insert(format!("presence/{uid}/status"), status.stored());
    }
    db.update("community", Json::Object(changes))
}

impl Presence {
    /// Não bloqueia: a marca é gravada por uma thread própria assim que a conexão estiver pronta, e
    /// de novo a cada vez que ela voltar de uma queda (o servidor apaga a marca quando a conexão cai).
    pub fn start(db: &Db, uid: &str) -> Presence {
        let inner = Arc::new(Inner {
            db: db.clone(),
            uid: uid.to_owned(),
            sid: session_id(),
            stopped: AtomicBool::new(false),
            turn: Mutex::new(()),
        });
        let weak = Arc::downgrade(&inner);
        db.on_status(move |status| {
            let (Some(inner), Status::Connected(true)) = (weak.upgrade(), status) else {
                return;
            };
            if inner.stopped.load(Ordering::Relaxed) {
                return;
            }
            // As gravações esperam a resposta do servidor: não podem rodar na thread da conexão.
            std::thread::spawn(move || {
                let _ = inner.mark();
            });
        });
        Presence { inner }
    }

    /// Identificador desta sessão em `sessions/` (para os testes conferirem a marca).
    pub fn session(&self) -> &str {
        &self.inner.sid
    }

    /// Para de marcar e apaga a marca desta sessão, com `seen` na hora do servidor. Bloqueia até o
    /// servidor responder: chame fora da thread que desenha. Fechar a conexão dá no mesmo (o servidor
    /// cumpre o pedido feito ao conectar); isto é para quando a conta sai ou fica invisível e a
    /// conexão continua.
    pub fn stop(&self) {
        if self.inner.stopped.swap(true, Ordering::Relaxed) {
            return;
        }
        let _turn = self.inner.turn.lock().expect("presença");
        let (session, seen) = (self.inner.session_path(), self.inner.seen_path());
        // Desfaz o que estava combinado para a queda da conexão: sem isto, quem ficou invisível teria
        // o "visto há…" regravado na hora em que fechasse o Nimbo, mostrando que esteve por aqui.
        let _ = self.inner.db.on_disconnect_cancel(&seen);
        let _ = self.inner.db.on_disconnect_cancel(&session);
        let _ = self.inner.db.remove(&session);
        // Quem perdeu a aprovação não grava mais `seen` (as regras recusam): fica a última marca.
        let _ = self.inner.db.set(&seen, server_time());
    }
}

impl Drop for Presence {
    fn drop(&mut self) {
        self.inner.stopped.store(true, Ordering::Relaxed);
    }
}

impl Inner {
    fn session_path(&self) -> String {
        format!("community/presence/{}/sessions/{}", self.uid, self.sid)
    }

    fn seen_path(&self) -> String {
        format!("community/presence/{}/seen", self.uid)
    }

    /// Primeiro o que o servidor faz quando a conexão cair, só depois a marca de online (a ordem
    /// recomendada pelo Firebase: uma queda logo depois de marcar não deixa a pessoa online para sempre).
    fn mark(&self) -> Result<(), DbError> {
        let _turn = self.turn.lock().expect("presença");
        let stopped = || self.stopped.load(Ordering::Relaxed);
        if stopped() {
            return Ok(());
        }
        let (session, seen) = (self.session_path(), self.seen_path());
        self.db.on_disconnect_remove(&session)?;
        self.db.on_disconnect_set(&seen, server_time())?;
        if stopped() {
            return Ok(());
        }
        self.db.set(&session, json!(true))?;
        if stopped() {
            // Parou enquanto a marca ia: desfaz, para não ficar online depois de sair.
            return self.db.remove(&session);
        }
        self.db.set(&seen, server_time())
    }
}

/// Doze caracteres ao acaso (as regras aceitam até 24).
fn session_id() -> String {
    let mut bytes = [0u8; 6];
    if getrandom::fill(&mut bytes).is_err() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        bytes.copy_from_slice(&nanos.to_le_bytes()[..6]);
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_reads_only_what_the_rules_accept() {
        assert_eq!(PersonStatus::parse(&json!("idle")), PersonStatus::Idle);
        assert_eq!(PersonStatus::parse(&json!("dnd")), PersonStatus::Dnd);
        assert_eq!(
            PersonStatus::parse(&json!("invisible")),
            PersonStatus::Invisible
        );
        // Nada gravado, ou um valor de uma versão mais nova: online.
        assert_eq!(PersonStatus::parse(&Json::Null), PersonStatus::Online);
        assert_eq!(PersonStatus::parse(&json!("ocupado")), PersonStatus::Online);
        // A marca pública nunca é "invisível".
        assert_eq!(PersonStatus::mark(&json!("idle")), Some(PersonStatus::Idle));
        assert_eq!(PersonStatus::mark(&json!("dnd")), Some(PersonStatus::Dnd));
        assert_eq!(PersonStatus::mark(&json!("invisible")), None);
        assert_eq!(PersonStatus::mark(&Json::Null), None);
        for status in PersonStatus::ALL {
            assert_eq!(PersonStatus::parse(&status.stored()), status);
            assert_eq!(status.shows_presence(), status != PersonStatus::Invisible);
        }
    }

    #[test]
    fn session_ids_fit_the_rules() {
        let (a, b) = (session_id(), session_id());
        assert_eq!(a.len(), 12);
        assert!(a.len() <= 24 && a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }
}
