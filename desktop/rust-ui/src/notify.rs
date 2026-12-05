//! Notificação do Windows para o aviso de live (o `notifyAway` de `src/lib/liveAlerts.ts` do site).
//! Quem chama só pede com o Nimbo minimizado ou atrás de outro programa (na frente, o aviso da
//! própria tela basta) e fora do "não perturbe". A notificação nunca toca som. Clicar nela devolve a
//! ação guardada: o app vem para a frente e faz o mesmo que "Assistir".
//!
//! O Windows só mostra notificação de programa que ele conhece pelo identificador
//! (`AppUserModelID`). O Nimbo nativo não tem instalador, então o próprio app se apresenta: grava o
//! nome e o ícone em `HKCU\Software\Classes\AppUserModelId\<id>` quando a pessoa liga a opção
//! (`register`). É a única coisa que o app escreve no registro, e só na parte do usuário.
//!
//! O clique só chega enquanto o app está aberto: sem um ativador COM registrado, o Windows entrega o
//! clique ao objeto da notificação, que vive neste processo. Com o Nimbo fechado, clicar numa
//! notificação antiga não faz nada.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, Sender, channel};

use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
    RegCreateKeyExW, RegSetValueExW,
};
use windows::core::{HSTRING, IInspectable, PCWSTR};

use crate::session_store;

/// Como o Windows conhece o Nimbo nativo nas notificações.
const APP_ID: &str = "app.nimbo.nativo";
const APP_NAME: &str = "Nimbo";
/// As notificações de live formam um grupo: uma nova da mesma live toma o lugar da anterior.
const GROUP: &str = "live";
const BODY: &str = "Clique para assistir no Nimbo.";
const ICON: &[u8] = include_bytes!("../../../public/nimbo-icon-256.png");
/// Quantas notificações ficam guardadas para o clique chegar (as mais antigas são soltas).
const KEPT: usize = 8;

/// Texto dentro do XML da notificação.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // Caracteres de controle não são aceitos em XML: o nome de alguém não derruba o aviso.
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// A notificação: o aviso em cima, "Clique para assistir no Nimbo." embaixo, sem som.
fn toast_xml(text: &str) -> String {
    format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding>\
         </visual><audio silent=\"true\"/></toast>",
        escape(text),
        escape(BODY),
    )
}

/// Etiqueta da notificação de uma live ("uid:tipo"): a mesma live sempre dá a mesma, para a nova
/// tomar o lugar da anterior. Curta e só com letras e números (o Windows limita o tamanho).
fn tag_of(key: &str) -> String {
    // FNV-1a de 64 bits.
    let hash = key.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    format!("{hash:016x}")
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Grava um texto no registro do usuário, criando a chave se preciso.
fn set_user_value(key: &str, name: &str, value: &str) -> bool {
    let (key, name, value) = (wide(key), wide(name), wide(value));
    let bytes: Vec<u8> = value.iter().flat_map(|unit| unit.to_le_bytes()).collect();
    let mut handle = HKEY::default();
    // SAFETY: os textos terminam em zero e vivem até o fim da função; `handle` é local e a chave
    // aberta é fechada antes de sair.
    unsafe {
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut handle,
            None,
        )
        .is_err()
        {
            return false;
        }
        let done = RegSetValueExW(handle, PCWSTR(name.as_ptr()), None, REG_SZ, Some(&bytes));
        let _ = RegCloseKey(handle);
        done.is_ok()
    }
}

/// O ícone do Nimbo num arquivo, para o Windows mostrar na notificação.
fn icon_file() -> Option<String> {
    let folder = session_store::folder()?;
    let path = folder.join("nimbo-icone.png");
    let fresh = std::fs::metadata(&path).is_ok_and(|file| file.len() == ICON.len() as u64);
    if !fresh {
        std::fs::create_dir_all(&folder).ok()?;
        std::fs::write(&path, ICON).ok()?;
    }
    Some(path.to_string_lossy().into_owned())
}

/// Apresenta o Nimbo ao Windows para ele poder mostrar notificações (o nome e o ícone). `false`
/// quando o Windows não deixou: aí a opção fica desligada.
pub fn register() -> bool {
    let key = format!("Software\\Classes\\AppUserModelId\\{APP_ID}");
    if !set_user_value(&key, "DisplayName", APP_NAME) {
        return false;
    }
    // Sem o ícone a notificação aparece do mesmo jeito, com o ícone padrão.
    if let Some(icon) = icon_file() {
        set_user_value(&key, "IconUri", &icon);
    }
    true
}

