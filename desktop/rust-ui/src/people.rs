//! Barra de pessoas, à direita: quem esta conta pode ver, online e offline, em que canal cada um está
//! e quem está ao vivo. Segue `src/components/MemberList.tsx` do site.
//!
//! Cada conta vê só quem divide um grupo com ela (o proprietário vê todos os aprovados). A lista vem
//! pronta de `Snapshot::people`, montada só com o que as regras do banco deixaram esta conta ler:
//! aqui nada é filtrado para "esconder" alguém.

use std::time::Duration;

use egui::{Align2, Color32, CursorIcon, Rect, Sense, Ui, pos2, vec2};
use lucide_icons::Icon;
use nimbo_core::community::{CustomStatus, Person, Snapshot, seen_ago};

use crate::emoji;
use crate::images::Images;
use crate::sidebar::Action;
use crate::theme;
use crate::widgets::{Dot, icon, icon_button_at, photo, status_dot};

pub const WIDTH: f32 = 248.0;

pub struct People<'a> {
    pub data: &'a Snapshot,
    pub images: &'a mut Images,
    /// Hora do servidor, para o "visto há X".
    pub now_ms: i64,
    /// Modo compacto: linhas mais baixas.
    pub compact: bool,
}

/// O status personalizado, quando é ele que aparece embaixo do nome: só de quem está online, fora de
/// um canal (o canal vem primeiro), e enquanto o prazo não venceu.
pub fn shown_custom(person: &Person, now_ms: i64) -> Option<&CustomStatus> {
    person
        .custom
        .as_ref()
        .filter(|_| person.online && person.channel.is_none() && !person.invisible)
        .filter(|custom| custom.active(now_ms as f64))
}

/// O que aparece embaixo do nome: onde a pessoa está, o status personalizado, o status que ela
/// mostra, ou quando esteve por último. Na própria linha de quem está invisível: "invisível para os
/// outros".
pub fn status_of(person: &Person, now_ms: i64) -> Option<(String, Color32)> {
    match (&person.channel, person.live, person.online) {
        (Some((_, channel)), true, _) => Some((format!("ao vivo em {channel}"), theme::LIVE)),
        (Some((_, channel)), false, _) => Some((format!("em {channel}"), theme::MUTED)),
        (None, ..) if person.invisible => {
            Some(("invisível para os outros".to_owned(), theme::MUTED))
        }
        (None, _, true) => match shown_custom(person, now_ms) {
            // Só com emoji, a frase fica por conta de quem desenha o emoji.
            Some(custom) if !custom.text.is_empty() => Some((custom.text.clone(), theme::MUTED)),
            _ => person
                .status
                .map(|status| (status.label().to_lowercase(), theme::MUTED)),
        },
        (None, _, false) if person.seen > 0.0 => Some((
            format!("visto {}", seen_ago(person.seen, now_ms)),
            theme::MUTED,
        )),
        _ => None,
    }
}

