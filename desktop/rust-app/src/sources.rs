//! "O que você quer compartilhar?": a lista de telas e janelas, com miniatura e ícone, para o
//! seletor que o site desenha (contrato em `src/desktop.ts`, `media.sources/thumbnail/icon`).
//! Os dados vêm de `nimbo-native`, que reproduz as regras do seletor do app antigo.

use std::collections::HashMap;
use std::sync::Mutex;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use nimbo_native::{
    CaptureTarget, IconSource, PickerSource, SourceKind, app_icon, capture_thumbnail, game_name,
    list_monitors, picker_sources, window_info,
};
use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::bridge::{FromApp, Reply};

/// Tamanho máximo das miniaturas do seletor.
const THUMB: (u32, u32) = (400, 250);
const ICON: u32 = 32;

/// A última lista entregue à página. Miniatura e ícone só saem para itens desta lista: a página
/// não escolhe janelas por conta própria.
#[derive(Default)]
pub struct Sources {
    last: Mutex<HashMap<String, PickerSource>>,
}

/// O que capturar, no formato do `media.start`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Capture {
    Monitor(usize),
    Window(isize),
}

#[derive(Serialize)]
pub struct SourceOut {
    id: String,
    kind: &'static str,
    title: String,
    app: String,
    minimized: bool,
    fullscreen: bool,
    game: bool,
    source: Capture,
    #[serde(skip_serializing_if = "Option::is_none")]
    pid: Option<u32>,
}

fn primary_monitor() -> usize {
    list_monitors()
        .into_iter()
        .find(|m| m.primary)
        .map_or(1, |m| m.index)
}

/// O monitor em que a janela está, pelo índice que o `media.start` usa.
fn monitor_of(hwnd: isize) -> Option<usize> {
    let geometry = window_info(hwnd).ok()?;
    list_monitors()
        .into_iter()
        .find(|m| m.rect == geometry.monitor)
        .map(|m| m.index)
}

/// O monitor que a janela cobre inteiro agora; `None` se ela não está em tela cheia. O
/// `media.start` confere de novo na hora de capturar: um jogo minimizado na lista volta em tela cheia.
pub fn covered_monitor(hwnd: isize) -> Option<usize> {
    window_info(hwnd)
        .is_ok_and(|geometry| geometry.fullscreen)
        .then(|| monitor_of(hwnd).unwrap_or_else(primary_monitor))
}

/// Jogo em tela cheia (ou sem janela listável) é transmitido pelo monitor dele: capturar a janela
/// de um jogo em tela cheia costuma dar imagem preta ou congelada.
fn capture_for(source: &PickerSource) -> Capture {
    match source.kind {
        SourceKind::Screen => Capture::Monitor(source.monitor),
        SourceKind::Game => Capture::Monitor(primary_monitor()),
        SourceKind::Window if source.fullscreen && source.game => {
            Capture::Monitor(monitor_of(source.hwnd).unwrap_or_else(primary_monitor))
        }
        SourceKind::Window => Capture::Window(source.hwnd),
    }
}

fn describe(source: &PickerSource) -> SourceOut {
    SourceOut {
        id: source.id.clone(),
        kind: if source.kind == SourceKind::Screen {
            "screen"
        } else {
            "window"
        },
        title: source.title.clone(),
        app: source
            .exe
            .strip_suffix(".exe")
            .unwrap_or(&source.exe)
            .to_owned(),
        minimized: source.minimized,
        fullscreen: source.fullscreen,
        game: source.game,
        source: capture_for(source),
        pid: (source.pid != 0).then_some(source.pid),
    }
}

fn data_url(mime: &str, bytes: &[u8]) -> String {
    format!("data:{mime};base64,{}", STANDARD.encode(bytes))
}

