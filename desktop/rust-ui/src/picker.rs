//! "O que você quer compartilhar?": lista de telas e janelas para transmitir. A lista e as regras do
//! que capturar vêm de `desktop/rust-native`, as mesmas do seletor do site (`SourcePicker.tsx` e
//! `desktop/rust-app/src/sources.rs`). Versão simples: nomes, sem miniaturas nem ícones.

use std::sync::mpsc::{Receiver, channel};

use egui::{Align2, CursorIcon, Sense, Ui, pos2, vec2};
use lucide_icons::Icon;
use nimbo_media::engine::{AudioSource, Quality, Source};
use sources::{PickerSource, SourceKind, game_name, list_monitors, picker_sources, window_info};

use crate::live::Capture;
use crate::prefs::StreamAudio;
use crate::theme;
use crate::widgets::icon;

struct Item {
    title: String,
    /// Nome do programa, para janelas.
    app: String,
    screen: bool,
    game: bool,
    capture: Capture,
    /// Janela minimizada: volta para a tela ao ser escolhida.
    restore: Option<isize>,
}

pub enum Choice {
    /// A pessoa escolheu o que transmitir.
    Start(Capture),
    Cancel,
}

pub struct Picker {
    items: Option<Vec<Item>>,
    loading: Receiver<Vec<Item>>,
    /// O som escolhido em Configurações > Transmissão, para a frase do alto.
    audio: StreamAudio,
}

fn primary_monitor() -> usize {
    list_monitors()
        .into_iter()
        .find(|monitor| monitor.primary)
        .map_or(1, |monitor| monitor.index)
}

/// Jogo em tela cheia (ou sem janela listável) é transmitido pelo monitor dele: capturar a janela
/// de um jogo em tela cheia costuma dar imagem preta ou congelada.
fn source_for(source: &PickerSource) -> Source {
    match source.kind {
        SourceKind::Screen => Source::Monitor(source.monitor),
        SourceKind::Game => Source::Monitor(primary_monitor()),
        SourceKind::Window if source.fullscreen && source.game => {
            let monitor = window_info(source.hwnd).ok().and_then(|geometry| {
                list_monitors()
                    .into_iter()
                    .find(|m| m.rect == geometry.monitor)
                    .map(|m| m.index)
            });
            Source::Monitor(monitor.unwrap_or_else(primary_monitor))
        }
        SourceKind::Window => Source::Window(source.hwnd),
    }
}

/// Som padrão da live no app, o mesmo do site (`src/live/audioDefault.ts`): só o som do programa
/// escolhido (com o som do computador inteiro, a voz da chamada entra na live e quem fala se ouve
/// com atraso); na tela inteira não há programa escolhido, e vai o som do computador, menos o do
/// próprio Nimbo e o dos apps de chamada de voz (como no Discord; app atual 0.5.7).
fn default_audio(source: &PickerSource) -> AudioSource {
    match source.kind {
        SourceKind::Window | SourceKind::Game if source.pid != 0 => {
            AudioSource::Include(source.pid)
        }
        _ => AudioSource::SystemExcept {
            own: std::process::id(),
        },
    }
}

/// O que transmitir de um item do seletor, com o som padrão dele. Quem começa a live troca a
/// qualidade e o som pelos escolhidos em "Transmissão".
fn capture_of(source: &PickerSource) -> Capture {
    Capture {
        source: source_for(source),
        quality: Quality::default(),
        audio: Some(default_audio(source)),
        game: if source.game {
            source.title.trim().chars().take(48).collect()
        } else {
            String::new()
        },
    }
}

/// O item do seletor para a janela da frente (`front_of` em `desktop/rust-app/src/sources.rs`).
/// Se a da frente é uma janela auxiliar (um diálogo, um menu), vale a primeira janela listada do
/// mesmo programa: é a ele que a pessoa está dando atenção. Jogo que só entra na lista pelo
/// processo (o anticheat esconde a janela) também vale: a janela da frente é dele.
fn front_of(sources: &[PickerSource], window: isize, pid: u32) -> Option<&PickerSource> {
    let of = |kind| sources.iter().filter(move |s| s.kind == kind);
    of(SourceKind::Window)
        .find(|s| s.hwnd == window)
        .or_else(|| of(SourceKind::Window).find(|s| pid != 0 && s.pid == pid))
        .or_else(|| of(SourceKind::Game).find(|s| pid != 0 && s.pid == pid))
}

/// De que jogo é o item, se for de um jogo de verdade (`game_of` em
/// `desktop/rust-app/src/sources.rs`): executável conhecido (com janela ou só pelo processo) ou
/// janela que é de jogo sem depender de cobrir o monitor (Unreal Engine). Janela que só "parece
/// jogo" por estar em tela cheia fica de fora: um navegador maximizado no segundo monitor também
/// cobre a tela, e ele não vai ao ar sem a pessoa escolher.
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

