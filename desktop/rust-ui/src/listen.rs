//! Atalhos que o Windows não deixa registrar (`desktop/rust-app/src/listen.rs` do app oficial): o
//! F12 (reservado ao depurador) e as combinações que outro programa já pegou. Para esses o app só
//! escuta o teclado, e a tecla continua chegando ao programa que está na frente (vale nos dois).
//!
//! A escuta é um gancho de teclado do Windows (`WH_KEYBOARD_LL`) numa thread só dele. Ele existe
//! apenas enquanto há um atalho assim, compara cada tecla com a lista pedida e mais nada: não
//! guarda, não registra em arquivo e não repassa o que foi digitado. Quem pediu só recebe a ação,
//! como nos atalhos registrados.
//!
//! Limite do Windows: com a janela de um programa aberto como administrador na frente, o gancho
//! não recebe as teclas (os atalhos registrados recebem).
//!
//! Outro limite do Windows, este contornado: ele não chama o gancho de teclado de um programa
//! enquanto a janela desse mesmo programa está em foco, se o programa pediu o teclado "cru" (raw
//! input). A biblioteca de janela (winit) faz esse pedido ao abrir, sem o app usar. Por isso o app
//! desfaz o pedido logo que abre (`release_raw_input`): sem isso, atalho só escutado não faria nada
//! com o próprio Nimbo na frente. Foi medido no app oficial (PR 49 do site, 0.6.2), que usa a
//! biblioteca irmã (tao) com o mesmo pedido.

use std::sync::mpsc;
use std::sync::{Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::Input::{
    GetRegisteredRawInputDevices, RAWINPUTDEVICE, RIDEV_REMOVE, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, MSG, PM_NOREMOVE, PeekMessageW,
    PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN,
    WM_QUIT, WM_SYSKEYDOWN,
};
use windows::core::PCWSTR;

use crate::shortcuts::{self, Shortcut};

const CTRL: u8 = 1;
const ALT: u8 = 2;
const SHIFT: u8 = 4;

/// Um atalho escutado: a tecla (código virtual do Windows), os modificadores e a ação.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Heard {
    vk: u32,
    mods: u8,
    pub action: Shortcut,
}

impl Heard {
    /// `None` para combinação que não serve de atalho (não há o que comparar).
    pub fn new(accelerator: &str, action: Shortcut) -> Option<Self> {
        if shortcuts::problem_with(accelerator).is_some() {
            return None;
        }
        let mut parts: Vec<&str> = accelerator.split('+').collect();
        let code = parts.pop()?;
        let mut mods = 0;
        for part in parts {
            mods |= match part {
                "Ctrl" => CTRL,
                "Alt" => ALT,
                "Shift" => SHIFT,
                _ => return None,
            };
        }
        Some(Heard {
            // O mesmo código que o registro de atalhos usa, para a combinação valer igual nos dois
            // caminhos.
            vk: shortcuts::virtual_key(code)?,
            mods,
            action,
        })
    }
}

/// Quem recebe a ação de um atalho escutado. Roda na thread do gancho: não pode demorar.
pub type Tell = Box<dyn Fn(Shortcut) + Send>;

struct Ears {
    heard: Vec<Heard>,
    /// Teclas de atalho que estão apertadas: segurar a tecla não repete a ação.
    down: Vec<u32>,
    tell: Option<Tell>,
}