/// Telas e janelas que dá para transmitir agora, na ordem do seletor (telas, depois jogos e janelas).
#[tauri::command]
pub async fn media_sources(_caller: FromApp, app: AppHandle) -> Reply<Vec<SourceOut>> {
    let listed = tauri::async_runtime::spawn_blocking(move || {
        let sources = picker_sources(&[]);
        let out: Vec<SourceOut> = sources.iter().map(describe).collect();
        let state = app.state::<Sources>();
        *state.last.lock().unwrap_or_else(|e| e.into_inner()) =
            sources.into_iter().map(|s| (s.id.clone(), s)).collect();
        out
    })
    .await;
    match listed {
        Ok(out) => Reply::ok(out),
        Err(_) => Reply::error("Não foi possível listar telas e janelas."),
    }
}

/// O que o atalho de transmitir põe no ar sem perguntar, pronto para o `media.start`: a janela em
/// que a pessoa está (a que estava na frente no toque do atalho) ou, se a da frente não é algo do
/// seletor (o próprio Nimbo, a área de trabalho, a barra de tarefas), o jogo aberto. `null` sem
/// nenhum dos dois: aí a página abre a escolha, em vez de transmitir a tela inteira sem perguntar.
#[tauri::command]
pub async fn media_front(_caller: FromApp, app: AppHandle) -> Reply<Option<SourceOut>> {
    let front = crate::shortcuts::front_window(&app);
    let found = tauri::async_runtime::spawn_blocking(move || {
        let sources = picker_sources(&[]);
        shortcut_source(&sources, front).map(describe)
    })
    .await;
    Reply::ok(found.ok().flatten())
}

/// A janela da frente (`front`: janela e processo) ou, sem ela, o jogo aberto.
fn shortcut_source(sources: &[PickerSource], front: Option<(isize, u32)>) -> Option<&PickerSource> {
    front
        .and_then(|(window, pid)| front_of(sources, window, pid))
        .or_else(|| open_game(sources))
}

/// O item do seletor para a janela da frente. Se a da frente é uma janela auxiliar (um diálogo, um
/// menu), vale a primeira janela listada do mesmo programa: é a ele que a pessoa está dando atenção.
/// Jogo que só entra na lista pelo processo (o anticheat esconde a janela) também vale: a janela
/// da frente é dele.
fn front_of(sources: &[PickerSource], window: isize, pid: u32) -> Option<&PickerSource> {
    let of = |kind| sources.iter().filter(move |s| s.kind == kind);
    of(SourceKind::Window)
        .find(|s| s.hwnd == window)
        .or_else(|| of(SourceKind::Window).find(|s| pid != 0 && s.pid == pid))
        .or_else(|| of(SourceKind::Game).find(|s| pid != 0 && s.pid == pid))
}

/// O jogo aberto, quando há um só: quem aperta o atalho de transmitir com o Nimbo na frente e o jogo
/// aberto (voltou do jogo para entrar no canal, ou o Nimbo está no outro monitor) quer o jogo, não
/// uma lista. Com dois jogos abertos, ou nenhum, a pessoa escolhe.
fn open_game(sources: &[PickerSource]) -> Option<&PickerSource> {
    // Na ordem do seletor a janela do jogo vem antes do item "só pelo processo" do mesmo jogo.
    let mut games = sources.iter().filter_map(|s| Some((s, game_of(s)?)));
    let (game, name) = games.next()?;
    games.all(|(_, other)| other == name).then_some(game)
}

/// De que jogo é o item, se for de um jogo de verdade: executável conhecido (com janela ou só pelo
/// processo) ou janela que é de jogo sem depender de cobrir o monitor (Unreal Engine). Janela que
/// só "parece jogo" por estar em tela cheia fica de fora: um navegador maximizado no segundo
/// monitor também cobre a tela, e ele não vai ao ar sem a pessoa escolher.
fn game_of(source: &PickerSource) -> Option<String> {
    match source.kind {
        SourceKind::Screen => None,
        // O título do item é o nome do jogo; o caminho pode vir vazio (processo protegido).
        SourceKind::Game => Some(source.title.clone()),
        SourceKind::Window => game_name(&source.exe)
            .map(str::to_owned)
            .or_else(|| (source.game && !source.fullscreen).then(|| format!("pid {}", source.pid))),
    }
}

