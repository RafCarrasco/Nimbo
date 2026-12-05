//! Comandos do motor de mídia (`nimbo-media`): a página pede a captura e repassa a oferta WebRTC de
//! cada pessoa que quer assistir; o motor captura, codifica uma vez e envia para todos.
//! O contrato é o `media` de `src/desktop.ts` (ver também `src/live/native.ts`).

use std::sync::atomic::{AtomicBool, AtomicI8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nimbo_media::engine::{AudioSource, CAPTURE_REFUSED, Engine, Quality, Source};
use nimbo_native::{Watch, WatchEvent, WatchTarget};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::bridge::{FromApp, Reply};

/// O motor é um só por app: uma captura, vários espectadores.
#[derive(Default)]
pub struct Media {
    engine: Engine,
    /// Vigia do jogo transmitido: diz quando ele sai da frente (Alt+Tab) e quando fecha.
    watch: Mutex<Option<Watch>>,
    game: Arc<Game>,
    /// A última fonte que entrou no ar: é para ela que a live volta se uma troca de fonte falhar.
    last: Mutex<Option<(Source, Quality)>>,
}

/// Quanto esperar a janela minimizada voltar para a tela antes de capturar: um jogo em tela cheia
/// troca o modo do monitor na volta e leva mais de um segundo.
const RESTORE_WAIT: Duration = Duration::from_secs(4);
/// Depois que a janela volta, o Windows ainda a desenha no lugar por um instante.
const SETTLE: Duration = Duration::from_millis(300);
/// Pausa antes de cada nova tentativa quando o Windows recusa criar a captura.
const RETRIES: [Duration; 3] = [
    Duration::from_millis(250),
    Duration::from_millis(600),
    Duration::from_millis(1200),
];

/// O que a vigia viu por último. A página consulta pelo `media_state`.
#[derive(Default)]
struct Game {
    /// -1 = não se sabe (ou não há jogo vigiado), 0 = em segundo plano, 1 = na frente.
    foreground: AtomicI8,
    exited: AtomicBool,
}

impl Game {
    fn reset(&self) {
        self.foreground.store(-1, Ordering::Relaxed);
        self.exited.store(false, Ordering::Relaxed);
    }
}

/// `{ monitor: n }` ou `{ window: hwnd }`; sem fonte, a tela principal.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SourceArg {
    Monitor(usize),
    Window(isize),
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QualityArg {
    fps: u32,
    bitrate: u32,
    max_height: u32,
}

impl QualityArg {
    /// A página é quem pede, mas os limites são do app: valores absurdos não chegam ao codificador.
    fn checked(&self) -> Quality {
        Quality {
            fps: self.fps.clamp(15, 60),
            bitrate: self.bitrate.clamp(500_000, 20_000_000),
            max_height: self.max_height.clamp(360, 2160),
        }
    }
}

/// `"system"` = todo o som do computador menos o do próprio Nimbo e o dos apps de chamada de voz
/// (Discord, Teams...); `{ app: pid }` = só o daquele programa. O formato é o que o site manda desde
/// a primeira versão do app: o significado de `"system"` mudou aqui, não no site.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AudioArg {
    System,
    App(u32),
}

#[derive(Debug, Default, Deserialize)]
pub struct StartOptions {
    audio: Option<AudioArg>,
    /// Processo do jogo a vigiar.
    watch: Option<u32>,
}

#[derive(Serialize)]
pub struct Accepted {
    id: u64,
    answer: String,
}

/// O que o `media_start` devolve à página.
#[derive(Debug, Serialize)]
pub struct Started {
    /// A captura é de um monitor inteiro, mesmo que o pedido fosse uma janela (ela cobre a tela).
    /// A página usa para pausar a live quando o jogo sai da frente.
    monitor: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    /// A fonte capturada ainda existe.
    capturing: bool,
    /// O jogo vigiado está na frente; `null` se não se sabe ou não há jogo vigiado.
    foreground: Option<bool>,
    /// O processo do jogo terminou.
    ended: bool,
    viewers: usize,
    encoder: String,
    target_bitrate: u32,
    /// Quanto o codificador produziu de verdade no último segundo, em bits por segundo.
    produced_bitrate: u32,
    /// A menor banda em que o motor confia entre os espectadores (0 = ninguém assistindo ainda).
    lowest_estimate: u32,
    /// Teto da taxa por perda alta no caminho de algum espectador (0 = nenhum).
    loss_limit: u32,
    audio: bool,
}