impl Ears {
    /// Uma tecla desceu ou subiu. Devolve a ação a disparar, se houver. `mods` só é consultado
    /// para tecla de atalho, e devolve `None` com a tecla Windows apertada.
    fn key(&mut self, vk: u32, down: bool, mods: impl FnOnce() -> Option<u8>) -> Option<Shortcut> {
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
            .map(|heard| heard.action)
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

/// Na tabela de aparelhos do Windows: a página "genérica" e, nela, o mouse e o teclado.
const GENERIC: u16 = 1;
const MOUSE: u16 = 2;
const KEYBOARD: u16 = 6;

/// Os pedidos de teclado e de mouse "crus" que este programa tem de pé no Windows (página e
/// aparelho de cada um). `None` quando o Windows não respondeu.
fn raw_requests() -> Option<Vec<(u16, u16)>> {
    let size = size_of::<RAWINPUTDEVICE>() as u32;
    let mut count = 0u32;
    // SAFETY: sem lista, o Windows só escreve em `count` quantos pedidos existem.
    unsafe { GetRegisteredRawInputDevices(None, &mut count, size) };
    let mut devices = vec![RAWINPUTDEVICE::default(); count as usize];
    if count > 0 {
        // SAFETY: `devices` tem lugar para `count` pedidos e vive até o fim da função.
        let read =
            unsafe { GetRegisteredRawInputDevices(Some(devices.as_mut_ptr()), &mut count, size) };
        if read == u32::MAX {
            return None;
        }
        devices.truncate(read as usize);
    }
    Some(
        devices
            .iter()
            .map(|device| (device.usUsagePage, device.usUsage))
            .filter(|&(page, usage)| page == GENERIC && (usage == MOUSE || usage == KEYBOARD))
            .collect(),
    )
}

/// Desfaz o pedido de teclado e de mouse "crus" que a biblioteca de janela faz ao abrir (o app
/// não usa nenhum dos dois). Com o pedido de pé, o Windows não chama o gancho deste módulo
/// enquanto a janela do Nimbo está em foco. É o que o `listen_device_events(Never)` do winit faz;
/// o eframe não dá acesso a ele, e o pedido vale para o programa inteiro, então dá para desfazer
/// daqui. Chamado uma vez, depois de a janela existir (o winit só pede ao abrir). `true` quando
/// não sobra pedido nenhum.
pub fn release_raw_input() -> bool {
    let size = size_of::<RAWINPUTDEVICE>() as u32;
    for usage in [MOUSE, KEYBOARD] {
        let device = RAWINPUTDEVICE {
            usUsagePage: GENERIC,
            usUsage: usage,
            dwFlags: RIDEV_REMOVE,
            // Para desfazer, o Windows exige que não se diga janela nenhuma.
            hwndTarget: HWND::default(),
        };
        // SAFETY: a lista é local e vive durante a chamada. Um de cada vez: se um deles não
        // estava pedido, o outro é desfeito do mesmo jeito.
        let _ = unsafe { RegisterRawInputDevices(&[device], size) };
    }
    raw_requests().is_some_and(|left| left.is_empty())
}

/// O gancho está posto agora (para o teste que o põe e tira de verdade).
#[cfg(test)]
pub fn hooked() -> bool {
    HOOK.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_some()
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
        let action = ears.key(vk, down, held_now);
        if let (Some(action), Some(tell)) = (action, ears.tell.as_ref()) {
            tell(action);
        }
    }
    // SAFETY: repassa a tecla adiante com os mesmos argumentos que o Windows entregou.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(accelerator: &str, action: Shortcut) -> Heard {
        Heard::new(accelerator, action).expect("atalho")
    }

    fn ears(list: &[Heard]) -> Ears {
        Ears {
            heard: list.to_vec(),
            down: Vec::new(),
            tell: None,
        }
    }

