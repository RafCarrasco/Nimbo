//! Atalhos globais (`src/lib/shortcuts.ts` do site e `desktop/rust-app/src/shortcuts.rs` do app
//! oficial): teclas que valem com o Nimbo atrás de outro programa, até de um jogo em tela cheia.
//! Aqui ficam as ações, a leitura da combinação e o registro no Windows. Nenhuma ação vem com
//! atalho; a pessoa escolhe em Configurações > Atalhos, e a escolha fica neste aparelho.
//!
//! Qualquer tecla do teclado serve de atalho, sozinha ou com Ctrl, Alt e Shift (app oficial 0.6.4);
//! só a tecla Windows fica de fora. Há dois caminhos para a mesma tecla. No registro do Windows a
//! combinação fica só com o Nimbo e vale até com um programa aberto como administrador na frente: é
//! o caminho das combinações com Ctrl ou Alt e das teclas de função. Na escuta (`listen.rs`) a tecla
//! continua chegando ao programa da frente e vale nos dois: é o caminho das teclas sozinhas (uma
//! letra que o Nimbo tomasse para si não seria mais digitada em lugar nenhum), das combinações que
//! quase todo programa usa e das que o Windows não deixa registrar (o F12, ou uma que outro programa
//! já pegou). Nenhuma combinação é recusada por já ter dono.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use egui::Modifiers;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey,
    UnregisterHotKey,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, MSG, PM_NOREMOVE, PeekMessageW,
    PostThreadMessageW, WM_APP, WM_HOTKEY, WM_QUIT, WM_USER,
};

use crate::listen::{self, ALT, CTRL, Heard, Key, SHIFT};
use crate::typed::Typed;

const INVALID: &str = "Atalho inválido.";
const NO_WINDOWS_KEY: &str = "A tecla Windows não pode fazer parte do atalho.";
const RESERVED: &str = "O Windows fica com Ctrl + Alt + Delete só para ele. Escolha outro.";
const UNKNOWN: &str = "O Nimbo não reconhece essa tecla. Escolha outra.";
const REPEATED: &str = "Essa combinação já é de outra ação.";
const NOT_HEARD: &str = "O Windows não deixou o Nimbo usar esse atalho. Escolha outro.";

/// Teto da pausa depois de gravar um atalho: a tecla pode ser solta em outro programa, e aí o
/// app nunca veria a soltura.
const HOLD_CAP: Duration = Duration::from_secs(4);
/// Quanto tempo a janela que estava na frente na hora do atalho ainda vale.
const FRONT_FOR: Duration = Duration::from_secs(3);
/// Um atalho escutado foi apertado (a thread do gancho avisa a dos atalhos).
const HEARD: u32 = WM_APP + 1;
/// Um toque de teste (`--press`): a janela "da frente" vem junto, em vez da de verdade.
const TEST_PRESS: u32 = WM_APP + 2;
/// Num toque de teste, "a janela da frente é a do próprio Nimbo" (`--front nimbo`).
pub const OWN_WINDOW: isize = -1;

/// Ctrl, Alt e Shift, na ordem em que entram no atalho, e o bit de cada um (`listen`).
const MODIFIERS: [&str; 3] = ["Ctrl", "Alt", "Shift"];
const MODIFIER_BITS: [u8; 3] = [CTRL, ALT, SHIFT];

/// O que um atalho faz. A webcam do site fica de fora: o app nativo ainda não transmite a câmera.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Shortcut {
    Screen,
    Leave,
    Show,
}

impl Shortcut {
    pub const ALL: [Self; 3] = [Self::Screen, Self::Leave, Self::Show];

    /// O nome que o site dá à ação (é o que fica guardado).
    pub fn key(self) -> &'static str {
        match self {
            Self::Screen => "screen",
            Self::Leave => "leave",
            Self::Show => "show",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.key() == key)
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Screen => "Transmitir a tela",
            Self::Leave => "Sair do canal",
            Self::Show => "Mostrar o Nimbo",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Screen => {
                "Começa ou encerra a sua transmissão. Começa pela janela em que você está, sem \
                 sair dela. Com o próprio Nimbo na frente, começa pelo jogo que estiver aberto; \
                 sem jogo aberto, abre a escolha do que mostrar. Com a live no ar, apertar em \
                 outra janela passa a live para ela; na janela transmitida ou no Nimbo, encerra."
            }
            Self::Leave => "Desconecta você do canal em que está.",
            Self::Show => "Traz a janela do Nimbo para a frente.",
        }
    }

    /// O número do atalho no registro do Windows.
    fn id(self) -> i32 {
        match self {
            Self::Screen => 1,
            Self::Leave => 2,
            Self::Show => 3,
        }
    }

    fn from_id(id: i32) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.id() == id)
    }
}

/// "9" de "F9", quando é uma tecla de função (F1 a F24).
fn function_number(code: &str) -> Option<u32> {
    let digits = code.strip_prefix('F')?;
    let number: u32 = digits.parse().ok()?;
    ((1..=24).contains(&number) && number.to_string() == digits).then_some(number)
}

/// O único caractere depois do prefixo ("L" de "KeyL").
fn one_after(code: &str, prefix: &str) -> Option<char> {
    let mut rest = code.strip_prefix(prefix)?.chars();
    let only = rest.next()?;
    rest.next().is_none().then_some(only)
}

/// Um atalho lido: Ctrl, Alt e Shift (os bits de `listen`), a tecla pela posição no teclado (é por
/// ela que a escuta reconhece o atalho) e o nome dela.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Parsed<'a> {
    mods: u8,
    key: Key,
    code: &'a str,
}

