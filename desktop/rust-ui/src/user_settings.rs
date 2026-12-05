//! Configurações da pessoa, num lugar só (`src/components/UserSettings.tsx` do site). O perfil vai
//! para o banco (é o que os outros veem), com barra de "alterações não salvas"; o resto fica guardado
//! neste aparelho e vale na hora.

use std::time::Instant;

use egui::{Color32, CursorIcon, Rect, Sense, Ui, pos2, vec2};
use lucide_icons::Icon;
use nimbo_core::community::{CustomStatus, Snapshot};
use nimbo_core::profile::{self, ABOUT_MAX, ACCENTS, NICKNAME_MAX};

use crate::card;
use crate::images::Images;
use crate::ops::Op;
use crate::theme;
use crate::widgets::{Kind, button_at, button_width, icon, photo, text_field};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Profile,
}

const TABS: [(Tab, &str, Icon); 1] = [(Tab::Profile, "Meu perfil", Icon::User)];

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
}

pub struct UserSettings {
    tab: Tab,
    original: Draft,
    draft: Draft,
    /// Acabou de salvar: até o banco devolver o novo valor (ou 3 s), a janela não volta ao antigo.
    saved: Option<Instant>,
    /// O seletor de "outra cor" está aberto.
    picking: bool,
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

impl UserSettings {
    pub fn open(data: &Snapshot, tab: Tab) -> Self {
        let draft = Self::read(data);
        Self {
            tab,
            original: draft.clone(),
            draft,
            saved: None,
            picking: false,
        }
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
                self.body(ui, body, data, images, custom, &mut event);
            });
        if event.is_none() && modal.should_close() {
            event = Some(self.close());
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

    fn body(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        data: &Snapshot,
        images: &mut Images,
        custom: Option<&CustomStatus>,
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
        let width = ui.available_width().min(520.0);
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
