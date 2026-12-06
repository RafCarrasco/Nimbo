//! Atalhos que o app não toma para si (`desktop/rust-app/src/listen.rs` do app oficial): as teclas
//! sozinhas (uma letra, o Num Lock), as combinações que quase todo programa usa, o F12 (reservado
//! ao depurador) e as que outro programa já pegou. Para esses o app só escuta o teclado, e a tecla
//! continua chegando ao programa que está na frente (vale nos dois).
//!
//! A escuta é um gancho de teclado do Windows (`WH_KEYBOARD_LL`) numa thread só dele. Ele existe
//! apenas enquanto há um atalho assim, compara cada tecla com a lista pedida e mais nada: não
//! guarda, não registra em arquivo e não repassa o que foi digitado. Quem pediu só recebe a ação,
//! como nos atalhos registrados.
//!
//! A tecla é reconhecida pela posição física no teclado (o código de varredura), que é o que o
//! atalho guarda (o nome do `KeyboardEvent.code`, como no site): o atalho vale igual no ABNT2 e no
//! americano, e o teclado numérico vale com o Num Lock ligado ou desligado.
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
    GetAsyncKeyState, MAPVK_VK_TO_CHAR, MAPVK_VK_TO_VSC_EX, MAPVK_VSC_TO_VK_EX, MapVirtualKeyW,
    VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::Input::{
    GetRegisteredRawInputDevices, RAWINPUTDEVICE, RIDEV_REMOVE, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, MSG, PM_NOREMOVE,
    PeekMessageW, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL,
    WM_KEYDOWN, WM_QUIT, WM_SYSKEYDOWN,
};
use windows::core::PCWSTR;

use crate::shortcuts::Shortcut;

/// Ctrl, Alt e Shift de um atalho, como bits.
pub const CTRL: u8 = 1;
pub const ALT: u8 = 2;
pub const SHIFT: u8 = 4;

/// Marca das teclas "estendidas" (setas, Num Lock, Enter do teclado numérico): dividem o código de
/// varredura com outra tecla e o Windows avisa qual das duas é.
const EXTENDED: u16 = 0x100;

/// Uma tecla pela posição física no teclado: o código de varredura, com [`EXTENDED`] somado nas
/// estendidas. É a mesma conta que o navegador faz para o `KeyboardEvent.code`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key(u16);

/// Código de varredura das letras, de "KeyA" a "KeyZ".
const LETTERS: [u16; 26] = [
    0x1E, 0x30, 0x2E, 0x20, 0x12, 0x21, 0x22, 0x23, 0x17, 0x24, 0x25, 0x26, 0x32, 0x31, 0x18, 0x19,
    0x10, 0x13, 0x1F, 0x14, 0x16, 0x2F, 0x11, 0x2D, 0x15, 0x2C,
];

/// Código de varredura do teclado numérico, de "Numpad0" a "Numpad9".
const NUMPAD: [u16; 10] = [0x52, 0x4F, 0x50, 0x51, 0x4B, 0x4C, 0x4D, 0x47, 0x48, 0x49];

/// As outras teclas, pelo nome do `KeyboardEvent.code`. Ctrl, Alt, Shift e a tecla Windows ficam de
/// fora: só entram num atalho como modificadores (e a tecla Windows, nem assim).
const NAMED: &[(&str, u16)] = &[
    ("Escape", 0x01),
    ("Minus", 0x0C),
    ("Equal", 0x0D),
    ("Backspace", 0x0E),
    ("Tab", 0x0F),
    ("BracketLeft", 0x1A),
    ("BracketRight", 0x1B),
    ("Enter", 0x1C),
    ("Semicolon", 0x27),
    ("Quote", 0x28),
    ("Backquote", 0x29),
    ("Backslash", 0x2B),
    ("Comma", 0x33),
    ("Period", 0x34),
    ("Slash", 0x35),
    ("NumpadMultiply", 0x37),
    ("Space", 0x39),
    ("CapsLock", 0x3A),
    ("Pause", 0x45),
    ("ScrollLock", 0x46),
    ("NumpadSubtract", 0x4A),
    ("NumpadAdd", 0x4E),
    ("NumpadDecimal", 0x53),
    ("IntlBackslash", 0x56),
    ("NumpadEqual", 0x59),
    // As duas teclas a mais do ABNT2: a barra ao lado do Shift direito e o ponto do teclado numérico.
    ("IntlRo", 0x73),
    ("IntlYen", 0x7D),
    ("NumpadComma", 0x7E),
    ("MediaTrackPrevious", 0x110),
    ("MediaTrackNext", 0x119),
    ("NumpadEnter", 0x11C),
    ("AudioVolumeMute", 0x120),
    ("LaunchApp2", 0x121),
    ("MediaPlayPause", 0x122),
    ("MediaStop", 0x124),
    ("AudioVolumeDown", 0x12E),
    ("AudioVolumeUp", 0x130),
    ("BrowserHome", 0x132),
    ("NumpadDivide", 0x135),
    ("PrintScreen", 0x137),
    ("NumLock", 0x145),
    ("Home", 0x147),
    ("ArrowUp", 0x148),
    ("PageUp", 0x149),
    ("ArrowLeft", 0x14B),
    ("ArrowRight", 0x14D),
    ("End", 0x14F),
    ("ArrowDown", 0x150),
    ("PageDown", 0x151),
    ("Insert", 0x152),
    ("Delete", 0x153),
    ("ContextMenu", 0x15D),
    ("BrowserSearch", 0x165),
    ("BrowserFavorites", 0x166),
    ("BrowserRefresh", 0x167),
    ("BrowserStop", 0x168),
    ("BrowserForward", 0x169),
    ("BrowserBack", 0x16A),
    ("LaunchApp1", 0x16B),
    ("LaunchMail", 0x16C),
    ("MediaSelect", 0x16D),
];

