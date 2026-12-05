//! Boas-vindas (`src/components/Welcome.tsx` do site): aparece uma vez, logo depois de a pessoa
//! escolher o nome, com o mínimo para ela se achar.

use egui::{Color32, CursorIcon, Sense, Ui, pos2, vec2};
use lucide_icons::Icon;

use crate::theme;
use crate::widgets::{Kind, button, icon};

const WIDTH: f32 = 400.0;
/// Quadrado do ícone de cada passo, e o vão até o texto.
const BADGE: f32 = 36.0;
const GAP: f32 = 12.0;

/// O que a caixa pediu neste quadro.
pub enum Event {
    Close,
    /// "Abrir meu perfil".
    Profile,
}

/// Um passo: o ícone num quadrado, o título e a explicação. Devolve se o link foi clicado.
fn step(
    ui: &mut Ui,
    glyph: Icon,
    tone: Color32,
    title: &str,
    text: &str,
    link: Option<&str>,
) -> bool {
    let painter = ui.painter().clone();
    let room = WIDTH - BADGE - GAP;
    let title = painter.layout_no_wrap(title.to_owned(), theme::semibold(13.5), theme::TEXT);
    let text = painter.layout(text.to_owned(), theme::regular(12.5), theme::MUTED, room);
    let link =
        link.map(|link| painter.layout_no_wrap(link.to_owned(), theme::semibold(12.5), tone));
    let link_height = link.as_ref().map_or(0.0, |link| link.size().y + 6.0);
    let height = (title.size().y + 2.0 + text.size().y + link_height).max(BADGE);
    let (row, _) = ui.allocate_exact_size(vec2(WIDTH, height), Sense::hover());
    let badge = egui::Rect::from_min_size(row.min, vec2(BADGE, BADGE));
    painter.rect_filled(badge, 10.0, tone.gamma_multiply(0.18));
    icon(&painter, badge.center(), glyph, 18.0, tone);
    let left = row.left() + BADGE + GAP;
    let below = row.top() + title.size().y + 2.0;
    let after = below + text.size().y + 6.0;
    painter.galley(pos2(left, row.top()), title, theme::TEXT);
    painter.galley(pos2(left, below), text, theme::MUTED);
    let Some(link) = link else { return false };
    let area = egui::Rect::from_min_size(pos2(left, after), link.size());
    let response = ui
        .interact(area, ui.scope_id().with("abrir-perfil"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    if response.hovered() {
        painter.hline(area.x_range(), area.bottom(), (1.0, tone));
    }
    painter.galley(area.min, link, tone);
    response.clicked()
}

/// `name`: o nome que a pessoa acabou de escolher.
pub fn show(ctx: &egui::Context, name: &str) -> Option<Event> {
    let frame = egui::Frame::new()
        .fill(theme::SURFACE)
        .stroke((1.0, theme::BORDER))
        .corner_radius(14.0)
        .inner_margin(egui::Margin::same(22));
    let mut event = None;
    let modal = egui::Modal::new(egui::Id::unique("boas-vindas"))
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(WIDTH);
            ui.label(
                egui::RichText::new("BOAS-VINDAS AO NIMBO")
                    .font(theme::bold(10.5))
                    .color(theme::MUTED),
            );
            ui.label(
                egui::RichText::new(format!("Que bom ter você aqui, {name}!"))
                    .font(theme::bold(17.0))
                    .color(theme::TEXT),
            );
            ui.add_space(16.0);
            step(
                ui,
                Icon::MonitorPlay,
                theme::PRIMARY,
                "Entre num canal",
                "Os canais ficam na barra da esquerda. Clique em um para entrar e ver quem está lá.",
                None,
            );
            ui.add_space(14.0);
            step(
                ui,
                Icon::Radio,
                theme::LIVE,
                "Assista ou transmita",
                "Clique em quem está AO VIVO para assistir. Para transmitir, entre num canal e use o \
                 botão Tela, no rodapé.",
                None,
            );
            ui.add_space(14.0);
            if step(
                ui,
                Icon::UserPen,
                theme::PRIMARY,
                "Deixe o perfil com a sua cara",
                "Cor do cartão, \"sobre mim\" e status: é o que os outros veem ao clicar em você.",
                Some("Abrir meu perfil"),
            ) {
                event = Some(Event::Profile);
            }
            ui.add_space(20.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let enter = ui.input(|input| input.key_pressed(egui::Key::Enter));
                if button(ui, "Começar", None, Kind::Primary, true).clicked() || enter {
                    event = Some(Event::Close);
                }
            });
        });
    if event.is_none() && modal.should_close() {
        event = Some(Event::Close);
    }
    event
}