/// Os jogos abertos, um item por jogo. O mesmo jogo pode estar na lista duas vezes (a janela e o
/// processo do lançador): vale o primeiro, e na ordem do seletor a janela vem antes do item "só
/// pelo processo".
fn open_games(sources: &[PickerSource]) -> Vec<&PickerSource> {
    let mut seen: Vec<String> = Vec::new();
    sources
        .iter()
        .filter(|source| match game_of(source) {
            Some(name) if !seen.contains(&name) => {
                seen.push(name);
                true
            }
            _ => false,
        })
        .collect()
}

/// O que o atalho de transmitir põe no ar sem perguntar (`shortcut_source` em
/// `desktop/rust-app/src/sources.rs`): a janela da frente (`front`: janela e processo) ou, se a da
/// frente não é algo do seletor (o próprio Nimbo, a área de trabalho, a barra de tarefas), o jogo
/// aberto, quando há um só. Quem aperta o atalho com o Nimbo na frente e o jogo aberto (voltou do
/// jogo para entrar no canal, ou o Nimbo está no outro monitor) quer o jogo, não uma lista. Sem
/// nenhum dos dois, o erro diz quantos jogos diferentes estão abertos (nenhum, ou mais de um).
fn shortcut_source(
    sources: &[PickerSource],
    front: Option<(isize, u32)>,
) -> Result<(&PickerSource, bool), usize> {
    if let Some(found) = front.and_then(|(window, pid)| front_of(sources, window, pid)) {
        return Ok((found, false));
    }
    match open_games(sources).as_slice() {
        [game] => Ok((game, true)),
        games => Err(games.len()),
    }
}

/// O que o atalho de transmitir achou.
pub enum Front {
    /// Algo para pôr no ar sem perguntar: o nome e o que capturar. `open_game`: não é a janela da
    /// frente, é o jogo aberto.
    Live {
        title: String,
        capture: Capture,
        open_game: bool,
    },
    /// Nada: quem chama abre a escolha, em vez de transmitir a tela inteira sem perguntar.
    /// `games`: quantos jogos diferentes estão abertos (nenhum, ou mais de um).
    Pick { games: usize },
}

/// Procura o que o atalho de transmitir põe no ar: a janela em que a pessoa está (a que estava na
/// frente no toque) ou o jogo aberto. Um jogo minimizado volta para a tela, como na escolha.
/// `only`: nos testes, as únicas janelas que entram na conta (as que o teste indicou); as de
/// verdade de quem usa o computador ficam de fora. Levanta a lista de janelas: chamar fora da
/// thread que desenha.
pub fn front_capture(front: Option<(isize, u32)>, only: Option<&[isize]>) -> Front {
    let sources = listed(only);
    match shortcut_source(&sources, front) {
        Ok((source, open_game)) => {
            if source.minimized && source.kind == SourceKind::Window {
                sources::restore(source.hwnd);
            }
            Front::Live {
                title: source.title.clone(),
                capture: capture_of(source),
                open_game,
            }
        }
        Err(games) => Front::Pick { games },
    }
}

/// O que dá para transmitir agora. Com `only` (testes), só as janelas indicadas.
fn listed(only: Option<&[isize]>) -> Vec<PickerSource> {
    let mut sources = picker_sources(&[]);
    if let Some(only) = only {
        sources.retain(|source| source.kind == SourceKind::Window && only.contains(&source.hwnd));
    }
    sources
}