/// Todos os nomes de tecla que um atalho pode guardar.
fn names() -> impl Iterator<Item = String> {
    let letters = (b'A'..=b'Z').map(|letter| format!("Key{}", letter as char));
    let digits = (0..=9).flat_map(|n| [format!("Digit{n}"), format!("Numpad{n}")]);
    let functions = (1..=24).map(|n| format!("F{n}"));
    let named = NAMED.iter().map(|(name, _)| (*name).to_owned());
    letters.chain(digits).chain(functions).chain(named)
}

impl Key {
    /// A tecla de um nome do `KeyboardEvent.code` ("KeyA", "Digit1", "F9", "NumLock").
    pub fn named(code: &str) -> Option<Self> {
        let number = |prefix: &str| {
            let digits = code.strip_prefix(prefix)?;
            // "F09" e "F+9" não são nomes de tecla.
            let plain = !digits.starts_with('0') || digits == "0";
            (plain && digits.bytes().all(|b| b.is_ascii_digit()))
                .then(|| digits.parse::<usize>().ok())
                .flatten()
        };
        if let Some(letter) = code.strip_prefix("Key")
            && let &[letter @ b'A'..=b'Z'] = letter.as_bytes()
        {
            return Some(Key(LETTERS[usize::from(letter - b'A')]));
        }
        if let Some(digit) = number("Digit").filter(|n| *n <= 9) {
            // A fileira vai de 1 a 9 e termina no 0.
            return Some(Key(if digit == 0 {
                0x0B
            } else {
                0x01 + digit as u16
            }));
        }
        if let Some(digit) = number("Numpad").filter(|n| *n <= 9) {
            return Some(Key(NUMPAD[digit]));
        }
        if let Some(n) = number("F") {
            return Some(Key(match n {
                1..=10 => 0x3A + n as u16,
                11 => 0x57,
                12 => 0x58,
                13..=23 => 0x64 + (n as u16 - 13),
                24 => 0x76,
                _ => return None,
            }));
        }
        NAMED
            .iter()
            .find(|(name, _)| *name == code)
            .map(|(_, scan)| Key(*scan))
    }

    /// O nome que o atalho guarda para esta tecla (o caminho de volta de [`Key::named`]). `None`
    /// para tecla que o Nimbo não conhece. Só é usado ao gravar um atalho.
    pub fn code(self) -> Option<String> {
        names().find(|name| Key::named(name) == Some(self))
    }

