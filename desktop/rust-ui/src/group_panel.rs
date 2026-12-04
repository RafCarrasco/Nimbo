//! Painel "Meu grupo", para quem cuida de um grupo sem ser o proprietário: a fila de pedidos de
//! entrada, o link de convite, as pessoas do grupo e os bloqueados. Segue `GroupAdmin.tsx` do site.
//!
//! O que aparece depende do que a pessoa pode fazer no grupo (aceitar pedidos e/ou cuidar das
//! pessoas), mas isso é só para não mostrar botão que não funciona: cada leitura e cada gravação
//! daqui é conferida pelas regras do banco, que recusam o que não for do grupo dela.

use egui::{Align2, CursorIcon, Rect, Sense, Ui, pos2, vec2};
use lucide_icons::Icon;
use nimbo_core::community::{Snapshot, name_key, seen_ago};
use nimbo_core::group::{GroupSnapshot, GroupWatch, ManagerPerms, invite_link};
use nimbo_core::rtdb::Db;

use crate::dialogs::{Dialog, Then};
use crate::images::Images;
use crate::ops::Op;
use crate::sidebar::Action;
use crate::theme;
use crate::widgets::{Kind, avatar, button, button_at, button_width, photo};

const MAX_WIDTH: f32 = 760.0;

#[derive(Default)]
pub struct GroupPanel {
    /// Grupo escolhido (quem cuida de mais de um troca nas etiquetas do topo).
    role: Option<String>,
    /// Fila, convite e bloqueados do grupo escolhido, lidos só enquanto o painel está aberto.
    watch: Option<(ManagerPerms, GroupWatch)>,
}

