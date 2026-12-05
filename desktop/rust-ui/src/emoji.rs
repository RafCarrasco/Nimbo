//! Emoji de canais, categorias e do status das pessoas: as mesmas listas do site
//! (`src/components/EmojiGrid.tsx`) e a grade para escolher um.

use egui::{Color32, CursorIcon, Painter, Pos2, Rect, Sense, Ui, pos2, vec2};

use crate::theme;

/// Emoji para um canal ou uma categoria.
pub const PLACE: [&str; 48] = [
    "🎮", "🕹️", "🏆", "⚽", "🏀", "🏎️", "🎯", "🎲", "♟️", "⚔️", "🔫", "🧩", "🎧", "🎵", "🎤", "🎬",
    "📺", "🎥", "🍿", "💻", "🖥️", "📱", "🛠️", "🧪", "💬", "📢", "📌", "📚", "🧠", "💼", "🏠", "🍕",
    "☕", "🍺", "🎉", "💤", "⭐", "🔥", "🚀", "⚡", "❤️", "👑", "🛡️", "🔒", "👀", "😎", "😂", "🌙",
];

/// Emoji para o status personalizado.
pub const STATUS: [&str; 48] = [
    "😀", "😂", "😎", "🥳", "😴", "🤔", "😤", "😭", "🤒", "🤫", "🔥", "❤️", "👍", "👀", "🎮", "🕹️",
    "🏆", "⚽", "🎧", "🎵", "🎬", "📺", "💻", "📚", "💼", "🏠", "🚗", "✈️", "🍕", "🍔", "☕", "🍺",
    "🌙", "☀️", "🌧️", "⏰", "📵", "🔕", "🛠️", "💤", "🧠", "💪", "🙏", "🎉", "⭐", "🚀", "🐶", "🐱",
];

/// Um emoji centrado num ponto. O centro é o do desenho, não o da linha de texto: a fonte de emoji
/// tem a linha mais alta que a do texto, e pelo centro da linha o emoji ficaria acima do nome.
pub fn draw(painter: &Painter, center: Pos2, emoji: &str, size: f32) {
    let galley = painter.layout_no_wrap(emoji.to_owned(), theme::regular(size), Color32::WHITE);
    let ink = galley.mesh_bounds;
    let corner = if ink.is_positive() {
        center - ink.center().to_vec2()
    } else {
        center - galley.size() / 2.0
    };
    painter.galley(corner.round(), galley, Color32::WHITE);
}

const SIDE: f32 = 36.0;
const GAP: f32 = 6.0;

/// Grade para escolher um emoji. Clicar de novo no escolhido tira. Devolve se a escolha mudou.
pub fn grid(ui: &mut Ui, emojis: &[&str], value: &mut String, width: f32) -> bool {
    let columns = (((width + GAP) / (SIDE + GAP)).floor() as usize).clamp(1, 12);
    let rows = emojis.len().div_ceil(columns);
    let size = vec2(
        columns as f32 * (SIDE + GAP) - GAP,
        rows as f32 * (SIDE + GAP) - GAP,
    );
    let (area, _) = ui.allocate_exact_size(size, Sense::hover());
    let mut changed = false;
    for (i, emoji) in emojis.iter().enumerate() {
        let corner = pos2(
            area.left() + (i % columns) as f32 * (SIDE + GAP),
            area.top() + (i / columns) as f32 * (SIDE + GAP),
        );
        let cell = Rect::from_min_size(corner, vec2(SIDE, SIDE));
        let response = ui
            .interact(cell, ui.scope_id().with(("emoji", i)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let on = value == emoji;
        let painter = ui.painter();
        if on {
            painter.rect_filled(cell, 8.0, theme::PRIMARY.gamma_multiply(0.25));
            painter.rect_stroke(cell, 8.0, (1.5, theme::PRIMARY), egui::StrokeKind::Inside);
        } else if response.hovered() {
            painter.rect_filled(cell, 8.0, theme::SURFACE_2);
        }
        draw(painter, cell.center(), emoji, 20.0);
        if response.clicked() {
            *value = if on {
                String::new()
            } else {
                (*emoji).to_owned()
            };
            changed = true;
        }
    }
    changed
}