fn find(app: &AppHandle, id: &str) -> Option<PickerSource> {
    app.state::<Sources>()
        .last
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(id)
        .cloned()
}

/// Miniatura de um item da lista. `null` quando não dá para capturar (minimizada, protegida).
#[tauri::command]
pub async fn media_thumbnail(
    _caller: FromApp,
    app: AppHandle,
    id: String,
) -> Reply<Option<String>> {
    let Some(source) = find(&app, &id) else {
        return Reply::ok(None);
    };
    let target = match source.kind {
        SourceKind::Screen => CaptureTarget::Monitor(source.monitor),
        SourceKind::Window => CaptureTarget::Window(source.hwnd),
        // Jogo sem janela não tem o que mostrar; o seletor usa o ícone.
        SourceKind::Game => return Reply::ok(None),
    };
    let image = tauri::async_runtime::spawn_blocking(move || {
        capture_thumbnail(target, THUMB.0, THUMB.1).ok()
    })
    .await;
    Reply::ok(
        image
            .ok()
            .flatten()
            .map(|thumb| data_url("image/jpeg", &thumb.data)),
    )
}

/// Ícone do aplicativo de um item da lista.
#[tauri::command]
pub async fn media_icon(_caller: FromApp, app: AppHandle, id: String) -> Reply<Option<String>> {
    let Some(source) = find(&app, &id) else {
        return Reply::ok(None);
    };
    if source.kind == SourceKind::Screen {
        return Reply::ok(None);
    }
    let icon = tauri::async_runtime::spawn_blocking(move || {
        let from_window = (source.hwnd != 0)
            .then(|| app_icon(IconSource::Window(source.hwnd), ICON).ok())
            .flatten();
        from_window.or_else(|| {
            (!source.path.is_empty())
                .then(|| app_icon(IconSource::Exe(&source.path), ICON).ok())
                .flatten()
        })
    })
    .await;
    Reply::ok(icon.ok().flatten().map(|png| data_url("image/png", &png)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(kind: SourceKind) -> PickerSource {
        PickerSource {
            id: "window:42".into(),
            kind,
            title: "Jogo".into(),
            exe: "jogo.exe".into(),
            path: String::new(),
            hwnd: 42,
            pid: 7,
            monitor: 0,
            minimized: false,
            fullscreen: false,
            game: false,
        }
    }

    #[test]
    fn a_window_is_described_the_way_the_site_expects() {
        let json = serde_json::to_value(describe(&source(SourceKind::Window))).unwrap();
        assert_eq!(json["kind"], "window");
        assert_eq!(json["app"], "jogo");
        assert_eq!(json["source"], serde_json::json!({ "window": 42 }));
        assert_eq!(json["pid"], 7);
    }

    #[test]
    fn a_screen_is_captured_by_its_monitor_index() {
        let mut screen = source(SourceKind::Screen);
        screen.monitor = 2;
        screen.pid = 0;
        let json = serde_json::to_value(describe(&screen)).unwrap();
        assert_eq!(json["kind"], "screen");
        assert_eq!(json["source"], serde_json::json!({ "monitor": 2 }));
        assert!(json.get("pid").is_none());
    }

    #[test]
    fn the_front_window_is_the_one_listed_or_another_of_the_same_program() {
        let mut game = source(SourceKind::Window);
        game.hwnd = 10;
        game.pid = 100;
        let mut chat = source(SourceKind::Window);
        chat.hwnd = 20;
        chat.pid = 200;
        let mut screen = source(SourceKind::Screen);
        screen.hwnd = 0;
        screen.pid = 0;
        let listed = [screen, game, chat];
        let hwnd_of = |window, pid| front_of(&listed, window, pid).map(|s| s.hwnd);
        assert_eq!(hwnd_of(20, 200), Some(20));
        // Um diálogo do jogo na frente (não está na lista): vale a janela do jogo.
        assert_eq!(hwnd_of(11, 100), Some(10));
        // O próprio Nimbo, a área de trabalho ou janela sem processo conhecido: nada.
        assert_eq!(hwnd_of(30, 300), None);
        assert_eq!(hwnd_of(30, 0), None);
        // Tela nunca é "a janela da frente", mesmo que os números coincidam.
        assert_eq!(hwnd_of(0, 0), None);
    }

    /// Janela de um jogo conhecido, de outro programa, e o item "só pelo processo".
    fn known(exe: &str, hwnd: isize, pid: u32) -> PickerSource {
        PickerSource {
            exe: exe.into(),
            hwnd,
            pid,
            game: true,
            ..source(SourceKind::Window)
        }
    }
    fn program(hwnd: isize, pid: u32) -> PickerSource {
        PickerSource {
            exe: "notepad.exe".into(),
            hwnd,
            pid,
            ..source(SourceKind::Window)
        }
    }
    fn by_process(name: &str, pid: u32) -> PickerSource {
        PickerSource {
            id: format!("game:{pid}"),
            title: name.into(),
            exe: String::new(),
            hwnd: 0,
            pid,
            game: true,
            ..source(SourceKind::Game)
        }
    }

    #[test]
    fn a_game_listed_only_by_its_process_is_the_front_window_too() {
        let listed = [program(20, 200), by_process("VALORANT", 300)];
        // A janela do jogo não está na lista (o anticheat a esconde), mas é do processo dele.
        let found = front_of(&listed, 31, 300).expect("the game");
        assert_eq!(found.kind, SourceKind::Game);
        assert_eq!(front_of(&listed, 31, 301).map(|s| s.pid), None);
    }

    #[test]
    fn the_shortcut_takes_the_front_window_and_then_the_open_game() {
        let listed = [program(20, 200), known("cs2.exe", 10, 100)];
        let hwnd_of = |front| shortcut_source(&listed, front).map(|s| s.hwnd);
        // Outro programa na frente: é ele, mesmo com o jogo aberto.
        assert_eq!(hwnd_of(Some((20, 200))), Some(20));
        // O próprio Nimbo, a área de trabalho ou nada na frente: o jogo aberto.
        assert_eq!(hwnd_of(Some((30, 300))), Some(10));
        assert_eq!(hwnd_of(None), Some(10));
        // Sem jogo aberto, nada: a página abre a escolha.
        assert_eq!(
            shortcut_source(&[program(20, 200)], None).map(|s| s.hwnd),
            None
        );
    }

    #[test]
    fn the_open_game_is_only_taken_when_there_is_a_single_one() {
        let cs = known("cs2.exe", 10, 100);
        let hwnd_of = |listed: &[PickerSource]| open_game(listed).map(|s| s.hwnd);
        // Dois jogos diferentes: a pessoa escolhe.
        assert_eq!(hwnd_of(&[cs.clone(), known("dota2.exe", 11, 110)]), None);
        assert_eq!(hwnd_of(&[cs.clone(), by_process("VALORANT", 300)]), None);
        // O mesmo jogo duas vezes (a janela e o processo do lançador): vale a janela.
        let valorant = known("VALORANT-Win64-Shipping.exe", 12, 120);
        assert_eq!(hwnd_of(&[valorant, by_process("VALORANT", 300)]), Some(12));
        // Jogo que só aparece pelo processo.
        let hidden = [program(20, 200), by_process("VALORANT", 300)];
        assert_eq!(open_game(&hidden).map(|s| s.pid), Some(300));
        // Janela de jogo da Unreal (sem executável conhecido) fora da tela cheia conta.
        let mut unreal = program(13, 130);
        unreal.game = true;
        assert_eq!(hwnd_of(&[unreal.clone()]), Some(13));
        // Janela que só parece jogo por cobrir o monitor (navegador maximizado no segundo monitor)
        // não conta, nem a tela.
        unreal.fullscreen = true;
        assert_eq!(hwnd_of(&[unreal, source(SourceKind::Screen)]), None);
    }

    #[test]
    fn images_travel_as_data_urls() {
        assert_eq!(data_url("image/png", b"abc"), "data:image/png;base64,YWJj");
    }
}
