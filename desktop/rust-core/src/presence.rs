//! Presença da conta na comunidade: "está com o Nimbo aberto agora" e "quando esteve por último".
//! É o que a barra de pessoas mostra. Igual a `startPresence` de `src/community.ts` do site:
//! `community/presence/{uid}/sessions/{sid}` existe enquanto a conexão durar e `seen` é gravado na
//! saída, com a hora do servidor.
//!
//! As regras do banco só deixam conta aprovada marcar presença: quem usa este módulo só deve
//! começá-lo depois da aprovação.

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
    /// cumpre o pedido feito ao conectar); isto é para quando a conta sai e a conexão continua.
    pub fn stop(&self) {
        if self.inner.stopped.swap(true, Ordering::Relaxed) {
            return;
        }
        let _turn = self.inner.turn.lock().expect("presença");
        let _ = self.inner.db.remove(&self.inner.session_path());
        // Quem perdeu a aprovação não grava mais `seen` (as regras recusam): fica a última marca.
        let _ = self.inner.db.set(&self.inner.seen_path(), server_time());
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
    fn session_ids_fit_the_rules() {
        let (a, b) = (session_id(), session_id());
        assert_eq!(a.len(), 12);
        assert!(a.len() <= 24 && a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }
}