/// Lê um atalho guardado ("Ctrl+Shift+KeyL": Ctrl, Alt e Shift nesta ordem, e a tecla pelo nome do
/// `KeyboardEvent.code`, como o site guarda). Qualquer tecla serve; só a tecla Windows fica de
/// fora, e Ctrl, Alt e Shift só entram acompanhando outra tecla.
fn parse(accelerator: &str) -> Result<Parsed<'_>, &'static str> {
    if accelerator.len() > 48 {
        return Err(INVALID);
    }
    let mut parts: Vec<&str> = accelerator.split('+').collect();
    let code = parts.pop().unwrap_or_default();
    if parts
        .iter()
        .any(|part| ["Super", "Win", "Meta", "Cmd"].contains(part))
        || matches!(code, "MetaLeft" | "MetaRight" | "Super" | "Meta")
    {
        return Err(NO_WINDOWS_KEY);
    }
    let order: Option<Vec<usize>> = parts
        .iter()
        .map(|part| MODIFIERS.iter().position(|known| known == part))
        .collect();
    let order = order
        .filter(|order| order.windows(2).all(|pair| pair[0] < pair[1]))
        .ok_or(INVALID)?;
    let key = Key::named(code).ok_or(INVALID)?;
    let mods = order.iter().fold(0, |mods, at| mods | MODIFIER_BITS[*at]);
    if code == "Delete" && mods == CTRL | ALT {
        return Err(RESERVED);
    }
    Ok(Parsed { mods, key, code })
}

/// O código da tecla no registro de atalhos do Windows; `None` para a que ele não conhece (aí o
/// atalho só é escutado). As teclas de sempre têm código fixo; as outras (a pontuação, as de
/// mídia) levam o que o Windows dá à tecla no teclado desta pessoa.
fn virtual_key(code: &str) -> Option<u32> {
    if let Some(letter) = one_after(code, "Key").filter(char::is_ascii_uppercase) {
        return Some(letter as u32);
    }
    if let Some(digit) = one_after(code, "Digit").and_then(|digit| digit.to_digit(10)) {
        return Some(0x30 + digit);
    }
    if let Some(digit) = one_after(code, "Numpad").and_then(|digit| digit.to_digit(10)) {
        return Some(0x60 + digit);
    }
    if let Some(number) = function_number(code) {
        return Some(0x70 + number - 1);
    }
    Some(match code {
        "Pause" => 0x13,
        "Space" => 0x20,
        "PageUp" => 0x21,
        "PageDown" => 0x22,
        "End" => 0x23,
        "Home" => 0x24,
        "ArrowLeft" => 0x25,
        "ArrowUp" => 0x26,
        "ArrowRight" => 0x27,
        "ArrowDown" => 0x28,
        "Insert" => 0x2d,
        "Delete" => 0x2e,
        "NumpadMultiply" => 0x6a,
        "NumpadAdd" => 0x6b,
        "NumpadSubtract" => 0x6d,
        "NumpadDecimal" => 0x6e,
        "NumpadDivide" => 0x6f,
        _ => {
            return Key::named(code)
                .map(Key::virtual_key)
                .filter(|key| *key != 0);
        }
    })
}

/// O que uma tecla de pontuação escreve no teclado americano, para quando o Windows não sabe dizer
/// o que ela escreve no desta pessoa. `None` para tecla que não é de pontuação.
fn us_symbol(code: &str) -> Option<&'static str> {
    Some(match code {
        "Backquote" => "`",
        "Minus" => "-",
        "Equal" => "=",
        "BracketLeft" => "[",
        "BracketRight" => "]",
        "Backslash" | "IntlBackslash" => "\\",
        "Semicolon" => ";",
        "Quote" => "'",
        "Comma" => ",",
        "Period" => ".",
        "Slash" | "IntlRo" => "/",
        "IntlYen" => "¥",
        _ => return None,
    })
}

/// Como a tecla aparece para a pessoa.
fn key_name(code: &str) -> Option<String> {
    let key = Key::named(code)?;
    if let Some(letter) = one_after(code, "Key") {
        return Some(letter.to_string());
    }
    if let Some(digit) = one_after(code, "Digit") {
        return Some(digit.to_string());
    }
    if let Some(digit) = one_after(code, "Numpad").filter(char::is_ascii_digit) {
        return Some(format!("Num {digit}"));
    }
    // Acento, cedilha e pontuação mudam de lugar entre o ABNT2 e o americano: o nome é o que a
    // tecla escreve no teclado desta pessoa.
    if let Some(american) = us_symbol(code) {
        return Some(key.symbol().map_or_else(
            || american.to_owned(),
            |symbol| symbol.to_uppercase().collect(),
        ));
    }
    Some(
        match code {
            "Space" => "Espaço",
            "PageUp" => "Page Up",
            "PageDown" => "Page Down",
            "ArrowUp" => "Seta para cima",
            "ArrowDown" => "Seta para baixo",
            "ArrowLeft" => "Seta para a esquerda",
            "ArrowRight" => "Seta para a direita",
            "CapsLock" => "Caps Lock",
            "NumLock" => "Num Lock",
            "ScrollLock" => "Scroll Lock",
            "PrintScreen" => "Print Screen",
            "ContextMenu" => "Menu",
            "NumpadAdd" => "Num +",
            "NumpadSubtract" => "Num -",
            "NumpadMultiply" => "Num *",
            "NumpadDivide" => "Num /",
            "NumpadEnter" => "Num Enter",
            "NumpadDecimal" => "Num Del",
            // O ponto do teclado numérico do ABNT2 (o americano não tem essa tecla).
            "NumpadComma" => "Num .",
            "NumpadEqual" => "Num =",
            "AudioVolumeMute" => "Mudo",
            "AudioVolumeDown" => "Volume -",
            "AudioVolumeUp" => "Volume +",
            "MediaPlayPause" => "Tocar/Pausar",
            "MediaStop" => "Parar a música",
            "MediaTrackNext" => "Próxima faixa",
            "MediaTrackPrevious" => "Faixa anterior",
            other => other,
        }
        .to_owned(),
    )
}

