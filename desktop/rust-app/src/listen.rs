//! Atalhos que o Windows não deixa registrar: o F12 (reservado ao depurador) e as combinações que
//! outro programa já pegou. Para esses o app só escuta o teclado, e a tecla continua chegando ao
//! programa que está na frente (vale nos dois).
//!
//! A escuta é um gancho de teclado do Windows (`WH_KEYBOARD_LL`) numa thread só dele. Ele existe
//! apenas enquanto há um atalho assim, compara cada tecla com a lista pedida e mais nada: não
//! guarda, não registra em arquivo e não repassa o que foi digitado. A página só recebe o nome da
//! ação, como nos atalhos registrados.
//!
//! Limite do Windows: com a janela de um programa aberto como administrador na frente, o gancho
//! não recebe as teclas (os atalhos registrados recebem).

use std::sync::mpsc;
use std::sync::{Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use tauri_plugin_global_shortcut::{Code, Modifiers, Shortcut};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, MSG, PM_NOREMOVE, PeekMessageW,
    PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN,
    WM_QUIT, WM_SYSKEYDOWN,
};
use windows::core::PCWSTR;

const CTRL: u8 = 1;
const ALT: u8 = 2;
const SHIFT: u8 = 4;

/// Um atalho escutado: a tecla (código virtual do Windows), os modificadores e a ação da página.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heard {
    vk: u32,
    mods: u8,
    pub action: String,
}

impl Heard {
    /// `None` para tecla que a página não usa em atalho (não há código do Windows para comparar).
    pub fn new(shortcut: &Shortcut, action: &str) -> Option<Self> {
        let held = |modifier, bit| {
            if shortcut.mods.contains(modifier) {
                bit
            } else {
                0
            }
        };
        Some(Heard {
            vk: vk_of(shortcut.key)?,
            mods: held(Modifiers::CONTROL, CTRL)
                | held(Modifiers::ALT, ALT)
                | held(Modifiers::SHIFT, SHIFT),
            action: action.to_owned(),
        })
    }
}

/// Código virtual do Windows das teclas que a página aceita em atalho (`src/lib/shortcuts.ts`): o
/// mesmo que o registro de atalhos usa, para a combinação valer igual nos dois caminhos.
fn vk_of(key: Code) -> Option<u32> {
    let name = key.to_string();
    let number = |prefix: &str| name.strip_prefix(prefix)?.parse::<u32>().ok();
    if let Some(letter) = name.strip_prefix("Key").filter(|rest| rest.len() == 1) {
        // "KeyA" a "KeyZ": o código virtual é a própria letra maiúscula.
        return Some(u32::from(letter.as_bytes()[0]));
    }
    if let Some(digit) = number("Digit").filter(|n| *n <= 9) {
        return Some(0x30 + digit);
    }
    if let Some(digit) = number("Numpad").filter(|n| *n <= 9) {
        return Some(0x60 + digit);
    }
    if let Some(n) = number("F").filter(|n| (1..=24).contains(n)) {
        return Some(0x6F + n);
    }
    Some(match key {
        Code::Pause => 0x13,
        Code::Space => 0x20,
        Code::PageUp => 0x21,
        Code::PageDown => 0x22,
        Code::End => 0x23,
        Code::Home => 0x24,
        Code::ArrowLeft => 0x25,
        Code::ArrowUp => 0x26,
        Code::ArrowRight => 0x27,
        Code::ArrowDown => 0x28,
        Code::Insert => 0x2D,
        Code::Delete => 0x2E,
        Code::NumpadMultiply => 0x6A,
        Code::NumpadAdd => 0x6B,
        Code::NumpadSubtract => 0x6D,
        Code::NumpadDivide => 0x6F,
        _ => return None,
    })
}

/// Quem recebe a ação de um atalho escutado. Roda na thread do gancho: não pode demorar.
pub type Tell = Box<dyn Fn(&str) + Send>;

struct Ears {
    heard: Vec<Heard>,
    /// Teclas de atalho que estão apertadas: segurar a tecla não repete a ação.
    down: Vec<u32>,
    tell: Option<Tell>,
}

