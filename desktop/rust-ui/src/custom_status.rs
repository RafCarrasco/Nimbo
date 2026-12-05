//! Status personalizado (`CustomStatusEditor` em `src/components/ProfileEditor.tsx` do site): uma frase
//! e um emoji embaixo do nome, que somem sozinhos no prazo escolhido.

use egui::{CursorIcon, Rect, Sense, Ui, vec2};
use nimbo_core::community::CustomStatus;
use nimbo_core::profile::{CUSTOM_MAX, Expiry};

use crate::clock;
use crate::emoji;
use crate::theme;
use crate::widgets::{Kind, button, text_field};

const WIDTH: f32 = 414.0;

pub struct CustomDialog {
    text: String,
    emoji: String,
    expiry: Expiry,
    /// O prazo que estava gravado (0: sem prazo), para "Manter como está".
    kept: f64,
    /// Já havia um status em vigor: dá para limpar.
    current: bool,
    focused: bool,
}

/// O que a caixa pediu neste quadro.
pub enum Event {
    Close,
    Save {
        text: String,
        emoji: String,
        expiry: Expiry,
        kept: f64,
    },
    Clear,
}

/// Título pequeno de cada parte da caixa.
fn label(ui: &mut Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .font(theme::bold(11.0))
            .color(theme::MUTED),
    );
    ui.add_space(6.0);
}

impl CustomDialog {
    /// `current`: o status em vigor, se houver.
    pub fn open(current: Option<&CustomStatus>) -> Self {
        let kept = current.map_or(0.0, |custom| custom.until);
        Self {
            text: current
                .map(|custom| custom.text.clone())
                .unwrap_or_default(),
            emoji: current
                .map(|custom| custom.emoji.clone())
                .unwrap_or_default(),
            expiry: if kept > 0.0 {
                Expiry::Keep
            } else {
                Expiry::Never
            },
            kept,
            current: current.is_some(),
            focused: false,
        }
    }

    /// As opções de prazo, quebrando a linha quando não cabem. A do prazo que já estava só aparece
    /// quando havia um.
    fn expiry_choice(&mut self, ui: &mut Ui) {
        let mut options = vec![
            Expiry::Never,
            Expiry::Minutes30,
            Expiry::Hour1,
            Expiry::Hours4,
            Expiry::Today,
        ];
        if self.kept > 0.0 {
            options.insert(0, Expiry::Keep);
        }
        let labels: Vec<String> = options
            .iter()
            .map(|option| match option {
                Expiry::Keep => {
                    format!("{} (até {})", option.label(), clock::hour_minute(self.kept))
                }
                _ => option.label().to_owned(),
            })
            .collect();
        let painter = ui.painter().clone();
        let galleys: Vec<_> = labels
            .iter()
            .map(|text| painter.layout_no_wrap(text.clone(), theme::semibold(12.5), theme::TEXT))
            .collect();
        // Primeiro decide as linhas, depois reserva a altura toda de uma vez.
        let mut spots = Vec::new();
        let (mut x, mut y) = (0.0, 0.0);
        for galley in &galleys {
            let width = galley.size().x + 24.0;
            if x > 0.0 && x + width > WIDTH {
                x = 0.0;
                y += 32.0 + 6.0;
            }
            spots.push((x, y, width));
            x += width + 6.0;
        }
        let (area, _) = ui.allocate_exact_size(vec2(WIDTH, y + 32.0), Sense::hover());
        for (index, ((x, y, width), galley)) in spots.into_iter().zip(galleys).enumerate() {
            let chip = Rect::from_min_size(area.min + vec2(x, y), vec2(width, 32.0));
            let response = ui
                .interact(chip, ui.scope_id().with(("prazo", index)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            let on = self.expiry == options[index];
            let fill = match (on, response.hovered()) {
                (true, _) => theme::PRIMARY.gamma_multiply(0.25),
                (false, true) => theme::SURFACE_3,
                (false, false) => theme::SURFACE_2,
            };
            painter.rect_filled(chip, 8.0, fill);
            if on {
                painter.rect_stroke(chip, 8.0, (1.5, theme::PRIMARY), egui::StrokeKind::Inside);
            }
            painter.galley(chip.center() - galley.size() / 2.0, galley, theme::TEXT);
            if response.clicked() {
                self.expiry = options[index];
            }
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Option<Event> {
        let frame = egui::Frame::new()
            .fill(theme::SURFACE)
            .stroke((1.0, theme::BORDER))
            .corner_radius(14.0)
            .inner_margin(egui::Margin::same(22));
        let mut event = None;
        let modal = egui::Modal::new(egui::Id::unique("status-personalizado"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(WIDTH);
                ui.label(
                    egui::RichText::new("CONTA")
                        .font(theme::bold(10.5))
                        .color(theme::MUTED),
                );
                ui.label(
                    egui::RichText::new("Status personalizado")
                        .font(theme::bold(17.0))
                        .color(theme::TEXT),
                );
                ui.add_space(14.0);
                label(ui, "O QUE ESTÁ ROLANDO?");
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let (square, _) = ui.allocate_exact_size(vec2(38.0, 38.0), Sense::hover());
                    ui.painter().rect_filled(square, 8.0, theme::PANEL);
                    let shown = if self.emoji.is_empty() {
                        "💬"
                    } else {
                        self.emoji.as_str()
                    };
                    emoji::draw(ui.painter(), square.center(), shown, 20.0);
                    let response = text_field(
                        ui,
                        &mut self.text,
                        WIDTH - 38.0 - 8.0,
                        CUSTOM_MAX,
                        "No trabalho até as 18h",
                    );
                    if !self.focused {
                        self.focused = true;
                        response.request_focus();
                    }
                });
                ui.add_space(14.0);
                label(ui, "EMOJI");
                emoji::grid(ui, &emoji::STATUS, &mut self.emoji, WIDTH);
                ui.add_space(14.0);
                label(ui, "LIMPAR DEPOIS DE");
                self.expiry_choice(ui);
                ui.add_space(12.0);
                ui.label(
                    egui::RichText::new(
                        "Aparece embaixo do seu nome para quem pode ver você, enquanto você estiver online.",
                    )
                    .font(theme::regular(12.5))
                    .color(theme::MUTED),
                );
                ui.add_space(18.0);
                let empty = self.text.trim().is_empty() && self.emoji.is_empty();
                let mut save = !empty && ui.input(|input| input.key_pressed(egui::Key::Enter));
                ui.horizontal(|ui| {
                    if self.current
                        && button(ui, "Limpar status", None, Kind::Ghost, true).clicked()
                    {
                        event = Some(Event::Clear);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if button(ui, "Salvar", None, Kind::Primary, !empty).clicked() {
                            save = true;
                        }
                        ui.add_space(8.0);
                        if button(ui, "Cancelar", None, Kind::Ghost, true).clicked() {
                            event = Some(Event::Close);
                        }
                    });
                });
                if save {
                    event = Some(Event::Save {
                        text: self.text.trim().to_owned(),
                        emoji: self.emoji.clone(),
                        expiry: self.expiry,
                        kept: self.kept,
                    });
                }
            });
        if event.is_none() && modal.should_close() {
            event = Some(Event::Close);
        }
        event
    }
}
