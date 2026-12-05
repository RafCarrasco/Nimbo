//! Barra lateral: categorias, canais, quem está em cada um e o painel da conta. Segue
//! `src/components/Sidebar.tsx` e `UserPanel.tsx` do site, com as mesmas regras do que aparece.
//!
//! Botão direito: numa pessoa abre o menu dela; num canal ou categoria (equipe), o menu de
//! edição. Cadeados e cores de cargo só aparecem para o proprietário (cargos são segredo dele).
//!
//! A equipe arrasta canais (dentro da categoria ou para outra) e categorias para reordenar. Só o que
//! foi arrastado muda de posição; os canais do Nimbo e a categoria padrão ficam sempre em cima.

use std::collections::BTreeSet;

use egui::{Align2, CursorIcon, PointerButton, Pos2, Rect, Sense, TextureHandle, Ui, pos2, vec2};
use lucide_icons::Icon;
use nimbo_core::admin::is_system_channel;
use nimbo_core::community::{Category, Channel, DEFAULT_CATEGORY, Snapshot};
use nimbo_core::presence::PersonStatus;

use crate::dialogs::Dialog;
use crate::emoji;
use crate::images::Images;
use crate::live::BroadcastState;
use crate::ops::Op;
use crate::settings::Tab as SettingsTab;
use crate::theme;
use crate::widgets::{
    Dot, avatar, icon, icon_button, icon_button_at, live_count, live_pill, photo, status_dot,
};

/// O que a pessoa pediu ao clicar (na barra, no palco, nos menus e janelas).
pub enum Action {
    ToggleCategory(String),
    Join(String),
    Watch(String, String),
    Leave,
    /// Abre ou fecha uma live no palco (a chave é "uid:screen" ou "uid:camera").
    ToggleLive(String),
    /// Abre uma live no palco (o "Assistir" do aviso de live nova).
    OpenLive(String),
    /// "Tentar de novo" nas lives de uma pessoa.
    RetryLive(String),
    /// Abre o seletor do que transmitir.
    PickSource,
    StopBroadcast,
    OpenAdmin,
    CloseAdmin,
    EditProfile,
    SignOut,
    /// Menu do botão direito numa pessoa (no canal, ou na lista de membros sem canal).
    PersonMenu {
        channel: Option<String>,
        uid: String,
        at: Pos2,
    },
    ChannelMenu {
        id: String,
        at: Pos2,
    },
    CategoryMenu {
        id: String,
        at: Pos2,
    },
    /// Janela de configurações de um canal ou categoria.
    Settings {
        category: bool,
        id: String,
        tab: SettingsTab,
    },
    CreateChannel(String),
    CreateCategory,
    /// Uma gravação (cargo, nível, canal...), que roda fora da thread que desenha.
    Run(Op),
    /// Uma caixa de confirmação ou de texto antes de agir.
    Ask(Box<Dialog>),
    /// Duplo clique num ladrilho: tela cheia com aquela live (ou sai dela).
    Fullscreen(String),
    /// Mostra ou esconde a barra de pessoas.
    TogglePeople,
    /// Menu do próprio status (clique na foto ou no nome, no rodapé).
    StatusMenu {
        at: Pos2,
    },
    /// Liga ou desliga o ausente automático (a escolha fica neste aparelho).
    AutoIdle(bool),
    /// Cartão de uma pessoa: clique nela na barra de pessoas (`anchor` é a linha) ou "Ver perfil"
    /// no menu (o ponto onde o menu estava).
    PersonCard {
        uid: String,
        anchor: Rect,
    },
    /// Abre a caixa do status personalizado.
    CustomStatus,
    /// Abre a caixa para colar o convite de um grupo.
    UseInvite,
    /// Copia um texto (o link do convite) e avisa.
    Copy {
        text: String,
        message: String,
    },
    /// Liga ou desliga o sino de uma pessoa: avisar ou não das lives dela (fica neste aparelho).
    Bell {
        uid: String,
        on: bool,
    },
}

/// Canal ou categoria que a equipe está arrastando para outro lugar da barra.
#[derive(Clone, Debug, PartialEq)]
pub struct Drag {
    pub category: bool,
    pub id: String,
    pub name: String,
}

/// Onde o item arrastado cairia: os vizinhos (sem ele), já na ordem, e a posição entre eles.
#[derive(Clone, Debug, PartialEq)]
struct Placement {
    /// Categoria de destino (só para canal).
    into: String,
    others: Vec<(String, f64)>,
    index: usize,
}

/// Uma categoria como foi desenhada neste quadro, para saber onde cai o que é arrastado.
struct Block {
    id: String,
    /// Dá para arrastar (a padrão fica sempre em cima).
    movable: bool,
    order: f64,
    header: Rect,
    /// Do título ao fim do último canal.
    whole: Rect,
    /// Canais que dá para arrastar, na ordem, com a posição de cada um (mesmo com ela recolhida).
    slots: Vec<(String, f64)>,
    /// Os mesmos canais, com a linha do nome de cada um na tela (nenhum, com ela recolhida).
    rows: Vec<(String, Rect)>,
}