/// A combinação faz falta nos outros programas? Aí o app nunca fica com ela só para si, só escuta
/// (`shared` em `desktop/rust-app/src/shortcuts.rs`).
fn shared(mods: u8, code: &str) -> bool {
    if function_number(code).is_some() {
        // Ajuda, atualizar e tela cheia, que quase todo programa usa sozinhas, o F12, que o Windows
        // reserva ao depurador, e fechar a janela.
        return (mods == 0 && matches!(code, "F1" | "F5" | "F11" | "F12"))
            || (mods == ALT && code == "F4");
    }
    if mods & (CTRL | ALT) == 0 {
        // Tecla sozinha ou só com Shift: é com ela que se escreve e se joga.
        return true;
    }
    match code {
        // Trocar de janela ou de aba, confirmar, desistir, apagar a palavra, o menu da janela.
        "Tab" | "Enter" | "NumpadEnter" | "Escape" | "Backspace" | "Space" => true,
        // Andar pelo texto e pelo histórico do navegador.
        "ArrowLeft" | "ArrowRight" => mods == CTRL || mods == ALT,
        "ArrowUp" | "ArrowDown" | "Home" | "End" | "Delete" | "Insert" => mods == CTRL,
        // Copiar, colar, desfazer, salvar, abrir, fechar a aba...
        _ => one_after(code, "Key").is_some_and(|letter| {
            "ACFNOPRSTVWXYZ".contains(letter)
                && (mods == CTRL || (mods == CTRL | SHIFT && "ZTN".contains(letter)))
        }),
    }
}

/// `None` quando a combinação serve de atalho ("Ctrl+Shift+KeyL": Ctrl, Alt e Shift nesta ordem, e
/// a tecla); senão, o motivo.
pub fn problem_with(accelerator: &str) -> Option<&'static str> {
    parse(accelerator).err()
}

/// O atalho é uma tecla de escrever sem Ctrl nem Alt (uma letra, um número, a barra de espaço)? O
/// app só escuta essas teclas, então o atalho dispara também no meio de um texto: a tela de atalhos
/// avisa (`firesWhileTyping` do site).
pub fn fires_while_typing(accelerator: &str) -> bool {
    let Ok(Parsed { mods, code, .. }) = parse(accelerator) else {
        return false;
    };
    mods & (CTRL | ALT) == 0
        && (one_after(code, "Key").is_some()
            || one_after(code, "Digit").is_some()
            || one_after(code, "Numpad").is_some_and(|digit| digit.is_ascii_digit())
            || us_symbol(code).is_some()
            || matches!(code, "Space" | "Enter" | "Backspace" | "Tab"))
}

/// "Ctrl+Shift+KeyL" → "Ctrl + Shift + L".
pub fn label(accelerator: &str) -> String {
    let mut parts: Vec<String> = accelerator.split('+').map(str::to_owned).collect();
    if let Some(code) = parts.pop() {
        parts.push(key_name(&code).unwrap_or(code));
    }
    parts.join(" + ")
}

/// Ctrl, Alt e Shift do egui, nos bits de `listen`.
pub fn mods_of(modifiers: Modifiers) -> u8 {
    [modifiers.ctrl, modifiers.alt, modifiers.shift]
        .into_iter()
        .zip(MODIFIER_BITS)
        .fold(0, |mods, (down, bit)| if down { mods | bit } else { mods })
}

/// Os nomes de Ctrl, Alt e Shift que estão em `mods`, na ordem do atalho.
fn held_parts(mods: u8) -> Vec<&'static str> {
    MODIFIER_BITS
        .into_iter()
        .zip(MODIFIERS)
        .filter_map(|(bit, name)| (mods & bit != 0).then_some(name))
        .collect()
}

/// "Ctrl + Shift", enquanto falta a tecla.
pub fn held(modifiers: Modifiers) -> String {
    held_parts(mods_of(modifiers)).join(" + ")
}

/// A tecla do egui com o nome que o atalho guarda. Só o roteiro de teste usa: as teclas de verdade
/// chegam pela mensagem do Windows (`typed.rs`), que conhece todas.
pub fn code_of(key: egui::Key) -> Option<String> {
    use egui::Key as K;
    let named = match key {
        K::Space => "Space",
        K::Escape => "Escape",
        K::Tab => "Tab",
        K::Enter => "Enter",
        K::Backspace => "Backspace",
        K::Insert => "Insert",
        K::Delete => "Delete",
        K::Home => "Home",
        K::End => "End",
        K::PageUp => "PageUp",
        K::PageDown => "PageDown",
        K::ArrowUp => "ArrowUp",
        K::ArrowDown => "ArrowDown",
        K::ArrowLeft => "ArrowLeft",
        K::ArrowRight => "ArrowRight",
        _ => "",
    };
    if !named.is_empty() {
        return Some(named.to_owned());
    }
    let name = key.name();
    if function_number(name).is_some() {
        return Some(name.to_owned());
    }
    let mut letters = name.chars();
    match (letters.next(), letters.next()) {
        (Some(letter), None) if letter.is_ascii_uppercase() => Some(format!("Key{letter}")),
        (Some(digit), None) if digit.is_ascii_digit() => Some(format!("Digit{digit}")),
        _ => None,
    }
}

/// Lê uma tecla apertada enquanto a pessoa grava um atalho: a combinação, ou por que ela não serve.
pub fn read_key(typed: &Typed) -> Result<String, &'static str> {
    if typed.win {
        return Err(NO_WINDOWS_KEY);
    }
    let code = typed.key.code().ok_or(UNKNOWN)?;
    let mut parts = held_parts(typed.mods);
    parts.push(&code);
    let accelerator = parts.join("+");
    match problem_with(&accelerator) {
        Some(problem) => Err(problem),
        None => Ok(accelerator),
    }
}

