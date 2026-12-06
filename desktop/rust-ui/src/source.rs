//! O que entra no ar: a janela pedida fica pronta para a captura, o Windows ganha uma segunda chance
//! quando recusa, e o atalho de transmitir sabe quando passa a live para outra janela. É o
//! `media_start` de `desktop/rust-app/src/media.rs` e o `switchesTo` de `src/live/native.ts` (app
//! oficial 0.6.4).

use std::time::{Duration, Instant};

use nimbo_media::engine::{CAPTURE_REFUSED, Engine, Quality, Source};
use sources::{list_monitors, window_info};

use crate::live::Capture;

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

pub fn primary_monitor() -> usize {
    list_monitors()
        .into_iter()
        .find(|monitor| monitor.primary)
        .map_or(1, |monitor| monitor.index)
}

/// O monitor em que a janela está, pelo índice que o motor usa.
pub fn monitor_of(hwnd: isize) -> Option<usize> {
    let geometry = window_info(hwnd).ok()?;
    list_monitors()
        .into_iter()
        .find(|monitor| monitor.rect == geometry.monitor)
        .map(|monitor| monitor.index)
}

/// O monitor que a janela cobre inteiro agora; `None` se ela não está em tela cheia.
fn covered_monitor(hwnd: isize) -> Option<usize> {
    window_info(hwnd)
        .is_ok_and(|geometry| geometry.fullscreen)
        .then(|| monitor_of(hwnd).unwrap_or_else(primary_monitor))
}

