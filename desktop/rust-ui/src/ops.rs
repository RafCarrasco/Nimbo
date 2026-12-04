//! Gravações pedidas pela interface (cargos, níveis, canais, categorias, aprovações, grupos). Cada
//! uma roda numa thread própria (a conversa com o servidor não pode travar o desenho) e devolve a
//! mensagem para o aviso, como os `toast.success`/`toast.error` do site. Quem decide o que é
//! permitido é o banco; a mensagem de erro dele chega à pessoa.

use std::collections::{BTreeMap, BTreeSet};

use nimbo_core::admin;
use nimbo_core::community::Level;
use nimbo_core::group::{self, ManagerPerms};
use nimbo_core::presence::{self, PersonStatus};
use nimbo_core::rtdb::{Db, DbError};

#[derive(Clone, Debug)]
pub enum Op {
    /// O status da própria conta (online, ausente, não perturbe, invisível).
    SetStatus(PersonStatus),
    SetMemberRole {
        uid: String,
        role: String,
        on: bool,
        message: String,
    },
    SetLevel {
        uid: String,
        level: Level,
    },
    Revoke {
        uid: String,
        roles: BTreeSet<String>,
    },
    /// Aprovação pelo proprietário. `requested` é o grupo do convite (vazio sem convite); `member`
    /// diz que a pessoa já estava aprovada e só pediu mais um grupo (o resto dela não muda).
    Approve {
        uid: String,
        roles: Vec<String>,
        requested: String,
        member: bool,
        message: String,
    },
    Reject {
        uid: String,
        requested: String,
    },
    CreateRole {
        name: String,
        color: String,
    },
    UpdateRole {
        id: String,
        name: String,
        color: String,
    },
    DeleteRole {
        id: String,
        member_roles: BTreeMap<String, BTreeSet<String>>,
        category_roles: BTreeMap<String, Vec<String>>,
        channel_roles: BTreeMap<String, Vec<String>>,
        managers: BTreeMap<String, BTreeMap<String, ManagerPerms>>,
    },
    SetAccess {
        category: bool,
        id: String,
        level: Level,
    },
    SetRoles {
        category: bool,
        id: String,
        roles: Vec<String>,
        message: String,
    },
    CreateChannel {
        name: String,
        category: String,
    },
    EditChannel {
        id: String,
        name: String,
        description: String,
        category: String,
    },
    DeleteChannel {
        id: String,
    },
    /// `roles`: os grupos que vão enxergar a categoria (vazio: aberta, só o proprietário consegue).
    CreateCategory {
        name: String,
        roles: Vec<String>,
    },
    RenameCategory {
        id: String,
        name: String,
    },
    DeleteCategory {
        id: String,
    },
    RemoveSession {
        room: String,
        uid: String,
    },
    /// Apelido dado pelo proprietário (vazio tira o apelido).
    SetNick {
        uid: String,
        name: String,
    },
    Ban {
        uid: String,
        name: String,
        roles: BTreeSet<String>,
    },
    Unban {
        uid: String,
        name: String,
    },
    /// Tira do grupo e impede a volta (quem cuida das pessoas do grupo).
    Block {
        uid: String,
        role: String,
        message: String,
    },
    Unblock {
        uid: String,
        role: String,
        message: String,
    },
    /// Aprovação por quem aceita pedidos do grupo: a pessoa entra só naquele grupo.
    ApproveIntoRole {
        uid: String,
        role: String,
        message: String,
    },
    RejectRoleRequest {
        uid: String,
        role: String,
    },
    /// Cria o convite do grupo, ou troca o que existe (`previous`) por um novo.
    RenewInvite {
        role: String,
        previous: String,
        message: String,
    },
    RevokeInvite {
        role: String,
        code: String,
    },
    /// Quem já é membro usa o convite de outro grupo: o pedido vai para a fila daquele grupo.
    UseInvite {
        code: String,
        email: String,
        name: String,
    },
    /// Várias gravações em sequência, com uma mensagem só (salvar a janela do canal).
    Batch {
        ops: Vec<Op>,
        message: String,
    },
}

/// O que voltou de uma gravação: a mensagem do aviso e, ao criar um cargo, o id dele.
pub struct Done {
    pub result: Result<String, String>,
    pub created_role: Option<String>,
    /// A mensagem é só um recado (nada deu errado, mas também nada foi gravado).
    pub info: bool,
}

fn error(e: DbError) -> String {
    match e {
        DbError::Denied => "Sem permissão para isso.".to_owned(),
        other => format!("Não deu certo: {other}"),
    }
}