/// Onde o item cairia se fosse solto com o ponteiro nesta altura (`locate` de `Sidebar.tsx`): os
/// vizinhos, a posição entre eles e a altura da linha que mostra isso. Nada quando não há lugar, ou
/// é o lugar em que ele já está.
fn locate(drag: &Drag, y: f32, blocks: &[Block]) -> Option<(Placement, f32)> {
    if drag.category {
        let movable: Vec<&Block> = blocks.iter().filter(|block| block.movable).collect();
        let others: Vec<&Block> = movable
            .iter()
            .copied()
            .filter(|block| block.id != drag.id)
            .collect();
        let last = others.last()?;
        let index = others
            .iter()
            .filter(|block| block.header.center().y < y)
            .count();
        if movable.iter().position(|block| block.id == drag.id) == Some(index) {
            return None;
        }
        let line = others
            .get(index)
            .map_or(last.whole.bottom() + 6.0, |block| block.whole.top() - 6.0);
        let placement = Placement {
            into: String::new(),
            others: others
                .iter()
                .map(|block| (block.id.clone(), block.order))
                .collect(),
            index,
        };
        return Some((placement, line));
    }
    // Canal: a categoria debaixo do ponteiro (ou a mais perto) e, nela, entre quais canais.
    let distance = |block: &Block| {
        if y < block.whole.top() {
            block.whole.top() - y
        } else if y > block.whole.bottom() {
            y - block.whole.bottom()
        } else {
            0.0
        }
    };
    let home = blocks
        .iter()
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))?;
    let others: Vec<(String, f64)> = home
        .slots
        .iter()
        .filter(|(id, _)| *id != drag.id)
        .cloned()
        .collect();
    let rows: Vec<&(String, Rect)> = home.rows.iter().filter(|(id, _)| *id != drag.id).collect();
    // Categoria recolhida: os canais não estão na tela, e o que cai nela vai para o fim.
    let index = if rows.len() == others.len() {
        rows.iter().filter(|(_, row)| row.center().y < y).count()
    } else {
        others.len()
    };
    if others.len() != home.slots.len()
        && home.slots.iter().position(|(id, _)| *id == drag.id) == Some(index)
    {
        return None;
    }
    let line = match rows.get(index) {
        Some((_, row)) => row.top() - 1.0,
        None => {
            rows.last()
                .map_or(home.whole.bottom(), |(_, row)| row.bottom())
                + 1.0
        }
    };
    let placement = Placement {
        into: home.id.clone(),
        others,
        index,
    };
    Some((placement, line))
}

/// Canal em que a pessoa está, para o painel de conexão acima da conta.
pub struct Connection<'a> {
    pub online: bool,
    pub channel: &'a str,
    /// Como está a transmissão desta pessoa, se houver.
    pub broadcasting: Option<BroadcastState>,
}

/// Pessoa ao vivo com o mouse em cima (para a prévia ao lado da barra).
#[derive(Clone, PartialEq)]
pub struct Hover {
    pub channel: String,
    pub uid: String,
    pub name: String,
    pub anchor: Rect,
}

pub struct Sidebar<'a> {
    pub data: &'a Snapshot,
    pub collapsed: &'a BTreeSet<String>,
    pub room: &'a str,
    pub logo: &'a TextureHandle,
    pub version: &'a str,
    pub connection: Option<Connection<'a>>,
    pub images: &'a mut Images,
    pub admin_open: bool,
    pub people_open: bool,
    /// Sai daqui: quem está ao vivo com o mouse em cima.
    pub hover: Option<Hover>,
    /// O que a equipe está arrastando na barra (fica guardado entre os quadros).
    pub drag: &'a mut Option<Drag>,
    /// Modo compacto: linhas mais baixas (`.compact` no site).
    pub compact: bool,
}