/// Uma oferta WebRTC legítima tem poucos KB; acima disto nem tenta interpretar.
const MAX_OFFER: usize = 256 * 1024;

/// Começa (ou troca) a captura. Quem já assiste continua conectado.
#[tauri::command]
pub async fn media_start(
    _caller: FromApp,
    app: AppHandle,
    source: Option<SourceArg>,
    quality: QualityArg,
    options: Option<StartOptions>,
) -> Reply<Started> {
    let asked = match source {
        None => Source::PrimaryMonitor,
        Some(SourceArg::Monitor(index)) => Source::Monitor(index),
        Some(SourceArg::Window(hwnd)) => Source::Window(hwnd),
    };
    let quality = quality.checked();
    let options = options.unwrap_or_default();
    // Trazer a janela de volta e criar a captura falam com o Windows e podem demorar: fora da
    // thread da interface.
    let started = tauri::async_runtime::spawn_blocking(move || {
        let media = app.state::<Media>();
        let source = ready(asked)?;
        media.capture(source, quality)?;
        // O som é opcional: se a captura de áudio falhar, a live segue só com a imagem.
        let audio = options.audio.map(|audio| match audio {
            // Tudo menos o próprio app (e o navegador embutido, que é filho dele), para as lives
            // que a pessoa está assistindo não voltarem na live dela, e menos os apps de chamada,
            // para quem está na chamada com ela não se ouvir.
            AudioArg::System => AudioSource::SystemExcept {
                own: std::process::id(),
            },
            AudioArg::App(pid) => AudioSource::Include(pid),
        });
        if let Err(e) = media.engine.set_audio(audio) {
            eprintln!("[nimbo] som da live indisponível: {e}");
        }
        media.follow(options.watch);
        Ok::<Started, String>(Started {
            monitor: !matches!(source, Source::Window(_)),
        })
    })
    .await;
    match started {
        Ok(Ok(started)) => Reply::ok(started),
        Ok(Err(e)) => Reply::error(e),
        Err(_) => Reply::error("Não foi possível capturar."),
    }
}

/// Deixa a janela pedida pronta para a captura e decide por onde capturar. A minimizada volta para a
/// tela, e a espera é pela volta de verdade: capturar um jogo no meio do caminho dava erro ou imagem
/// parada. A que cobre o monitor inteiro é capturada pelo monitor, como o seletor já faz com jogo em
/// tela cheia; aqui a conta é refeita porque o jogo que estava minimizado na lista volta em tela cheia.
fn ready(source: Source) -> Result<Source, String> {
    let Source::Window(hwnd) = source else {
        return Ok(source);
    };
    let minimized = || nimbo_native::window_info(hwnd).is_ok_and(|info| info.minimized);
    if minimized() {
        nimbo_native::restore(hwnd);
        let limit = Instant::now() + RESTORE_WAIT;
        while minimized() && Instant::now() < limit {
            std::thread::sleep(Duration::from_millis(50));
        }
        if minimized() {
            return Err(
                "Essa janela não voltou para a tela. Abra ela e aperte o atalho de novo.".into(),
            );
        }
        std::thread::sleep(SETTLE);
    }
    Ok(crate::sources::covered_monitor(hwnd).map_or(source, Source::Monitor))
}

/// A fonte, do jeito que entra numa mensagem de erro: com o que o app viu dela, para dar para
/// entender depois por que o Windows recusou.
fn describe(source: Source) -> String {
    match source {
        Source::PrimaryMonitor => "a tela principal".into(),
        Source::Monitor(index) => format!("a tela {index}"),
        Source::Window(hwnd) => match nimbo_native::window_info(hwnd) {
            Ok(info) => format!(
                "a janela ({}x{}{}{})",
                info.window.right - info.window.left,
                info.window.bottom - info.window.top,
                if info.minimized { ", minimizada" } else { "" },
                if info.fullscreen {
                    ", em tela cheia"
                } else {
                    ""
                },
            ),
            Err(_) => "a janela (que fechou)".into(),
        },
    }
}

/// O erro é do Windows recusando criar a captura (e não de uma janela que já fechou, por exemplo)?
fn refused(error: &str) -> bool {
    error.starts_with(CAPTURE_REFUSED)
}