/// Um atalho acabou de ser gravado e a tecla dele ainda está apertada: os atalhos só voltam a
/// valer quando ela é solta (o `holdShortcutsUntilReleased` do site). A gravação lê a tecla ao
/// apertar; se os atalhos voltassem na hora, o Windows registraria o atalho novo com a tecla no
/// fundo e a repetição do teclado já o dispararia: quem segurasse a combinação meio segundo veria
/// a escolha do que transmitir abrir no meio das configurações. Até soltar, a tecla também não
/// faz mais nada na janela (`typed::Watch::One`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hold {
    key: Key,
    since: Instant,
}

impl Hold {
    pub fn new(key: Key, now: Instant) -> Self {
        Self { key, since: now }
    }

    pub fn key(&self) -> Key {
        self.key
    }

    /// A pausa acabou: a tecla foi solta, a janela perdeu o foco (a tecla pode ser solta em outro
    /// programa) ou passou o teto.
    pub fn over(&self, released: bool, focused: bool, now: Instant) -> bool {
        released || !focused || now.saturating_duration_since(self.since) >= HOLD_CAP
    }

    /// Quanto falta para o teto, para a tela conferir de novo mesmo sem tecla nenhuma chegar.
    pub fn left(&self, now: Instant) -> Duration {
        HOLD_CAP.saturating_sub(now.saturating_duration_since(self.since))
    }
}

/// A combinação do jeito que o Windows registra, quando o Nimbo fica com ela só para si. `None`
/// para a que ele só escuta: a que faz falta nos outros programas e a tecla que o registro não
/// conhece.
fn hot_key(parsed: &Parsed<'_>) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    if shared(parsed.mods, parsed.code) {
        return None;
    }
    let key = virtual_key(parsed.code)?;
    // Tecla segurada não repete o atalho.
    let mut modifiers = MOD_NOREPEAT;
    for (bit, modifier) in [(CTRL, MOD_CONTROL), (ALT, MOD_ALT), (SHIFT, MOD_SHIFT)] {
        if parsed.mods & bit != 0 {
            modifiers |= modifier;
        }
    }
    Some((modifiers, key))
}

type Problems = BTreeMap<Shortcut, &'static str>;
type Wanted = Vec<(Shortcut, String)>;

/// Como ficaram os atalhos pedidos.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// Atalhos que não deu para pôr para valer, com o motivo.
    pub problems: Problems,
    /// Atalhos que o app só escuta: a tecla sozinha, a combinação que quase todo programa usa e a
    /// que o Windows não deixa registrar (o F12, ou uma que outro programa já pegou). A tecla vale
    /// no Nimbo e continua valendo nos outros programas.
    pub shared: BTreeSet<Shortcut>,
}

/// Decide o caminho de cada atalho pedido. `register` tenta o registro no Windows (a combinação
/// fica só com o Nimbo); o que ele recusa, e as teclas que nunca são tomadas, vão para a escuta.
fn plan(
    wanted: &[(Shortcut, String)],
    mut register: impl FnMut(Shortcut, HOT_KEY_MODIFIERS, u32) -> bool,
) -> (Problems, Vec<Heard>) {
    let mut problems = Problems::new();
    let mut heard = Vec::new();
    let mut seen: Vec<(u8, Key)> = Vec::new();
    for (action, accelerator) in wanted {
        let parsed = match parse(accelerator) {
            Ok(parsed) => parsed,
            Err(reason) => {
                problems.insert(*action, reason);
                continue;
            }
        };
        if seen.contains(&(parsed.mods, parsed.key)) {
            problems.insert(*action, REPEATED);
            continue;
        }
        seen.push((parsed.mods, parsed.key));
        let own =
            hot_key(&parsed).is_some_and(|(modifiers, key)| register(*action, modifiers, key));
        if !own {
            // Tecla que o app não toma para si, ou que o Windows não deixou registrar: o app
            // escuta, sem tirá-la de ninguém.
            heard.push(Heard::new(parsed.key, parsed.mods, *action));
        }
    }
    (problems, heard)
}

/// A janela que está na frente agora e o processo dela.
fn front_now() -> (isize, u32) {
    // SAFETY: consulta sem estado; devolve zero sem janela na frente.
    let window = unsafe { GetForegroundWindow() };
    (window.0 as isize, process_of(window.0 as isize))
}

/// A janela "da frente" de um toque de teste e o processo dela: a que o teste indicou, ou a do
/// próprio Nimbo (`OWN_WINDOW`).
fn test_front(window: isize) -> (isize, u32) {
    if window == OWN_WINDOW {
        (window, std::process::id())
    } else {
        (window, process_of(window))
    }
}

/// O processo de uma janela (0 para janela que não existe).
fn process_of(window: isize) -> u32 {
    let mut pid = 0u32;
    if window != 0 {
        // SAFETY: `pid` é uma variável local válida durante a chamada; uma janela que já fechou
        // só deixa zero.
        unsafe { GetWindowThreadProcessId(HWND(window as *mut _), Some(&mut pid)) };
    }
    pid
}

/// Um toque de atalho: a ação e a janela que estava na frente naquela hora.
#[derive(Clone, Copy, Debug)]
pub struct Press {
    pub action: Shortcut,
    /// A janela e o processo dela (zeros sem janela na frente).
    front: (isize, u32),
    at: Instant,
}

impl Press {
    /// A janela em que a pessoa estava ao apertar, para "transmitir a janela da frente". `None`
    /// sem janela nenhuma na frente, ou se o toque já ficou velho (aí a pessoa pode estar em
    /// outro lugar: melhor perguntar o que transmitir).
    pub fn front(&self) -> Option<(isize, u32)> {
        (self.front.0 != 0 && self.at.elapsed() < FRONT_FOR).then_some(self.front)
    }

    /// O próprio Nimbo estava na frente ao apertar.
    pub fn own(&self) -> bool {
        self.front.1 == std::process::id()
    }
}