/// Deixa a janela pedida pronta para a captura e decide por onde capturar. A minimizada volta para a
/// tela, e a espera é pela volta de verdade: capturar um jogo no meio do caminho dava erro ou imagem
/// parada. A que cobre o monitor inteiro é capturada pelo monitor, como a escolha já faz com jogo em
/// tela cheia; aqui a conta é refeita porque o jogo que estava minimizado na lista volta em tela
/// cheia. Pode levar alguns segundos: chamar fora da thread que desenha.
pub fn ready(source: Source) -> Result<Source, String> {
    let Source::Window(hwnd) = source else {
        return Ok(source);
    };
    let minimized = || window_info(hwnd).is_ok_and(|info| info.minimized);
    if minimized() {
        sources::restore(hwnd);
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
    Ok(covered_monitor(hwnd).map_or(source, Source::Monitor))
}

/// A fonte, do jeito que entra numa mensagem de erro: com o que o app viu dela, para dar para
/// entender depois por que o Windows recusou.
fn describe(source: Source) -> String {
    match source {
        Source::PrimaryMonitor => "a tela principal".into(),
        Source::Monitor(index) => format!("a tela {index}"),
        Source::Window(hwnd) => match window_info(hwnd) {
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

/// Tenta de novo, com as pausas de `RETRIES`, enquanto o erro for o Windows recusando criar a
/// captura: a recusa costuma ser de uma janela ou de um monitor no meio de uma mudança. `gone`: a
/// fonte deixou de existir (aí não adianta insistir).
fn insist(
    mut start: impl FnMut() -> Result<(), String>,
    gone: impl Fn() -> bool,
    mut pause: impl FnMut(Duration),
) -> Result<(), String> {
    let mut outcome = start();
    for wait in RETRIES {
        let Err(error) = &outcome else { break };
        if !refused(error) || gone() {
            break;
        }
        pause(wait);
        outcome = start();
    }
    outcome
}

/// Põe a fonte no ar no motor, insistindo por um instante quando o Windows recusa. O erro diz o que
/// o app viu da fonte.
pub fn begin(engine: &Engine, source: Source, quality: Quality) -> Result<(), String> {
    let gone = || matches!(source, Source::Window(hwnd) if window_info(hwnd).is_err());
    insist(
        || engine.start(source, quality).map_err(|e| e.to_string()),
        gone,
        std::thread::sleep,
    )
    .map_err(|error| {
        if refused(&error) {
            let what = describe(source);
            format!(
                "O Windows não deixou capturar {what}. Tente de novo ou transmita a tela inteira. \
                 Detalhe: {error}"
            )
        } else {
            format!("Não foi possível capturar: {error}")
        }
    })
}

/// O atalho de transmitir foi apertado com a live no ar e a pessoa em outra janela: a live passa
/// para `front`, o que o atalho achou ali? Só quando é outra coisa que não a transmitida. Com uma
/// tela inteira no ar o atalho encerra: o que está na frente já aparece na live. Vale o que a
/// pessoa pôs no ar (`id`, o item da escolha), não por onde o motor captura: a janela que virou
/// tela cheia continua sendo a mesma janela.
pub fn switches_to(current: &Capture, front: &Capture) -> bool {
    if current.id.is_empty() || current.id.starts_with("screen:") || front.id == current.id {
        return false;
    }
    match (current.source, front.source) {
        // Jogo em tela cheia é capturado pelo monitor: outro programa em tela cheia no mesmo
        // monitor já aparece.
        (Source::Monitor(now), Source::Monitor(next)) => now != next,
        (Source::Window(now), Source::Window(next)) => now != next,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    fn capture(id: &str, source: Source) -> Capture {
        Capture {
            source,
            quality: Quality::default(),
            audio: None,
            game: String::new(),
            id: id.to_owned(),
        }
    }

    #[test]
    fn the_shortcut_moves_the_live_only_to_another_window() {
        let chat = capture("window:10", Source::Window(10));
        let editor = capture("window:20", Source::Window(20));
        // Outra janela: a live passa para ela. A mesma: o atalho encerra.
        assert!(switches_to(&chat, &editor));
        assert!(!switches_to(&chat, &chat));
        // A janela que foi para tela cheia depois de entrar no ar continua sendo a mesma.
        let chat_fullscreen = capture("window:10", Source::Monitor(1));
        assert!(!switches_to(&chat, &chat_fullscreen));
        // Jogo em tela cheia no ar (capturado pelo monitor): outra janela comum troca; outro
        // programa em tela cheia no mesmo monitor já aparece, no outro monitor troca.
        let game = capture("window:30", Source::Monitor(1));
        assert!(switches_to(&game, &chat));
        assert!(!switches_to(
            &game,
            &capture("window:40", Source::Monitor(1))
        ));
        assert!(switches_to(
            &game,
            &capture("window:40", Source::Monitor(2))
        ));
        // De janela para jogo sem janela listada (vai pelo monitor).
        assert!(switches_to(&chat, &capture("game:77", Source::Monitor(1))));
        // Tela inteira no ar: o que está na frente já aparece.
        let screen = capture("screen:1", Source::Monitor(1));
        assert!(!switches_to(&screen, &chat));
        // Live que não veio da escolha (`--broadcast`): não há com o que comparar.
        assert!(!switches_to(&capture("", Source::Window(10)), &editor));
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
    fn a_refused_capture_is_tried_again_a_few_times() {
        let no = || Err::<(), String>(format!("{CAPTURE_REFUSED}: Parâmetro incorreto."));
        // Recusa duas vezes e depois aceita: duas pausas, as duas primeiras da lista.
        let (tries, pauses) = (RefCell::new(0), RefCell::new(Vec::new()));
        let outcome = insist(
            || {
                *tries.borrow_mut() += 1;
                if *tries.borrow() < 3 { no() } else { Ok(()) }
            },
            || false,
            |wait| pauses.borrow_mut().push(wait),
        );
        assert_eq!(outcome, Ok(()));
        assert_eq!(*tries.borrow(), 3);
        assert_eq!(*pauses.borrow(), RETRIES[..2]);
        // Recusa sempre: a primeira tentativa e mais três, e o erro volta.
        let tries = RefCell::new(0);
        let outcome = insist(
            || {
                *tries.borrow_mut() += 1;
                no()
            },
            || false,
            |_| {},
        );
        assert!(outcome.is_err_and(|error| refused(&error)));
        assert_eq!(*tries.borrow(), 1 + RETRIES.len());
        // Outro erro (a janela fechou), ou a janela sumiu no meio: não insiste.
        let tries = RefCell::new(0);
        let closed = insist(
            || {
                *tries.borrow_mut() += 1;
                Err("essa janela não pode ser capturada (fechada ou invisível)".to_owned())
            },
            || false,
            |_| panic!("não é recusa do Windows: não espera"),
        );
        assert!(closed.is_err());
        assert_eq!(*tries.borrow(), 1);
        let tries = RefCell::new(0);
        let gone = insist(
            || {
                *tries.borrow_mut() += 1;
                no()
            },
            || true,
            |_| panic!("a janela sumiu: não espera"),
        );
        assert!(gone.is_err());
        assert_eq!(*tries.borrow(), 1);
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
        assert_eq!(monitor_of(0), None);
    }
}