    /// A tecla de um aviso do Windows (do gancho de teclado ou de uma mensagem à janela): o código
    /// virtual, o de varredura e a marca de estendida.
    pub fn pressed(vk: u32, scan: u32, extended: bool) -> Self {
        // Teclas que o Windows entrega de mais de um jeito (o Pause com Ctrl vira Break, o Print
        // Screen com Alt vira SysRq, o Num Lock e o Pause dividem o código de varredura): nelas
        // vale o código virtual, que não muda.
        match vk {
            0x03 | 0x13 => return Key(0x45),
            0x14 => return Key(0x3A),
            0x2C => return Key(0x137),
            0x90 => return Key(0x145),
            0x91 => return Key(0x46),
            _ => {}
        }
        let scan = scan & 0xFF;
        if scan != 0 {
            return Key(scan as u16 | if extended { EXTENDED } else { 0 });
        }
        // Tecla que chega sem código de varredura (as de mídia de alguns teclados, ou uma mandada
        // por outro programa): o Windows diz qual seria, com 0xE0 na frente quando é estendida.
        // SAFETY: consulta a uma tabela do sistema, sem ponteiros.
        let mapped = unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_VSC_EX) };
        Key((mapped & 0xFF) as u16 | if mapped & 0xFF00 != 0 { EXTENDED } else { 0 })
    }

    /// O código de varredura, sem a marca de estendida.
    pub fn scan(self) -> u16 {
        self.0 & 0xFF
    }

    pub fn extended(self) -> bool {
        self.0 & EXTENDED != 0
    }

    /// O código virtual que o Windows dá a esta tecla no teclado desta pessoa (0 se não há): é o
    /// que o registro de atalhos pede e o que vai numa mensagem de tecla.
    pub fn virtual_key(self) -> u32 {
        // As que [`Key::pressed`] reconhece pelo código virtual: o caminho de volta é fixo.
        match self.0 {
            0x45 => return 0x13,
            0x3A => return 0x14,
            0x137 => return 0x2C,
            0x145 => return 0x90,
            0x46 => return 0x91,
            _ => {}
        }
        let scan = u32::from(self.scan()) | if self.extended() { 0xE000 } else { 0 };
        // SAFETY: consulta a uma tabela do sistema, sem ponteiros.
        unsafe { MapVirtualKeyW(scan, MAPVK_VSC_TO_VK_EX) }
    }

    /// O que a tecla escreve no teclado desta pessoa, sem Shift (para o nome das teclas de
    /// pontuação, que mudam de lugar entre o ABNT2 e o americano). `None` para tecla que não
    /// escreve nada.
    pub fn symbol(self) -> Option<char> {
        let vk = self.virtual_key();
        if vk == 0 {
            return None;
        }
        // O bit mais alto marca tecla de acento (o til, a crase): o caractere vem nos outros.
        // SAFETY: consulta a uma tabela do sistema, sem ponteiros.
        let written = unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_CHAR) } & 0x7FFF_FFFF;
        char::from_u32(written).filter(|symbol| !symbol.is_control() && !symbol.is_whitespace())
    }
}

/// Um atalho escutado: a tecla, os modificadores e a ação.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Heard {
    key: Key,
    mods: u8,
    pub action: Shortcut,
}

impl Heard {
    /// `mods`: Ctrl, Alt e Shift do atalho, nos bits deste módulo.
    pub fn new(key: Key, mods: u8, action: Shortcut) -> Self {
        Heard { key, mods, action }
    }
}

/// Quem recebe a ação de um atalho escutado. Roda na thread do gancho: não pode demorar.
pub type Tell = Box<dyn Fn(Shortcut) + Send>;

struct Ears {
    heard: Vec<Heard>,
    /// Teclas de atalho que estão apertadas: segurar a tecla não repete a ação.
    down: Vec<Key>,
    tell: Option<Tell>,
}

