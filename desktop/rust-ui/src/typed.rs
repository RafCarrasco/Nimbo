//! As teclas que chegam à janela do Nimbo enquanto a pessoa grava um atalho (Configurações >
//! Atalhos) e até a tecla gravada ser solta.
//!
//! Qualquer tecla do teclado serve de atalho (app oficial 0.6.4), e a interface não diz de que
//! lugar do teclado a tecla veio: o 5 do teclado numérico chega como o 5 da fileira, o Enter do
//! numérico como Enter, a pontuação pelo que escreve (que muda entre o ABNT2 e o americano), e as
//! teclas de mídia e a barra a mais do ABNT2 nem chegam. Por isso a gravação lê a tecla um passo
//! antes, na mensagem do Windows para a janela (`on_message`, ligado ao laço de mensagens em
//! `main.rs`), que traz o código de varredura: é a posição física da tecla, o mesmo que o atalho
//! guarda.
//!
//! Só olha as teclas mandadas à própria janela do Nimbo, e só enquanto há o que ler (`Watch`).
//! Nessas horas a tecla é do atalho e não segue para a janela: o Esc não fecha as configurações,
//! o Alt+F4 não fecha o app e a tecla segurada não repete nada. Ctrl, Alt, Shift e a tecla Windows
//! sempre seguem: só acompanham outra tecla, e a interface precisa deles para mostrar "Ctrl + …".

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumThreadWindows, IsWindowVisible, MSG, PostMessageW, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN,
    WM_SYSKEYUP,
};
use windows::core::BOOL;

use crate::listen::{ALT, CTRL, Key, SHIFT};

/// Uma tecla que chegou à janela: qual, se desceu ou subiu, e o que estava apertado junto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Typed {
    pub key: Key,
    pub down: bool,
    /// Ctrl, Alt e Shift apertados naquela hora (os bits de `listen`).
    pub mods: u8,
    /// A tecla Windows estava apertada (nunca faz parte de atalho).
    pub win: bool,
}

/// O que a janela está lendo do teclado.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Watch {
    Nothing,
    /// Gravando um atalho: toda tecla é do atalho.
    All,
    /// Atalho recém-gravado com a tecla ainda no fundo: só ela, até ser solta.
    One(Key),
}

impl Watch {
    fn wants(self, key: Key) -> bool {
        match self {
            Watch::Nothing => false,
            Watch::All => true,
            Watch::One(held) => held == key,
        }
    }
}

static WATCH: Mutex<Watch> = Mutex::new(Watch::Nothing);
static QUEUE: Mutex<VecDeque<Typed>> = Mutex::new(VecDeque::new());
/// Acorda a tela quando chega uma tecla: a mensagem não segue para a janela, então sem isto não
/// haveria um quadro para ler a tecla.
static WAKE: OnceLock<egui::Context> = OnceLock::new();
/// Janela de teste: o estado de verdade de Ctrl, Alt e Shift (de quem usa o computador) nunca é
/// consultado; as teclas de teste chegam sem modificador.
static TEST: AtomicBool = AtomicBool::new(false);

/// Liga a leitura à tela do app. `test`: janela de teste (ver `TEST`).
pub fn start(wake: egui::Context, test: bool) {
    let _ = WAKE.set(wake);
    TEST.store(test, Ordering::Relaxed);
}

/// Troca o que a janela lê do teclado. Ao começar a gravar, o que sobrou de antes é jogado fora.
pub fn watch(what: Watch) {
    let mut watch = WATCH.lock().unwrap_or_else(PoisonError::into_inner);
    if *watch == what {
        return;
    }
    if what == Watch::All || what == Watch::Nothing {
        QUEUE.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }
    *watch = what;
}

/// As teclas lidas desde a última pergunta, na ordem em que chegaram.
pub fn take() -> Vec<Typed> {
    QUEUE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .drain(..)
        .collect()
}

/// Uma tecla chegou à janela. `true` se ela é do atalho (fica guardada para `take` e não segue
/// para a janela). É por aqui que entram as teclas de verdade (`on_message`) e as do roteiro de
/// teste (`script.rs`).
pub fn push(typed: Typed) -> bool {
    let wanted = WATCH
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .wants(typed.key);
    if wanted {
        QUEUE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(typed);
        if let Some(wake) = WAKE.get() {
            wake.request_repaint();
        }
    }
    wanted
}

/// Ctrl, Alt, Shift e a tecla Windows, dos dois lados do teclado.
fn modifier(vk: u32) -> bool {
    matches!(vk, 0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5)
}

/// Lê uma mensagem de teclado do Windows: a tecla e se desceu. `None` para o que não é tecla e
/// para os modificadores.
fn decode(message: u32, wparam: usize, lparam: isize) -> Option<(Key, bool)> {
    let down = match message {
        WM_KEYDOWN | WM_SYSKEYDOWN => true,
        WM_KEYUP | WM_SYSKEYUP => false,
        _ => return None,
    };
    let vk = wparam as u32;
    if modifier(vk) {
        return None;
    }
    // Na mensagem, o código de varredura vai nos bits 16 a 23 e a marca de estendida no 24.
    let scan = (lparam >> 16) as u32 & 0xFF;
    let extended = lparam & (1 << 24) != 0;
    Some((Key::pressed(vk, scan, extended), down))
}