fn section(ui: &mut Ui, title: &str) {
    ui.add_space(6.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
    let label = theme::spaced(
        ui.painter(),
        title,
        theme::bold(11.0),
        theme::MUTED,
        rect.width(),
        0.66,
    );
    ui.painter().galley(
        pos2(rect.left(), rect.center().y - label.size().y / 2.0),
        label,
        theme::MUTED,
    );
    ui.add_space(4.0);
}

fn note(ui: &mut Ui, text: &str) {
    let width = ui.available_width();
    let galley = ui
        .painter()
        .layout(text.to_owned(), theme::regular(12.5), theme::MUTED, width);
    let (rect, _) = ui.allocate_exact_size(vec2(width, galley.size().y), Sense::hover());
    ui.painter().galley(rect.min, galley, theme::MUTED);
    ui.add_space(8.0);
}

impl GroupPanel {
    /// Para de acompanhar o grupo (o painel fechou ou a aba mudou).
    pub fn close(&mut self) {
        self.watch = None;
    }

    /// Escolhe o grupo pelo nome (para as fotos de teste).
    pub fn select(&mut self, data: &Snapshot, name: &str) {
        if let Some((id, ..)) = data
            .managed_roles()
            .into_iter()
            .find(|(_, def, _)| def.name == name)
        {
            self.role = Some(id.clone());
        }
    }

    #[expect(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut Ui,
        data: &Snapshot,
        images: &mut Images,
        now_ms: i64,
        db: &Db,
        site: &str,
        actions: &mut Vec<Action>,
    ) {
        let managed = data.managed_roles();
        if !managed
            .iter()
            .any(|(id, ..)| Some(*id) == self.role.as_ref())
        {
            self.role = managed.first().map(|(id, ..)| (*id).clone());
        }
        let Some((role, def, perms)) = managed
            .iter()
            .find(|(id, ..)| Some(*id) == self.role.as_ref())
            .map(|(id, def, perms)| ((*id).clone(), (*def).clone(), *perms))
        else {
            self.watch = None;
            note(ui, "Você não cuida de nenhum grupo.");
            return;
        };
        let stale = self
            .watch
            .as_ref()
            .is_none_or(|(known, watch)| watch.role() != role || *known != perms);
        if stale {
            let repaint = ui.ctx().clone();
            let watch = GroupWatch::start(db, &role, perms, move || repaint.request_repaint());
            self.watch = Some((perms, watch));
        }
        let state = self
            .watch
            .as_ref()
            .map(|(_, watch)| watch.snapshot())
            .unwrap_or_default();

        ui.set_max_width(ui.available_width().min(MAX_WIDTH));
        if managed.len() > 1 {
            self.picker(ui, &managed);
        }
        let color = theme::hex(&def.color).unwrap_or(theme::MUTED);
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
        let painter = ui.painter().clone();
        painter.circle_filled(pos2(head.left() + 7.0, head.center().y), 6.0, color);
        let title = theme::line(
            &painter,
            &def.name,
            theme::bold(17.0),
            theme::TEXT,
            head.width() - 24.0,
        );
        painter.galley(
            pos2(head.left() + 22.0, head.center().y - title.size().y / 2.0),
            title,
            theme::TEXT,
        );
        let can = match (perms.accept, perms.members) {
            (true, true) => "Você aceita os pedidos de entrada e cuida das pessoas deste grupo.",
            (true, false) => "Você aceita os pedidos de entrada deste grupo.",
            _ => "Você cuida das pessoas deste grupo.",
        };
        note(ui, can);

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if perms.accept {
                    Self::requests(ui, &role, &def.name, &state, now_ms, actions);
                    Self::invite(ui, &role, &state, site, actions);
                }
                Self::members(ui, data, images, &role, perms, now_ms, actions);
                if perms.members && !state.blocked.is_empty() {
                    Self::blocked(ui, data, images, &role, &state, actions);
                }
                ui.add_space(12.0);
            });
    }

    /// Etiquetas para trocar de grupo (só para quem cuida de mais de um).
    fn picker(
        &mut self,
        ui: &mut Ui,
        managed: &[(&String, &nimbo_core::community::RoleDef, ManagerPerms)],
    ) {
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
        let painter = ui.painter().clone();
        let mut x = row.left();
        for (id, def, _) in managed {
            let on = Some(*id) == self.role.as_ref();
            let galley =
                painter.layout_no_wrap(def.name.clone(), theme::semibold(12.5), theme::TEXT);
            let chip = Rect::from_min_size(
                pos2(x, row.top() + 2.0),
                vec2(8.0 + 10.0 + 6.0 + galley.size().x + 10.0, 26.0),
            );
            if chip.right() > row.right() {
                break;
            }
            let response = ui.interact(chip, ui.scope_id().with(("grupo", *id)), Sense::click());
            let color = theme::hex(&def.color).unwrap_or(theme::MUTED);
            painter.rect_filled(
                chip,
                13.0,
                if on {
                    color.gamma_multiply(0.22)
                } else {
                    theme::SURFACE_2
                },
            );
            painter.rect_stroke(
                chip,
                13.0,
                (1.0, if on { color } else { theme::BORDER }),
                egui::StrokeKind::Inside,
            );
            painter.circle_filled(pos2(chip.left() + 13.0, chip.center().y), 5.0, color);
            painter.galley(
                pos2(chip.left() + 24.0, chip.center().y - galley.size().y / 2.0),
                galley,
                theme::TEXT,
            );
            if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.role = Some((*id).clone());
            }
            x = chip.right() + 6.0;
        }
        ui.add_space(6.0);
    }

    /// Fila de pedidos de entrada feitos pelo convite do grupo.
    fn requests(
        ui: &mut Ui,
        role: &str,
        role_name: &str,
        state: &GroupSnapshot,
        now_ms: i64,
        actions: &mut Vec<Action>,
    ) {
        let mut pending: Vec<_> = state.requests.iter().collect();
        pending.sort_by(|a, b| a.1.created_at.total_cmp(&b.1.created_at));
        if pending.is_empty() {
            section(ui, "NENHUM PEDIDO DE ENTRADA");
            return;
        }
        section(ui, &format!("PEDIDOS DE ENTRADA ({})", pending.len()));
        for (uid, request) in pending {
            let (card, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::hover());
            let painter = ui.painter().clone();
            painter.rect_filled(card, 12.0, theme::SURFACE);
            painter.rect_stroke(card, 12.0, (1.0, theme::BORDER), egui::StrokeKind::Inside);
            let shown = if request.name.is_empty() {
                &request.email
            } else {
                &request.name
            };
            avatar(
                &painter,
                pos2(card.left() + 16.0 + 18.0, card.center().y),
                36.0,
                shown,
            );
            let left = card.left() + 16.0 + 36.0 + 12.0;
            let approve = Rect::from_min_size(
                pos2(card.right() - 14.0 - 104.0, card.top() + 15.0),
                vec2(104.0, 34.0),
            );
            let reject = Rect::from_min_size(
                pos2(approve.left() - 8.0 - 92.0, card.top() + 15.0),
                vec2(92.0, 34.0),
            );
            let room = reject.left() - 12.0 - left;
            let title = theme::line(&painter, shown, theme::bold(14.0), theme::TEXT, room);
            painter.galley(pos2(left, card.top() + 13.0), title, theme::TEXT);
            let when = seen_ago(request.created_at, now_ms);
            let detail = if request.name.is_empty() {
                format!("pediu {when}")
            } else {
                format!("{} · pediu {when}", request.email)
            };
            let detail = theme::line(&painter, &detail, theme::regular(12.5), theme::MUTED, room);
            painter.galley(pos2(left, card.top() + 36.0), detail, theme::MUTED);
            if button_at(
                ui,
                reject,
                ui.scope_id().with(("recusar-pedido", uid)),
                "Recusar",
                None,
                Kind::Ghost,
                true,
            )
            .clicked()
            {
                actions.push(Action::Run(Op::RejectRoleRequest {
                    uid: uid.clone(),
                    role: role.to_owned(),
                }));
            }
            if button_at(
                ui,
                approve,
                ui.scope_id().with(("aprovar-pedido", uid)),
                "Aprovar",
                Some(Icon::Check),
                Kind::Primary,
                true,
            )
            .clicked()
            {
                actions.push(Action::Run(Op::ApproveIntoRole {
                    uid: uid.clone(),
                    role: role.to_owned(),
                    message: format!("Entrou em {role_name}"),
                }));
            }
            ui.add_space(8.0);
        }
    }

    /// O link de convite do grupo: copiar, gerar um novo (o anterior para de valer) ou desligar.
    fn invite(
        ui: &mut Ui,
        role: &str,
        state: &GroupSnapshot,
        site: &str,
        actions: &mut Vec<Action>,
    ) {
        section(ui, "CONVITE DESTE GRUPO");
        if state.invite.is_empty() {
            note(
                ui,
                "Sem convite ligado. Com o link, as pessoas pedem para entrar direto neste grupo.",
            );
            if button(
                ui,
                "Criar link de convite",
                Some(Icon::Copy),
                Kind::Primary,
                true,
            )
            .clicked()
            {
                actions.push(Action::Run(Op::RenewInvite {
                    role: role.to_owned(),
                    previous: String::new(),
                    message: "Convite criado".to_owned(),
                }));
            }
            ui.add_space(8.0);
            return;
        }
        let link = invite_link(site, &state.invite);
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
        let copy_width = button_width(ui, "Copiar", true);
        let copy = Rect::from_min_size(
            pos2(row.right() - copy_width, row.top() + 1.0),
            vec2(copy_width, 36.0),
        );
        let field = Rect::from_min_max(row.min, pos2(copy.left() - 8.0, row.bottom()));
        let painter = ui.painter().clone();
        painter.rect_filled(field, 8.0, theme::PANEL);
        painter.rect_stroke(field, 8.0, (1.0, theme::BORDER), egui::StrokeKind::Inside);
        let text = theme::line(
            &painter,
            &link,
            theme::regular(13.5),
            theme::TEXT,
            field.width() - 22.0,
        );
        painter.galley(
            pos2(field.left() + 11.0, field.center().y - text.size().y / 2.0),
            text,
            theme::TEXT,
        );
        if button_at(
            ui,
            copy,
            ui.scope_id().with("copiar-convite"),
            "Copiar",
            Some(Icon::Copy),
            Kind::Primary,
            true,
        )
        .clicked()
        {
            actions.push(Action::Copy {
                text: link,
                message: "Link copiado".to_owned(),
            });
        }
        ui.add_space(8.0);
        note(
            ui,
            "Quem abrir este link e entrar com o Google pede para participar deste grupo. A pessoa só entra depois de aprovada, e só vê o que é deste grupo.",
        );
        ui.horizontal(|ui| {
            if button(ui, "Gerar novo", Some(Icon::RefreshCw), Kind::Ghost, true).clicked() {
                let dialog = Dialog::confirm(
                    "Gerar um link novo?",
                    "O link atual para de funcionar. Quem já pediu continua na fila.",
                    "Gerar novo",
                    false,
                    Then::Run(Op::RenewInvite {
                        role: role.to_owned(),
                        previous: state.invite.clone(),
                        message: "Link novo gerado".to_owned(),
                    }),
                );
                actions.push(Action::Ask(Box::new(dialog)));
            }
            ui.add_space(8.0);
            if button(
                ui,
                "Desligar convite",
                Some(Icon::Trash2),
                Kind::Ghost,
                true,
            )
            .clicked()
            {
                actions.push(Action::Run(Op::RevokeInvite {
                    role: role.to_owned(),
                    code: state.invite.clone(),
                }));
            }
        });
        ui.add_space(8.0);
    }

    /// As pessoas do grupo: clicar abre o menu da pessoa (tirar do grupo, bloquear).
    fn members(
        ui: &mut Ui,
        data: &Snapshot,
        images: &mut Images,
        role: &str,
        perms: ManagerPerms,
        now_ms: i64,
        actions: &mut Vec<Action>,
    ) {
        let name_of = |uid: &str| {
            data.profiles
                .get(uid)
                .cloned()
                .unwrap_or_else(|| "Ainda sem nickname".to_owned())
        };
        let mut members: Vec<&String> = data.role_members.get(role).into_iter().flatten().collect();
        members.sort_by_cached_key(|uid| name_key(&name_of(uid)));
        section(ui, &format!("PESSOAS DO GRUPO ({})", members.len()));
        if perms.members {
            note(ui, "Clique numa pessoa para tirar do grupo ou bloquear.");
        }
        let people = data.people();
        let ctx = ui.ctx().clone();
        for uid in members {
            let (row, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
            let painter = ui.painter().clone();
            if response.hovered() {
                painter.rect_filled(row, 10.0, theme::SURFACE);
            }
            let name = name_of(uid);
            let texture = data
                .avatars
                .get(uid)
                .and_then(|source| images.get(&ctx, source));
            photo(
                &painter,
                pos2(row.left() + 12.0 + 18.0, row.center().y),
                36.0,
                &name,
                texture.as_ref(),
            );
            let left = row.left() + 12.0 + 36.0 + 12.0;
            let room = row.right() - 12.0 - left;
            let shown = if *uid == data.uid {
                format!("{name} (você)")
            } else {
                name
            };
            let color = data
                .person_color(uid)
                .and_then(theme::hex)
                .unwrap_or(theme::TEXT);
            let title = theme::line(&painter, &shown, theme::bold(14.0), color, room);
            let person = people.iter().find(|person| person.id == *uid);
            let (detail, tone) = match person {
                Some(person) => match crate::people::status_of(person, now_ms) {
                    Some(status) => status,
                    None if person.online => ("online".to_owned(), theme::SUCCESS),
                    None => ("offline".to_owned(), theme::MUTED),
                },
                None => (String::new(), theme::MUTED),
            };
            let detail = theme::line(&painter, &detail, theme::regular(12.5), tone, room);
            painter.galley(pos2(left, row.top() + 8.0), title, color);
            painter.galley(pos2(left, row.top() + 29.0), detail, tone);
            let response = response.on_hover_cursor(CursorIcon::PointingHand);
            if response.clicked() || response.secondary_clicked() {
                let at = response.interact_pointer_pos().unwrap_or(row.center());
                actions.push(Action::PersonMenu {
                    channel: person.and_then(|p| p.channel.as_ref().map(|(id, _)| id.clone())),
                    uid: uid.clone(),
                    at,
                });
            }
        }
        ui.add_space(8.0);
    }

    /// Quem foi bloqueado no grupo: não consegue pedir a entrada de novo até ser desbloqueado.
    fn blocked(
        ui: &mut Ui,
        data: &Snapshot,
        images: &mut Images,
        role: &str,
        state: &GroupSnapshot,
        actions: &mut Vec<Action>,
    ) {
        section(
            ui,
            &format!("BLOQUEADOS NESTE GRUPO ({})", state.blocked.len()),
        );
        let ctx = ui.ctx().clone();
        for uid in state.blocked.keys() {
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
            let painter = ui.painter().clone();
            let name = state
                .names
                .get(uid)
                .or_else(|| data.profiles.get(uid))
                .cloned()
                .unwrap_or_else(|| "Pessoa".to_owned());
            let texture = state
                .avatars
                .get(uid)
                .or_else(|| data.avatars.get(uid))
                .and_then(|source| images.get(&ctx, source));
            photo(
                &painter,
                pos2(row.left() + 12.0 + 18.0, row.center().y),
                36.0,
                &name,
                texture.as_ref(),
            );
            let left = row.left() + 12.0 + 36.0 + 12.0;
            let width = button_width(ui, "Desbloquear", false);
            let unblock = Rect::from_min_size(
                pos2(row.right() - 12.0 - width, row.center().y - 17.0),
                vec2(width, 34.0),
            );
            painter.text(
                pos2(left, row.center().y),
                Align2::LEFT_CENTER,
                &name,
                theme::bold(14.0),
                theme::TEXT,
            );
            if button_at(
                ui,
                unblock,
                ui.scope_id().with(("desbloquear", uid)),
                "Desbloquear",
                None,
                Kind::Ghost,
                true,
            )
            .clicked()
            {
                actions.push(Action::Run(Op::Unblock {
                    uid: uid.clone(),
                    role: role.to_owned(),
                    message: format!("{name} pode pedir para entrar de novo"),
                }));
            }
        }
        ui.add_space(8.0);
    }
}
