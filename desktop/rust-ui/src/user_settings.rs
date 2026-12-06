//! Configurações da pessoa, num lugar só (`src/components/UserSettings.tsx` do site). O perfil vai
//! para o banco (é o que os outros veem), com barra de "alterações não salvas"; o resto fica guardado
//! neste aparelho e vale na hora.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use egui::{Align2, Color32, CursorIcon, Rect, Sense, Ui, pos2, vec2};
use lucide_icons::Icon;
use nimbo_core::community::{CustomStatus, Snapshot};
use nimbo_core::presence::IDLE_MINUTES;
use nimbo_core::profile::{self, ABOUT_MAX, ACCENTS, NICKNAME_MAX};

use crate::card;
use crate::images::Images;
use crate::listen::Key;
use crate::ops::Op;
use crate::prefs::{Prefs, StreamAudio, ZOOMS};
use crate::shortcuts::{self, Shortcut};
use crate::theme;
use crate::typed;
use crate::widgets::{
    Kind, button_at, button_width, icon, icon_button_at, photo, switch, text_field,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Profile,
    Appearance,
    Notices,
    Stream,
    Shortcuts,
}

const TABS: [(Tab, &str, Icon); 5] = [
    (Tab::Profile, "Meu perfil", Icon::User),
    (Tab::Appearance, "Aparência", Icon::Palette),
    (Tab::Notices, "Avisos e status", Icon::Bell),
    (Tab::Stream, "Transmissão", Icon::MonitorPlay),
    (Tab::Shortcuts, "Atalhos", Icon::Keyboard),
];

/// Largura do que se lê e se escolhe em cada aba.
const COLUMN: f32 = 520.0;

/// O que a pessoa edita do perfil: nome, cor do topo do cartão e "sobre mim".
#[derive(Clone, PartialEq)]
struct Draft {
    name: String,
    /// "#rrggbb", ou vazio para a cor do Nimbo.
    accent: String,
    about: String,
}

/// O que a janela pediu neste quadro.
pub enum Event {
    /// Fechar (sem nada pendente).
    Close,
    /// Fechar com o perfil alterado: perguntar antes.
    AskClose,
    Save(Op),
    /// Abrir a caixa do status personalizado.
    Custom,
    SignOut,
    /// Um aviso para mostrar (uma ação ficou sem atalho).
    Notice(String),
}

/// O que é deste aparelho.
pub struct Device<'a> {
    /// As escolhas guardadas: mudam aqui mesmo, e quem chama guarda e aplica.
    pub prefs: &'a mut Prefs,
    /// Há uma transmissão no ar.
    pub live: bool,
    /// Atalhos que não deu para pôr para valer, com o motivo.
    pub problems: &'a BTreeMap<Shortcut, &'static str>,
    /// Atalhos que o app só escuta: a tecla continua valendo nos outros programas.
    pub shared: &'a BTreeSet<Shortcut>,
    /// A tecla de um atalho gravado agora, que ainda está apertada: quem chama segura os atalhos
    /// até ela ser solta.
    pub recorded: &'a mut Option<Key>,
}

pub struct UserSettings {
    tab: Tab,
    original: Draft,
    draft: Draft,
    /// Acabou de salvar: até o banco devolver o novo valor (ou 3 s), a janela não volta ao antigo.
    saved: Option<Instant>,
    /// O seletor de "outra cor" está aberto.
    picking: bool,
    /// Ação cujo atalho está sendo gravado: a próxima combinação apertada vira o atalho.
    recording: Option<Shortcut>,
    /// Por que a última combinação apertada não serviu.
    refused: &'static str,
    /// Um clique fora acabou de desistir da gravação: ele não fecha a janela.
    gave_up: bool,
}

/// Título pequeno de um campo.
fn field_label(ui: &mut Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .font(theme::bold(11.0))
            .color(theme::MUTED),
    );
    ui.add_space(6.0);
}

fn note(ui: &mut Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .font(theme::regular(12.5))
            .color(theme::MUTED),
    );
}

