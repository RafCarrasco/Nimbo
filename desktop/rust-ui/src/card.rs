//! Cartão de uma pessoa (`PersonCard` em `src/components/ProfileCard.tsx` do site): abre ao clicar nela
//! na barra de pessoas ou por "Ver perfil" no menu, ao lado de onde foi clicado. Mostra só o que esta
//! conta já recebe do banco: o nível e os cargos aparecem apenas para quem pode vê-los. Fecha com
//! clique fora ou Esc.

use std::time::{Duration, Instant};

use egui::{Align2, Color32, CursorIcon, Mesh, Pos2, Rect, Sense, Shape, Ui, pos2, vec2};
use lucide_icons::Icon;
use nimbo_core::alerts::BELL_LABEL;
use nimbo_core::community::{Level, Person, Snapshot, seen_ago};
use nimbo_core::presence::PersonStatus;

use crate::clock;
use crate::emoji;
use crate::images::Images;
use crate::theme;
use crate::widgets::{Dot, icon, photo, status_dot};

pub const WIDTH: f32 = 300.0;
pub const BACKGROUND: Color32 = Color32::from_rgb(0x0d, 0x13, 0x25);
const BANNER: f32 = 56.0;
/// Fim da faixa de quem não escolheu cor (`.profile-banner` do site: do roxo do Nimbo ao azul).
const BANNER_END: Color32 = Color32::from_rgb(0x3a, 0xa0, 0xff);

pub struct Card {
    pub uid: String,
    /// O que foi clicado: a linha da pessoa, ou o ponto onde o menu estava.
    anchor: Rect,
    opened: Instant,
    /// Altura medida no quadro anterior, para o cartão caber na janela.
    height: Option<f32>,
}

/// O que o cartão pediu neste quadro.
pub enum Event {
    Close,
    /// "Assistir live", com o canal em que a pessoa está.
    Watch(String),
    /// Clique no sino: quem chama troca o estado dele, e o cartão continua aberto.
    Bell,
    Edit,
    Nick,
    /// "Mais opções…": o menu da pessoa, neste ponto.
    More(Pos2),
}

/// Faixa do topo: a cor que a pessoa escolheu, ou o degradê do Nimbo. `all`: os quatro cantos
/// arredondados (a prévia, nas configurações); no cartão, só os de cima.
pub fn banner(painter: &egui::Painter, rect: Rect, radius: u8, all: bool, accent: Option<Color32>) {
    let round = |west: u8, east: u8| egui::CornerRadius {
        nw: west,
        ne: east,
        sw: if all { west } else { 0 },
        se: if all { east } else { 0 },
    };
    if let Some(color) = accent {
        painter.rect_filled(rect, round(radius, radius), color);
        return;
    }
    // O degradê vai num retângulo reto no meio; as pontas, com o canto redondo, levam a cor que o
    // degradê tem ali (não aparece emenda).
    let edge = f32::from(radius);
    let mix = |x: f32| {
        let t = ((x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        let channel = |from: u8, to: u8| {
            (f32::from(from) + (f32::from(to) - f32::from(from)) * t).round() as u8
        };
        Color32::from_rgb(
            channel(theme::PRIMARY_STRONG.r(), BANNER_END.r()),
            channel(theme::PRIMARY_STRONG.g(), BANNER_END.g()),
            channel(theme::PRIMARY_STRONG.b(), BANNER_END.b()),
        )
    };
    let (left, right) = (rect.left() + edge, rect.right() - edge);
    painter.rect_filled(rect, round(radius, radius), mix(left));
    painter.rect_filled(
        Rect::from_min_max(pos2(right - edge, rect.top()), rect.max),
        round(0, radius),
        mix(right),
    );
    let mut mesh = Mesh::default();
    for (x, y) in [
        (left, rect.top()),
        (right, rect.top()),
        (right, rect.bottom()),
        (left, rect.bottom()),
    ] {
        mesh.colored_vertex(pos2(x, y), mix(x));
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(mesh));
}

/// A linha pequena embaixo do nome: onde a pessoa está, o status dela, ou quando esteve por último.
fn where_is(person: &Person, now_ms: i64) -> (String, Color32) {
    match (&person.channel, person.live) {
        (Some((_, channel)), true) => (format!("ao vivo em {channel}"), theme::LIVE),
        (Some((_, channel)), false) => (format!("em {channel}"), theme::MUTED),
        (None, _) if person.invisible => ("invisível para os outros".to_owned(), theme::MUTED),
        (None, _) if person.online => (
            person
                .status
                .unwrap_or(PersonStatus::Online)
                .label()
                .to_owned(),
            theme::MUTED,
        ),
        (None, _) if person.seen > 0.0 => (
            format!("visto {}", seen_ago(person.seen, now_ms)),
            theme::MUTED,
        ),
        _ => ("Offline".to_owned(), theme::MUTED),
    }
}

/// Título pequeno de uma parte do cartão ("SOBRE MIM").
fn heading(ui: &mut Ui, text: &str, first: bool) {
    ui.add_space(if first { 5.0 } else { 9.0 });
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 14.0), Sense::hover());
    let label = theme::spaced(
        ui.painter(),
        text,
        theme::bold(11.0),
        theme::MUTED,
        rect.width() - 16.0,
        0.66,
    );
    ui.painter().galley(
        pos2(rect.left() + 8.0, rect.center().y - label.size().y / 2.0),
        label,
        theme::MUTED,
    );
    ui.add_space(3.0);
}