impl Picker {
    /// Abre o seletor; a lista é levantada fora da thread que desenha. `only`: nos testes de
    /// atalho, as únicas janelas listadas (ver `front_capture`).
    pub fn open(ctx: &egui::Context, audio: StreamAudio, only: Option<Vec<isize>>) -> Self {
        let (tx, loading) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let items = listed(only.as_deref())
                .iter()
                .map(|source| Item {
                    title: source.title.clone(),
                    app: source
                        .exe
                        .strip_suffix(".exe")
                        .unwrap_or(&source.exe)
                        .to_owned(),
                    screen: source.kind == SourceKind::Screen,
                    game: source.game,
                    capture: capture_of(source),
                    restore: (source.minimized && source.kind == SourceKind::Window)
                        .then_some(source.hwnd),
                })
                .collect();
            let _ = tx.send(items);
            ctx.request_repaint();
        });
        Self {
            items: None,
            loading,
            audio,
        }
    }

    /// Desenha o seletor por cima de tudo. Devolve a escolha quando a pessoa clica em algo.
    pub fn show(&mut self, ctx: &egui::Context) -> Option<Choice> {
        if let Ok(items) = self.loading.try_recv() {
            self.items = Some(items);
        }
        let frame = egui::Frame::new()
            .fill(theme::SURFACE)
            .corner_radius(14.0)
            .inner_margin(egui::Margin::same(20));
        let mut choice = None;
        let modal = egui::Modal::new(egui::Id::unique("o-que-transmitir")).frame(frame).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.label(egui::RichText::new("O que você quer compartilhar?").font(theme::bold(17.0)));
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(match self.audio {
                    StreamAudio::Program => "A live leva junto só o som do programa escolhido; na tela inteira, o som do computador (menos o do Nimbo).",
                    StreamAudio::Computer => "A live leva junto o som do computador, menos o do Nimbo e o das chamadas de voz (escolhido em Configurações > Transmissão).",
                    StreamAudio::Silent => "A live vai sem som (escolhido em Configurações > Transmissão).",
                })
                    .font(theme::regular(12.0))
                    .color(theme::MUTED),
            );
            ui.add_space(12.0);
            match &self.items {
                None => {
                    ui.add(egui::Spinner::new().size(24.0).color(theme::MUTED));
                }
                Some(items) if items.is_empty() => {
                    ui.label(egui::RichText::new("Nenhuma tela ou janela para compartilhar.").color(theme::MUTED));
                }
                Some(items) => {
                    egui::ScrollArea::vertical().max_height(380.0).auto_shrink([false, true]).show(ui, |ui| {
                        for (label, screens) in [("TELAS", true), ("APLICATIVOS", false)] {
                            if !items.iter().any(|item| item.screen == screens) {
                                continue;
                            }
                            ui.add_space(6.0);
                            ui.label(egui::RichText::new(label).font(theme::bold(11.0)).color(theme::MUTED));
                            ui.add_space(4.0);
                            for item in items.iter().filter(|item| item.screen == screens) {
                                if row(ui, item) {
                                    if let Some(window) = item.restore {
                                        sources::restore(window);
                                    }
                                    choice = Some(Choice::Start(item.capture.clone()));
                                }
                            }
                        }
                    });
                }
            }
            ui.add_space(14.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let text = ui.painter().layout_no_wrap("Cancelar".to_owned(), theme::semibold(14.0), theme::TEXT);
                let (rect, response) = ui.allocate_exact_size(vec2(text.size().x + 32.0, 36.0), Sense::click());
                ui.painter().rect_filled(rect, 8.0, if response.hovered() { theme::SURFACE_3 } else { theme::SURFACE_2 });
                ui.painter().text(rect.center(), Align2::CENTER_CENTER, "Cancelar", theme::semibold(14.0), theme::TEXT);
                if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    choice = Some(Choice::Cancel);
                }
            });
        });
        if choice.is_none() && modal.should_close() {
            choice = Some(Choice::Cancel);
        }
        choice
    }
}