impl Ears {
    /// Uma tecla desceu ou subiu. Devolve a ação a disparar, se houver. `mods` só é consultado
    /// para tecla de atalho, e devolve `None` com a tecla Windows apertada.
    fn key(&mut self, key: Key, down: bool, mods: impl FnOnce() -> Option<u8>) -> Option<Shortcut> {
        if !self.heard.iter().any(|heard| heard.key == key) {
            return None;
        }
        if !down {
            self.down.retain(|held| *held != key);
            return None;
        }
        if self.down.contains(&key) {
            return None;
        }
        self.down.push(key);
        let held = mods()?;
        self.heard
            .iter()
            .find(|heard| heard.key == key && heard.mods == held)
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
        let event = unsafe { *(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let key = Key::pressed(
            event.vkCode,
            event.scanCode,
            event.flags.contains(LLKHF_EXTENDED),
        );
        let message = wparam.0 as u32;
        let down = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
        let mut ears = EARS.lock().unwrap_or_else(PoisonError::into_inner);
        let action = ears.key(key, down, held_now);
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

    fn key(code: &str) -> Key {
        Key::named(code).unwrap_or_else(|| panic!("{code} devia ser tecla"))
    }

    fn heard(code: &str, mods: u8, action: Shortcut) -> Heard {
        Heard::new(key(code), mods, action)
    }

    fn ears(list: &[Heard]) -> Ears {
        Ears {
            heard: list.to_vec(),
            down: Vec::new(),
            tell: None,
        }
    }

    #[test]
    fn every_key_of_the_keyboard_has_its_place() {
        let cases = [
            ("KeyA", 0x1E),
            ("KeyQ", 0x10),
            ("KeyZ", 0x2C),
            ("Digit1", 0x02),
            ("Digit9", 0x0A),
            ("Digit0", 0x0B),
            ("F1", 0x3B),
            ("F10", 0x44),
            ("F11", 0x57),
            ("F12", 0x58),
            ("F13", 0x64),
            ("F24", 0x76),
            ("Numpad0", 0x52),
            ("Numpad5", 0x4C),
            ("Numpad7", 0x47),
            ("NumLock", 0x145),
            ("CapsLock", 0x3A),
            ("ScrollLock", 0x46),
            ("PrintScreen", 0x137),
            ("Pause", 0x45),
            ("Home", 0x147),
            ("ArrowDown", 0x150),
            ("NumpadEnter", 0x11C),
            ("Enter", 0x1C),
            ("NumpadDivide", 0x135),
            ("Slash", 0x35),
            ("Semicolon", 0x27),
            ("IntlRo", 0x73),
            ("NumpadComma", 0x7E),
            ("Space", 0x39),
            ("AudioVolumeUp", 0x130),
        ];
        for (code, scan) in cases {
            assert_eq!(key(code), Key(scan), "{code}");
        }
        // Ctrl, Alt, Shift e a tecla Windows só valem como modificadores; o resto não é tecla.
        for odd in [
            "ControlLeft",
            "ShiftRight",
            "AltLeft",
            "MetaLeft",
            "",
            "Key",
            "Keya",
            "KeyAB",
            "Digit10",
            "Numpad12",
            "F0",
            "F25",
            "F09",
            "Nada",
        ] {
            assert_eq!(Key::named(odd), None, "{odd}");
        }
    }

    #[test]
    fn no_two_names_share_a_key_and_every_key_finds_its_name() {
        let names: Vec<String> = names().collect();
        let mut keys: Vec<(Key, &str)> = names
            .iter()
            .map(|name| (key(name), name.as_str()))
            .collect();
        keys.sort_by_key(|(key, _)| key.0);
        for pair in keys.windows(2) {
            assert_ne!(pair[0].0, pair[1].0, "{} e {}", pair[0].1, pair[1].1);
        }
        // Gravar um atalho faz o caminho de volta: da tecla apertada para o nome guardado.
        for name in &names {
            assert_eq!(key(name).code().as_deref(), Some(name.as_str()));
        }
        // Tecla que o Nimbo não conhece não tem nome (e não vira atalho).
        assert_eq!(Key(0x7F).code(), None);
        assert_eq!(Key::pressed(0x11, 0x1D, false).code(), None);
    }

    #[test]
    fn a_key_press_is_read_by_its_place_on_the_keyboard() {
        // F9 e a letra A: código de varredura simples.
        assert_eq!(Key::pressed(0x78, 0x43, false), key("F9"));
        assert_eq!(Key::pressed(0x41, 0x1E, false), key("KeyA"));
        // O Home e o 7 do teclado numérico dividem o código; a marca de estendida separa os dois,
        // e o 7 continua sendo o 7 com o Num Lock desligado (o Windows o entrega como Home).
        assert_eq!(Key::pressed(0x24, 0x47, true), key("Home"));
        assert_eq!(Key::pressed(0x67, 0x47, false), key("Numpad7"));
        assert_eq!(Key::pressed(0x24, 0x47, false), key("Numpad7"));
        assert_eq!(Key::pressed(0x0D, 0x1C, true), key("NumpadEnter"));
        assert_eq!(Key::pressed(0x0D, 0x1C, false), key("Enter"));
        // Num Lock e Pause dividem o código de varredura: vale o código virtual.
        assert_eq!(Key::pressed(0x90, 0x45, true), key("NumLock"));
        assert_eq!(Key::pressed(0x90, 0x45, false), key("NumLock"));
        assert_eq!(Key::pressed(0x13, 0x45, false), key("Pause"));
        assert_eq!(Key::pressed(0x03, 0x46, true), key("Pause"));
        assert_eq!(Key::pressed(0x2C, 0x54, false), key("PrintScreen"));
        assert_eq!(Key::pressed(0x14, 0x3A, false), key("CapsLock"));
        assert_eq!(Key::pressed(0x91, 0x46, false), key("ScrollLock"));
        // Sem código de varredura (tecla mandada por outro programa): o Windows diz qual seria.
        assert_eq!(Key::pressed(0x78, 0, false), key("F9"));
        assert_eq!(Key::pressed(0x41, 0, false), key("KeyA"));
    }

    #[test]
    fn a_key_goes_back_to_the_code_windows_uses() {
        // As que o Windows entrega de mais de um jeito têm o caminho de volta fixo.
        for (code, vk) in [
            ("NumLock", 0x90),
            ("Pause", 0x13),
            ("PrintScreen", 0x2C),
            ("CapsLock", 0x14),
            ("ScrollLock", 0x91),
        ] {
            assert_eq!(key(code).virtual_key(), vk, "{code}");
        }
        // As outras, pela tabela do Windows: as que não dependem do teclado da pessoa.
        for (code, vk) in [
            ("F9", 0x78),
            ("Tab", 0x09),
            ("Enter", 0x0D),
            ("NumpadEnter", 0x0D),
            ("Space", 0x20),
            ("Home", 0x24),
            ("ArrowUp", 0x26),
            ("Delete", 0x2E),
        ] {
            assert_eq!(key(code).virtual_key(), vk, "{code}");
        }
        assert!(key("Home").extended() && !key("Numpad7").extended());
        assert_eq!(key("Home").scan(), key("Numpad7").scan());
        // A tecla de escrever tem o que mostrar; a de função, não.
        assert!(key("Comma").symbol().is_some());
        assert_eq!(key("F9").symbol(), None);
        assert_eq!(key("Space").symbol(), None);
    }

    #[test]
    fn fires_once_per_press_with_exactly_the_chosen_modifiers() {
        let (f12, f9) = (key("F12"), key("F9"));
        let mut ears = ears(&[
            heard("F12", 0, Shortcut::Leave),
            heard("F9", CTRL | ALT, Shortcut::Screen),
        ]);
        assert_eq!(ears.key(f12, true, || Some(0)), Some(Shortcut::Leave));
        // Tecla segurada: o Windows repete "desceu" e a ação não repete.
        assert_eq!(ears.key(f12, true, || Some(0)), None);
        assert_eq!(ears.key(f12, false, || Some(0)), None);
        assert_eq!(ears.key(f12, true, || Some(0)), Some(Shortcut::Leave));
        assert_eq!(ears.key(f12, false, || Some(0)), None);
        // Com outro modificador junto não é o atalho; com a tecla Windows, nunca.
        assert_eq!(ears.key(f12, true, || Some(CTRL)), None);
        assert_eq!(ears.key(f12, false, || Some(CTRL)), None);
        assert_eq!(ears.key(f12, true, || None), None);
        assert_eq!(ears.key(f12, false, || None), None);
        assert_eq!(
            ears.key(f9, true, || Some(CTRL | ALT)),
            Some(Shortcut::Screen)
        );
        assert_eq!(ears.key(f9, false, || Some(0)), None);
        assert_eq!(ears.key(f9, true, || Some(CTRL)), None);
    }

    #[test]
    fn the_same_key_with_other_modifiers_is_another_shortcut() {
        let f9 = key("F9");
        let mut ears = ears(&[
            heard("F9", 0, Shortcut::Show),
            heard("F9", CTRL, Shortcut::Leave),
        ]);
        assert_eq!(ears.key(f9, true, || Some(CTRL)), Some(Shortcut::Leave));
        assert_eq!(ears.key(f9, false, || Some(CTRL)), None);
        assert_eq!(ears.key(f9, true, || Some(0)), Some(Shortcut::Show));
        assert_eq!(ears.key(f9, false, || Some(0)), None);
        assert_eq!(ears.key(f9, true, || Some(SHIFT)), None);
    }

    #[test]
    fn a_plain_key_is_a_shortcut_only_without_modifiers() {
        let (num, j) = (key("NumLock"), key("KeyJ"));
        let mut ears = ears(&[
            heard("NumLock", 0, Shortcut::Screen),
            heard("KeyJ", SHIFT, Shortcut::Leave),
        ]);
        assert_eq!(ears.key(num, true, || Some(0)), Some(Shortcut::Screen));
        assert_eq!(ears.key(num, false, || Some(0)), None);
        assert_eq!(ears.key(num, true, || Some(SHIFT)), None);
        assert_eq!(ears.key(num, false, || Some(SHIFT)), None);
        // Shift+J é o atalho; o J de uma frase, não.
        assert_eq!(ears.key(j, true, || Some(0)), None);
        assert_eq!(ears.key(j, false, || Some(0)), None);
        assert_eq!(ears.key(j, true, || Some(SHIFT)), Some(Shortcut::Leave));
    }

    #[test]
    fn other_keys_are_not_even_looked_at() {
        let mut ears = ears(&[heard("F12", 0, Shortcut::Leave)]);
        let never =
            || -> Option<u8> { panic!("não é tecla de atalho: nem consulta os modificadores") };
        assert_eq!(ears.key(key("KeyA"), true, never), None);
        assert_eq!(ears.key(key("KeyA"), true, never), None);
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