struct Request<A> {
    text: String,
    key: String,
    action: A,
}

/// Mostra as notificações numa thread só dela (falar com o Windows não pode travar a tela) e
/// recolhe os cliques.
pub struct Notifier<A> {
    requests: Option<Sender<Request<A>>>,
    clicks: (Sender<A>, Receiver<A>),
    repaint: egui::Context,
}

impl<A: Clone + Send + 'static> Notifier<A> {
    pub fn new(repaint: &egui::Context) -> Self {
        Self {
            requests: None,
            clicks: channel(),
            repaint: repaint.clone(),
        }
    }

    /// Mostra o aviso como notificação do Windows. `key` é a live ("uid:tipo"); `action` volta por
    /// `clicked` quando a pessoa clica. Se o Windows não mostrar, nada acontece: o aviso da tela já
    /// foi dado.
    pub fn show(&mut self, text: &str, key: &str, action: A) {
        let mut request = Request {
            text: text.to_owned(),
            key: key.to_owned(),
            action,
        };
        // A thread só existe depois da primeira notificação (e é refeita se tiver caído).
        if let Some(thread) = &self.requests {
            match thread.send(request) {
                Ok(()) => return,
                Err(lost) => request = lost.0,
            }
        }
        let (requests, inbox) = channel();
        let (clicks, repaint) = (self.clicks.0.clone(), self.repaint.clone());
        std::thread::spawn(move || run(&inbox, &clicks, &repaint));
        let _ = requests.send(request);
        self.requests = Some(requests);
    }

    /// A ação de uma notificação em que a pessoa clicou, se houver.
    pub fn clicked(&self) -> Option<A> {
        self.clicks.1.try_recv().ok()
    }
}

fn run<A: Clone + Send + 'static>(
    inbox: &Receiver<Request<A>>,
    clicks: &Sender<A>,
    repaint: &egui::Context,
) {
    // As notificações ficam guardadas: é no objeto delas que o clique chega.
    let mut kept: VecDeque<ToastNotification> = VecDeque::new();
    for request in inbox {
        let (clicks, repaint, action) = (clicks.clone(), repaint.clone(), request.action);
        let on_click = move || {
            let _ = clicks.send(action.clone());
            repaint.request_repaint();
        };
        if let Ok(toast) = show(&request.text, &request.key, on_click) {
            kept.push_back(toast);
            if kept.len() > KEPT {
                kept.pop_front();
            }
        }
    }
}

fn show(
    text: &str,
    key: &str,
    on_click: impl Fn() + Send + 'static,
) -> windows::core::Result<ToastNotification> {
    let document = XmlDocument::new()?;
    document.LoadXml(&HSTRING::from(toast_xml(text)))?;
    let toast = ToastNotification::CreateToastNotification(&document)?;
    toast.SetTag(&HSTRING::from(tag_of(key)))?;
    toast.SetGroup(&HSTRING::from(GROUP))?;
    toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(
        move |_, _| {
            on_click();
            Ok(())
        },
    ))?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))?.Show(&toast)?;
    Ok(toast)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_cannot_break_or_change_the_notification() {
        let xml = toast_xml("<Ana & \"Bia\"> começou uma live em 'Geral'\u{7}");
        assert_eq!(
            xml,
            "<toast><visual><binding template=\"ToastGeneric\">\
             <text>&lt;Ana &amp; &quot;Bia&quot;&gt; começou uma live em &apos;Geral&apos; </text>\
             <text>Clique para assistir no Nimbo.</text></binding></visual>\
             <audio silent=\"true\"/></toast>"
        );
        // Nunca toca som: quem toca (ou não) é o Nimbo.
        assert!(toast_xml("Ana começou uma live").contains("<audio silent=\"true\"/>"));
    }

    #[test]
    fn the_same_live_always_gets_the_same_short_tag() {
        let tag = tag_of("W5geeMy1ZByb4pEctA2VsPwVQPRi:screen");
        assert_eq!(tag, tag_of("W5geeMy1ZByb4pEctA2VsPwVQPRi:screen"));
        assert_ne!(tag, tag_of("W5geeMy1ZByb4pEctA2VsPwVQPRi:camera"));
        assert_eq!(tag.len(), 16);
        assert!(tag.chars().all(|c| c.is_ascii_hexdigit()));
    }
}