impl Media {
    /// Põe a fonte no ar. Quando o Windows recusa criar a captura, insiste por um instante: a
    /// recusa costuma ser de uma janela ou de um monitor no meio de uma mudança. Se mesmo assim não
    /// der e havia uma live no ar, ela volta para a fonte de antes: uma troca que falha não derruba
    /// a live.
    fn capture(&self, source: Source, quality: Quality) -> Result<(), String> {
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        let live = self.engine.stats().capturing;
        let start = || {
            self.engine
                .start(source, quality)
                .map_err(|e| e.to_string())
        };
        let mut outcome = start();
        for pause in RETRIES {
            let Err(error) = &outcome else { break };
            let gone =
                matches!(source, Source::Window(hwnd) if nimbo_native::window_info(hwnd).is_err());
            if !refused(error) || gone {
                break;
            }
            std::thread::sleep(pause);
            outcome = start();
        }
        let Err(error) = outcome else {
            *last = Some((source, quality));
            return Ok(());
        };
        let what = describe(source);
        eprintln!("[nimbo] captura de {what} não começou: {error}");
        if live
            && !self.engine.stats().capturing
            && let Some((before, quality)) = *last
            && self.engine.start(before, quality).is_err()
        {
            *last = None;
        }
        Err(if refused(&error) {
            format!(
                "O Windows não deixou capturar {what}. Tente de novo ou transmita a tela inteira. Detalhe: {error}"
            )
        } else {
            format!("Não foi possível capturar: {error}")
        })
    }

    /// Troca o jogo vigiado (ou para de vigiar, com `None`).
    fn follow(&self, pid: Option<u32>) {
        let mut watch = self.watch.lock().unwrap_or_else(|e| e.into_inner());
        // A vigia anterior termina antes: os avisos dela não podem cair no jogo novo.
        drop(watch.take());
        self.game.reset();
        let Some(pid) = pid else { return };
        let game = self.game.clone();
        *watch = nimbo_native::watch(WatchTarget::Process(pid), move |event| match event {
            WatchEvent::Foreground(front) => {
                game.foreground.store(i8::from(front), Ordering::Relaxed)
            }
            WatchEvent::Exited => game.exited.store(true, Ordering::Relaxed),
        })
        .ok();
    }
}

/// Entrega ao motor a oferta de um espectador e devolve a resposta dele.
#[tauri::command]
pub async fn media_accept(_caller: FromApp, app: AppHandle, offer: String) -> Reply<Accepted> {
    if offer.len() > MAX_OFFER {
        return Reply::error("Oferta inválida.");
    }
    // Descobrir o endereço público (STUN) pode levar até ~1 s: fora da thread da interface.
    let accepted = tauri::async_runtime::spawn_blocking(move || {
        app.state::<Media>()
            .engine
            .accept(offer.as_bytes())
            .map_err(|e| e.to_string())
    })
    .await;
    match accepted {
        Ok(Ok((id, answer))) => match String::from_utf8(answer) {
            Ok(answer) => Reply::ok(Accepted { id, answer }),
            Err(_) => Reply::error("Resposta inválida do motor de vídeo."),
        },
        Ok(Err(e)) => Reply::error(format!("Não foi possível conectar o espectador: {e}")),
        Err(_) => Reply::error("Não foi possível conectar o espectador."),
    }
}

/// Encerra a conexão de um espectador.
#[tauri::command]
pub async fn media_close(_caller: FromApp, app: AppHandle, id: u64) -> Reply<()> {
    app.state::<Media>().engine.close(id);
    Reply::done()
}

/// Para a captura e desconecta todo mundo.
#[tauri::command]
pub async fn media_stop(_caller: FromApp, app: AppHandle) -> Reply<()> {
    let stopped = tauri::async_runtime::spawn_blocking(move || {
        let media = app.state::<Media>();
        media.follow(None);
        media.engine.stop();
        *media.last.lock().unwrap_or_else(|e| e.into_inner()) = None;
    })
    .await;
    match stopped {
        Ok(()) => Reply::done(),
        Err(_) => Reply::error("Não foi possível parar a captura."),
    }
}

/// Pausa ou retoma a live: pausada, quem assiste vê uma tela escura no lugar da captura.
#[tauri::command]
pub async fn media_pause(_caller: FromApp, app: AppHandle, paused: bool) -> Reply<()> {
    app.state::<Media>().engine.set_paused(paused);
    Reply::done()
}