/// Parágrafo com quebra de linha.
fn paragraph(ui: &mut Ui, text: &str) {
    let width = ui.available_width() - 16.0;
    let galley = ui
        .painter()
        .layout(text.to_owned(), theme::regular(13.0), theme::TEXT, width);
    let (rect, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), galley.size().y + 4.0),
        Sense::hover(),
    );
    ui.painter()
        .galley(pos2(rect.left() + 8.0, rect.top()), galley, theme::TEXT);
}

/// Etiquetas dos cargos, quebrando a linha quando não cabem.
fn chips(ui: &mut Ui, roles: &[(String, Color32)]) {
    let painter = ui.painter().clone();
    let room = ui.available_width() - 16.0;
    let galleys: Vec<_> = roles
        .iter()
        .map(|(name, _)| {
            theme::line(
                &painter,
                name,
                theme::semibold(11.5),
                theme::TEXT,
                room - 30.0,
            )
        })
        .collect();
    let width_of = |index: usize| 8.0 + 8.0 + 6.0 + galleys[index].size().x + 8.0;
    let mut rows: Vec<Vec<usize>> = vec![Vec::new()];
    let mut x = 0.0;
    for index in 0..galleys.len() {
        let width = width_of(index);
        if x + width > room && !rows.last().is_none_or(Vec::is_empty) {
            rows.push(Vec::new());
            x = 0.0;
        }
        rows.last_mut().expect("linha").push(index);
        x += width + 4.0;
    }
    ui.add_space(3.0);
    for row in rows {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
        let mut x = rect.left() + 8.0;
        for index in row {
            let width = width_of(index);
            let chip = Rect::from_min_size(pos2(x, rect.top() + 2.0), vec2(width, 20.0));
            painter.rect_filled(chip, 10.0, theme::SURFACE_2);
            painter.circle_filled(
                pos2(chip.left() + 8.0 + 4.0, chip.center().y),
                4.0,
                roles[index].1,
            );
            painter.galley(
                pos2(
                    chip.left() + 22.0,
                    chip.center().y - galleys[index].size().y / 2.0,
                ),
                galleys[index].clone(),
                theme::TEXT,
            );
            x += width + 4.0;
        }
    }
    ui.add_space(6.0);
}