/// Ctrl, Alt e Shift apertados na hora da mensagem, e se a tecla Windows estava apertada.
fn held_now() -> (u8, bool) {
    if TEST.load(Ordering::Relaxed) {
        return (0, false);
    }
    // SAFETY: consulta do estado de uma tecla na hora da mensagem que esta thread está lendo.
    let down = |key: u16| unsafe { GetKeyState(i32::from(key)) } < 0;
    let bit = |key: u16, bit| if down(key) { bit } else { 0 };
    (
        bit(VK_CONTROL.0, CTRL) | bit(VK_MENU.0, ALT) | bit(VK_SHIFT.0, SHIFT),
        down(VK_LWIN.0) || down(VK_RWIN.0),
    )
}

/// Chamado pelo laço de mensagens da janela a cada mensagem do Windows, antes de ela seguir.
/// Devolve `true` quando a mensagem é uma tecla do atalho: aí ela não segue para a janela.
pub fn on_message(message: *const c_void) -> bool {
    // SAFETY: o laço de mensagens passa um ponteiro para o `MSG` que acabou de ler, válido durante
    // esta chamada.
    let message = unsafe { &*message.cast::<MSG>() };
    let Some((key, down)) = decode(message.message, message.wParam.0, message.lParam.0) else {
        return false;
    };
    let (mods, win) = held_now();
    push(Typed {
        key,
        down,
        mods,
        win,
    })
}

unsafe extern "system" fn first_visible(window: HWND, found: LPARAM) -> BOOL {
    // SAFETY: consulta sobre um HWND; `found` é a variável de `post_for_test`, viva na enumeração.
    unsafe {
        if IsWindowVisible(window).as_bool() {
            *(found.0 as *mut HWND) = window;
            return false.into();
        }
    }
    true.into()
}

/// Para os testes sem mão humana (`mensagem:` no roteiro): põe na fila da própria janela do app a
/// mensagem que o Windows mandaria se a tecla fosse apertada (ou solta) com a janela em foco. Só a
/// janela do app recebe: o teclado de quem usa o computador e os outros programas não ficam
/// sabendo. Chamar da thread que desenha. `false` se não achou a janela.
pub fn post_for_test(key: Key, down: bool) -> bool {
    let mut window = HWND::default();
    // SAFETY: a enumeração é síncrona e `window` vive até ela terminar; a mensagem só entra na
    // fila de uma janela deste programa.
    unsafe {
        let _ = EnumThreadWindows(
            GetCurrentThreadId(),
            Some(first_visible),
            LPARAM(&raw mut window as isize),
        );
        if window.is_invalid() {
            return false;
        }
        let (message, state) = if down {
            (WM_KEYDOWN, 0)
        } else {
            // Solta: a tecla estava apertada (bit 30) e está subindo (bit 31).
            (WM_KEYUP, 0xC000_0000u32)
        };
        let extended = if key.extended() { 1 << 24 } else { 0 };
        let lparam = 1 | (u32::from(key.scan()) << 16) | extended | state;
        PostMessageW(
            Some(window),
            message,
            WPARAM(key.virtual_key() as usize),
            LPARAM(lparam as i32 as isize),
        )
        .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: &str) -> Key {
        Key::named(code).unwrap_or_else(|| panic!("{code} devia ser tecla"))
    }

    /// O `lParam` de uma mensagem de tecla.
    fn lparam(scan: u32, extended: bool) -> isize {
        (1 | (scan << 16) | if extended { 1 << 24 } else { 0 }) as isize
    }

    #[test]
    fn a_window_message_says_which_key_by_its_place_on_the_keyboard() {
        // F9 e a letra A.
        assert_eq!(
            decode(WM_KEYDOWN, 0x78, lparam(0x43, false)),
            Some((key("F9"), true))
        );
        assert_eq!(
            decode(WM_KEYUP, 0x41, lparam(0x1E, false)),
            Some((key("KeyA"), false))
        );
        // Com Alt apertado o Windows manda a tecla como "de sistema".
        assert_eq!(
            decode(WM_SYSKEYDOWN, 0x73, lparam(0x3E, false)),
            Some((key("F4"), true))
        );
        // As teclas que a interface não conhece: Num Lock, Print Screen (só ao soltar), o 5 do
        // teclado numérico com o Num Lock desligado (chega como "Clear"), a pontuação.
        assert_eq!(
            decode(WM_KEYDOWN, 0x90, lparam(0x45, true)),
            Some((key("NumLock"), true))
        );
        assert_eq!(
            decode(WM_KEYUP, 0x2C, lparam(0x37, true)),
            Some((key("PrintScreen"), false))
        );
        assert_eq!(
            decode(WM_KEYDOWN, 0x0C, lparam(0x4C, false)),
            Some((key("Numpad5"), true))
        );
        assert_eq!(
            decode(WM_KEYDOWN, 0xBA, lparam(0x27, false)),
            Some((key("Semicolon"), true))
        );
        // O Enter do teclado numérico é o estendido.
        assert_eq!(
            decode(WM_KEYDOWN, 0x0D, lparam(0x1C, true)),
            Some((key("NumpadEnter"), true))
        );
        // Ctrl, Alt, Shift e a tecla Windows seguem para a janela; o resto nem é tecla.
        for vk in [0x10, 0x11, 0x12, 0xA0, 0xA3, 0xA5, 0x5B, 0x5C] {
            assert_eq!(decode(WM_KEYDOWN, vk, lparam(0x1D, false)), None, "{vk:#x}");
        }
        assert_eq!(decode(0x0200, 0, 0), None);
    }

    #[test]
    fn only_the_keys_being_read_are_kept() {
        let (a, f9) = (key("KeyA"), key("F9"));
        assert!(!Watch::Nothing.wants(a));
        assert!(Watch::All.wants(a) && Watch::All.wants(f9));
        assert!(Watch::One(f9).wants(f9));
        assert!(!Watch::One(f9).wants(a));
    }
}