/// Como está a captura e o jogo vigiado. A página consulta de tempos em tempos.
#[tauri::command]
pub async fn media_state(_caller: FromApp, app: AppHandle) -> Reply<State> {
    let media = app.state::<Media>();
    let stats = media.engine.stats();
    Reply::ok(State {
        capturing: stats.capturing,
        foreground: match media.game.foreground.load(Ordering::Relaxed) {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        },
        ended: media.game.exited.load(Ordering::Relaxed),
        viewers: stats.viewers,
        encoder: stats.encoder,
        target_bitrate: stats.target_bitrate,
        produced_bitrate: stats.produced_bitrate,
        lowest_estimate: stats.lowest_estimate,
        loss_limit: stats.loss_limit,
        audio: stats.audio,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_follows_the_shape_the_site_sends() {
        let monitor: SourceArg = serde_json::from_str(r#"{"monitor":2}"#).unwrap();
        assert!(matches!(monitor, SourceArg::Monitor(2)));
        let window: SourceArg = serde_json::from_str(r#"{"window":65852}"#).unwrap();
        assert!(matches!(window, SourceArg::Window(65852)));
        let none: Option<SourceArg> = serde_json::from_str("null").unwrap();
        assert!(none.is_none());
        assert!(serde_json::from_str::<SourceArg>(r#"{"file":"c:/x"}"#).is_err());
    }

    #[test]
    fn quality_is_clamped_to_what_the_encoder_supports() {
        let wild: QualityArg =
            serde_json::from_str(r#"{"fps":1000,"bitrate":1,"maxHeight":99999}"#).unwrap();
        let q = wild.checked();
        assert_eq!((q.fps, q.bitrate, q.max_height), (60, 500_000, 2160));
        let normal: QualityArg =
            serde_json::from_str(r#"{"fps":60,"bitrate":6000000,"maxHeight":1080}"#).unwrap();
        let q = normal.checked();
        assert_eq!((q.fps, q.bitrate, q.max_height), (60, 6_000_000, 1080));
    }

    #[test]
    fn start_options_follow_the_shape_the_site_sends() {
        let system: StartOptions = serde_json::from_str(r#"{"audio":"system"}"#).unwrap();
        assert!(matches!(system.audio, Some(AudioArg::System)));
        assert!(system.watch.is_none());
        let app: StartOptions =
            serde_json::from_str(r#"{"audio":{"app":4242},"watch":4242}"#).unwrap();
        assert!(matches!(app.audio, Some(AudioArg::App(4242))));
        assert_eq!(app.watch, Some(4242));
        let silent: StartOptions = serde_json::from_str("{}").unwrap();
        assert!(silent.audio.is_none());
    }

    #[test]
    fn the_page_learns_when_the_capture_is_a_whole_monitor() {
        let started = serde_json::to_string(&Started { monitor: true }).unwrap();
        assert_eq!(started, r#"{"monitor":true}"#);
    }

    #[test]
    fn only_a_refusal_from_windows_is_worth_another_try() {
        assert!(refused(
            "captura falhou: Graphics capture error: Windows API error: Parâmetro incorreto. (0x80070057)"
        ));
        assert!(!refused(
            "essa janela não pode ser capturada (fechada ou invisível)"
        ));
    }

    #[test]
    fn a_screen_needs_no_preparation_and_is_named_in_errors() {
        assert!(matches!(ready(Source::Monitor(2)), Ok(Source::Monitor(2))));
        assert!(matches!(
            ready(Source::PrimaryMonitor),
            Ok(Source::PrimaryMonitor)
        ));
        assert_eq!(describe(Source::Monitor(2)), "a tela 2");
        assert_eq!(describe(Source::PrimaryMonitor), "a tela principal");
        // Janela que não existe: nem volta para a tela nem cobre monitor; segue como janela.
        assert!(matches!(ready(Source::Window(0)), Ok(Source::Window(0))));
        assert_eq!(describe(Source::Window(0)), "a janela (que fechou)");
    }

    #[test]
    fn game_state_starts_unknown() {
        let game = Game::default();
        game.reset();
        assert_eq!(game.foreground.load(Ordering::Relaxed), -1);
        assert!(!game.exited.load(Ordering::Relaxed));
    }
}