/// Por que o atalho de transmitir abriu a escolha em vez de começar direto, para um aviso na tela
/// (`whyPicker` em `src/lib/shortcuts.ts`). Quem aperta o atalho espera a live, não uma lista:
/// sem o motivo, parece defeito. `own`: o Nimbo estava na frente no toque; `games`: quantos jogos
/// diferentes estavam abertos (com um só a escolha nem abre).
pub fn why_picker(own: bool, games: usize) -> &'static str {
    match (own, games) {
        (false, _) => "O atalho não achou o que transmitir na janela em foco. Escolha aqui.",
        (true, 0) => "Atalho com o Nimbo em foco e nenhum jogo aberto: escolha o que transmitir.",
        (true, _) => {
            "Atalho com o Nimbo em foco e mais de um jogo aberto: escolha o que transmitir."
        }
    }
}

/// O registro dos atalhos no Windows. Eles pertencem a uma thread própria, que só espera as
/// mensagens do sistema: cada toque volta por `pressed()`.
pub struct Hotkeys {
    /// A thread que registra e recebe os atalhos (`None`: não deu para criar).
    thread: Option<u32>,
    orders: Sender<Wanted>,
    presses: Receiver<Press>,
    /// O que não deu para pôr para valer e o que ficou só escutado.
    state: Arc<Mutex<State>>,
    /// O que está pedido agora, para não registrar de novo a cada quadro.
    current: BTreeMap<Shortcut, String>,
}

impl Hotkeys {
    /// `repaint`: acorda a tela quando um atalho é apertado ou o registro muda. `test`: janela de
    /// teste. Nela o gancho de teclado nunca é posto: ele leria o teclado de quem usa o computador,
    /// e agora qualquer tecla pode ser atalho. O atalho só escutado aparece como tal e só dispara
    /// por `--press`.
    pub fn start(repaint: egui::Context, test: bool) -> Self {
        let (orders, inbox) = channel::<Wanted>();
        let (pressed, presses) = channel();
        let (ready, started) = channel();
        let state = Arc::new(Mutex::new(State::default()));
        let shared = state.clone();
        std::thread::spawn(move || {
            let mut message = MSG::default();
            // SAFETY: `message` vive até o fim da thread; as funções só leem a fila de mensagens
            // desta thread e registram atalhos em nome dela (sem janela).
            unsafe {
                // Cria a fila de mensagens antes de dizer que a thread existe.
                let _ = PeekMessageW(&mut message, None, WM_USER, WM_USER, PM_NOREMOVE);
                let thread = GetCurrentThreadId();
                let _ = ready.send(thread);
                let mut registered: Vec<i32> = Vec::new();
                while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                    match message.message {
                        // O toque chega aqui pelos dois caminhos: o Windows entrega o atalho
                        // registrado, e a thread do gancho avisa do escutado. A janela da
                        // frente é anotada na hora, antes de qualquer coisa mudar de lugar.
                        WM_HOTKEY | HEARD | TEST_PRESS => {
                            let id = i32::try_from(message.wParam.0).unwrap_or(0);
                            if let Some(action) = Shortcut::from_id(id) {
                                let front = if message.message == TEST_PRESS {
                                    // Nos testes a janela vem no pedido: a de verdade é de
                                    // quem está usando o computador e nunca é consultada.
                                    test_front(message.lParam.0)
                                } else {
                                    front_now()
                                };
                                let _ = pressed.send(Press {
                                    action,
                                    front,
                                    at: Instant::now(),
                                });
                                repaint.request_repaint();
                            }
                        }
                        WM_APP => {
                            // Só o último pedido interessa.
                            let Some(wanted) = inbox.try_iter().last() else {
                                continue;
                            };
                            for id in registered.drain(..) {
                                let _ = UnregisterHotKey(None, id);
                            }
                            let (mut problems, heard) = plan(&wanted, |action, modifiers, key| {
                                let done =
                                    RegisterHotKey(None, action.id(), modifiers, key).is_ok();
                                if done {
                                    registered.push(action.id());
                                }
                                done
                            });
                            let mut only_heard: BTreeSet<Shortcut> =
                                heard.iter().map(|key| key.action).collect();
                            // Roda na thread do gancho de teclado: só põe o aviso na fila desta
                            // thread, para a tecla voltar ao Windows sem esperar ninguém.
                            let tell = Box::new(move |action: Shortcut| {
                                let _ = PostThreadMessageW(
                                    thread,
                                    HEARD,
                                    WPARAM(action.id() as usize),
                                    LPARAM(0),
                                );
                            });
                            if !test && !listen::set(heard, tell) {
                                for action in std::mem::take(&mut only_heard) {
                                    problems.insert(action, NOT_HEARD);
                                }
                            }
                            *shared.lock().unwrap_or_else(PoisonError::into_inner) = State {
                                problems,
                                shared: only_heard,
                            };
                            repaint.request_repaint();
                        }
                        _ => {}
                    }
                }
                for id in registered {
                    let _ = UnregisterHotKey(None, id);
                }
                // O gancho só existe enquanto há o que escutar.
                listen::set(Vec::new(), Box::new(|_| {}));
            }
        });
        Self {
            thread: started.recv_timeout(Duration::from_secs(2)).ok(),
            orders,
            presses,
            state,
            current: BTreeMap::new(),
        }
    }

    fn post(&self, message: u32, value: usize, extra: isize) {
        if let Some(thread) = self.thread {
            // SAFETY: só entrega uma mensagem à fila da thread dos atalhos.
            let _ = unsafe { PostThreadMessageW(thread, message, WPARAM(value), LPARAM(extra)) };
        }
    }

    /// Troca todos os atalhos pelos pedidos (ação → "Ctrl+Shift+F9"). Vazio solta todas as teclas.
    pub fn set(&mut self, wanted: &BTreeMap<Shortcut, String>) {
        if *wanted == self.current {
            return;
        }
        self.current = wanted.clone();
        let list = wanted
            .iter()
            .map(|(action, accelerator)| (*action, accelerator.clone()))
            .collect();
        let _ = self.orders.send(list);
        self.post(WM_APP, 0, 0);
    }

    /// Um atalho apertado desde a última pergunta.
    pub fn pressed(&self) -> Option<Press> {
        self.presses.try_recv().ok()
    }

    pub fn state(&self) -> State {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Para os testes sem mão humana (`--press`): entrega o toque à thread dos atalhos como o
    /// Windows entregaria, sem mexer no teclado de quem está usando o computador. `front` é a
    /// janela que o teste diz estar na frente (0: nenhuma); a de verdade não é consultada.
    pub fn press_for_test(&self, action: Shortcut, front: isize) {
        self.post(TEST_PRESS, action.id() as usize, front);
    }
}