/// Uma escolha entre poucas, em botões lado a lado que ocupam a largura toda (`.segmented.wide` do
/// site). Devolve a que foi clicada, se mudou.
fn segmented(ui: &mut Ui, id: &str, width: f32, options: &[&str], on: usize) -> Option<usize> {
    const GAP: f32 = 2.0;
    let (area, _) = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
    let painter = ui.painter().clone();
    painter.rect_filled(area, 9.0, theme::PANEL);
    painter.rect_stroke(area, 9.0, (1.0, theme::BORDER), egui::StrokeKind::Inside);
    let inner = area.shrink(3.0);
    let count = options.len() as f32;
    let each = (inner.width() - GAP * (count - 1.0)) / count;
    let mut clicked = None;
    for (index, label) in options.iter().enumerate() {
        let rect = Rect::from_min_size(
            pos2(inner.left() + index as f32 * (each + GAP), inner.top()),
            vec2(each, inner.height()),
        );
        let response = ui
            .interact(rect, ui.scope_id().with((id, index)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let chosen = index == on;
        if chosen {
            painter.rect_filled(rect, 6.0, theme::SURFACE_3);
        } else if response.hovered() {
            painter.rect_filled(rect, 6.0, theme::SURFACE);
        }
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            *label,
            theme::semibold(13.0),
            if chosen || response.hovered() {
                theme::TEXT
            } else {
                theme::MUTED
            },
        );
        if response.clicked() && !chosen {
            clicked = Some(index);
        }
    }
    clicked
}

/// Cartão com título, explicação e a chave liga/desliga (`Switch` do site). Devolve se foi clicado.
fn switch_row(ui: &mut Ui, width: f32, title: &str, hint: &str, on: bool) -> bool {
    const PAD: f32 = 14.0;
    const SWITCH: egui::Vec2 = vec2(40.0, 24.0);
    let painter = ui.painter().clone();
    let room = width - PAD * 2.0 - 14.0 - SWITCH.x;
    let title = painter.layout_no_wrap(title.to_owned(), theme::semibold(13.5), theme::TEXT);
    let hint = painter.layout(hint.to_owned(), theme::regular(12.5), theme::MUTED, room);
    let height = PAD * 2.0 + title.size().y + 3.0 + hint.size().y;
    let (row, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    painter.rect_filled(row, 10.0, theme::SURFACE);
    let top = row.top() + PAD;
    let below = top + title.size().y + 3.0;
    painter.galley(pos2(row.left() + PAD, top), title, theme::TEXT);
    painter.galley(pos2(row.left() + PAD, below), hint, theme::MUTED);
    switch(
        &painter,
        Rect::from_min_size(
            pos2(
                row.right() - PAD - SWITCH.x,
                row.center().y - SWITCH.y / 2.0,
            ),
            SWITCH,
        ),
        on,
        true,
    );
    response.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// Aviso amarelo, no alto de uma aba.
fn warning(ui: &mut Ui, width: f32, text: &str) {
    let painter = ui.painter().clone();
    let label = painter.layout(
        text.to_owned(),
        theme::regular(12.5),
        theme::WARNING,
        width - 24.0,
    );
    let (rect, _) = ui.allocate_exact_size(vec2(width, label.size().y + 16.0), Sense::hover());
    painter.rect_filled(rect, 8.0, theme::WARNING.gamma_multiply(0.12));
    painter.galley(
        pos2(rect.left() + 12.0, rect.top() + 8.0),
        label,
        theme::WARNING,
    );
}

/// Aparência: o tamanho de tudo e o modo compacto. Vale na hora.
fn appearance(ui: &mut Ui, prefs: &mut Prefs) {
    let width = ui.available_width().min(COLUMN);
    ui.set_max_width(width);
    field_label(ui, "TAMANHO DA INTERFACE");
    let labels: Vec<String> = ZOOMS.iter().map(|zoom| format!("{zoom}%")).collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let on = ZOOMS.iter().position(|zoom| *zoom == prefs.zoom);
    if let Some(index) = segmented(ui, "tamanho", width, &labels, on.unwrap_or(usize::MAX)) {
        prefs.zoom = ZOOMS[index];
    }
    ui.add_space(8.0);
    note(
        ui,
        "Aumenta ou diminui tudo: textos, botões e listas. O vídeo das lives não muda de qualidade.",
    );
    ui.add_space(18.0);
    if switch_row(
        ui,
        width,
        "Modo compacto",
        "Linhas mais baixas na lista de canais e de pessoas, para caber mais na tela.",
        prefs.compact,
    ) {
        prefs.compact = !prefs.compact;
    }
    ui.add_space(12.0);
    note(ui, "A aparência fica guardada neste aparelho.");
    ui.add_space(8.0);
}

/// Avisos e status: o aviso de live, a notificação do Windows e o ausente automático (o app nativo
/// não toca sons). Quem chama cuida de apresentar o app ao Windows quando a notificação é ligada.
fn notices(ui: &mut Ui, prefs: &mut Prefs) {
    let width = ui.available_width().min(COLUMN);
    ui.set_max_width(width);
    if switch_row(
        ui,
        width,
        "Aviso de live",
        "Conectado num canal, você é avisado quando alguém começa uma live em outro canal da mesma \
         categoria. Sem estar conectado, o Nimbo não avisa. Para não ser avisado de uma pessoa, \
         desligue o sino no cartão dela.",
        prefs.live_alerts,
    ) {
        prefs.live_alerts = !prefs.live_alerts;
    }
    ui.add_space(10.0);
    if switch_row(
        ui,
        width,
        "Notificação do Windows",
        "Com o Nimbo minimizado ou atrás de outro programa, o aviso de live aparece também como \
         notificação do Windows. Em não perturbe, não aparece.",
        prefs.system_alerts,
    ) {
        prefs.system_alerts = !prefs.system_alerts;
    }
    ui.add_space(10.0);
    if switch_row(
        ui,
        width,
        "Ausente automático",
        &format!(
            "Depois de {IDLE_MINUTES} min sem mexer no computador você aparece como ausente, e volta \
             ao mexer. Transmitindo, não."
        ),
        prefs.auto_idle,
    ) {
        prefs.auto_idle = !prefs.auto_idle;
    }
    ui.add_space(12.0);
    note(ui, "Estas escolhas ficam guardadas neste aparelho.");
    ui.add_space(8.0);
}

/// Transmissão: resolução, quadros por segundo e som da live. `live`: há uma transmissão no ar.
fn stream(ui: &mut Ui, prefs: &mut Prefs, live: bool) {
    let width = ui.available_width().min(COLUMN);
    ui.set_max_width(width);
    if live {
        warning(ui, width, "As mudanças valem para a próxima transmissão.");
        ui.add_space(14.0);
    }
    let half = (width - 12.0) / 2.0;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        ui.vertical(|ui| {
            field_label(ui, "RESOLUÇÃO");
            let on = usize::from(prefs.height >= 1080);
            if let Some(index) = segmented(ui, "resolucao", half, &["720p", "1080p"], on) {
                prefs.height = [720, 1080][index];
            }
        });
        ui.vertical(|ui| {
            field_label(ui, "QUADROS POR SEGUNDO");
            let on = usize::from(prefs.fps >= 60);
            if let Some(index) = segmented(ui, "quadros", half, &["30 FPS", "60 FPS"], on) {
                prefs.fps = [30, 60][index];
            }
        });
    });
    ui.add_space(18.0);
    field_label(ui, "ÁUDIO");
    const AUDIO: [StreamAudio; 3] = [
        StreamAudio::Program,
        StreamAudio::Computer,
        StreamAudio::Silent,
    ];
    let on = AUDIO.iter().position(|audio| *audio == prefs.audio);
    if let Some(index) = segmented(
        ui,
        "audio",
        width,
        &["Jogo ou janela", "Computador", "Sem áudio"],
        on.unwrap_or(0),
    ) {
        prefs.audio = AUDIO[index];
    }
    ui.add_space(8.0);
    note(
        ui,
        match prefs.audio {
            StreamAudio::Program => {
                "Só o som do jogo ou programa escolhido vai para a live; as vozes do Discord ficam de \
                 fora. Ao transmitir a tela inteira, vai o som do computador, também sem as vozes dos \
                 apps de chamada. Se o jogo ficar sem som, use \"Computador\"."
            }
            StreamAudio::Computer => {
                "Todo o som do computador vai para a live, menos as vozes dos apps de chamada \
                 (Discord, TeamSpeak, Teams, Zoom...): quem está na chamada com você não se ouve. O \
                 som das lives que você assiste no Nimbo também fica de fora."
            }
            StreamAudio::Silent => "Somente vídeo.",
        },
    );
    ui.add_space(18.0);
    note(
        ui,
        "Cada pessoa assistindo usa parte do seu upload. Com muitos espectadores, 720p ou 30 FPS \
         deixam a live mais estável.",
    );
    ui.add_space(12.0);
    note(ui, "Estas escolhas ficam guardadas neste aparelho.");
    ui.add_space(8.0);
}

impl UserSettings {
    pub fn open(data: &Snapshot, tab: Tab) -> Self {
        let draft = Self::read(data);
        Self {
            tab,
            original: draft.clone(),
            draft,
            saved: None,
            picking: false,
            recording: None,
            refused: "",
            gave_up: false,
        }
    }

    /// A pessoa está gravando um atalho: os atalhos ficam em pausa (sem isso, o atalho antigo
    /// dispararia a ação em vez de ser lido).
    pub fn recording(&self) -> bool {
        self.recording.is_some()
    }

    /// O perfil como a pessoa gravou (sem o apelido dado pelo proprietário).
    fn read(data: &Snapshot) -> Draft {
        let card = data.cards.get(&data.uid).cloned().unwrap_or_default();
        Draft {
            name: data.chosen_name(&data.uid).unwrap_or_default().to_owned(),
            accent: card.accent,
            about: card.about,
        }
    }

    fn dirty(&self) -> bool {
        self.draft.name.trim() != self.original.name
            || self.draft.accent != self.original.accent
            || self.draft.about.trim() != self.original.about
    }

    /// Pedido de fechar (X, Esc, clique fora).
    fn close(&self) -> Event {
        if self.dirty() {
            Event::AskClose
        } else {
            Event::Close
        }
    }

    /// `custom`: o status personalizado em vigor. `version`: o que aparece no pé da navegação.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        data: &Snapshot,
        images: &mut Images,
        custom: Option<&CustomStatus>,
        version: &str,
        mut device: Device<'_>,
    ) -> Option<Event> {
        // Sem alteração pendente, a janela acompanha o banco (acabou de salvar, ou mudou em outro
        // aparelho).
        let fresh = Self::read(data);
        if fresh == self.original {
            self.saved = None;
        } else if !self.dirty() && !self.saved.is_some_and(|at| at.elapsed().as_secs() < 3) {
            self.original = fresh.clone();
            self.draft = fresh;
        }
        let screen = ctx.content_rect();
        let size = vec2(
            820.0_f32.min(screen.width() - 40.0),
            580.0_f32.min(screen.height() - 40.0),
        );
        let frame = egui::Frame::new()
            .fill(theme::BG)
            .stroke((1.0, theme::BORDER))
            .corner_radius(14.0);
        let mut event = None;
        let modal = egui::Modal::new(egui::Id::unique("configuracoes-da-pessoa"))
            .frame(frame)
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                let nav = Rect::from_min_max(rect.min, pos2(rect.left() + 210.0, rect.bottom()));
                ui.painter().rect_filled(
                    nav,
                    egui::CornerRadius {
                        nw: 14,
                        sw: 14,
                        ne: 0,
                        se: 0,
                    },
                    theme::SIDEBAR,
                );
                self.nav(ui, nav, version, &mut event);
                let body = Rect::from_min_max(pos2(nav.right(), rect.top()), rect.max);
                self.body(ui, body, data, images, custom, &mut device, &mut event);
            });
        // O clique que desistiu de gravar um atalho não fecha a janela.
        if event.is_none() && modal.should_close() && !self.gave_up {
            event = Some(self.close());
        }
        if ctx.input(|input| input.pointer.any_released() || !input.pointer.any_down()) {
            self.gave_up = false;
        }
        event
    }

    fn nav(&mut self, ui: &mut Ui, nav: Rect, version: &str, event: &mut Option<Event>) {
        let painter = ui.painter().clone();
        painter.text(
            pos2(nav.left() + 18.0, nav.top() + 34.0),
            egui::Align2::LEFT_CENTER,
            "Configurações",
            theme::bold(15.0),
            theme::TEXT,
        );
        let mut y = nav.top() + 64.0;
        for (tab, label, glyph) in TABS {
            let row =
                Rect::from_min_size(pos2(nav.left() + 10.0, y), vec2(nav.width() - 20.0, 34.0));
            let response = ui.interact(row, ui.scope_id().with(("aba", label)), Sense::click());
            let on = self.tab == tab;
            if on || response.hovered() {
                painter.rect_filled(row, 6.0, if on { theme::SURFACE_2 } else { theme::SURFACE });
            }
            let color = if on { theme::TEXT } else { theme::MUTED };
            icon(
                &painter,
                pos2(row.left() + 10.0 + 8.0, row.center().y),
                glyph,
                15.0,
                color,
            );
            painter.text(
                pos2(row.left() + 34.0, row.center().y),
                egui::Align2::LEFT_CENTER,
                label,
                theme::semibold(13.5),
                color,
            );
            if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.tab = tab;
                self.recording = None;
            }
            y += 38.0;
        }
        painter.text(
            pos2(nav.left() + 20.0, nav.bottom() - 16.0),
            egui::Align2::LEFT_CENTER,
            format!("Nimbo {version}"),
            theme::regular(11.0),
            theme::MUTED.gamma_multiply(0.7),
        );
        let row = Rect::from_min_size(
            pos2(nav.left() + 10.0, nav.bottom() - 30.0 - 34.0),
            vec2(nav.width() - 20.0, 34.0),
        );
        painter.hline(row.x_range(), row.top() - 10.0, (1.0, theme::BORDER));
        let response = ui.interact(row, ui.scope_id().with("sair"), Sense::click());
        if response.hovered() {
            painter.rect_filled(row, 6.0, theme::DANGER.gamma_multiply(0.18));
        }
        icon(
            &painter,
            pos2(row.left() + 10.0 + 8.0, row.center().y),
            Icon::LogOut,
            15.0,
            theme::DANGER,
        );
        painter.text(
            pos2(row.left() + 34.0, row.center().y),
            egui::Align2::LEFT_CENTER,
            "Sair da conta",
            theme::semibold(13.5),
            theme::DANGER,
        );
        if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            *event = Some(Event::SignOut);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn body(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        data: &Snapshot,
        images: &mut Images,
        custom: Option<&CustomStatus>,
        device: &mut Device<'_>,
        event: &mut Option<Event>,
    ) {
        let painter = ui.painter().clone();
        let title = TABS
            .iter()
            .find(|(tab, ..)| *tab == self.tab)
            .map_or("", |(_, label, _)| *label);
        painter.text(
            pos2(body.left() + 28.0, body.top() + 34.0),
            egui::Align2::LEFT_CENTER,
            title,
            theme::bold(19.0),
            theme::TEXT,
        );
        let close = Rect::from_center_size(
            pos2(body.right() - 26.0, body.top() + 30.0),
            vec2(32.0, 32.0),
        );
        let response = ui.interact(close, ui.scope_id().with("fechar"), Sense::click());
        if response.hovered() {
            painter.rect_filled(close, 8.0, theme::SURFACE_2);
        }
        icon(
            &painter,
            close.center(),
            Icon::X,
            18.0,
            if response.hovered() {
                theme::TEXT
            } else {
                theme::MUTED
            },
        );
        if response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Fechar (Esc)")
            .clicked()
        {
            *event = Some(self.close());
        }
        let unsaved = self.tab == Tab::Profile && self.dirty();
        let bar = if unsaved { 64.0 } else { 0.0 };
        let content = Rect::from_min_max(
            pos2(body.left() + 28.0, body.top() + 64.0),
            pos2(body.right() - 28.0, body.bottom() - 12.0 - bar),
        );
        let mut inner = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(content)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(&mut inner, |ui| match self.tab {
                Tab::Profile => self.profile(ui, data, images, custom, event),
                Tab::Appearance => appearance(ui, device.prefs),
                Tab::Notices => notices(ui, device.prefs),
                Tab::Stream => stream(ui, device.prefs, device.live),
                Tab::Shortcuts => self.shortcuts(ui, device, event),
            });
        if unsaved {
            let bar = Rect::from_min_max(
                pos2(body.left() + 16.0, body.bottom() - 12.0 - 52.0),
                pos2(body.right() - 16.0, body.bottom() - 12.0),
            );
            self.unsaved(ui, bar, event);
        }
    }

    fn profile(
        &mut self,
        ui: &mut Ui,
        data: &Snapshot,
        images: &mut Images,
        custom: Option<&CustomStatus>,
        event: &mut Option<Event>,
    ) {
        let width = ui.available_width().min(COLUMN);
        // Como o topo do cartão vai ficar: a faixa na cor escolhida e a foto por cima.
        let (preview, _) = ui.allocate_exact_size(vec2(width, 84.0), Sense::hover());
        let painter = ui.painter().clone();
        card::banner(
            &painter,
            Rect::from_min_size(preview.min, vec2(width, 44.0)),
            10,
            true,
            theme::hex(&self.draft.accent),
        );
        let center = pos2(preview.left() + 14.0 + 33.0, preview.top() + 18.0 + 33.0);
        painter.circle_filled(center, 33.0, theme::BG);
        let ctx = ui.ctx().clone();
        let texture = data
            .avatars
            .get(&data.uid)
            .and_then(|source| images.get(&ctx, source));
        photo(&painter, center, 56.0, &self.draft.name, texture.as_ref());
        painter.text(
            pos2(center.x + 33.0 + 10.0, preview.top() + 44.0 + 20.0),
            egui::Align2::LEFT_CENTER,
            "A foto é trocada pelo site ou pelo app oficial.",
            theme::regular(12.5),
            theme::MUTED,
        );
        ui.add_space(14.0);

        field_label(ui, "NOME");
        text_field(ui, &mut self.draft.name, width, NICKNAME_MAX, "");
        if let Some(error) = profile::nickname_error(&self.draft.name) {
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(error)
                    .font(theme::regular(12.5))
                    .color(theme::DANGER),
            );
        }
        ui.add_space(18.0);

        field_label(ui, "COR DO SEU CARTÃO");
        self.palette(ui);
        ui.add_space(18.0);

        field_label(ui, "SOBRE MIM");
        egui::Frame::new()
            .fill(theme::PANEL)
            .stroke((1.0, theme::BORDER))
            .corner_radius(8.0)
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut self.draft.about)
                        .frame(egui::Frame::NONE)
                        .desired_width(width - 22.0)
                        .desired_rows(3)
                        .char_limit(ABOUT_MAX)
                        .font(theme::regular(14.0))
                        .text_color(theme::TEXT)
                        .hint_text(
                            egui::RichText::new(
                                "Uma frase sobre você, o que joga, quando costuma aparecer…",
                            )
                            .color(theme::MUTED),
                        ),
                );
            });
        ui.add_space(4.0);
        let (counter, _) = ui.allocate_exact_size(vec2(width, 16.0), Sense::hover());
        ui.painter().text(
            counter.right_center(),
            egui::Align2::RIGHT_CENTER,
            format!("{}/{ABOUT_MAX}", self.draft.about.encode_utf16().count()),
            theme::regular(12.0),
            theme::MUTED,
        );
        ui.add_space(14.0);

        // Status personalizado: é gravado na hora, na caixa dele.
        let (row, _) = ui.allocate_exact_size(vec2(width, 64.0), Sense::hover());
        let painter = ui.painter().clone();
        painter.rect_filled(row, 10.0, theme::SURFACE);
        let label = if custom.is_some() {
            "Editar"
        } else {
            "Definir"
        };
        let button_size = vec2(button_width(ui, label, false), 34.0);
        let button = Rect::from_min_size(
            pos2(
                row.right() - 14.0 - button_size.x,
                row.center().y - button_size.y / 2.0,
            ),
            button_size,
        );
        icon(
            &painter,
            pos2(row.left() + 14.0 + 7.0, row.top() + 22.0),
            Icon::Smile,
            14.0,
            theme::TEXT,
        );
        painter.text(
            pos2(row.left() + 14.0 + 20.0, row.top() + 22.0),
            egui::Align2::LEFT_CENTER,
            "Status personalizado",
            theme::semibold(13.5),
            theme::TEXT,
        );
        let detail = match custom {
            Some(custom) => [custom.emoji.as_str(), custom.text.as_str()]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" "),
            None => "Uma frase e um emoji ao lado do seu nome, com hora para sair.".to_owned(),
        };
        let detail = theme::line(
            &painter,
            &detail,
            theme::regular(12.5),
            theme::MUTED,
            button.left() - row.left() - 28.0,
        );
        painter.galley(
            pos2(row.left() + 14.0, row.top() + 42.0 - detail.size().y / 2.0),
            detail,
            theme::MUTED,
        );
        if button_at(
            ui,
            button,
            ui.scope_id().with("status-personalizado"),
            label,
            None,
            Kind::Ghost,
            true,
        )
        .clicked()
        {
            *event = Some(Event::Custom);
        }
        ui.add_space(12.0);
        note(
            ui,
            "O perfil é o que as pessoas veem ao clicar em você na lista de pessoas.",
        );
        ui.add_space(8.0);
    }

    /// Atalhos globais: cada ação com a sua combinação. Clicar no botão começa a gravar; a próxima
    /// tecla apertada, sozinha ou com Ctrl, Alt e Shift, vira o atalho (Esc ou clicar fora
    /// desiste). Vale na hora.
    fn shortcuts(&mut self, ui: &mut Ui, device: &mut Device<'_>, event: &mut Option<Event>) {
        const PAD: f32 = 14.0;
        const KEY: egui::Vec2 = vec2(168.0, 34.0);
        const CLEAR: f32 = 32.0;
        const LISTENED: &str =
            "O Nimbo só escuta essa tecla: ela continua valendo nos outros programas.";
        const LISTENED_TYPING: &str = "O Nimbo só escuta essa tecla: ela continua valendo nos outros \
             programas. É tecla de escrever: o atalho dispara também quando você digita.";
        let width = ui.available_width().min(COLUMN);
        ui.set_max_width(width);
        note(
            ui,
            "Valem com o Nimbo atrás de outro programa, até de um jogo em tela cheia. Clique no botão \
             de uma ação e aperte a tecla que quiser, sozinha ou com Ctrl, Alt e Shift: qualquer tecla \
             do teclado serve, menos a tecla Windows. Esc desiste.",
        );
        ui.add_space(12.0);
        // Gravando: as teclas são do atalho, não da janela (Esc não fecha, Tab não muda o foco). Elas
        // vêm da mensagem do Windows à janela (`typed.rs`), que conhece o teclado inteiro; Ctrl, Alt
        // e Shift continuam chegando à interface, para o "Ctrl + …" do botão.
        let mut modifiers = egui::Modifiers::NONE;
        if let Some(action) = self.recording {
            let focused = ui.input_mut(|input| {
                input
                    .events
                    .retain(|event| !matches!(event, egui::Event::Key { .. }));
                modifiers = input.modifiers;
                input.focused
            });
            let (escape, print_screen) = (Key::named("Escape"), Key::named("PrintScreen"));
            let typed = typed::take();
            for (at, pressed) in typed.iter().enumerate() {
                // O Print Screen só chega à janela quando é solto: é aí que ele vira o atalho. As
                // outras teclas valem ao apertar.
                let on_release = Some(pressed.key) == print_screen;
                if pressed.down == on_release {
                    continue;
                }
                if Some(pressed.key) == escape {
                    self.recording = None;
                    break;
                }
                match shortcuts::read_key(pressed) {
                    Ok(keys) => {
                        // A tecla ainda está no fundo: os atalhos só voltam quando ela for solta
                        // (senão o atalho novo dispararia pela repetição do teclado).
                        let released = typed[at + 1..]
                            .iter()
                            .any(|later| later.key == pressed.key && !later.down);
                        if pressed.down && !released {
                            *device.recorded = Some(pressed.key);
                        }
                        if let Some(other) = device.prefs.set_shortcut(action, Some(keys)) {
                            *event = Some(Event::Notice(format!(
                                "{} ficou sem atalho: a combinação agora é de {}.",
                                other.title(),
                                action.title()
                            )));
                        }
                        self.recording = None;
                        break;
                    }
                    Err(reason) => self.refused = reason,
                }
            }
            // A janela perdeu o foco: desiste.
            if !focused {
                self.recording = None;
            }
        }
        // O botão da ação que está gravando, para saber se um clique foi fora dele.
        let mut recording_button = None;
        for action in Shortcut::ALL {
            let on = self.recording == Some(action);
            let keys = device.prefs.shortcuts.get(&action).cloned();
            let problem = if on {
                self.refused
            } else {
                device.problems.get(&action).copied().unwrap_or("")
            };
            let painter = ui.painter().clone();
            let room = width - PAD * 2.0 - 14.0 - KEY.x - 6.0 - CLEAR;
            let title = painter.layout_no_wrap(
                action.title().to_owned(),
                theme::semibold(13.5),
                theme::TEXT,
            );
            let hint = painter.layout(
                action.hint().to_owned(),
                theme::regular(12.5),
                theme::MUTED,
                room,
            );
            let bad = !problem.is_empty();
            // Embaixo da ação: por que o atalho não vale, ou que o Nimbo só escuta a tecla.
            let (remark, tone) = if bad {
                (problem, theme::DANGER)
            } else if !on && keys.is_some() && device.shared.contains(&action) {
                let typing = keys.as_deref().is_some_and(shortcuts::fires_while_typing);
                (
                    if typing { LISTENED_TYPING } else { LISTENED },
                    theme::MUTED,
                )
            } else {
                ("", theme::MUTED)
            };
            let problem = (!remark.is_empty())
                .then(|| painter.layout(remark.to_owned(), theme::regular(12.5), tone, room));
            let text = title.size().y
                + 3.0
                + hint.size().y
                + problem.as_ref().map_or(0.0, |line| 3.0 + line.size().y);
            let (row, _) =
                ui.allocate_exact_size(vec2(width, (PAD * 2.0 + text).max(62.0)), Sense::hover());
            painter.rect_filled(row, 10.0, theme::SURFACE);
            let top = row.center().y - text / 2.0;
            let below = top + title.size().y + 3.0;
            let after = below + hint.size().y + 3.0;
            painter.galley(pos2(row.left() + PAD, top), title, theme::TEXT);
            painter.galley(pos2(row.left() + PAD, below), hint, theme::MUTED);
            if let Some(line) = problem {
                painter.galley(pos2(row.left() + PAD, after), line, tone);
            }
            let clear = Rect::from_min_size(
                pos2(row.right() - PAD - CLEAR, row.center().y - CLEAR / 2.0),
                vec2(CLEAR, CLEAR),
            );
            let button = Rect::from_min_size(
                pos2(clear.left() - 6.0 - KEY.x, row.center().y - KEY.y / 2.0),
                KEY,
            );
            let response = ui
                .interact(
                    button,
                    ui.scope_id().with(("atalho", action.key())),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            let (fill, border) = match (on, response.hovered(), bad) {
                (true, ..) => (theme::PRIMARY.gamma_multiply(0.25), theme::PRIMARY),
                (false, hovered, bad) => (
                    if hovered {
                        theme::SURFACE_3
                    } else {
                        theme::SURFACE_2
                    },
                    if bad { theme::DANGER } else { theme::BORDER },
                ),
            };
            if on {
                painter.rect_filled(
                    button.expand(3.0),
                    11.0,
                    theme::PRIMARY.gamma_multiply(0.25),
                );
                recording_button = Some(button);
            }
            painter.rect_filled(button, 8.0, fill);
            painter.rect_stroke(button, 8.0, (1.0, border), egui::StrokeKind::Inside);
            let held = shortcuts::held(modifiers);
            let label = match (on, &keys) {
                (true, _) if !held.is_empty() => format!("{held} + …"),
                (true, _) => "Aperte as teclas…".to_owned(),
                (false, Some(keys)) => shortcuts::label(keys),
                (false, None) => "Definir atalho".to_owned(),
            };
            let label = theme::line(
                &painter,
                &label,
                theme::semibold(13.0),
                theme::TEXT,
                KEY.x - 16.0,
            );
            painter.galley(button.center() - label.size() / 2.0, label, theme::TEXT);
            if response.clicked() {
                self.refused = "";
                self.recording = if on { None } else { Some(action) };
            }
            // "Tirar o atalho": só quando há um, e não durante a gravação.
            if keys.is_some() && !on {
                let response = ui.interact(
                    clear,
                    ui.scope_id().with(("tirar-atalho", action.key())),
                    Sense::click(),
                );
                if icon_button_at(ui, clear, response, Icon::X, 15.0, "Tirar o atalho", false)
                    .clicked()
                {
                    device.prefs.set_shortcut(action, None);
                }
            } else {
                icon(
                    &painter,
                    clear.center(),
                    Icon::X,
                    15.0,
                    theme::MUTED.gamma_multiply(0.4),
                );
            }
            ui.add_space(8.0);
        }
        // Um clique fora do botão desiste da gravação (e não fecha a janela).
        if let Some(button) = recording_button {
            let outside = ui.input(|input| {
                input.pointer.any_pressed()
                    && input
                        .pointer
                        .interact_pos()
                        .is_none_or(|at| !button.contains(at))
            });
            if outside {
                self.recording = None;
                self.gave_up = true;
            }
            // O "Ctrl + …" acompanha as teclas apertadas.
            ui.ctx().request_repaint();
        }
        ui.add_space(4.0);
        note(
            ui,
            "Combinação com Ctrl ou Alt e tecla de função ficam só com o Nimbo enquanto ele estiver \
             aberto, sem chegar aos outros programas: escolha uma que você não use no jogo. Tecla \
             sozinha (uma letra, o Num Lock), combinação que quase todo programa usa (Ctrl+C, Alt+F4) \
             e as que o Windows não deixa pegar (o F12, ou uma que outro programa já pegou) o Nimbo \
             só escuta: valem nele e continuam valendo nos outros programas; com um programa aberto \
             como administrador na frente, o Nimbo não recebe essas teclas. Os atalhos ficam \
             guardados neste aparelho.",
        );
        ui.add_space(8.0);
    }

    /// As cores do cartão: a paleta do site e, por último, "outra cor".
    fn palette(&mut self, ui: &mut Ui) {
        const SIDE: f32 = 32.0;
        const GAP: f32 = 8.0;
        let count = ACCENTS.len() + 1;
        let (area, _) = ui.allocate_exact_size(
            vec2(count as f32 * (SIDE + GAP) - GAP, SIDE),
            Sense::hover(),
        );
        let other = !self.draft.accent.is_empty() && !ACCENTS.contains(&self.draft.accent.as_str());
        let painter = ui.painter().clone();
        // As cores da paleta e, no fim, "outra cor".
        let swatches = ACCENTS.iter().copied().map(Some).chain([None]);
        for (index, accent) in swatches.enumerate() {
            let swatch = Rect::from_min_size(
                pos2(area.left() + index as f32 * (SIDE + GAP), area.top()),
                vec2(SIDE, SIDE),
            );
            let response = ui
                .interact(swatch, ui.scope_id().with(("cor", index)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            let (color, on) = match accent {
                // A primeira é a cor do Nimbo: vale para quem não escolheu nenhuma.
                Some(accent) => (
                    theme::hex(accent).unwrap_or(theme::PRIMARY_STRONG),
                    if self.draft.accent.is_empty() {
                        index == 0
                    } else {
                        self.draft.accent == accent
                    },
                ),
                None => (
                    theme::hex(&self.draft.accent)
                        .filter(|_| other)
                        .unwrap_or(theme::SURFACE_3),
                    other,
                ),
            };
            painter.rect_filled(swatch, 8.0, color);
            if on || response.hovered() {
                painter.rect_stroke(
                    swatch.expand(2.0),
                    10.0,
                    (2.0, if on { Color32::WHITE } else { theme::MUTED }),
                    egui::StrokeKind::Outside,
                );
            }
            let glyph = match (on, accent.is_none()) {
                (true, _) => Some(Icon::Check),
                (false, true) => Some(Icon::Plus),
                (false, false) => None,
            };
            if let Some(glyph) = glyph {
                icon(&painter, swatch.center(), glyph, 15.0, Color32::WHITE);
            }
            match accent {
                None => {
                    if response.on_hover_text("Outra cor").clicked() {
                        self.picking = !self.picking;
                    }
                }
                Some(accent) if response.clicked() => {
                    self.picking = false;
                    self.draft.accent = if index == 0 {
                        String::new()
                    } else {
                        accent.to_owned()
                    };
                }
                Some(_) => {}
            }
        }
        if self.picking {
            ui.add_space(10.0);
            let mut color = theme::hex(&self.draft.accent).unwrap_or(theme::PRIMARY_STRONG);
            if egui::color_picker::color_picker_color32(
                ui,
                &mut color,
                egui::color_picker::Alpha::Opaque,
            ) {
                self.draft.accent = format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b());
            }
        }
    }

    /// Barra de "alterações não salvas" do perfil.
    fn unsaved(&mut self, ui: &mut Ui, bar: Rect, event: &mut Option<Event>) {
        let painter = ui.painter().clone();
        painter.rect_filled(
            bar.translate(vec2(0.0, 4.0)),
            10.0,
            Color32::from_black_alpha(70),
        );
        painter.rect_filled(bar, 10.0, Color32::from_rgb(0x11, 0x17, 0x2a));
        painter.rect_stroke(bar, 10.0, (1.0, theme::BORDER), egui::StrokeKind::Inside);
        let problem = profile::nickname_error(&self.draft.name);
        let text = problem.map_or(
            "Cuidado: há alterações não salvas.".to_owned(),
            |error| format!("Nome: {}", error.to_lowercase()),
        );
        let color = if problem.is_some() {
            theme::WARNING
        } else {
            theme::TEXT
        };
        let save = Rect::from_min_size(
            pos2(bar.right() - 12.0 - 150.0, bar.center().y - 17.0),
            vec2(150.0, 34.0),
        );
        let undo = Rect::from_min_size(
            pos2(save.left() - 8.0 - 92.0, bar.center().y - 17.0),
            vec2(92.0, 34.0),
        );
        let label = theme::line(
            &painter,
            &text,
            theme::regular(13.5),
            color,
            undo.left() - bar.left() - 28.0,
        );
        painter.galley(
            pos2(bar.left() + 16.0, bar.center().y - label.size().y / 2.0),
            label,
            color,
        );
        if button_at(
            ui,
            undo,
            ui.scope_id().with("desfazer"),
            "Desfazer",
            None,
            Kind::Ghost,
            true,
        )
        .clicked()
        {
            self.draft = self.original.clone();
            self.picking = false;
        }
        let ok = problem.is_none();
        let response = button_at(
            ui,
            save,
            ui.scope_id().with("salvar"),
            "Salvar alterações",
            None,
            Kind::Primary,
            ok,
        );
        if ok
            && (response.clicked() || ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::S)))
        {
            let draft = Draft {
                name: self.draft.name.trim().to_owned(),
                accent: self.draft.accent.clone(),
                about: self.draft.about.trim().to_owned(),
            };
            *event = Some(Event::Save(Op::SaveProfile {
                name: draft.name.clone(),
                accent: draft.accent.clone(),
                about: draft.about.clone(),
            }));
            // Fica como salvo já: a resposta do banco chega em seguida e confirma (ou o aviso diz que
            // não).
            self.draft = draft.clone();
            self.original = draft;
            self.saved = Some(Instant::now());
        }
    }
}