/// Uma ação do cartão, no formato dos itens de menu.
fn action(ui: &mut Ui, glyph: Icon, label: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    let hovered = response.hovered();
    if hovered {
        ui.painter()
            .rect_filled(rect, 6.0, theme::PRIMARY.gamma_multiply(0.85));
    }
    let color = if hovered { Color32::WHITE } else { theme::TEXT };
    icon(
        ui.painter(),
        pos2(rect.left() + 10.0 + 8.0, rect.center().y),
        glyph,
        15.0,
        color,
    );
    ui.painter().text(
        pos2(rect.left() + 36.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        theme::regular(13.5),
        color,
    );
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// O sino da pessoa: avisar ou não das lives dela. Mostra o estado, com a explicação em letra
/// pequena embaixo e a caixa de marcar à direita.
fn bell_row(ui: &mut Ui, on: bool) -> egui::Response {
    const PAD: f32 = 7.0;
    let width = ui.available_width();
    let hint = if on {
        "Você é avisado quando esta pessoa começa uma live na categoria em que você está conectado."
    } else {
        "Sino desligado: as lives desta pessoa não geram aviso para você."
    };
    let small = ui.painter().layout(
        hint.to_owned(),
        theme::regular(11.5),
        theme::MUTED,
        width - 36.0 - 34.0,
    );
    let height = PAD + 18.0 + 2.0 + small.size().y + PAD;
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let hovered = response.hovered();
    let painter = ui.painter();
    if hovered {
        painter.rect_filled(rect, 6.0, theme::PRIMARY.gamma_multiply(0.85));
    }
    let (color, soft) = if hovered {
        (Color32::WHITE, Color32::WHITE)
    } else {
        (theme::TEXT, theme::MUTED)
    };
    let middle = rect.top() + PAD + 9.0;
    let glyph = if on { Icon::Bell } else { Icon::BellOff };
    icon(
        painter,
        pos2(rect.left() + 18.0, middle),
        glyph,
        15.0,
        color,
    );
    painter.text(
        pos2(rect.left() + 36.0, middle),
        Align2::LEFT_CENTER,
        BELL_LABEL,
        theme::regular(13.5),
        color,
    );
    painter.galley_with_override_text_color(
        pos2(rect.left() + 36.0, rect.top() + PAD + 20.0),
        small,
        soft,
    );
    let check =
        Rect::from_center_size(pos2(rect.right() - 16.0, rect.center().y), vec2(16.0, 16.0));
    if on {
        let (fill, mark) = if hovered {
            (Color32::WHITE, theme::PRIMARY)
        } else {
            (theme::PRIMARY, Color32::WHITE)
        };
        painter.rect_filled(check, 4.0, fill);
        icon(painter, check.center(), Icon::Check, 12.0, mark);
    } else {
        painter.rect_stroke(check, 4.0, (1.5, soft), egui::StrokeKind::Inside);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Uma caixa do cartão (`.profile-box`): fundo mais claro, cantos redondos.
fn boxed(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(theme::SURFACE)
        .corner_radius(9.0)
        .outer_margin(egui::Margin {
            left: 8,
            right: 8,
            top: 0,
            bottom: 8,
        })
        .inner_margin(egui::Margin::same(5))
        .show(ui, |ui| {
            ui.set_width(WIDTH - 16.0 - 10.0);
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            add(ui);
        });
}

/// Topo do cartão (`ProfileHead` do site): faixa, foto grande com a bolinha de status, selo de nível,
/// nome, a linha de onde a pessoa está e o status personalizado.
#[allow(clippy::too_many_arguments)]
pub fn head(
    ui: &mut Ui,
    name: &str,
    you: bool,
    texture: Option<&egui::TextureHandle>,
    accent: Option<Color32>,
    dot: Dot,
    level: Option<Level>,
    sub: (&str, Color32, bool),
    custom: Option<(&str, &str)>,
) {
    let width = ui.available_width();
    let (top, _) = ui.allocate_exact_size(vec2(width, 104.0), Sense::hover());
    let painter = ui.painter().clone();
    banner(
        &painter,
        Rect::from_min_size(top.min, vec2(width, BANNER)),
        11,
        false,
        accent,
    );
    let center = pos2(top.left() + 14.0 + 37.0, top.top() + 24.0 + 37.0);
    painter.circle_filled(center, 37.0, BACKGROUND);
    photo(&painter, center, 64.0, name, texture);
    status_dot(
        &painter,
        pos2(center.x + 23.0, center.y + 23.0),
        7.0,
        BACKGROUND,
        dot,
    );
    // Selo de nível: só para quem recebe o nível da pessoa (o proprietário, e cada um o seu).
    if let Some(level) = level.filter(|level| *level != Level::Member) {
        let (glyph, tone) = match level {
            Level::Owner => (Icon::Crown, Color32::from_rgb(0xf5, 0xb1, 0x4c)),
            _ => (Icon::Shield, Color32::from_rgb(0x4c, 0xc3, 0xf5)),
        };
        let label =
            painter.layout_no_wrap(level.label().to_owned(), theme::bold(11.5), theme::TEXT);
        let pill_width = 9.0 + 12.0 + 5.0 + label.size().x + 9.0;
        let pill = Rect::from_min_size(
            pos2(top.right() - 14.0 - pill_width, top.top() + 66.0),
            vec2(pill_width, 22.0),
        );
        painter.rect_filled(pill, 11.0, theme::SURFACE_2);
        icon(
            &painter,
            pos2(pill.left() + 9.0 + 6.0, pill.center().y),
            glyph,
            12.0,
            tone,
        );
        painter.galley(
            pos2(pill.left() + 26.0, pill.center().y - label.size().y / 2.0),
            label,
            theme::TEXT,
        );
    }
    let room = width - 28.0;
    let you_label =
        you.then(|| painter.layout_no_wrap(" (você)".to_owned(), theme::bold(17.0), theme::MUTED));
    let you_width = you_label.as_ref().map_or(0.0, |label| label.size().x);
    let title = theme::line(
        &painter,
        name,
        theme::bold(17.0),
        theme::TEXT,
        room - you_width,
    );
    let (row, _) = ui.allocate_exact_size(vec2(width, title.size().y.max(22.0)), Sense::hover());
    let y = row.center().y - title.size().y / 2.0;
    let after = row.left() + 14.0 + title.size().x;
    painter.galley(pos2(row.left() + 14.0, y), title, theme::TEXT);
    if let Some(label) = you_label {
        painter.galley(pos2(after, y), label, theme::MUTED);
    }
    let (text, tone, live) = sub;
    if !text.is_empty() {
        let (row, _) = ui.allocate_exact_size(vec2(width, 17.0), Sense::hover());
        let mut x = row.left() + 14.0;
        if live {
            icon(
                &painter,
                pos2(x + 5.5, row.center().y),
                Icon::Radio,
                11.0,
                tone,
            );
            x += 15.0;
        }
        let line = theme::line(
            &painter,
            text,
            theme::regular(12.5),
            tone,
            row.right() - 14.0 - x,
        );
        painter.galley(pos2(x, row.center().y - line.size().y / 2.0), line, tone);
    }
    if let Some((glyph, text)) = custom {
        ui.add_space(7.0);
        let left = if glyph.is_empty() { 14.0 } else { 14.0 + 22.0 };
        let galley = painter.layout(
            text.to_owned(),
            theme::regular(13.0),
            theme::TEXT,
            width - left - 14.0,
        );
        let (row, _) =
            ui.allocate_exact_size(vec2(width, galley.size().y.max(18.0)), Sense::hover());
        if !glyph.is_empty() {
            emoji::draw(
                &painter,
                pos2(row.left() + 14.0 + 8.0, row.top() + 9.0),
                glyph,
                15.0,
            );
        }
        painter.galley(pos2(row.left() + left, row.top()), galley, theme::TEXT);
    }
    ui.add_space(10.0);
}

impl Card {
    pub fn new(uid: String, anchor: Rect) -> Self {
        Self {
            uid,
            anchor,
            opened: Instant::now(),
            height: None,
        }
    }

    /// Ao lado de onde clicou, do lado que tiver espaço (a barra de pessoas fica na direita); em
    /// janela estreita, no meio.
    fn place(&self, screen: Rect, height: f32) -> Pos2 {
        let mut left = self.anchor.left() - WIDTH - 10.0;
        if left < screen.left() + 8.0 {
            left = self.anchor.right() + 10.0;
        }
        if left + WIDTH > screen.right() - 8.0 {
            left = (screen.left() + 8.0).max(screen.center().x - WIDTH / 2.0);
        }
        let top = (self.anchor.top() - 24.0)
            .min(screen.bottom() - height - 8.0)
            .max(screen.top() + 8.0);
        pos2(left, top)
    }

    /// Desenha o cartão. `more`: o menu da pessoa tem o que fazer além do que o cartão já oferece.
    /// `bell`: o sino desta pessoa está ligado (no próprio cartão não há sino).
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        data: &Snapshot,
        images: &mut Images,
        now_ms: i64,
        more: bool,
        bell: bool,
    ) -> Option<Event> {
        // A pessoa saiu do que esta conta enxerga (ou perdeu o perfil): o cartão fecha.
        let Some(person) = data
            .people()
            .into_iter()
            .find(|person| person.id == self.uid)
        else {
            return Some(Event::Close);
        };
        let you = self.uid == data.uid;
        let profile = data.cards.get(&self.uid).cloned().unwrap_or_default();
        let custom = person
            .custom
            .as_ref()
            .filter(|custom| custom.active(now_ms as f64));
        let level = (data.owner || you).then(|| data.level_of(&self.uid));
        let roles: Vec<(String, Color32)> = data
            .shown_roles_of(&self.uid)
            .into_iter()
            .map(|(_, def)| {
                (
                    def.name.clone(),
                    theme::hex(&def.color).unwrap_or(theme::MUTED),
                )
            })
            .collect();
        let joined = clock::long_date(profile.created_at);
        let texture = data
            .avatars
            .get(&self.uid)
            .and_then(|source| images.get(ctx, source));
        let (sub, tone) = where_is(&person, now_ms);
        let watch = person
            .channel
            .as_ref()
            .filter(|_| person.live && !you)
            .map(|(id, _)| id.clone());
        let nick = data.owner && !you;

        let screen = ctx.content_rect();
        let frame = egui::Frame::new()
            .fill(BACKGROUND)
            .stroke((1.0, theme::BORDER))
            .corner_radius(12.0)
            .shadow(egui::epaint::Shadow {
                offset: [0, 18],
                blur: 50,
                spread: 0,
                color: Color32::from_black_alpha(140),
            });
        let mut event = None;
        let measured = self.height;
        let area = egui::Area::new(egui::Id::unique("cartao-da-pessoa"))
            .order(egui::Order::Foreground)
            .fixed_pos(self.place(screen, measured.unwrap_or(260.0)))
            .show(ctx, |ui| {
                // O primeiro quadro só mede a altura: o cartão aparece já no lugar certo.
                if measured.is_none() {
                    ui.set_opacity(0.0);
                }
                frame.show(ui, |ui| {
                    ui.set_width(WIDTH);
                    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                    head(
                        ui,
                        &person.name,
                        you,
                        texture.as_ref(),
                        theme::hex(&profile.accent),
                        Dot::of(person.online, person.status),
                        level,
                        (&sub, tone, person.live && person.channel.is_some()),
                        custom.map(|custom| (custom.emoji.as_str(), custom.text.as_str())),
                    );
                    if !profile.about.is_empty() || !joined.is_empty() || !roles.is_empty() {
                        boxed(ui, |ui| {
                            let mut first = true;
                            if !profile.about.is_empty() {
                                heading(ui, "SOBRE MIM", first);
                                paragraph(ui, &profile.about);
                                first = false;
                            }
                            if !joined.is_empty() {
                                heading(ui, "MEMBRO DESDE", first);
                                paragraph(ui, &joined);
                                first = false;
                            }
                            if !roles.is_empty() {
                                heading(ui, "CARGOS", first);
                                chips(ui, &roles);
                            }
                        });
                    }
                    // Sempre há o que fazer: no próprio cartão, editar o perfil; no dos outros, o
                    // sino.
                    boxed(ui, |ui| {
                        if let Some(channel) = &watch
                            && action(ui, Icon::Eye, "Assistir live").clicked()
                        {
                            event = Some(Event::Watch(channel.clone()));
                        }
                        if !you && bell_row(ui, bell).clicked() {
                            event = Some(Event::Bell);
                        }
                        if you && action(ui, Icon::Pencil, "Editar perfil").clicked() {
                            event = Some(Event::Edit);
                        }
                        if nick && action(ui, Icon::UserPen, "Apelido…").clicked() {
                            event = Some(Event::Nick);
                        }
                        if more {
                            let response = action(ui, Icon::Ellipsis, "Mais opções…");
                            if response.clicked() {
                                event =
                                    Some(Event::More(response.rect.left_bottom() + vec2(0.0, 4.0)));
                            }
                        }
                    });
                });
            });
        let rect = area.response.rect;
        if self.height != Some(rect.height()) {
            self.height = Some(rect.height());
            ctx.request_repaint();
        }
        let settled = self.opened.elapsed() > Duration::from_millis(120);
        let (escape, outside) = ctx.input(|input| {
            let outside = input.pointer.any_pressed()
                && input
                    .pointer
                    .interact_pos()
                    .is_some_and(|pos| !rect.contains(pos));
            (input.key_pressed(egui::Key::Escape), outside)
        });
        if event.is_none() && (escape || (settled && outside)) {
            event = Some(Event::Close);
        }
        event
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(anchor: Rect) -> Card {
        Card::new("a".into(), anchor)
    }

    #[test]
    fn opens_beside_what_was_clicked_and_stays_in_the_window() {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0));
        // Linha da barra de pessoas, à direita: o cartão abre à esquerda dela, um pouco acima.
        let row = Rect::from_min_size(pos2(1040.0, 200.0), vec2(232.0, 44.0));
        assert_eq!(card(row).place(screen, 300.0), pos2(730.0, 176.0));
        // Perto do fim da janela, sobe para caber; perto do topo, não passa dele.
        let low = Rect::from_min_size(pos2(1040.0, 690.0), vec2(232.0, 44.0));
        assert_eq!(card(low).place(screen, 300.0), pos2(730.0, 412.0));
        let high = Rect::from_min_size(pos2(1040.0, 10.0), vec2(232.0, 44.0));
        assert_eq!(card(high).place(screen, 300.0).y, 8.0);
        // Sem espaço à esquerda (o menu de quem está na barra de canais): abre à direita do ponto.
        let point = Rect::from_min_size(pos2(120.0, 300.0), vec2(0.0, 0.0));
        assert_eq!(card(point).place(screen, 300.0).x, 130.0);
        // Janela estreita demais para os dois lados: no meio.
        let narrow = Rect::from_min_size(pos2(0.0, 0.0), vec2(420.0, 720.0));
        let middle = Rect::from_min_size(pos2(200.0, 300.0), vec2(40.0, 44.0));
        assert_eq!(card(middle).place(narrow, 300.0).x, 60.0);
    }

    #[test]
    fn the_small_line_says_where_the_person_is() {
        let mut ana = Person {
            id: "a".into(),
            name: "Ana".into(),
            online: true,
            status: None,
            invisible: false,
            seen: 0.0,
            channel: None,
            live: false,
            room: None,
            color: None,
            custom: None,
        };
        let now = 10 * 60_000;
        assert_eq!(where_is(&ana, now).0, "Online");
        ana.status = Some(PersonStatus::Dnd);
        assert_eq!(where_is(&ana, now).0, "Não perturbe");
        ana.channel = Some(("geral".into(), "Geral".into()));
        assert_eq!(where_is(&ana, now).0, "em Geral");
        ana.live = true;
        assert_eq!(
            where_is(&ana, now),
            ("ao vivo em Geral".to_owned(), theme::LIVE)
        );
        ana.channel = None;
        ana.online = false;
        ana.seen = 5.0 * 60_000.0;
        assert_eq!(where_is(&ana, now).0, "visto há 5 min");
        ana.seen = 0.0;
        assert_eq!(where_is(&ana, now).0, "Offline");
        ana.invisible = true;
        assert_eq!(where_is(&ana, now).0, "invisível para os outros");
    }
}