impl Op {
    /// Faz a gravação (bloqueia até o servidor responder).
    pub fn run(self, db: &Db, me: &str) -> Done {
        let mut created_role = None;
        let mut info = false;
        let result =
            match self {
                // Sem aviso quando dá certo: a bolinha da própria conta já mostra a troca.
                Op::SetStatus(status) => {
                    presence::set_status(db, me, status).map(|()| String::new())
                }
                Op::SetMemberRole {
                    uid,
                    role,
                    on,
                    message,
                } => admin::set_member_role(db, &uid, &role, on).map(|()| message),
                Op::SetLevel { uid, level } => {
                    admin::set_level(db, &uid, level).map(|()| "Nível atualizado".to_owned())
                }
                Op::Revoke { uid, roles } => {
                    admin::revoke_member(db, &uid, &roles).map(|()| "Acesso revogado".to_owned())
                }
                Op::Approve {
                    uid,
                    roles,
                    requested,
                    member,
                    message,
                } => if member {
                    admin::grant_requested_roles(db, &uid, &roles, &requested)
                } else {
                    admin::approve_member(db, &uid, &roles, &requested)
                }
                .map(|()| message),
                Op::Reject { uid, requested } => admin::reject_request(db, &uid, &requested)
                    .map(|()| "Solicitação recusada".to_owned()),
                Op::CreateRole { name, color } => admin::create_role(db, &name, &color).map(|id| {
                    created_role = Some(id);
                    "Cargo criado".to_owned()
                }),
                Op::UpdateRole { id, name, color } => admin::update_role(db, &id, &name, &color)
                    .map(|()| "Cargo atualizado".to_owned()),
                Op::DeleteRole {
                    id,
                    member_roles,
                    category_roles,
                    channel_roles,
                    managers,
                } => admin::delete_role(
                    db,
                    &id,
                    &member_roles,
                    &category_roles,
                    &channel_roles,
                    &managers,
                )
                .map(|()| "Cargo excluído".to_owned()),
                Op::SetAccess {
                    category,
                    id,
                    level,
                } => admin::set_access(db, category, &id, level)
                    .map(|()| "Permissão atualizada".to_owned()),
                Op::SetRoles {
                    category,
                    id,
                    roles,
                    message,
                } => admin::set_roles(db, category, &id, &roles).map(|()| message),
                Op::CreateChannel { name, category } => {
                    admin::create_channel(db, me, &name, "", &category)
                        .map(|_| "Canal criado".to_owned())
                }
                Op::EditChannel {
                    id,
                    name,
                    description,
                    category,
                } => admin::edit_channel(db, &id, &name, &description, &category)
                    .map(|()| "Canal atualizado".to_owned()),
                Op::DeleteChannel { id } => {
                    admin::delete_channel(db, &id).map(|()| "Canal excluído".to_owned())
                }
                Op::CreateCategory { name, roles } => admin::create_category(db, me, &name, &roles)
                    .map(|_| "Categoria criada".to_owned()),
                Op::RenameCategory { id, name } => admin::rename_category(db, &id, &name)
                    .map(|()| "Categoria atualizada".to_owned()),
                Op::DeleteCategory { id } => {
                    admin::delete_category(db, &id).map(|()| "Categoria excluída".to_owned())
                }
                Op::RemoveSession { room, uid } => admin::remove_room_session(db, &room, &uid)
                    .map(|()| "Sessão removida".to_owned()),
                Op::SetNick { uid, name } => {
                    let name = name.trim();
                    group::set_nick(db, &uid, Some(name)).map(|()| {
                        if name.is_empty() {
                            "Apelido removido"
                        } else {
                            "Apelido salvo"
                        }
                        .to_owned()
                    })
                }
                Op::Ban { uid, name, roles } => group::ban_member(db, &uid, &name, &roles)
                    .map(|()| format!("{name} foi banido")),
                Op::Unban { uid, name } => group::unban_member(db, &uid)
                    .map(|()| format!("{name} pode pedir para entrar de novo")),
                Op::Block { uid, role, message } => {
                    group::block_from_role(db, &uid, &role).map(|()| message)
                }
                Op::Unblock { uid, role, message } => {
                    group::unblock_from_role(db, &uid, &role).map(|()| message)
                }
                Op::ApproveIntoRole { uid, role, message } => {
                    group::approve_into_role(db, &uid, &role).map(|()| message)
                }
                Op::RejectRoleRequest { uid, role } => group::reject_role_request(db, &uid, &role)
                    .map(|()| "Pedido recusado".to_owned()),
                Op::RenewInvite {
                    role,
                    previous,
                    message,
                } => group::renew_invite(db, &role, me, &previous).map(|_| message),
                Op::RevokeInvite { role, code } => {
                    group::revoke_invite(db, &role, &code).map(|()| "Convite desligado".to_owned())
                }
                Op::UseInvite { code, email, name } => {
                    // O cargo é conferido no banco: a lista que a tela monta pode ainda não ter chegado.
                    let role = group::invite_role(db, &code);
                    if role.is_empty() {
                        info = true;
                        Ok("Este convite não vale mais.".to_owned())
                    } else if group::has_role_now(db, me, &role) {
                        info = true;
                        Ok("Você já faz parte deste grupo.".to_owned())
                    } else {
                        group::request_access_with(db, me, &email, &name, &code, false).map(|sent| {
                        if sent.is_empty() {
                            info = true;
                            "Este convite não está disponível para a sua conta.".to_owned()
                        } else {
                            "Pedido de entrada no grupo enviado. Você entra quando aprovarem."
                                .to_owned()
                        }
                    })
                    }
                }
                Op::Batch { ops, message } => {
                    let mut failed = None;
                    for op in ops {
                        if let Err(e) = op.run(db, me).result {
                            failed = Some(e);
                            break;
                        }
                    }
                    return Done {
                        result: failed.map_or(Ok(message), Err),
                        created_role: None,
                        info: false,
                    };
                }
            };
        Done {
            result: result.map_err(error),
            created_role,
            info,
        }
    }
}