impl People<'_> {
    pub fn show(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let frame = egui::Frame::new().fill(theme::SIDEBAR);
        egui::Panel::right("pessoas")
            .exact_size(WIDTH)
            .resizable(false)
            .show_separator_line(false)
            .frame(frame)
            .show(ui, |ui| {
                let whole = ui.max_rect();
                egui::Panel::top("pessoas-topo")
                    .exact_size(56.0)
                    .resizable(false)
                    .show_separator_line(false)
                    .frame(egui::Frame::new())
                    .show(ui, |ui| Self::head(ui, actions));
                // O proprietário já vê todo mundo: convite é para quem quer entrar em outro grupo.
                if !self.data.owner {
                    egui::Panel::bottom("pessoas-convite")
                        .resizable(false)
                        .show_separator_line(false)
                        .frame(egui::Frame::new().fill(theme::PANEL))
                        .show(ui, |ui| Self::invite(ui, actions));
                }
                egui::CentralPanel::default()
                    .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 10)))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| self.list(ui, actions));
                    });
                ui.painter()
                    .vline(whole.left() + 0.5, whole.y_range(), (1.0, theme::BORDER));
            });
    }

    fn head(ui: &mut Ui, actions: &mut Vec<Action>) {
        let rect = ui.max_rect();
        let painter = ui.painter().clone();
        painter.hline(rect.x_range(), rect.bottom() - 0.5, (1.0, theme::BORDER));
        painter.text(
            pos2(rect.left() + 16.0, rect.center().y),
            Align2::LEFT_CENTER,
            "Pessoas",
            theme::bold(16.0),
            theme::TEXT,
        );
        let button = Rect::from_center_size(
            pos2(rect.right() - 10.0 - 16.0, rect.center().y),
            vec2(32.0, 32.0),
        );
        let response = ui.interact(button, ui.scope_id().with("fechar-pessoas"), Sense::click());
        if icon_button_at(
            ui,
            button,
            response,
            Icon::X,
            18.0,
            "Fechar a lista de pessoas",
            false,
        )
        .clicked()
        {
            actions.push(Action::TogglePeople);
        }
    }

    /// "Usar convite": quem já é membro pede a entrada em outro grupo com o link que recebeu.
    fn invite(ui: &mut Ui, actions: &mut Vec<Action>) {
        let top = ui.max_rect();
        ui.painter()
            .hline(top.x_range(), top.top() + 0.5, (1.0, theme::BORDER));
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
        let button = row.shrink2(vec2(10.0, 9.0));
        let response = ui.interact(button, ui.scope_id().with("usar-convite"), Sense::click());
        let fill = if response.hovered() {
            theme::SURFACE_3
        } else {
            theme::SURFACE_2
        };
        let painter = ui.painter();
        painter.rect_filled(button, 8.0, fill);
        let label = painter.layout_no_wrap(
            "Usar convite".to_owned(),
            theme::semibold(13.0),
            theme::TEXT,
        );
        let x = button.center().x - (16.0 + 6.0 + label.size().x) / 2.0;
        icon(
            painter,
            pos2(x + 8.0, button.center().y),
            Icon::Ticket,
            16.0,
            theme::TEXT,
        );
        painter.galley(
            pos2(x + 22.0, button.center().y - label.size().y / 2.0),
            label,
            theme::TEXT,
        );
        if response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(
                "Pedir para entrar em outro grupo com o link de convite que você recebeu",
            )
            .clicked()
        {
            actions.push(Action::UseInvite);
        }
    }

    fn list(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let people = self.data.people();
        let (online, offline): (Vec<&Person>, Vec<&Person>) =
            people.iter().partition(|person| person.online);
        for (title, group) in [("ONLINE", online), ("OFFLINE", offline)] {
            if group.is_empty() {
                continue;
            }
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
            let text = format!("{title} — {}", group.len());
            let label = theme::spaced(
                ui.painter(),
                &text,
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
            for person in group {
                self.row(ui, actions, person);
            }
            ui.add_space(12.0);
        }
        if people.len() <= 1 {
            let width = ui.available_width() - 16.0;
            let note = ui.painter().layout(
                "Aqui aparecem as pessoas dos seus grupos, online e offline. Ainda não há mais ninguém."
                    .to_owned(),
                theme::regular(12.5),
                theme::MUTED,
                width,
            );
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), note.size().y), Sense::hover());
            ui.painter()
                .galley(pos2(rect.left() + 8.0, rect.top()), note, theme::MUTED);
        }
        // O "visto há X" anda de minuto em minuto, mesmo com a tela parada.
        ui.ctx().request_repaint_after(Duration::from_secs(30));
    }

    fn row(&mut self, ui: &mut Ui, actions: &mut Vec<Action>, person: &Person) {
        // No modo compacto, linha mais baixa e letras um pouco menores (`.compact .person` no site).
        let (height, name_size, status_size) = if self.compact {
            (36.0, 13.0, 11.0)
        } else {
            (44.0, 13.5, 12.0)
        };
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
        let painter = ui.painter().clone();
        let ring = if response.hovered() {
            painter.rect_filled(rect, 8.0, theme::SURFACE);
            theme::SURFACE
        } else {
            theme::SIDEBAR
        };
        let ctx = ui.ctx().clone();
        let texture = self
            .data
            .avatars
            .get(&person.id)
            .and_then(|source| self.images.get(&ctx, source));
        let center = pos2(rect.left() + 8.0 + 16.0, rect.center().y);
        photo(&painter, center, 32.0, &person.name, texture.as_ref());
        if !person.online {
            // Quem está offline fica apagado, como no site.
            painter.circle_filled(center, 16.5, theme::SIDEBAR.gamma_multiply(0.55));
        }
        // Verde, lua amarela (ausente), vermelha com traço (não perturbe) ou cinza (offline).
        status_dot(
            &painter,
            pos2(center.x + 11.0, center.y + 11.0),
            4.5,
            ring,
            Dot::of(person.online, person.status),
        );
        let left = rect.left() + 8.0 + 32.0 + 10.0;
        let room = rect.right() - 8.0 - left;
        let color = match person.color.as_deref().and_then(theme::hex) {
            Some(color) if person.online => color,
            Some(color) => color.gamma_multiply(0.6),
            None if person.online => theme::TEXT,
            None => theme::MUTED,
        };
        let shown = if person.id == self.data.uid {
            format!("{} (você)", person.name)
        } else {
            person.name.clone()
        };
        let name = theme::line(&painter, &shown, theme::semibold(name_size), color, room);
        match (
            shown_custom(person, self.now_ms),
            status_of(person, self.now_ms),
        ) {
            // Status personalizado: o emoji (desenhado à parte, colorido) e a frase.
            (Some(custom), _) => {
                let shift = if custom.emoji.is_empty() { 0.0 } else { 18.0 };
                let status = theme::line(
                    &painter,
                    &custom.text,
                    theme::regular(status_size),
                    theme::MUTED,
                    room - shift,
                );
                let height = status.size().y.max(15.0);
                let top = rect.center().y - (name.size().y + height) / 2.0;
                let below = top + name.size().y;
                painter.galley(pos2(left, top), name, color);
                if !custom.emoji.is_empty() {
                    emoji::draw(
                        &painter,
                        pos2(left + 7.0, below + height / 2.0),
                        &custom.emoji,
                        12.0,
                    );
                }
                painter.galley(pos2(left + shift, below), status, theme::MUTED);
            }
            (None, Some((text, tone))) => {
                let status = theme::line(&painter, &text, theme::regular(status_size), tone, room);
                let top = rect.center().y - (name.size().y + status.size().y) / 2.0;
                let below = top + name.size().y;
                painter.galley(pos2(left, top), name, color);
                painter.galley(pos2(left, below), status, tone);
            }
            (None, None) => {
                painter.galley(
                    pos2(left, rect.center().y - name.size().y / 2.0),
                    name,
                    color,
                );
            }
        }
        // Clique abre o cartão da pessoa, ao lado da linha; o botão direito, o menu (como no site).
        let response = response.on_hover_cursor(CursorIcon::PointingHand);
        if response.clicked() {
            actions.push(Action::PersonCard {
                uid: person.id.clone(),
                anchor: rect,
            });
        } else if response.secondary_clicked() {
            let at = response
                .interact_pointer_pos()
                .unwrap_or(rect.left_bottom());
            actions.push(Action::PersonMenu {
                channel: person.room.clone(),
                uid: person.id.clone(),
                at,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(online: bool, channel: Option<&str>, live: bool, seen: f64) -> Person {
        Person {
            id: "a".into(),
            name: "Ana".into(),
            online,
            status: None,
            invisible: false,
            seen,
            channel: channel.map(|name| ("id".to_owned(), name.to_owned())),
            live,
            room: channel.map(|_| "id".to_owned()),
            color: None,
            custom: None,
        }
    }

    #[test]
    fn custom_status_shows_only_online_out_of_a_channel_and_before_it_expires() {
        let now = 10 * 60_000;
        let custom = |until: f64| {
            Some(CustomStatus {
                text: "No trabalho".into(),
                emoji: "💼".into(),
                until,
            })
        };
        let mut ana = person(true, None, false, 0.0);
        ana.custom = custom(0.0);
        assert_eq!(
            shown_custom(&ana, now).map(|c| c.emoji.as_str()),
            Some("💼")
        );
        assert_eq!(
            status_of(&ana, now).map(|(text, _)| text).as_deref(),
            Some("No trabalho")
        );
        // Com prazo: vale até ele, depois some sozinho (e volta o status comum).
        ana.custom = custom(now as f64 + 1.0);
        assert!(shown_custom(&ana, now).is_some());
        ana.custom = custom(now as f64);
        ana.status = Some(nimbo_core::presence::PersonStatus::Idle);
        assert!(shown_custom(&ana, now).is_none());
        assert_eq!(
            status_of(&ana, now).map(|(text, _)| text).as_deref(),
            Some("ausente")
        );
        // Num canal, o canal vem primeiro; offline e invisível, nada de frase.
        let mut busy = person(true, Some("Geral"), false, 0.0);
        busy.custom = custom(0.0);
        assert!(shown_custom(&busy, now).is_none());
        let mut gone = person(false, None, false, 5.0 * 60_000.0);
        gone.custom = custom(0.0);
        assert!(shown_custom(&gone, now).is_none());
        // Só emoji: quem desenha mostra o emoji; em texto fica o status comum.
        let mut only = person(true, None, false, 0.0);
        only.custom = Some(CustomStatus {
            text: String::new(),
            emoji: "🎮".into(),
            until: 0.0,
        });
        assert!(shown_custom(&only, now).is_some());
        assert_eq!(status_of(&only, now), None);
    }

    #[test]
    fn status_says_where_the_person_is_or_when_she_was_last_seen() {
        let now = 10 * 60_000;
        let text = |person: &Person| status_of(person, now).map(|(text, _)| text);
        assert_eq!(
            text(&person(true, Some("Geral"), true, 0.0)).as_deref(),
            Some("ao vivo em Geral")
        );
        assert_eq!(
            text(&person(true, Some("Geral"), false, 0.0)).as_deref(),
            Some("em Geral")
        );
        assert_eq!(text(&person(true, None, false, 1.0)), None);
        assert_eq!(
            text(&person(false, None, false, 5.0 * 60_000.0)).as_deref(),
            Some("visto há 5 min")
        );
        // Nunca vista: sem linha de baixo.
        assert_eq!(text(&person(false, None, false, 0.0)), None);
    }

    #[test]
    fn status_shows_the_mark_only_while_online_and_tells_the_invisible_account() {
        use nimbo_core::presence::PersonStatus;

        let now = 10 * 60_000;
        let text = |person: &Person| status_of(person, now).map(|(text, _)| text);
        let mut ana = person(true, None, false, 0.0);
        ana.status = Some(PersonStatus::Idle);
        assert_eq!(text(&ana).as_deref(), Some("ausente"));
        ana.status = Some(PersonStatus::Dnd);
        assert_eq!(text(&ana).as_deref(), Some("não perturbe"));
        assert_eq!(Dot::of(true, ana.status), Dot::Dnd);
        // Num canal, o canal vem primeiro; a bolinha continua mostrando o status.
        let mut busy = person(true, Some("Geral"), false, 0.0);
        busy.status = Some(PersonStatus::Dnd);
        assert_eq!(text(&busy).as_deref(), Some("em Geral"));
        // A marca fica gravada depois que a pessoa fecha o Nimbo: offline, ela não aparece.
        assert_eq!(Dot::of(false, Some(PersonStatus::Idle)), Dot::Offline);
        // A própria conta invisível se vê offline, com o aviso no lugar do "visto há".
        let mut me = person(false, None, false, 5.0 * 60_000.0);
        me.invisible = true;
        assert_eq!(text(&me).as_deref(), Some("invisível para os outros"));
        assert_eq!(Dot::choice(PersonStatus::Invisible), Dot::Offline);
        assert_eq!(Dot::choice(PersonStatus::Online), Dot::Online);
        assert_eq!(Dot::choice(PersonStatus::Idle), Dot::Idle);
    }
}