/// Uma linha do seletor: ícone, nome e, nas janelas, o programa. Devolve `true` ao clicar.
fn row(ui: &mut Ui, item: &Item) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(rect, 8.0, theme::SURFACE_2);
    }
    let glyph = if item.screen {
        Icon::Monitor
    } else if item.game {
        Icon::Gamepad2
    } else {
        Icon::AppWindow
    };
    icon(
        painter,
        pos2(rect.left() + 12.0 + 10.0, rect.center().y),
        glyph,
        20.0,
        theme::MUTED,
    );
    let left = rect.left() + 44.0;
    let width = rect.right() - 12.0 - left;
    let title = theme::line(
        painter,
        &item.title,
        theme::regular(14.0),
        theme::TEXT,
        width,
    );
    if item.screen || item.app.is_empty() {
        painter.galley(
            pos2(left, rect.center().y - title.size().y / 2.0),
            title,
            theme::TEXT,
        );
    } else {
        let app = theme::line(
            painter,
            &item.app,
            theme::regular(12.0),
            theme::MUTED,
            width,
        );
        let top = rect.center().y - (title.size().y + app.size().y) / 2.0;
        let below = top + title.size().y;
        painter.galley(pos2(left, top), title, theme::TEXT);
        painter.galley(pos2(left, below), app, theme::MUTED);
    }
    response.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(kind: SourceKind, hwnd: isize, pid: u32) -> PickerSource {
        PickerSource {
            id: String::new(),
            kind,
            title: format!("janela {hwnd}"),
            exe: String::new(),
            path: String::new(),
            hwnd,
            pid,
            monitor: 0,
            minimized: false,
            fullscreen: false,
            game: false,
        }
    }

    #[test]
    fn the_front_window_is_the_one_listed_or_another_of_the_same_program() {
        let listed = [
            source(SourceKind::Screen, 0, 0),
            source(SourceKind::Window, 10, 100),
            source(SourceKind::Window, 20, 200),
            source(SourceKind::Game, 0, 400),
        ];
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
            game: true,
            ..source(SourceKind::Window, hwnd, pid)
        }
    }
    fn program(hwnd: isize, pid: u32) -> PickerSource {
        PickerSource {
            exe: "notepad.exe".into(),
            ..source(SourceKind::Window, hwnd, pid)
        }
    }
    fn by_process(name: &str, pid: u32) -> PickerSource {
        PickerSource {
            id: format!("game:{pid}"),
            title: name.into(),
            game: true,
            ..source(SourceKind::Game, 0, pid)
        }
    }
    /// A janela achada (ou quantos jogos abertos havia) e se foi pelo jogo aberto.
    fn taken(listed: &[PickerSource], front: Option<(isize, u32)>) -> Result<(isize, bool), usize> {
        shortcut_source(listed, front).map(|(source, open_game)| (source.hwnd, open_game))
    }

    #[test]
    fn a_game_listed_only_by_its_process_is_the_front_window_too() {
        let listed = [program(20, 200), by_process("VALORANT", 300)];
        // A janela do jogo não está na lista (o anticheat a esconde), mas é do processo dele.
        let found = front_of(&listed, 31, 300).expect("o jogo");
        assert_eq!(found.kind, SourceKind::Game);
        assert_eq!(front_of(&listed, 31, 301).map(|s| s.pid), None);
    }

    #[test]
    fn the_shortcut_takes_the_front_window_and_then_the_open_game() {
        let listed = [program(20, 200), known("cs2.exe", 10, 100)];
        // Outro programa na frente: é ele, mesmo com o jogo aberto.
        assert_eq!(taken(&listed, Some((20, 200))), Ok((20, false)));
        // O próprio Nimbo, a área de trabalho ou nada na frente: o jogo aberto.
        assert_eq!(taken(&listed, Some((30, 300))), Ok((10, true)));
        assert_eq!(taken(&listed, None), Ok((10, true)));
        // O jogo na frente é a janela da frente, não "o jogo aberto".
        assert_eq!(taken(&listed, Some((10, 100))), Ok((10, false)));
        // Sem jogo aberto, nada: quem chama abre a escolha.
        assert_eq!(taken(&[program(20, 200)], None), Err(0));
        assert_eq!(taken(&[program(20, 200)], Some((30, 300))), Err(0));
    }

    #[test]
    fn the_open_game_is_only_taken_when_there_is_a_single_one() {
        let cs = known("cs2.exe", 10, 100);
        let open = |listed: &[PickerSource]| taken(listed, None).map(|(hwnd, _)| hwnd);
        // Dois jogos diferentes: a pessoa escolhe.
        assert_eq!(open(&[cs.clone(), known("dota2.exe", 11, 110)]), Err(2));
        assert_eq!(open(&[cs.clone(), by_process("VALORANT", 300)]), Err(2));
        // O mesmo jogo duas vezes (a janela e o processo do lançador): vale a janela.
        let valorant = known("VALORANT-Win64-Shipping.exe", 12, 120);
        assert_eq!(open(&[valorant, by_process("VALORANT", 300)]), Ok(12));
        // Jogo que só aparece pelo processo.
        let hidden = [program(20, 200), by_process("VALORANT", 300)];
        let found = shortcut_source(&hidden, None).map(|(source, _)| source.pid);
        assert_eq!(found, Ok(300));
        // Janela de jogo da Unreal (sem executável conhecido) fora da tela cheia conta.
        let mut unreal = program(13, 130);
        unreal.game = true;
        assert_eq!(open(&[unreal.clone()]), Ok(13));
        // Janela que só parece jogo por cobrir o monitor (navegador maximizado no segundo monitor)
        // não conta, nem a tela.
        unreal.fullscreen = true;
        assert_eq!(open(&[unreal, source(SourceKind::Screen, 0, 0)]), Err(0));
    }

    #[test]
    fn a_front_window_goes_live_like_the_same_item_of_the_picker() {
        // Janela comum: a própria janela, com o som só do programa dela.
        let plain = capture_of(&source(SourceKind::Window, 10, 100));
        assert!(matches!(plain.source, Source::Window(10)));
        assert!(matches!(plain.audio, Some(AudioSource::Include(100))));
        assert!(plain.game.is_empty());
        // Jogo em janela: o nome vai no anúncio da live.
        let mut game = source(SourceKind::Window, 10, 100);
        game.game = true;
        game.title = "  Jogo de Teste  ".into();
        assert_eq!(capture_of(&game).game, "Jogo de Teste");
    }
}
