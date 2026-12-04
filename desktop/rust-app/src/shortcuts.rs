//! Atalhos globais: teclas que valem com o Nimbo atrás de outro programa (um jogo em tela cheia).
//! A página diz quais quer (`shortcuts_set`), o Windows registra, e cada toque volta para ela por
//! um canal. Quem decide o que cada atalho faz é a página; aqui só passam teclas que não
//! atrapalham digitar. Também mora aqui o tempo sem tocar no computador (`idle_seconds`), que a
//! página usa para o "ausente automático".

use std::collections::BTreeMap;
use std::str::FromStr;
use std::sync::{Mutex, PoisonError};

use serde::Serialize;
use tauri::ipc::Channel;
use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Manager, Wry};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

use crate::bridge::{FromApp, Reply};

/// A página tem poucas ações; mais que isto é pedido estranho.
const MAX_BINDINGS: usize = 12;

const INVALID: &str = "Atalho inválido.";
const NO_WINDOWS_KEY: &str = "A tecla Windows não pode fazer parte do atalho.";
const NEEDS_MODIFIER: &str =
    "Use Ctrl ou Alt junto com a tecla, ou uma tecla de função (F1 a F24).";
const TAKEN: &str = "Esse atalho já está em uso por outro programa ou pelo Windows.";

/// Um toque de atalho, do jeito que a página recebe.
#[derive(Clone, Serialize)]
pub struct Pressed {
    action: String,
}

/// Para onde vão os toques: o canal da última página que pediu atalhos.
#[derive(Default)]
pub struct Shortcuts {
    watcher: Mutex<Option<Channel<Pressed>>>,
}

/// Só o registro de teclas no Windows; os comandos do plugin não são liberados para a página.
pub fn plugin() -> TauriPlugin<Wry> {
    tauri_plugin_global_shortcut::Builder::new().build()
}

/// Lê "Ctrl+Shift+F9" (nomes de tecla do `KeyboardEvent.code`) e recusa o que atrapalharia o uso
/// do computador: tecla comum sem Ctrl nem Alt viraria atalho no meio de uma frase.
fn parse(accelerator: &str) -> Result<Shortcut, &'static str> {
    if accelerator.len() > 48 {
        return Err(INVALID);
    }
    let shortcut = Shortcut::from_str(accelerator).map_err(|_| INVALID)?;
    if shortcut.mods.contains(Modifiers::SUPER) {
        return Err(NO_WINDOWS_KEY);
    }
    if !function_key(shortcut.key)
        && !shortcut
            .mods
            .intersects(Modifiers::CONTROL | Modifiers::ALT)
    {
        return Err(NEEDS_MODIFIER);
    }
    Ok(shortcut)
}

fn function_key(key: Code) -> bool {
    use Code::*;
    matches!(
        key,
        F1 | F2
            | F3
            | F4
            | F5
            | F6
            | F7
            | F8
            | F9
            | F10
            | F11
            | F12
            | F13
            | F14
            | F15
            | F16
            | F17
            | F18
            | F19
            | F20
            | F21
            | F22
            | F23
            | F24
    )
}

/// Nome de ação que a página manda: letras minúsculas, curto.
fn valid_action(action: &str) -> bool {
    (1..=24).contains(&action.len()) && action.bytes().all(|b| b.is_ascii_lowercase())
}