impl Ears {
    /// Uma tecla desceu ou subiu. Devolve a ação a disparar, se houver. `mods` só é consultado
    /// para tecla de atalho, e devolve `None` com a tecla Windows apertada.
    fn key(&mut self, vk: u32, down: bool, mods: impl FnOnce() -> Option<u8>) -> Option<&str> {
        if !self.heard.iter().any(|heard| heard.vk == vk) {
            return None;
        }
        if !down {
            self.down.retain(|key| *key != vk);
            return None;
        }
        if self.down.contains(&vk) {
            return None;
        }
        self.down.push(vk);
        let held = mods()?;
        self.heard
            .iter()
            .find(|heard| heard.vk == vk && heard.mods == held)
            .map(|heard| heard.action.as_str())
    }
}

static EARS: Mutex<Ears> = Mutex::new(Ears {
    heard: Vec::new(),
    down: Vec::new(),
    tell: None,
});

/// A thread do gancho, enquanto ele existe: o identificador (para mandar parar) e a própria thread.
static HOOK: Mutex<Option<(u32, JoinHandle<()>)>> = Mutex::new(None);

/// Troca a lista escutada. O gancho é posto quando há o que escutar e tirado quando não há.
/// `false` quando o Windows não deixou pôr o gancho: aí nada é escutado.
pub fn set(heard: Vec<Heard>, tell: Tell) -> bool {
    let wanted = !heard.is_empty();
    {
        let mut ears = EARS.lock().unwrap_or_else(PoisonError::into_inner);
        ears.heard = heard;
        ears.down.clear();
        ears.tell = wanted.then_some(tell);
    }
    let mut hook = HOOK.lock().unwrap_or_else(PoisonError::into_inner);
    if !wanted {
        if let Some((thread, running)) = hook.take() {
            // SAFETY: só põe uma mensagem na fila da thread do gancho; se ela já acabou, falha e pronto.
            let _ = unsafe { PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
            let _ = running.join();
        }
        return true;
    }
    if hook.is_some() {
        return true;
    }
    let (ready, started) = mpsc::channel();
    let running = std::thread::spawn(move || run(&ready));
    match started.recv_timeout(Duration::from_secs(3)) {
        Ok(Some(thread)) => {
            *hook = Some((thread, running));
            true
        }
        _ => {
            let mut ears = EARS.lock().unwrap_or_else(PoisonError::into_inner);
            ears.heard.clear();
            ears.tell = None;
            false
        }
    }
}

/// A thread do gancho: põe o gancho, avisa que está pronta e fica na fila de mensagens (é nela
/// que o Windows entrega cada tecla) até mandarem parar.
fn run(ready: &mpsc::Sender<Option<u32>>) {
    let mut message = MSG::default();
    // SAFETY: `message` é local e vive até o fim da função; o gancho é tirado nesta mesma thread
    // antes de ela acabar, e `on_key` é uma função do próprio programa, que vive enquanto ele roda.
    unsafe {
        // Cria a fila de mensagens da thread antes de avisar: é nela que o pedido de parar chega.
        let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
        let module = GetModuleHandleW(PCWSTR::null()).ok().map(Into::into);
        let Ok(hook) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), module, 0) else {
            let _ = ready.send(None);
            return;
        };
        let _ = ready.send(Some(GetCurrentThreadId()));
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {}
        let _ = UnhookWindowsHookEx(hook);
    }
}

/// Modificadores apertados agora; `None` com a tecla Windows apertada (nunca faz parte de atalho).
fn held_now() -> Option<u8> {
    // SAFETY: consulta do estado de uma tecla, sem ponteiros.
    let down = |key: u16| unsafe { GetAsyncKeyState(i32::from(key)) } < 0;
    if down(VK_LWIN.0) || down(VK_RWIN.0) {
        return None;
    }
    let bit = |key: u16, bit| if down(key) { bit } else { 0 };
    Some(bit(VK_CONTROL.0, CTRL) | bit(VK_MENU.0, ALT) | bit(VK_SHIFT.0, SHIFT))
}