impl Sidebar<'_> {
    pub fn show(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let frame = egui::Frame::new().fill(theme::SIDEBAR);
        egui::Panel::left("barra")
            .exact_size(theme::SIDEBAR_WIDTH)
            .resizable(false)
            .show_separator_line(false)
            .frame(frame)
            .show(ui, |ui| {
                let whole = ui.max_rect();
                egui::Panel::top("barra-topo")
                    .exact_size(56.0)
                    .resizable(false)
                    .show_separator_line(false)
                    .frame(egui::Frame::new())
                    .show(ui, |ui| self.head(ui, actions));
                egui::Panel::bottom("barra-conta")
                    .resizable(false)
                    .show_separator_line(false)
                    .frame(egui::Frame::new().fill(theme::PANEL))
                    .show(ui, |ui| self.account(ui, actions));
                egui::CentralPanel::default()
                    .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 10)))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| self.channels(ui, actions));
                    });
                ui.painter()
                    .vline(whole.right() - 0.5, whole.y_range(), (1.0, theme::BORDER));
            });
    }

    fn head(&self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let rect = ui.max_rect();
        let painter = ui.painter().clone();
        painter.hline(rect.x_range(), rect.bottom() - 0.5, (1.0, theme::BORDER));
        let logo = Rect::from_center_size(
            pos2(rect.left() + 14.0 + 15.0, rect.center().y),
            vec2(30.0, 30.0),
        );
        painter.image(
            self.logo.id(),
            logo,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
        painter.text(
            pos2(logo.right() + 10.0, rect.center().y),
            Align2::LEFT_CENTER,
            "Nimbo",
            theme::bold(16.0),
            theme::TEXT,
        );
        // A engrenagem é da equipe e de quem cuida de um grupo (que vê só o painel do grupo dela).
        let staff = self.data.level.is_staff();
        let groups = self.data.managed_roles().len();
        let mut right = rect.right() - 10.0;
        if staff || groups > 0 {
            let button =
                Rect::from_center_size(pos2(right - 16.0, rect.center().y), vec2(32.0, 32.0));
            right = button.left() - 2.0;
            let response = ui.interact(button, ui.scope_id().with("admin"), Sense::click());
            if self.admin_open {
                painter.rect_filled(button, 8.0, theme::SURFACE_2);
            }
            let hint = match (staff, groups) {
                (true, _) => "Gerenciar comunidade",
                (false, 1) => "Meu grupo",
                (false, _) => "Meus grupos",
            };
            let response = icon_button_at(ui, button, response, Icon::Settings, 18.0, hint, false);
            // Solicitações esperando o proprietário: uma bolinha no canto da engrenagem.
            let pending = self.data.pending_requests().len();
            if pending > 0 {
                let dot = pos2(button.right() - 6.0, button.top() + 6.0);
                painter.circle_filled(dot, 7.0, theme::LIVE);
                painter.text(
                    dot,
                    Align2::CENTER_CENTER,
                    pending.min(9).to_string(),
                    theme::bold(9.5),
                    egui::Color32::WHITE,
                );
            }
            if response.clicked() {
                actions.push(if self.admin_open {
                    Action::CloseAdmin
                } else {
                    Action::OpenAdmin
                });
            }
        }
        // Barra de pessoas, à direita da janela.
        let button = Rect::from_center_size(pos2(right - 16.0, rect.center().y), vec2(32.0, 32.0));
        let response = ui.interact(button, ui.scope_id().with("pessoas"), Sense::click());
        if self.people_open {
            painter.rect_filled(button, 8.0, theme::SURFACE_2);
        }
        let hint = if self.people_open {
            "Esconder a lista de pessoas"
        } else {
            "Mostrar a lista de pessoas"
        };
        if icon_button_at(ui, button, response, Icon::Users, 18.0, hint, false).clicked() {
            actions.push(Action::TogglePeople);
        }
    }

    fn channels(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let data = self.data;
        let uid = data.uid.as_str();
        let staff = data.level.is_staff();
        let mut first = true;
        // O que está na barra neste desenho, para saber onde cai o que a equipe arrasta.
        let mut blocks: Vec<Block> = Vec::new();
        for (category_id, category) in data.ordered_categories() {
            let channels: Vec<_> = data
                .ordered_channels()
                .into_iter()
                .filter(|(id, c)| {
                    c.enabled
                        && c.category_id == *category_id
                        && (data.owner || data.channel_allowed(id, uid))
                })
                .collect();
            // Só o proprietário vê o que está trancado para ele mesmo. Administrador vê a categoria
            // vazia (para criar canais nela), desde que tenha acesso a ela.
            if !data.owner
                && (!data.category_allowed(category_id, uid) || (!staff && channels.is_empty()))
            {
                continue;
            }
            if !first {
                ui.add_space(if self.compact { 8.0 } else { 12.0 });
            }
            first = false;
            let collapsed = self.collapsed.contains(category_id);
            let lock = data.restricted_label(
                data.category_access.get(category_id).copied(),
                data.category_roles.get(category_id),
            );
            let top = ui.cursor().top();
            let header =
                self.category_row(ui, actions, category_id, category, collapsed, &lock, staff);
            // A equipe arrasta o que pode editar: os canais a que tem acesso (menos os que vêm com o
            // Nimbo) e as categorias (menos a padrão, que fica sempre em cima).
            let sortable =
                |id: &str| staff && !is_system_channel(id) && data.channel_allowed(id, uid);
            let mut block = Block {
                id: category_id.clone(),
                movable: staff && category_id != DEFAULT_CATEGORY,
                order: category.order,
                header,
                whole: header,
                slots: channels
                    .iter()
                    .filter(|(id, _)| sortable(id))
                    .map(|(id, channel)| ((*id).clone(), channel.slot()))
                    .collect(),
                rows: Vec::new(),
            };
            if !collapsed {
                for (id, channel) in channels {
                    let row = self.channel_row(ui, actions, id, channel, staff);
                    if sortable(id) {
                        block.rows.push((id.clone(), row));
                    }
                }
            }
            block.whole = Rect::from_min_max(
                pos2(header.left(), top),
                pos2(header.right(), ui.cursor().top()),
            );
            blocks.push(block);
        }
        self.dragging(ui, actions, &blocks);
    }

    /// Arrastar para reordenar: a linha de onde o item cairia, a etiqueta que segue o mouse e, ao
    /// soltar, a gravação. Esc cancela.
    fn dragging(&mut self, ui: &mut Ui, actions: &mut Vec<Action>, blocks: &[Block]) {
        let Some(drag) = self.drag.clone() else {
            return;
        };
        let (pointer, down, escape) = ui.input(|i| {
            (
                i.pointer.latest_pos(),
                i.pointer.primary_down(),
                i.key_pressed(egui::Key::Escape),
            )
        });
        if escape {
            *self.drag = None;
            return;
        }
        let frame = ui.clip_rect();
        let target = pointer
            .and_then(|pointer| locate(&drag, pointer.y, blocks))
            .filter(|(_, line)| frame.y_range().contains(*line));
        if !down {
            *self.drag = None;
            if let Some((placement, _)) = target {
                actions.push(Action::Run(self.place_op(&drag, placement)));
            }
            return;
        }
        ui.ctx().request_repaint();
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        let Some(pointer) = pointer else {
            return;
        };
        // Perto da borda, a lista rola.
        if pointer.y < frame.top() + 28.0 {
            ui.scroll_with_delta(vec2(0.0, 14.0));
        } else if pointer.y > frame.bottom() - 28.0 {
            ui.scroll_with_delta(vec2(0.0, -14.0));
        }
        if let Some((_, line)) = target {
            ui.painter()
                .hline(frame.x_range(), line, (2.0, theme::PRIMARY));
        }
        let painter = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            egui::Id::unique("arrasto-da-barra"),
        ));
        let label = theme::line(
            &painter,
            &drag.name,
            theme::semibold(13.0),
            theme::TEXT,
            200.0,
        );
        let tag = Rect::from_min_size(pointer + vec2(14.0, 12.0), label.size() + vec2(20.0, 12.0));
        painter.rect_filled(tag, 8.0, theme::SURFACE_3);
        painter.rect_stroke(tag, 8.0, (1.0, theme::BORDER), egui::StrokeKind::Inside);
        painter.galley(tag.min + vec2(10.0, 6.0), label, theme::TEXT);
    }

    /// A gravação de onde o item foi solto, com o que esta conta sabe de onde ele estava.
    fn place_op(&self, drag: &Drag, placement: Placement) -> Op {
        let data = self.data;
        if drag.category {
            return Op::PlaceCategory {
                id: drag.id.clone(),
                others: placement.others,
                index: placement.index,
                category_roles: data.category_roles.clone(),
            };
        }
        Op::PlaceChannel {
            id: drag.id.clone(),
            category: placement.into,
            others: placement.others,
            index: placement.index,
            from: data
                .channels
                .get(&drag.id)
                .map_or(DEFAULT_CATEGORY, |channel| channel.category_id.as_str())
                .to_owned(),
            own_roles: data
                .channel_roles
                .get(&drag.id)
                .is_some_and(|roles| !roles.is_empty()),
        }
    }

    #[expect(clippy::too_many_arguments)]
    fn category_row(
        &mut self,
        ui: &mut Ui,
        actions: &mut Vec<Action>,
        id: &str,
        category: &Category,
        collapsed: bool,
        lock: &str,
        staff: bool,
    ) -> Rect {
        let name = category.name.as_str();
        let movable = staff && id != DEFAULT_CATEGORY;
        let sense = if movable {
            Sense::click_and_drag()
        } else {
            Sense::click()
        };
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), sense);
        if movable && response.drag_started_by(PointerButton::Primary) {
            *self.drag = Some(Drag {
                category: true,
                id: id.to_owned(),
                name: name.to_owned(),
            });
        }
        // Durante um arrasto, as outras linhas não acendem nem mostram os botões.
        let hovered = self.drag.is_none() && ui.rect_contains_pointer(rect);
        let mut color = if hovered { theme::TEXT } else { theme::MUTED };
        // O que está sendo arrastado fica apagado no lugar de origem.
        if self
            .drag
            .as_ref()
            .is_some_and(|drag| drag.category && drag.id == id)
        {
            color = color.gamma_multiply(0.4);
        }
        let painter = ui.painter().clone();
        let chevron = if collapsed {
            Icon::ChevronRight
        } else {
            Icon::ChevronDown
        };
        icon(
            &painter,
            pos2(rect.left() + 4.0 + 7.0, rect.center().y),
            chevron,
            14.0,
            color,
        );
        // O emoji da categoria vem antes do nome.
        let lead = if category.icon.is_empty() {
            0.0
        } else {
            emoji::draw(
                &painter,
                pos2(rect.left() + 22.0 + 7.0, rect.center().y),
                &category.icon,
                12.0,
            );
            19.0
        };
        let reserved = if staff { 52.0 } else { 0.0 } + if lock.is_empty() { 0.0 } else { 16.0 };
        let title = theme::spaced(
            &painter,
            &name.to_uppercase(),
            theme::bold(11.0),
            color,
            rect.width() - 26.0 - reserved - lead,
            0.66,
        );
        let text_at = pos2(
            rect.left() + 22.0 + lead,
            rect.center().y - title.size().y / 2.0,
        );
        let after = text_at.x + title.size().x;
        painter.galley(text_at, title, color);
        if !lock.is_empty() {
            icon(
                &painter,
                pos2(after + 4.0 + 5.5, rect.center().y),
                Icon::Lock,
                11.0,
                color,
            );
        }
        let response = response.on_hover_cursor(CursorIcon::PointingHand);
        let response = if lock.is_empty() {
            response
        } else {
            response.on_hover_text(lock)
        };
        // Os botões da equipe aparecem ao passar o mouse, como no site.
        if staff && hovered {
            let buttons = [
                (Icon::Settings, 13.0, format!("Permissões de {name}")),
                (Icon::Plus, 14.0, format!("Criar canal em {name}")),
            ];
            for (i, (glyph, size, hint)) in buttons.into_iter().enumerate() {
                let button = Rect::from_center_size(
                    pos2(rect.right() - 12.0 - i as f32 * 24.0, rect.center().y),
                    vec2(24.0, 24.0),
                );
                let button_response =
                    ui.interact(button, ui.scope_id().with(("cat", id, i)), Sense::click());
                if icon_button_at(ui, button, button_response, glyph, size, &hint, false).clicked()
                {
                    actions.push(match i {
                        0 => Action::Settings {
                            category: true,
                            id: id.to_owned(),
                            tab: SettingsTab::Permissions,
                        },
                        _ => Action::CreateChannel(id.to_owned()),
                    });
                }
            }
        }
        if response.clicked() {
            actions.push(Action::ToggleCategory(id.to_owned()));
        }
        if staff && response.secondary_clicked() {
            let at = response
                .interact_pointer_pos()
                .unwrap_or(rect.left_bottom());
            actions.push(Action::CategoryMenu {
                id: id.to_owned(),
                at,
            });
        }
        rect
    }

    /// Desenha o canal e quem está nele. Devolve a linha do nome (para o arrasto).
    fn channel_row(
        &mut self,
        ui: &mut Ui,
        actions: &mut Vec<Action>,
        id: &str,
        channel: &Channel,
        staff: bool,
    ) -> Rect {
        let name = channel.name.as_str();
        let data = self.data;
        let uid = data.uid.as_str();
        let allowed = data.channel_allowed(id, uid);
        let empty = Default::default();
        let here = data.presence.get(id).filter(|_| allowed).unwrap_or(&empty);
        // Sem perfil: sessão abandonada, que só a equipe vê (para remover). Enquanto o perfil ainda
        // está sendo buscado, a pessoa não aparece como abandonada.
        let members: Vec<&String> = here
            .members
            .iter()
            .filter(|m| {
                *m == uid
                    || data.profiles.contains_key(*m)
                    || (staff && !data.resolving.contains(*m))
            })
            .collect();
        let live_now = members
            .iter()
            .filter(|m| here.streams.contains_key(**m))
            .count();
        let lock = data.restricted_label(
            data.channel_access.get(id).copied(),
            data.channel_roles.get(id),
        );

        ui.add_space(if self.compact { 1.0 } else { 2.0 });
        let sortable = staff && allowed && !is_system_channel(id);
        let sense = if sortable {
            Sense::click_and_drag()
        } else {
            Sense::click()
        };
        let height = if self.compact { 28.0 } else { 34.0 };
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), sense);
        if sortable && response.drag_started_by(PointerButton::Primary) {
            *self.drag = Some(Drag {
                category: false,
                id: id.to_owned(),
                name: name.to_owned(),
            });
        }
        // Durante um arrasto, as outras linhas não acendem nem mostram os botões.
        let hovered = self.drag.is_none() && ui.rect_contains_pointer(rect);
        let active = self.room == id;
        let painter = ui.painter().clone();
        if active {
            painter.rect_filled(rect, 8.0, theme::SURFACE_2);
        } else if hovered {
            painter.rect_filled(rect, 8.0, theme::SURFACE);
        }
        let mut color = if active || (hovered && allowed) {
            theme::TEXT
        } else {
            theme::MUTED
        };
        if !allowed {
            color = color.gamma_multiply(0.5);
        }
        // O que está sendo arrastado fica apagado no lugar de origem.
        if self
            .drag
            .as_ref()
            .is_some_and(|drag| !drag.category && drag.id == id)
        {
            color = color.gamma_multiply(0.4);
        }
        let (glyph, size) = if allowed {
            (Icon::MonitorPlay, 16.0)
        } else {
            (Icon::Lock, 15.0)
        };
        let mark = pos2(rect.left() + 8.0 + 8.0, rect.center().y);
        // Com emoji escolhido, ele fica no lugar do ícone do canal (o cadeado continua valendo).
        if allowed && !channel.icon.is_empty() {
            emoji::draw(&painter, mark, &channel.icon, 15.0);
        } else {
            icon(&painter, mark, glyph, size, color);
        }
        let mut right = rect.right() - 8.0 - if staff { 24.0 } else { 0.0 };
        if live_now > 0 {
            right -= live_count(&painter, pos2(right, rect.center().y), live_now) + 8.0;
        }
        if !lock.is_empty() && allowed {
            icon(
                &painter,
                pos2(right - 5.5, rect.center().y),
                Icon::Lock,
                11.0,
                theme::MUTED,
            );
            right -= 11.0 + 8.0;
        }
        let label = theme::line(
            &painter,
            name,
            theme::regular(14.0),
            color,
            right - (rect.left() + 32.0),
        );
        painter.galley(
            pos2(rect.left() + 32.0, rect.center().y - label.size().y / 2.0),
            label,
            color,
        );
        let hint = if allowed {
            if lock.is_empty() {
                format!("Entrar em {name}")
            } else {
                format!("Entrar em {name} ({lock})")
            }
        } else {
            "Você não tem acesso a este canal".to_owned()
        };
        let response = response.on_hover_text(hint);
        if staff && response.secondary_clicked() {
            let at = response
                .interact_pointer_pos()
                .unwrap_or(rect.left_bottom());
            actions.push(Action::ChannelMenu {
                id: id.to_owned(),
                at,
            });
        }
        if allowed && response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            actions.push(Action::Join(id.to_owned()));
        }
        if staff && hovered {
            let button = Rect::from_center_size(
                pos2(rect.right() - 4.0 - 12.0, rect.center().y),
                vec2(24.0, 24.0),
            );
            let button_response =
                ui.interact(button, ui.scope_id().with(("chan", id)), Sense::click());
            let hint = format!("Permissões do canal {name}");
            if icon_button_at(
                ui,
                button,
                button_response,
                Icon::Settings,
                13.0,
                &hint,
                false,
            )
            .clicked()
            {
                actions.push(Action::Settings {
                    category: false,
                    id: id.to_owned(),
                    tab: SettingsTab::Permissions,
                });
            }
        }

        if members.is_empty() {
            return rect;
        }
        ui.add_space(if self.compact { 1.0 } else { 2.0 });
        let ctx = ui.ctx().clone();
        // Linha de quem está no canal e a foto dela.
        let (line, face) = if self.compact {
            (24.0, 18.0)
        } else {
            (30.0, 22.0)
        };
        for member in members {
            let profile = data.profiles.get(member);
            let live = here.streams.get(member).copied().unwrap_or_default();
            let on_air = live.screen || live.camera;
            let (row, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), line), Sense::click());
            let item = Rect::from_min_max(pos2(row.left() + 22.0, row.top()), row.max);
            let pointer = ui.rect_contains_pointer(item);
            let hovered = on_air && allowed && pointer;
            if hovered {
                painter.rect_filled(item, 6.0, theme::SURFACE);
            }
            let shown = match profile {
                Some(name) if member == uid => format!("{name} (você)"),
                Some(name) => name.clone(),
                None => "Sessão sem perfil".to_owned(),
            };
            let texture = data
                .avatars
                .get(member)
                .and_then(|source| self.images.get(&ctx, source));
            let center = pos2(item.left() + 6.0 + face / 2.0, item.center().y);
            match profile {
                Some(name) => photo(&painter, center, face, name, texture.as_ref()),
                None => avatar(&painter, center, face, ""),
            }
            let mut right = item.right() - 6.0;
            if on_air {
                right -= live_pill(
                    &painter,
                    pos2(right, item.center().y),
                    live.screen,
                    live.camera,
                ) + 8.0;
            }
            let color = data
                .role_color(member)
                .and_then(theme::hex)
                .unwrap_or(if hovered { theme::TEXT } else { theme::MUTED });
            let left = item.left() + 6.0 + face + 8.0;
            let label = theme::line(&painter, &shown, theme::regular(13.0), color, right - left);
            painter.galley(
                pos2(left, item.center().y - label.size().y / 2.0),
                label,
                color,
            );
            if hovered {
                self.hover = Some(Hover {
                    channel: id.to_owned(),
                    uid: member.clone(),
                    name: profile
                        .cloned()
                        .unwrap_or_else(|| "Participante".to_owned()),
                    anchor: item,
                });
            }
            if response.secondary_clicked() {
                let at = response
                    .interact_pointer_pos()
                    .unwrap_or(item.left_bottom());
                actions.push(Action::PersonMenu {
                    channel: Some(id.to_owned()),
                    uid: member.clone(),
                    at,
                });
            } else if on_air && allowed {
                let response = response.on_hover_cursor(CursorIcon::PointingHand);
                if response.clicked() {
                    actions.push(Action::Watch(id.to_owned(), member.clone()));
                }
            }
        }
        ui.add_space(4.0);
        rect
    }

    /// "Conectado" + nome do canal + botão de sair, como o painel de voz do site.
    fn connection(&self, ui: &mut Ui, actions: &mut Vec<Action>, connection: &Connection<'_>) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::hover());
        let painter = ui.painter().clone();
        let live = matches!(
            connection.broadcasting,
            Some(BroadcastState::Starting | BroadcastState::Live)
        );
        let (glyph, color, status) = match (connection.online, live) {
            (false, _) => (Icon::WifiOff, theme::WARNING, "Reconectando…"),
            (true, true) => (Icon::Signal, theme::LIVE, "Ao vivo"),
            (true, false) => (Icon::Signal, theme::SUCCESS, "Conectado"),
        };
        icon(
            &painter,
            pos2(rect.left() + 10.0 + 15.0, rect.center().y),
            glyph,
            16.0,
            color,
        );
        let left = rect.left() + 10.0 + 30.0 + 8.0;
        let room = rect.right() - 10.0 - 32.0 - 8.0 - left;
        let title = theme::line(&painter, status, theme::bold(13.0), color, room);
        let channel = theme::line(
            &painter,
            connection.channel,
            theme::regular(12.0),
            theme::MUTED,
            room,
        );
        let y = rect.center().y - (title.size().y + channel.size().y) / 2.0;
        let channel_y = y + title.size().y;
        painter.galley(pos2(left, y), title, color);
        painter.galley(pos2(left, channel_y), channel, theme::MUTED);
        let button = Rect::from_center_size(
            pos2(rect.right() - 10.0 - 16.0, rect.center().y),
            vec2(32.0, 32.0),
        );
        let response = ui.interact(button, ui.scope_id().with("sair-do-canal"), Sense::click());
        if icon_button_at(
            ui,
            button,
            response,
            Icon::PhoneOff,
            16.0,
            "Sair do canal",
            true,
        )
        .clicked()
        {
            actions.push(Action::Leave);
        }
        // Botão de transmitir a tela, como "Tela" / "Encerrar" no site (a webcam ainda não existe aqui).
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
        let button = Rect::from_min_max(
            pos2(row.left() + 10.0, row.top()),
            pos2(row.right() - 10.0, row.bottom()),
        );
        let response = ui.interact(
            button,
            ui.scope_id().with("transmitir-tela"),
            Sense::click(),
        );
        let (fill, text, glyph, hint) = match (live, response.hovered()) {
            (true, hovered) => (
                theme::LIVE.gamma_multiply(if hovered { 0.85 } else { 1.0 }),
                "Encerrar",
                Icon::MonitorOff,
                "Encerrar transmissão",
            ),
            (false, true) => (
                theme::SURFACE_3,
                "Tela",
                Icon::MonitorUp,
                "Compartilhar tela",
            ),
            (false, false) => (
                theme::SURFACE_2,
                "Tela",
                Icon::MonitorUp,
                "Compartilhar tela",
            ),
        };
        ui.painter().rect_filled(button, 8.0, fill);
        let color = if live {
            egui::Color32::WHITE
        } else {
            theme::TEXT
        };
        let label = ui
            .painter()
            .layout_no_wrap(text.to_owned(), theme::semibold(13.0), color);
        let x = button.center().x - (18.0 + 6.0 + label.size().x) / 2.0;
        icon(
            ui.painter(),
            pos2(x + 9.0, button.center().y),
            glyph,
            18.0,
            color,
        );
        ui.painter().galley(
            pos2(x + 24.0, button.center().y - label.size().y / 2.0),
            label,
            color,
        );
        if response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(hint)
            .clicked()
        {
            actions.push(if live {
                Action::StopBroadcast
            } else {
                Action::PickSource
            });
        }
        ui.add_space(8.0);
        ui.painter().hline(
            rect.x_range(),
            ui.cursor().top() - 0.5,
            (1.0, theme::BORDER),
        );
    }

    fn account(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let data = self.data;
        let top = ui.max_rect();
        ui.painter()
            .hline(top.x_range(), top.top() + 0.5, (1.0, theme::BORDER));
        if let Some(connection) = &self.connection {
            self.connection(ui, actions, connection);
        }
        let nickname = data.profiles.get(&data.uid).map_or("", String::as_str);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::hover());
        let painter = ui.painter().clone();
        let ctx = ui.ctx().clone();
        // Foto e nome abrem o menu de status, como o cartão de perfil do site.
        let who = Rect::from_min_max(
            rect.left_top() + vec2(4.0, 4.0),
            pos2(rect.right() - 8.0 - 64.0 - 4.0, rect.bottom() - 4.0),
        );
        let response = ui
            .interact(who, ui.scope_id().with("meu-status"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Seu status");
        let ring = if response.hovered() {
            painter.rect_filled(who, 8.0, theme::SURFACE);
            theme::SURFACE
        } else {
            theme::SIDEBAR
        };
        if response.clicked() {
            // O menu abre para cima: o rodapé fica no fim da janela.
            actions.push(Action::StatusMenu {
                at: pos2(who.left() + 4.0, who.top() - 6.0),
            });
        }
        let texture = data
            .avatars
            .get(&data.uid)
            .and_then(|source| self.images.get(&ctx, source));
        let center = pos2(rect.left() + 10.0 + 16.0, rect.center().y);
        photo(&painter, center, 32.0, nickname, texture.as_ref());
        // A bolinha é a que os outros veem: invisível aparece cinza. Sem ela até a escolha chegar.
        if let Some(status) = data.own_status {
            status_dot(
                &painter,
                pos2(center.x + 11.0, center.y + 11.0),
                4.5,
                ring,
                Dot::choice(status),
            );
        }
        let left = rect.left() + 10.0 + 32.0 + 8.0;
        let room = rect.right() - 8.0 - 64.0 - 8.0 - left;
        let name = theme::line(&painter, nickname, theme::bold(13.0), theme::TEXT, room);
        let level = theme::line(
            &painter,
            data.own_status
                .map_or(data.level.label(), PersonStatus::label),
            theme::regular(12.0),
            theme::MUTED,
            room,
        );
        let height = name.size().y + level.size().y;
        let y = rect.center().y - height / 2.0;
        let level_y = y + name.size().y;
        painter.galley(pos2(left, y), name, theme::TEXT);
        painter.galley(pos2(left, level_y), level, theme::MUTED);
        let mut buttons = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(Rect::from_min_size(
                    pos2(rect.right() - 8.0 - 64.0, rect.center().y - 16.0),
                    vec2(64.0, 32.0),
                ))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        if icon_button(&mut buttons, Icon::Settings, 32.0, 16.0, "Configurações").clicked() {
            actions.push(Action::EditProfile);
        }
        if icon_button(&mut buttons, Icon::LogOut, 32.0, 16.0, "Sair da conta").clicked() {
            actions.push(Action::SignOut);
        }
        let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 21.0), Sense::hover());
        ui.painter().text(
            pos2(line.center().x, line.top() + 7.0),
            Align2::CENTER_CENTER,
            format!("Nimbo {}", self.version),
            theme::regular(10.5),
            theme::MUTED.gamma_multiply(0.55),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Uma categoria como a barra desenha: título de 24 px e 36 px por canal.
    fn block(id: &str, movable: bool, order: f64, top: f32, channels: &[(&str, f64)]) -> Block {
        let header = Rect::from_min_size(pos2(0.0, top), vec2(240.0, 24.0));
        let rows: Vec<(String, Rect)> = channels
            .iter()
            .enumerate()
            .map(|(i, (id, _))| {
                let row =
                    Rect::from_min_size(pos2(0.0, top + 26.0 + i as f32 * 36.0), vec2(240.0, 34.0));
                ((*id).to_owned(), row)
            })
            .collect();
        let bottom = rows.last().map_or(header.bottom(), |(_, row)| row.bottom());
        Block {
            id: id.to_owned(),
            movable,
            order,
            header,
            whole: Rect::from_min_max(header.min, pos2(240.0, bottom)),
            slots: channels
                .iter()
                .map(|(id, slot)| ((*id).to_owned(), *slot))
                .collect(),
            rows,
        }
    }

    fn collapsed(mut block: Block) -> Block {
        block.rows.clear();
        block.whole = block.header;
        block
    }

    fn channel(id: &str) -> Drag {
        Drag {
            category: false,
            id: id.to_owned(),
            name: id.to_owned(),
        }
    }

    fn category(id: &str) -> Drag {
        Drag {
            category: true,
            id: id.to_owned(),
            name: id.to_owned(),
        }
    }

    /// Padrão (nada para arrastar), A com três canais e B com um.
    fn bar() -> Vec<Block> {
        vec![
            block("lives", false, 0.0, 0.0, &[]),
            block(
                "a",
                true,
                1000.0,
                40.0,
                &[("a1", 1000.0), ("a2", 2000.0), ("a3", 3000.0)],
            ),
            block("b", true, 2000.0, 200.0, &[("b1", 500.0)]),
        ]
    }

    fn ids(placement: &Placement) -> Vec<&str> {
        placement.others.iter().map(|(id, _)| id.as_str()).collect()
    }

    #[test]
    fn a_channel_lands_between_the_ones_around_the_pointer() {
        let bar = bar();
        // a1 em 66..100, a2 em 102..136, a3 em 138..172.
        let (placement, line) = locate(&channel("a1"), 125.0, &bar).expect("depois do a2");
        assert_eq!(placement.into, "a");
        assert_eq!(ids(&placement), ["a2", "a3"]);
        assert_eq!(placement.index, 1);
        assert_eq!(line, 137.0);

        // No fim da categoria, a linha fica debaixo do último.
        let (placement, line) = locate(&channel("a1"), 170.0, &bar).expect("no fim");
        assert_eq!(placement.index, 2);
        assert_eq!(line, 173.0);

        // De baixo para cima.
        let (placement, line) = locate(&channel("a3"), 70.0, &bar).expect("no começo");
        assert_eq!((placement.index, line), (0, 65.0));
        assert_eq!(placement.others[0], ("a1".to_owned(), 1000.0));
    }

    #[test]
    fn dropping_where_it_already_is_does_nothing() {
        let bar = bar();
        // Em cima dele mesmo e logo acima do vizinho de baixo: continua o primeiro.
        assert_eq!(locate(&channel("a1"), 80.0, &bar), None);
        assert_eq!(locate(&channel("a1"), 110.0, &bar), None);
        assert_eq!(locate(&channel("a2"), 120.0, &bar), None);
        // Único canal da categoria.
        assert_eq!(locate(&channel("b1"), 240.0, &bar), None);
        // Categoria no lugar dela, e quando só há uma para arrastar.
        assert_eq!(locate(&category("a"), 45.0, &bar), None);
        assert_eq!(locate(&category("b"), 300.0, &bar), None);
        assert_eq!(locate(&category("a"), 300.0, &bar[..2]), None);
    }

    #[test]
    fn a_channel_changes_category_when_dropped_in_another() {
        let mut bar = bar();
        let (placement, line) = locate(&channel("a2"), 250.0, &bar).expect("depois do b1");
        assert_eq!(placement.into, "b");
        assert_eq!(ids(&placement), ["b1"]);
        assert_eq!(placement.index, 1);
        assert_eq!(line, 261.0);

        // Categoria sem canal que dê para arrastar: cai nela, no fim.
        let (placement, _) = locate(&channel("a2"), 10.0, &bar).expect("na padrão");
        assert_eq!(placement.into, "lives");
        assert!(placement.others.is_empty());
        assert_eq!(placement.index, 0);

        // Recolhida: os canais não estão na tela e o que cai nela vai para o fim.
        bar[2] = collapsed(block(
            "b",
            true,
            2000.0,
            200.0,
            &[("b1", 500.0), ("b2", 900.0)],
        ));
        let (placement, line) = locate(&channel("a2"), 210.0, &bar).expect("na recolhida");
        assert_eq!(placement.into, "b");
        assert_eq!(placement.index, 2);
        assert_eq!(line, 225.0);
    }

    #[test]
    fn a_category_lands_between_the_other_ones_and_never_above_the_default() {
        let mut bar = bar();
        bar.push(block("c", true, 3000.0, 300.0, &[]));
        // C para cima de A: a padrão não entra na conta, então a posição 0 é logo depois dela.
        let (placement, line) = locate(&category("c"), 5.0, &bar).expect("em cima");
        assert_eq!(ids(&placement), ["a", "b"]);
        assert_eq!(placement.index, 0);
        assert_eq!(line, 34.0);
        assert_eq!(placement.others[1], ("b".to_owned(), 2000.0));

        // A para o fim.
        let (placement, line) = locate(&category("a"), 400.0, &bar).expect("no fim");
        assert_eq!(ids(&placement), ["b", "c"]);
        assert_eq!(placement.index, 2);
        assert_eq!(line, 330.0);

        // A entre B e C.
        let (placement, _) = locate(&category("a"), 250.0, &bar).expect("no meio");
        assert_eq!(placement.index, 1);
    }
}