/// Troca todos os atalhos pelos pedidos. Devolve, por ação, `null` (registrado) ou o motivo de não
/// ter dado. Os que deram certo valem mesmo se outro falhou.
#[tauri::command]
pub async fn shortcuts_set(
    _caller: FromApp,
    app: AppHandle,
    bindings: BTreeMap<String, String>,
    events: Channel<Pressed>,
) -> Reply<BTreeMap<String, Option<String>>> {
    if bindings.len() > MAX_BINDINGS || !bindings.keys().all(|action| valid_action(action)) {
        return Reply::error("Atalhos inválidos.");
    }
    let registry = app.global_shortcut();
    if let Err(e) = registry.unregister_all() {
        return Reply::error(format!("Não deu para trocar os atalhos: {e}"));
    }
    *app.state::<Shortcuts>()
        .watcher
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = Some(events);
    let mut outcome = BTreeMap::new();
    for (action, accelerator) in bindings {
        let problem = match parse(&accelerator) {
            Err(reason) => Some(reason.to_string()),
            Ok(shortcut) => {
                let name = action.clone();
                registry
                    .on_shortcut(shortcut, move |app, _shortcut, event| {
                        if event.state == ShortcutState::Pressed {
                            pressed(app, &name);
                        }
                    })
                    .err()
                    .map(|_| TAKEN.to_string())
            }
        };
        outcome.insert(action, problem);
    }
    Reply::ok(outcome)
}

fn pressed(app: &AppHandle, action: &str) {
    let shortcuts = app.state::<Shortcuts>();
    let watcher = shortcuts
        .watcher
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(channel) = watcher.as_ref() {
        // Página recarregando: o canal antigo some e o toque se perde; ela pede os atalhos de novo.
        let _ = channel.send(Pressed {
            action: action.to_string(),
        });
    }
}

/// Traz a janela do Nimbo para a frente (a página pede quando o atalho precisa de uma escolha na
/// tela, como o que transmitir).
#[tauri::command]
pub async fn focus_window(_caller: FromApp, app: AppHandle) -> Reply<()> {
    crate::focus_main(&app);
    Reply::done()
}

/// Segundos desde o último toque no teclado ou no mouse, em qualquer programa.
#[tauri::command]
pub async fn idle_seconds(_caller: FromApp) -> Reply<u64> {
    Reply::ok(idle_seconds_now())
}

fn idle_seconds_now() -> u64 {
    let mut last = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: `last` é uma estrutura válida, com o tamanho preenchido, e vive até a chamada voltar.
    if !unsafe { GetLastInputInfo(&mut last) }.as_bool() {
        return 0;
    }
    // SAFETY: função sem argumentos nem estado; só lê o relógio do sistema.
    let now = unsafe { GetTickCount() };
    // Os dois contadores dão a volta juntos (a cada ~49 dias): a diferença continua certa.
    u64::from(now.wrapping_sub(last.dwTime) / 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_combinations_that_do_not_get_in_the_way_of_typing() {
        for good in [
            "Ctrl+Shift+KeyL",
            "Alt+F9",
            "Ctrl+Alt+Digit1",
            "F13",
            "Shift+F10",
            "Ctrl+Numpad5",
            "Alt+PageUp",
        ] {
            assert!(parse(good).is_ok(), "{good}");
        }
    }

    #[test]
    fn refuses_plain_keys_the_windows_key_and_nonsense() {
        assert_eq!(parse("KeyA").err(), Some(NEEDS_MODIFIER));
        assert_eq!(parse("Shift+KeyA").err(), Some(NEEDS_MODIFIER));
        assert_eq!(parse("Space").err(), Some(NEEDS_MODIFIER));
        assert_eq!(parse("Super+F9").err(), Some(NO_WINDOWS_KEY));
        assert_eq!(parse("Ctrl+Super+KeyL").err(), Some(NO_WINDOWS_KEY));
        for bad in [
            "",
            "Ctrl",
            "Ctrl+",
            "Ctrl+KeyA+KeyB",
            "Ctrl+Nada",
            &"F1+".repeat(20),
        ] {
            assert_eq!(parse(bad).err(), Some(INVALID), "{bad}");
        }
    }

    #[test]
    fn action_names_are_short_lowercase_words() {
        assert!(valid_action("screen"));
        assert!(valid_action("show"));
        for bad in ["", "Screen", "sair do canal", "a1", &"a".repeat(25)] {
            assert!(!valid_action(bad), "{bad}");
        }
    }

    #[test]
    fn idle_time_is_a_small_number_of_seconds() {
        // Não dá para saber o valor, só que é plausível: menos que os 49 dias do contador.
        assert!(idle_seconds_now() < 49 * 24 * 60 * 60);
    }
}