/// Chamada pelo Windows a cada tecla, em qualquer programa. Só compara com a lista e devolve a
/// tecla ao sistema na hora: demorar aqui atrasaria o teclado do computador inteiro.
unsafe extern "system" fn on_key(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: com `HC_ACTION`, o Windows garante que `lparam` aponta para um KBDLLHOOKSTRUCT
        // válido durante esta chamada.
        let vk = unsafe { (*(lparam.0 as *const KBDLLHOOKSTRUCT)).vkCode };
        let message = wparam.0 as u32;
        let down = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
        let mut ears = EARS.lock().unwrap_or_else(PoisonError::into_inner);
        let action = ears.key(vk, down, held_now).map(str::to_owned);
        if let (Some(action), Some(tell)) = (action, ears.tell.as_ref()) {
            tell(&action);
        }
    }
    // SAFETY: repassa a tecla adiante com os mesmos argumentos que o Windows entregou.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use super::*;

    fn heard(accelerator: &str, action: &str) -> Heard {
        Heard::new(&Shortcut::from_str(accelerator).unwrap(), action).unwrap()
    }

    fn ears(list: &[Heard]) -> Ears {
        Ears {
            heard: list.to_vec(),
            down: Vec::new(),
            tell: None,
        }
    }

    #[test]
    fn every_key_the_page_accepts_has_a_windows_code() {
        let cases = [
            ("F12", 0x7B, 0),
            ("F1", 0x70, 0),
            ("F24", 0x87, 0),
            ("Ctrl+Alt+F9", 0x78, CTRL | ALT),
            ("Ctrl+Shift+KeyL", 0x4C, CTRL | SHIFT),
            ("Alt+Digit0", 0x30, ALT),
            ("Ctrl+Digit9", 0x39, CTRL),
            ("Ctrl+Numpad5", 0x65, CTRL),
            ("Alt+PageUp", 0x21, ALT),
            ("Ctrl+Space", 0x20, CTRL),
            ("Ctrl+Insert", 0x2D, CTRL),
            ("Alt+ArrowDown", 0x28, ALT),
            ("Ctrl+NumpadAdd", 0x6B, CTRL),
            ("Ctrl+NumpadDivide", 0x6F, CTRL),
            ("Ctrl+Pause", 0x13, CTRL),
        ];
        for (accelerator, vk, mods) in cases {
            let heard = heard(accelerator, "screen");
            assert_eq!((heard.vk, heard.mods), (vk, mods), "{accelerator}");
        }
        // Tecla que a página não oferece: sem código, o atalho fica recusado em vez de mudo.
        let odd = Shortcut::from_str("Ctrl+Semicolon").unwrap();
        assert_eq!(Heard::new(&odd, "screen"), None);
    }

    #[test]
    fn fires_once_per_press_with_exactly_the_chosen_modifiers() {
        let mut ears = ears(&[heard("F12", "leave"), heard("Ctrl+Alt+F9", "camera")]);
        assert_eq!(ears.key(0x7B, true, || Some(0)), Some("leave"));
        // Tecla segurada: o Windows repete "desceu" e a ação não repete.
        assert_eq!(ears.key(0x7B, true, || Some(0)), None);
        assert_eq!(ears.key(0x7B, false, || Some(0)), None);
        assert_eq!(ears.key(0x7B, true, || Some(0)), Some("leave"));
        assert_eq!(ears.key(0x7B, false, || Some(0)), None);
        // Com outro modificador junto não é o atalho; com a tecla Windows, nunca.
        assert_eq!(ears.key(0x7B, true, || Some(CTRL)), None);
        assert_eq!(ears.key(0x7B, false, || Some(CTRL)), None);
        assert_eq!(ears.key(0x7B, true, || None), None);
        assert_eq!(ears.key(0x7B, false, || None), None);
        assert_eq!(ears.key(0x78, true, || Some(CTRL | ALT)), Some("camera"));
        assert_eq!(ears.key(0x78, false, || Some(0)), None);
        assert_eq!(ears.key(0x78, true, || Some(CTRL)), None);
    }

    #[test]
    fn other_keys_are_not_even_looked_at() {
        let mut ears = ears(&[heard("F12", "leave")]);
        let never =
            || -> Option<u8> { panic!("não é tecla de atalho: nem consulta os modificadores") };
        assert_eq!(ears.key(0x41, true, never), None);
        assert!(ears.down.is_empty());
    }
}