    #[test]
    fn every_key_a_shortcut_accepts_has_a_windows_code() {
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
            ("Alt+Insert", 0x2D, ALT),
            ("Alt+ArrowDown", 0x28, ALT),
            ("Ctrl+NumpadAdd", 0x6B, CTRL),
            ("Ctrl+NumpadDivide", 0x6F, CTRL),
            ("Ctrl+Pause", 0x13, CTRL),
            ("Ctrl+Alt+Shift+F24", 0x87, CTRL | ALT | SHIFT),
        ];
        for (accelerator, vk, mods) in cases {
            let heard = heard(accelerator, Shortcut::Screen);
            assert_eq!((heard.vk, heard.mods), (vk, mods), "{accelerator}");
        }
        // O que não serve de atalho não é escutado: fica recusado em vez de mudo.
        for odd in ["Ctrl+Semicolon", "KeyA", "Ctrl+KeyC", "Super+F9", ""] {
            assert_eq!(Heard::new(odd, Shortcut::Screen), None, "{odd}");
        }
    }

    #[test]
    fn fires_once_per_press_with_exactly_the_chosen_modifiers() {
        let mut ears = ears(&[
            heard("F12", Shortcut::Leave),
            heard("Ctrl+Alt+F9", Shortcut::Screen),
        ]);
        assert_eq!(ears.key(0x7B, true, || Some(0)), Some(Shortcut::Leave));
        // Tecla segurada: o Windows repete "desceu" e a ação não repete.
        assert_eq!(ears.key(0x7B, true, || Some(0)), None);
        assert_eq!(ears.key(0x7B, false, || Some(0)), None);
        assert_eq!(ears.key(0x7B, true, || Some(0)), Some(Shortcut::Leave));
        assert_eq!(ears.key(0x7B, false, || Some(0)), None);
        // Com outro modificador junto não é o atalho; com a tecla Windows, nunca.
        assert_eq!(ears.key(0x7B, true, || Some(CTRL)), None);
        assert_eq!(ears.key(0x7B, false, || Some(CTRL)), None);
        assert_eq!(ears.key(0x7B, true, || None), None);
        assert_eq!(ears.key(0x7B, false, || None), None);
        assert_eq!(
            ears.key(0x78, true, || Some(CTRL | ALT)),
            Some(Shortcut::Screen)
        );
        assert_eq!(ears.key(0x78, false, || Some(0)), None);
        assert_eq!(ears.key(0x78, true, || Some(CTRL)), None);
    }

    #[test]
    fn the_same_key_with_other_modifiers_is_another_shortcut() {
        let mut ears = ears(&[
            heard("F9", Shortcut::Show),
            heard("Ctrl+F9", Shortcut::Leave),
        ]);
        assert_eq!(ears.key(0x78, true, || Some(CTRL)), Some(Shortcut::Leave));
        assert_eq!(ears.key(0x78, false, || Some(CTRL)), None);
        assert_eq!(ears.key(0x78, true, || Some(0)), Some(Shortcut::Show));
        assert_eq!(ears.key(0x78, false, || Some(0)), None);
        assert_eq!(ears.key(0x78, true, || Some(SHIFT)), None);
    }

    #[test]
    fn other_keys_are_not_even_looked_at() {
        let mut ears = ears(&[heard("F12", Shortcut::Leave)]);
        let never =
            || -> Option<u8> { panic!("não é tecla de atalho: nem consulta os modificadores") };
        assert_eq!(ears.key(0x41, true, never), None);
        assert!(ears.down.is_empty());
    }

    /// De verdade no Windows, mas sem janela, sem tecla e sem gancho: o pedido é só deste
    /// programa de teste, que nunca tem o foco, então nada chega a ele e nada muda para os outros
    /// programas.
    #[test]
    fn the_raw_keyboard_and_mouse_the_window_library_asks_for_are_given_back() {
        use windows::Win32::UI::Input::RAWINPUTDEVICE_FLAGS;
        // Como a biblioteca de janela ao abrir: teclado e mouse "crus" pedidos para o programa.
        let ask = |usage| RAWINPUTDEVICE {
            usUsagePage: GENERIC,
            usUsage: usage,
            dwFlags: RAWINPUTDEVICE_FLAGS(0),
            hwndTarget: HWND::default(),
        };
        let size = size_of::<RAWINPUTDEVICE>() as u32;
        // SAFETY: a lista é local e vive durante a chamada.
        unsafe { RegisterRawInputDevices(&[ask(MOUSE), ask(KEYBOARD)], size) }
            .expect("o Windows aceita o pedido");
        let mut asked = raw_requests().expect("o Windows responde");
        asked.sort_unstable();
        assert_eq!(asked, [(GENERIC, MOUSE), (GENERIC, KEYBOARD)]);
        // O app desfaz os dois.
        assert!(release_raw_input());
        assert_eq!(raw_requests(), Some(Vec::new()));
        // Sem pedido nenhum de pé, desfazer de novo não é erro.
        assert!(release_raw_input());
    }
}
