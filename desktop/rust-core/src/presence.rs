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
//!
//! E o "ausente automático" (`AutoIdle`): quem está online e fica um tempo sem mexer no computador
//! passa a aparecer como ausente, e volta ao mexer. Só a marca pública muda; a escolha continua
//! "online".

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;

use crate::Json;
use crate::rtdb::{Db, DbError, Event, ListenId, Status};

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

/// Minutos sem mexer até a conta aparecer como ausente (`IDLE_MINUTES` do site).
pub const IDLE_MINUTES: u64 = 10;
/// Marca de ausente com a pessoa mexendo aqui: é desfeita depois deste tempo.
const UNDO_AFTER: Duration = Duration::from_millis(1500);

/// O que o ausente automático sabe: `away`, aqui a pessoa está parada; `marked`, o que está gravado
/// no banco (`useAutoIdle` do site).
#[derive(Default)]
struct IdleState {
    away: bool,
    marked: bool,
    undo_at: Option<Instant>,
}

impl IdleState {
    /// A pessoa está parada (`away`) ou não, agora. Devolve o que gravar: `Some(true)` põe a marca de
    /// ausente, `Some(false)` tira.
    fn tick(&mut self, now: Instant, away: bool) -> Option<bool> {
        if self.away != away {
            self.away = away;
            if self.marked != away {
                // Como se a resposta já tivesse chegado: a próxima olhada não grava de novo.
                self.marked = away;
                self.undo_at = None;
                return Some(away);
            }
        }
        if self.undo_at.is_some_and(|at| now >= at) {
            self.undo_at = None;
            if self.marked && !self.away {
                self.marked = false;
                return Some(false);
            }
        }
        None
    }

    /// A marca mudou no banco. De ausente com a pessoa mexendo aqui: ficou de uma sessão que fechou
    /// parada, ou veio de outro aparelho da conta. É desfeita depois de um instante: se foi a própria
    /// pessoa que acabou de escolher "ausente", até lá o app já largou o ausente automático e a marca
    /// dela fica.
    fn on_mark(&mut self, now: Instant, idle: bool) {
        self.marked = idle;
        self.undo_at = (idle && !self.away).then(|| now + UNDO_AFTER);
    }
}

struct IdleShared {
    enabled: AtomicBool,
    busy: AtomicBool,
    stopped: AtomicBool,
    state: Mutex<IdleState>,
}

/// Ausente automático: enquanto existir, põe e tira a marca pública de ausente conforme a pessoa
/// para e volta a mexer. Só deve existir com a conta aprovada e a escolha em "online": quem escolheu
/// ausente, não perturbe ou invisível não é tocado. Ao sumir não grava nada (se a pessoa escolheu
/// outro status, quem grava a marca é essa escolha: `set_status`).
///
/// A mesma conta pode estar aberta em mais de um lugar: quem está mexendo desfaz a marca posta por
/// outro lugar que ficou parado.
pub struct AutoIdle {
    shared: Arc<IdleShared>,
    db: Db,
    listen: ListenId,
}

impl AutoIdle {
    /// `after`: tempo parado até marcar. `idle_for`: há quanto tempo ninguém mexe (no computador
    /// inteiro, para não marcar ausente quem está jogando com o Nimbo atrás do jogo). Não bloqueia:
    /// uma thread própria olha de tempos em tempos, também com a janela escondida.
    pub fn start(
        db: &Db,
        uid: &str,
        after: Duration,
        idle_for: impl Fn() -> Duration + Send + 'static,
    ) -> AutoIdle {
        let shared = Arc::new(IdleShared {
            enabled: AtomicBool::new(true),
            busy: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            state: Mutex::new(IdleState::default()),
        });
        let mark = format!("community/presence/{uid}/status");
        let watching = Arc::clone(&shared);
        let listen = db.listen(&mark, move |event| {
            let idle = matches!(event, Event::Value(value) if value.as_str() == Some("idle"));
            watching
                .state
                .lock()
                .expect("ausente automático")
                .on_mark(Instant::now(), idle);
        });
        let (ticking, writer) = (Arc::clone(&shared), db.clone());
        let every = (after / 2).clamp(Duration::from_millis(100), Duration::from_secs(1));
        std::thread::spawn(move || {
            // O tempo parado conta, no máximo, desde que o app abriu ou parou de transmitir.
            let mut last = Instant::now();
            loop {
                std::thread::sleep(every);
                if ticking.stopped.load(Ordering::Relaxed) {
                    return;
                }
                // Transmitindo, ninguém fica ausente.
                if ticking.busy.load(Ordering::Relaxed) {
                    last = Instant::now();
                }
                let away = ticking.enabled.load(Ordering::Relaxed)
                    && idle_for().min(last.elapsed()) >= after;
                let write = ticking
                    .state
                    .lock()
                    .expect("ausente automático")
                    .tick(Instant::now(), away);
                if let Some(idle) = write {
                    let value = if idle { json!("idle") } else { Json::Null };
                    writer.set_then(&mark, value, |_| {});
                }
            }
        });
        AutoIdle {
            shared,
            db: db.clone(),
            listen,
        }
    }

    /// `enabled`: a pessoa deixou o ausente automático ligado (a escolha fica no aparelho). `busy`:
    /// está transmitindo.
    pub fn set(&self, enabled: bool, busy: bool) {
        self.shared.enabled.store(enabled, Ordering::Relaxed);
        self.shared.busy.store(busy, Ordering::Relaxed);
    }
}

impl Drop for AutoIdle {
    fn drop(&mut self) {
        self.shared.stopped.store(true, Ordering::Relaxed);
        self.db.unlisten(self.listen);
    }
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
    fn auto_idle_marks_once_and_undoes_a_mark_left_by_another_place() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut state = IdleState::default();
        // Mexendo: nada a gravar. Parou: marca uma vez só, mesmo antes de o banco responder.
        assert_eq!(state.tick(at(0), false), None);
        assert_eq!(state.tick(at(10), true), Some(true));
        assert_eq!(state.tick(at(20), true), None);
        state.on_mark(at(30), true);
        assert_eq!(state.tick(at(40), true), None);
        // Voltou a mexer: tira, uma vez só.
        assert_eq!(state.tick(at(50), false), Some(false));
        assert_eq!(state.tick(at(60), false), None);
        state.on_mark(at(70), false);
        assert_eq!(state.tick(at(5000), false), None);

        // Marca que apareceu com a pessoa mexendo aqui (outro aparelho parado, ou uma sessão que
        // fechou ausente): desfeita depois de um instante, não na hora.
        state.on_mark(at(6000), true);
        assert_eq!(state.tick(at(6100), false), None);
        assert_eq!(state.tick(at(7600), false), Some(false));
        assert_eq!(state.tick(at(7700), false), None);

        // Se a marca sai sozinha antes do prazo, não há o que desfazer.
        state.on_mark(at(8000), true);
        state.on_mark(at(8100), false);
        assert_eq!(state.tick(at(10000), false), None);

        // Parado aqui também: a marca do outro lugar fica (é verdade para os dois).
        state.on_mark(at(11000), true);
        assert_eq!(state.tick(at(11100), true), None);
        assert_eq!(state.tick(at(13000), true), None);
        // E quem volta a mexer aqui tira.
        assert_eq!(state.tick(at(13100), false), Some(false));
    }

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