impl Drop for Hotkeys {
    fn drop(&mut self) {
        // A thread solta as teclas, tira o gancho e termina.
        self.post(WM_QUIT, 0, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: &str) -> Key {
        Key::named(code).unwrap_or_else(|| panic!("{code} devia ser tecla"))
    }

    /// O atalho no registro do Windows, se o Nimbo fica com ele só para si.
    fn hot(accelerator: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
        hot_key(&parse(accelerator).unwrap_or_else(|why| panic!("{accelerator}: {why}")))
    }

    #[test]
    fn any_key_of_the_keyboard_can_be_a_shortcut() {
        for good in [
            "Ctrl+Shift+KeyL",
            "Alt+F9",
            "Ctrl+Alt+Digit1",
            "F13",
            "Shift+F10",
            "Ctrl+Numpad5",
            "Alt+PageUp",
            "Ctrl+Alt+Shift+F24",
            // Sozinhas, e as que antes ficavam de fora.
            "KeyA",
            "Shift+KeyA",
            "Space",
            "NumLock",
            "CapsLock",
            "ScrollLock",
            "PrintScreen",
            "Tab",
            "Enter",
            "NumpadEnter",
            "NumpadDecimal",
            "Semicolon",
            "IntlRo",
            "Ctrl+KeyC",
            "Alt+F4",
            "Ctrl+Alt+Shift+Backquote",
            "AudioVolumeUp",
        ] {
            assert_eq!(problem_with(good), None, "{good}");
        }
    }

    #[test]
    fn refuses_the_windows_key_modifiers_alone_and_nonsense() {
        for windows in ["Super+F9", "Ctrl+Super+KeyL", "MetaLeft", "Ctrl+MetaRight"] {
            assert_eq!(problem_with(windows), Some(NO_WINDOWS_KEY), "{windows}");
        }
        assert_eq!(problem_with("Ctrl+Alt+Delete"), Some(RESERVED));
        assert_eq!(problem_with("Ctrl+Shift+Delete"), None);
        for bad in [
            "",
            "Ctrl",
            "Ctrl+",
            "Ctrl+Shift",
            "ControlLeft",
            "ShiftRight",
            "Ctrl+KeyA+KeyB",
            "Ctrl+Nada",
            "Shift+Ctrl+KeyL",
            "Ctrl+Ctrl+KeyL",
            "Ctrl+Keyl",
            "ctrl+KeyA",
            "F0",
            "F25",
            "F09",
            &"F1+".repeat(20),
        ] {
            assert_eq!(problem_with(bad), Some(INVALID), "{bad}");
        }
    }

    #[test]
    fn keys_other_programs_need_are_only_listened_to() {
        for listened in [
            // Teclas de função que quase todo programa usa sozinhas.
            "F1",
            "F5",
            "F11",
            "F12",
            // Teclas sozinhas ou só com Shift.
            "KeyA",
            "Shift+KeyA",
            "Digit1",
            "Space",
            "NumLock",
            "CapsLock",
            "Numpad5",
            "Insert",
            "Semicolon",
            // Combinações que quase todo programa usa.
            "Ctrl+KeyC",
            "Ctrl+KeyV",
            "Ctrl+Shift+KeyT",
            "Alt+F4",
            "Alt+Tab",
            "Ctrl+Tab",
            "Alt+Enter",
            "Alt+ArrowLeft",
            "Ctrl+Home",
            "IntlRo",
        ] {
            assert_eq!(hot(listened), None, "{listened}");
        }
        // Com Ctrl ou Alt, ou outra tecla de função: o Nimbo tenta ficar com a combinação.
        for own in [
            "Ctrl+F12",
            "Shift+F5",
            "F9",
            "F2",
            "Alt+F1",
            "Ctrl+Shift+KeyL",
            "Ctrl+Alt+F9",
            "Ctrl+KeyK",
            "Ctrl+Shift+KeyC",
            "Alt+PageUp",
            "Ctrl+Numpad5",
            "Ctrl+NumLock",
            "Alt+Semicolon",
        ] {
            assert!(hot(own).is_some(), "{own}");
        }
    }

    #[test]
    fn a_typing_key_alone_is_said_to_fire_while_typing() {
        for typing in [
            "KeyA",
            "Shift+KeyA",
            "Digit1",
            "Numpad5",
            "Space",
            "Enter",
            "Semicolon",
        ] {
            assert!(fires_while_typing(typing), "{typing}");
        }
        for other in [
            "Ctrl+KeyA",
            "Alt+Space",
            "F9",
            "NumLock",
            "NumpadAdd",
            "Insert",
            "Nada",
        ] {
            assert!(!fires_while_typing(other), "{other}");
        }
    }

    /// Nenhuma combinação é recusada por já ter dono: o que o Windows não registra é escutado.
    #[test]
    fn a_key_windows_refuses_is_listened_to_instead() {
        let wanted = vec![
            (Shortcut::Screen, "Ctrl+Alt+F9".to_owned()),
            (Shortcut::Leave, "F12".to_owned()),
            (Shortcut::Show, "Alt+F10".to_owned()),
        ];
        // Outro programa já registrou Alt+F10; o resto o Windows aceita.
        let mut asked = Vec::new();
        let (problems, heard) = plan(&wanted, |action, _, key| {
            asked.push(action);
            key != 0x79
        });
        // O F12 sozinho nem é pedido ao Windows.
        assert_eq!(asked, [Shortcut::Screen, Shortcut::Show]);
        assert!(problems.is_empty());
        assert_eq!(
            heard,
            [
                Heard::new(key("F12"), 0, Shortcut::Leave),
                Heard::new(key("F10"), ALT, Shortcut::Show),
            ]
        );

        // Tudo registrado: nada a escutar, o gancho nem é posto.
        let (problems, heard) = plan(&wanted[..1], |_, _, _| true);
        assert!(problems.is_empty() && heard.is_empty());
    }

    /// A tecla sozinha e a combinação que todo programa usa nem são pedidas ao Windows: uma letra
    /// tomada pelo Nimbo não seria mais digitada em lugar nenhum.
    #[test]
    fn a_plain_key_is_never_taken_from_the_other_programs() {
        let wanted = vec![
            (Shortcut::Screen, "NumLock".to_owned()),
            (Shortcut::Leave, "Shift+KeyJ".to_owned()),
            (Shortcut::Show, "Ctrl+KeyC".to_owned()),
        ];
        let (problems, heard) = plan(&wanted, |_, _, _| -> bool {
            panic!("essas teclas nunca são registradas")
        });
        assert!(problems.is_empty());
        assert_eq!(
            heard,
            [
                Heard::new(key("NumLock"), 0, Shortcut::Screen),
                Heard::new(key("KeyJ"), SHIFT, Shortcut::Leave),
                Heard::new(key("KeyC"), CTRL, Shortcut::Show),
            ]
        );
    }

    #[test]
    fn a_repeated_or_invalid_combination_is_refused_with_the_reason() {
        let wanted = vec![
            (Shortcut::Screen, "Alt+F9".to_owned()),
            (Shortcut::Leave, "Alt+F9".to_owned()),
            (Shortcut::Show, "Ctrl+Super+KeyC".to_owned()),
        ];
        let mut asked = Vec::new();
        let (problems, heard) = plan(&wanted, |action, _, _| {
            asked.push(action);
            true
        });
        assert_eq!(asked, [Shortcut::Screen]);
        assert!(heard.is_empty());
        assert_eq!(
            problems,
            Problems::from([
                (Shortcut::Leave, REPEATED),
                (Shortcut::Show, NO_WINDOWS_KEY)
            ])
        );
    }

    /// Põe para valer um atalho que só pode ser escutado (o F12), entrega um toque de teste e
    /// solta tudo. Instala por um instante o gancho de teclado de verdade, sem apertar tecla
    /// nenhuma e sem abrir janela; por isso só roda a pedido, com o computador sossegado:
    /// `cargo test --release -- --ignored hook`.
    #[test]
    #[ignore = "instala o gancho de teclado do Windows por um instante"]
    fn the_hook_goes_in_and_out_and_a_test_press_arrives() {
        fn soon(mut pass: impl FnMut() -> bool) -> bool {
            for _ in 0..300 {
                if pass() {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            false
        }
        let mut hotkeys = Hotkeys::start(egui::Context::default(), false);
        hotkeys.set(&BTreeMap::from([(Shortcut::Leave, "F12".to_owned())]));
        assert!(soon(listen::hooked), "{:?}", hotkeys.state());
        assert!(soon(|| hotkeys.state().shared.contains(&Shortcut::Leave)));
        assert!(hotkeys.state().problems.is_empty());
        hotkeys.press_for_test(Shortcut::Leave, 0);
        let mut press = None;
        assert!(soon(|| {
            press = hotkeys.pressed();
            press.is_some()
        }));
        let press = press.expect("toque");
        assert_eq!(press.action, Shortcut::Leave);
        assert_eq!(press.front(), None);
        // Sem atalho escutado, o gancho sai.
        hotkeys.set(&BTreeMap::new());
        assert!(soon(|| !listen::hooked()));
        assert!(hotkeys.state().shared.is_empty());
    }

    #[test]
    fn the_front_window_of_a_press_is_good_for_a_few_seconds() {
        let press = |front, age| Press {
            action: Shortcut::Screen,
            front,
            at: Instant::now() - age,
        };
        assert_eq!(press((10, 100), Duration::ZERO).front(), Some((10, 100)));
        // Sem janela na frente (a área de trabalho), ou toque velho: nada.
        assert_eq!(press((0, 0), Duration::ZERO).front(), None);
        assert_eq!(press((10, 100), FRONT_FOR).front(), None);
        assert_eq!(process_of(0), 0);
        // O próprio Nimbo na frente: a janela vale (não é ela que vai ao ar, mas diz onde a pessoa
        // estava), também no toque de teste que pede "a do Nimbo".
        let own = std::process::id();
        assert!(press((10, own), Duration::ZERO).own());
        assert!(!press((10, 100), Duration::ZERO).own());
        assert!(!press((0, 0), Duration::ZERO).own());
        assert_eq!(test_front(OWN_WINDOW), (OWN_WINDOW, own));
        assert_eq!(test_front(0), (0, 0));
        assert!(
            press(test_front(OWN_WINDOW), Duration::ZERO)
                .front()
                .is_some()
        );
    }

    #[test]
    fn the_picker_says_why_it_opened() {
        // Os dois textos do site; com mais de um jogo aberto o nativo sabe dizer.
        let other = "O atalho não achou o que transmitir na janela em foco. Escolha aqui.";
        assert_eq!(why_picker(false, 0), other);
        assert_eq!(why_picker(false, 2), other);
        assert_eq!(
            why_picker(true, 0),
            "Atalho com o Nimbo em foco e nenhum jogo aberto: escolha o que transmitir."
        );
        assert_eq!(
            why_picker(true, 2),
            "Atalho com o Nimbo em foco e mais de um jogo aberto: escolha o que transmitir."
        );
    }

    #[test]
    fn keys_reach_windows_with_the_right_codes() {
        let (modifiers, key) = hot("Ctrl+Shift+KeyL").expect("atalho");
        assert_eq!(modifiers, MOD_NOREPEAT | MOD_CONTROL | MOD_SHIFT);
        assert_eq!(key, 0x4c);
        let code = |accelerator| hot(accelerator).map(|(_, key)| key);
        assert_eq!(code("Alt+F9"), Some(0x78));
        assert_eq!(code("F24"), Some(0x87));
        assert_eq!(code("Ctrl+Digit0"), Some(0x30));
        assert_eq!(code("Ctrl+Numpad9"), Some(0x69));
        // As que antes ficavam de fora.
        assert_eq!(code("Ctrl+NumLock"), Some(0x90));
        assert_eq!(code("Ctrl+NumpadDecimal"), Some(0x6e));
        assert_eq!(code("Alt+PrintScreen"), Some(0x2c));
        assert_eq!(code("Ctrl+Alt+CapsLock"), Some(0x14));
    }

    #[test]
    fn a_pressed_key_becomes_the_stored_combination() {
        let typed = |code: &str, mods: u8| Typed {
            key: key(code),
            down: true,
            mods,
            win: false,
        };
        assert_eq!(
            read_key(&typed("KeyL", CTRL | SHIFT)),
            Ok("Ctrl+Shift+KeyL".to_owned())
        );
        assert_eq!(read_key(&typed("F9", 0)), Ok("F9".to_owned()));
        assert_eq!(
            read_key(&typed("ArrowUp", ALT | SHIFT)),
            Ok("Alt+Shift+ArrowUp".to_owned())
        );
        assert_eq!(read_key(&typed("Digit7", ALT)), Ok("Alt+Digit7".to_owned()));
        // Sozinhas, e as que antes ficavam de fora.
        assert_eq!(read_key(&typed("KeyL", 0)), Ok("KeyL".to_owned()));
        assert_eq!(read_key(&typed("NumLock", 0)), Ok("NumLock".to_owned()));
        assert_eq!(
            read_key(&typed("Numpad5", SHIFT)),
            Ok("Shift+Numpad5".to_owned())
        );
        assert_eq!(read_key(&typed("KeyC", CTRL)), Ok("Ctrl+KeyC".to_owned()));
        assert_eq!(read_key(&typed("Comma", CTRL)), Ok("Ctrl+Comma".to_owned()));
        // A tecla Windows, o que é só do Windows e a tecla que o Nimbo não conhece.
        let windows = Typed {
            win: true,
            ..typed("F9", 0)
        };
        assert_eq!(read_key(&windows), Err(NO_WINDOWS_KEY));
        assert_eq!(read_key(&typed("Delete", CTRL | ALT)), Err(RESERVED));
        let strange = Typed {
            key: Key::pressed(0xFF, 0x7F, false),
            ..typed("F9", 0)
        };
        assert_eq!(read_key(&strange), Err(UNKNOWN));
    }

    #[test]
    fn keys_are_shown_by_name() {
        let ctrl_shift = Modifiers::CTRL | Modifiers::SHIFT;
        assert_eq!(mods_of(ctrl_shift), CTRL | SHIFT);
        assert_eq!(held(ctrl_shift), "Ctrl + Shift");
        assert_eq!(label("Ctrl+Shift+KeyL"), "Ctrl + Shift + L");
        assert_eq!(label("Alt+PageUp"), "Alt + Page Up");
        assert_eq!(label("Ctrl+Numpad5"), "Ctrl + Num 5");
        assert_eq!(label("NumLock"), "Num Lock");
        assert_eq!(label("Shift+PrintScreen"), "Shift + Print Screen");
        assert_eq!(label("Ctrl+NumpadDecimal"), "Ctrl + Num Del");
        assert_eq!(label("AudioVolumeUp"), "Volume +");
        // Tecla sem nome próprio: o do código.
        assert_eq!(label("BrowserBack"), "BrowserBack");
        // Pontuação: o que a tecla escreve no teclado de quem roda o teste, nunca vazio.
        assert!(!label("Semicolon").is_empty());
        assert_eq!(us_symbol("Semicolon"), Some(";"));
        assert_eq!(us_symbol("IntlRo"), Some("/"));
        assert_eq!(us_symbol("KeyA"), None);
        // O roteiro de teste fala as teclas pelo nome do egui.
        assert_eq!(code_of(egui::Key::L).as_deref(), Some("KeyL"));
        assert_eq!(code_of(egui::Key::F9).as_deref(), Some("F9"));
        assert_eq!(code_of(egui::Key::Num7).as_deref(), Some("Digit7"));
        assert_eq!(code_of(egui::Key::Escape).as_deref(), Some("Escape"));
        assert_eq!(code_of(egui::Key::Comma), None);
    }

    #[test]
    fn a_recorded_shortcut_waits_for_its_key_to_be_released() {
        let start = Instant::now();
        let hold = Hold::new(key("F9"), start);
        let after = |ms| start + Duration::from_millis(ms);
        // Tecla ainda no fundo, janela em foco: os atalhos continuam em pausa, mesmo depois de a
        // repetição do teclado ter começado (250 a 500 ms).
        assert!(!hold.over(false, true, start));
        assert!(!hold.over(false, true, after(1_500)));
        assert!(!hold.over(false, true, after(3_999)));
        // Soltou: voltam a valer.
        assert!(hold.over(true, true, after(80)));
        // A janela perdeu o foco: a tecla pode ser solta em outro programa.
        assert!(hold.over(false, false, after(80)));
        // Teto de 4 s.
        assert!(hold.over(false, true, after(4_000)));
        assert_eq!(hold.left(after(1_000)), Duration::from_secs(3));
        assert_eq!(hold.left(after(9_000)), Duration::ZERO);
    }

    #[test]
    fn actions_keep_the_names_the_site_uses() {
        for action in Shortcut::ALL {
            assert_eq!(Shortcut::from_key(action.key()), Some(action));
            assert_eq!(Shortcut::from_id(action.id()), Some(action));
        }
        assert_eq!(Shortcut::from_key("camera"), None);
    }
}
