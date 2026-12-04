import {
  get,
  onDisconnect,
  onValue,
  push,
  ref,
  remove,
  runTransaction,
  serverTimestamp,
  set,
  update,
} from 'firebase/database';
import { db } from './firebase';
export type Category = { name: string; createdAt: number; createdBy: string; order: number };
export const DEFAULT_CATEGORY_ID = 'lives';
export const DEFAULT_CATEGORIES: Record<string, Category> = {
  lives: { name: 'Lives', createdAt: 0, createdBy: 'system', order: 0 },
};
// Categorias e canais são lidos um a um a partir de um índice só com ids: os que a pessoa não pode
// ver são recusados pelo servidor e simplesmente não aparecem.
//
// A leitura fica no ar enquanto a pessoa está no app. Quando cargos ou permissões mudam, `retry` pede
// de novo só o que tinha sido recusado (pode ter sido liberado agora). O que já estava carregado não
// é desligado: refazer tudo do zero deixava a lista por um instante só com os canais padrão, e quem
// estava num canal criado era tirado dele (medido em 17/11/2026: dar um cargo derrubava todo mundo).
export type IndexedWatch = { off: () => void; retry: () => void };
function watchIndexed<T>(
  index: string,
  items: string,
  base: Record<string, T>,
  cb: (v: Record<string, T>) => void,
): IndexedWatch {
  const loaded: Record<string, T> = {};
  const subs = new Map<string, () => void>();
  let ids: string[] = [];
  let closed = false;
  const emit = () => !closed && cb({ ...base, ...loaded });
  const attach = (id: string) =>
    subs.set(
      id,
      onValue(
        ref(db, `${items}/${id}`),
        (item) => {
          if (item.exists()) loaded[id] = item.val();
          else delete loaded[id];
          emit();
        },
        // Recusado (sem acesso, ou o acesso acabou): sai da lista e pode ser pedido de novo em retry.
        () => {
          subs.delete(id);
          delete loaded[id];
          emit();
        },
      ),
    );
  const offIndex = onValue(
    ref(db, index),
    (snap) => {
      ids = Object.keys(snap.val() || {});
      for (const [id, off] of subs)
        if (!ids.includes(id)) {
          off();
          subs.delete(id);
          delete loaded[id];
        }
      for (const id of ids) if (!subs.has(id)) attach(id);
      emit();
    },
    () => emit(),
  );
  return {
    off: () => {
      closed = true;
      offIndex();
      subs.forEach((off) => off());
      subs.clear();
    },
    retry: () => {
      for (const id of ids) if (!subs.has(id)) attach(id);
    },
  };
}

export const watchCategories = (cb: (categories: Record<string, Category>) => void) =>
  watchIndexed('community/categoryIds', 'community/categories', DEFAULT_CATEGORIES, cb);
// roleIds: a categoria já nasce só desses cargos. Quem não é o proprietário é obrigado a informar um
// cargo de que cuida (as regras recusam categoria aberta a todos criada por outra pessoa).
export async function createCategory(uid: string, name: string, roleIds: string[] = []) {
  const value = name.trim().slice(0, 32);
  if (value.length < 2) throw Error('Informe um nome de categoria');
  const id = push(ref(db, 'community/categories')).key;
  if (!id) throw Error('Falha ao criar categoria');
  const order = Date.now();
  await update(ref(db, 'community'), {
    [`categories/${id}`]: { name: value, createdAt: Date.now(), createdBy: uid, order },
    [`categoryIds/${id}`]: order,
    ...(roleIds.length ? { [`categoryRoles/${id}`]: roleIds.slice(0, ROLE_SLOTS) } : {}),
  });
  return id;
}
export async function renameCategory(id: string, name: string) {
  if (id === DEFAULT_CATEGORY_ID) throw Error('Categoria padrão não pode ser renomeada');
  await update(ref(db, 'community/categories/' + id), { name: name.trim().slice(0, 32) });
}
export async function deleteCategory(id: string) {
  if (id === DEFAULT_CATEGORY_ID) throw Error('Categoria padrão não pode ser excluída');
  await update(ref(db, 'community'), { [`categories/${id}`]: null, [`categoryIds/${id}`]: null });
  await remove(ref(db, 'community/categoryAccess/' + id)).catch(() => {});
  await remove(ref(db, 'community/categoryRoles/' + id)).catch(() => {});
}
export type Channel = {
  categoryId?: string;
  name: string;
  description: string;
  createdBy: string;
  createdAt: number;
  visibility: 'public' | 'restricted';
  enabled: boolean;
};
export type Profile = { displayName: string; createdAt: number; updatedAt: number };
export type CommunityRole = 'owner' | 'admin' | 'member';
export const SYSTEM_CHANNELS: Record<string, Channel> = {
  geral: {
    name: 'Geral',
    description: 'Jogos, lives e conversa',
    createdBy: 'system',
    createdAt: 0,
    visibility: 'public',
    enabled: true,
  },
  competitivo: {
    name: 'Competitivo',
    description: 'Partidas e comunicação de equipe',
    createdBy: 'system',
    createdAt: 0,
    visibility: 'public',
    enabled: true,
  },
};
export const watchChannels = (cb: (channels: Record<string, Channel>) => void) =>
  watchIndexed('community/channelIds', 'community/channels', SYSTEM_CHANNELS, cb);
// Listas inteiras (perfis, fotos, níveis, cargos): só o proprietário lê. Os demais usam watchOne,
// um item por vez; o que o servidor recusa chega como null.
export const watchOne = <T>(path: string, cb: (value: T | null) => void) =>
  onValue(
    ref(db, path),
    (s) => cb(s.exists() ? (s.val() as T) : null),
    () => cb(null),
  );
export const watchProfiles = (cb: (profiles: Record<string, Profile>) => void) =>
  onValue(ref(db, 'community/profiles'), (s) => cb(s.val() || {}));
// Servidor de retransmissão (TURN): endereços separados por vírgula, usuário, senha e validade.
export type TurnConfig = {
  urls: string;
  username: string;
  credential: string;
  updatedAt: number;
  expiresAt?: number;
  monthlyLimitGb?: number;
};
// Mês corrente (UTC) usado no contador de uso do servidor, ex.: "2026-11".
export const usageMonth = () => new Date().toISOString().slice(0, 7);
export const watchTurnUsage = (cb: (bytes: number) => void) =>
  onValue(
    ref(db, `community/turnUsage/${usageMonth()}`),
    (s) => cb(Number(s.val()) || 0),
    () => cb(0),
  );
export const loadTurnUsage = () =>
  get(ref(db, `community/turnUsage/${usageMonth()}`)).then(
    (s) => Number(s.val()) || 0,
    () => 0,
  );
// Soma ao contador do mês (transação: vários apps somando ao mesmo tempo não se perdem).
export const addTurnUsage = (bytes: number) =>
  runTransaction(ref(db, `community/turnUsage/${usageMonth()}`), (v) => (Number(v) || 0) + Math.min(bytes, 5e9)).then(
    () => undefined,
  );
export const watchNetAdmins = (cb: (ids: Record<string, true>) => void) =>
  onValue(
    ref(db, 'community/netAdmins'),
    (s) => cb(s.val() || {}),
    () => cb({}),
  );
export const setNetAdmin = (uid: string, on: boolean) =>
  on ? set(ref(db, `community/netAdmins/${uid}`), true) : remove(ref(db, `community/netAdmins/${uid}`));
export const watchTurn = (cb: (turn: TurnConfig | null) => void) =>
  onValue(
    ref(db, 'community/turn'),
    (s) => cb(s.val()),
    () => cb(null),
  );
export const loadTurn = () =>
  get(ref(db, 'community/turn')).then(
    (s) => s.val() as TurnConfig | null,
    () => null,
  );
export const saveTurn = (turn: Omit<TurnConfig, 'updatedAt'>) =>
  set(ref(db, 'community/turn'), { ...turn, updatedAt: Date.now() });
export const removeTurn = () => remove(ref(db, 'community/turn'));

// Fotos de perfil (data URL pequena ou foto da conta Google), por uid.
export const watchAvatars = (cb: (avatars: Record<string, string>) => void) =>
  onValue(ref(db, 'community/avatars'), (s) => cb(s.val() || {}));
export const setAvatar = (uid: string, photo: string | null) =>
  photo ? set(ref(db, `community/avatars/${uid}`), photo) : remove(ref(db, `community/avatars/${uid}`));
export const watchRoles = (cb: (roles: Record<string, CommunityRole>) => void) =>
  onValue(ref(db, 'community/roles'), (s) => cb(s.val() || {}));
export const NICKNAME_MIN = 3;
export const NICKNAME_MAX = 24;
export function nicknameError(name: string) {
  const length = name.trim().length;
  return length < NICKNAME_MIN || length > NICKNAME_MAX
    ? `Use de ${NICKNAME_MIN} a ${NICKNAME_MAX} caracteres.`
    : '';
}
export async function saveProfile(uid: string, name: string) {
  const displayName = name.trim();
  const invalid = nicknameError(displayName);
  if (invalid) throw Error(invalid);
  const p = ref(db, 'community/profiles/' + uid);
  const old = await get(p);
  await set(p, { displayName, createdAt: old.val()?.createdAt || Date.now(), updatedAt: Date.now() });
}
export async function createChannel(
  uid: string,
  name: string,
  description: string,
  categoryId = DEFAULT_CATEGORY_ID,
) {
  const normalized = name.trim().slice(0, 32);
  if (normalized.length < 2) throw Error('Nome do canal muito curto');
  const id = push(ref(db, 'community/channels')).key;
  if (!id) throw Error('Não foi possível gerar o canal');
  await update(ref(db, 'community'), {
    [`channels/${id}`]: {
      name: normalized,
      categoryId,
      description: description.trim().slice(0, 160),
      createdBy: uid,
      createdAt: Date.now(),
      visibility: 'public',
      enabled: true,
    },
    [`channelIds/${id}`]: true,
  });
  return id;
}
export async function editChannel(
  id: string,
  fields: Partial<Pick<Channel, 'name' | 'description' | 'enabled' | 'categoryId'>>,
) {
  await update(ref(db, 'community/channels/' + id), fields);
}
export const isSystemChannel = (id: string) => id in SYSTEM_CHANNELS;
export async function deleteChannel(id: string) {
  if (isSystemChannel(id)) throw Error('Canais padrão não podem ser excluídos');
  await update(ref(db, 'community'), { [`channels/${id}`]: null, [`channelIds/${id}`]: null });
  await remove(ref(db, 'community/channelAccess/' + id)).catch(() => {});
  await remove(ref(db, 'community/channelRoles/' + id)).catch(() => {});
  // A sala do canal (presença, lives, sinalização) não tem mais dono: sem isso as sessões ficam presas.
  await remove(ref(db, 'rooms/' + id)).catch(() => {});
}
export async function assignRole(uid: string, role: CommunityRole) {
  await set(ref(db, 'community/roles/' + uid), role);
}

export type AccessLevel = 'member' | 'admin' | 'owner';
export const accessLabel: Record<AccessLevel, string> = {
  member: 'Todos os membros',
  admin: 'Administradores e proprietário',
  owner: 'Somente proprietário',
};
export const watchCategoryAccess = (cb: (v: Record<string, AccessLevel>) => void) =>
  onValue(ref(db, 'community/categoryAccess'), (s) => cb(s.val() || {}));
export const watchChannelAccess = (cb: (v: Record<string, AccessLevel>) => void) =>
  onValue(ref(db, 'community/channelAccess'), (s) => cb(s.val() || {}));
export const setCategoryAccess = (id: string, level: AccessLevel) =>
  set(ref(db, 'community/categoryAccess/' + id), level);
export const setChannelAccess = (id: string, level: AccessLevel) =>
  set(ref(db, 'community/channelAccess/' + id), level);
export function canAccess(level: AccessLevel, role: CommunityRole) {
  return level === 'member' || role === 'owner' || (level === 'admin' && role === 'admin');
}
export const isStaff = (role: CommunityRole | undefined) => role === 'owner' || role === 'admin';

// Cargos personalizados (grupos de amigos), além do nível owner/admin/member.
export type RoleDef = { name: string; color: string; createdAt: number };
export const ROLE_SLOTS = 5;
export const ROLE_COLORS = [
  '#7c6cff',
  '#3ecf8e',
  '#f0475a',
  '#f5b14c',
  '#4cc3f5',
  '#ff7ac6',
  '#a3e635',
  '#94a3b8',
];
export type RoleLists = Record<string, string[]>;
const asList = (v: unknown) => Object.values((v as Record<string, string>) || {}).filter(Boolean);
export const watchRoleDefs = (cb: (v: Record<string, RoleDef>) => void) =>
  onValue(ref(db, 'community/roleDefs'), (s) => cb(s.val() || {}));
export const watchMemberRoles = (cb: (v: Record<string, Record<string, true>>) => void) =>
  onValue(ref(db, 'community/memberRoles'), (s) => cb(s.val() || {}));
const watchRoleLists = (path: string) => (cb: (v: RoleLists) => void) =>
  onValue(ref(db, path), (s) =>
    cb(Object.fromEntries(Object.entries(s.val() || {}).map(([id, v]) => [id, asList(v)]))),
  );
export const watchCategoryRoles = watchRoleLists('community/categoryRoles');
export const watchChannelRoles = watchRoleLists('community/channelRoles');

export async function createRole(name: string, color: string) {
  const id = push(ref(db, 'community/roleDefs')).key!;
  await set(ref(db, 'community/roleDefs/' + id), { name: name.trim(), color, createdAt: Date.now() });
  return id;
}
export const updateRole = (id: string, fields: Partial<Pick<RoleDef, 'name' | 'color'>>) =>
  update(ref(db, 'community/roleDefs/' + id), fields);
// O cargo de alguém fica em dois lugares, gravados juntos: memberRoles (o que as regras consultam) e
// roleMembers (cargo → pessoas, que os colegas do mesmo grupo leem).
export const setMemberRole = (uid: string, roleId: string, on: boolean) =>
  update(ref(db, 'community'), {
    [`memberRoles/${uid}/${roleId}`]: on ? true : null,
    [`roleMembers/${roleId}/${uid}`]: on ? true : null,
  });
export const watchRoleMembers = (cb: (v: Record<string, Record<string, true>>) => void) =>
  onValue(ref(db, 'community/roleMembers'), (s) => cb(s.val() || {}));
// Acerta roleMembers quando ele sai do lugar (cargo dado por uma versão antiga do app ou direto no
// console do Firebase). Só o proprietário consegue gravar.
export async function repairRoleMembers(
  memberRoles: Record<string, Record<string, true>>,
  roleMembers: Record<string, Record<string, true>>,
) {
  const changes: Record<string, true | null> = {};
  for (const [uid, roles] of Object.entries(memberRoles))
    for (const roleId of Object.keys(roles))
      if (!roleMembers[roleId]?.[uid]) changes[`roleMembers/${roleId}/${uid}`] = true;
  for (const [roleId, members] of Object.entries(roleMembers))
    for (const uid of Object.keys(members))
      if (!memberRoles[uid]?.[roleId]) changes[`roleMembers/${roleId}/${uid}`] = null;
  if (Object.keys(changes).length) await update(ref(db, 'community'), changes);
}
export const setCategoryRoles = (id: string, roleIds: string[]) =>
  set(ref(db, 'community/categoryRoles/' + id), roleIds.length ? roleIds.slice(0, ROLE_SLOTS) : null);
export const setChannelRoles = (id: string, roleIds: string[]) =>
  set(ref(db, 'community/channelRoles/' + id), roleIds.length ? roleIds.slice(0, ROLE_SLOTS) : null);
// Excluir um cargo também o tira das pessoas e das categorias/canais, numa única escrita.
export async function deleteRole(
  id: string,
  memberRoles: Record<string, Record<string, true>>,
  categoryRoles: RoleLists,
  channelRoles: RoleLists,
  managers: Managers = {},
) {
  const changes: Record<string, unknown> = {
    [`roleDefs/${id}`]: null,
    [`roleMembers/${id}`]: null,
    [`roleRequests/${id}`]: null,
    [`roleBans/${id}`]: null,
    [`roleInvites/${id}`]: null,
  };
  // O convite do cargo e as gerências dele saem junto.
  const invite = await get(ref(db, `community/roleInvites/${id}`)).then(
    (s) => (typeof s.val() === 'string' ? (s.val() as string) : ''),
    () => '',
  );
  if (invite) changes[`invites/${invite}`] = null;
  for (const [uid, roles] of Object.entries(managers)) if (roles[id]) changes[`managers/${uid}/${id}`] = null;
  for (const [uid, roles] of Object.entries(memberRoles))
    if (roles[id]) changes[`memberRoles/${uid}/${id}`] = null;
  const lists: Array<[string, RoleLists]> = [
    ['categoryRoles', categoryRoles],
    ['channelRoles', channelRoles],
  ];
  for (const [key, byTarget] of lists)
    for (const [target, list] of Object.entries(byTarget))
      if (list.includes(id)) {
        const rest = list.filter((r) => r !== id);
        changes[`${key}/${target}`] = rest.length ? rest : null;
      }
  await update(ref(db, 'community'), changes);
}

export type AccessData = {
  roles: Record<string, CommunityRole>;
  memberRoles: Record<string, Record<string, true>>;
  channels: Record<string, Channel>;
  channelAccess: Record<string, AccessLevel>;
  categoryAccess: Record<string, AccessLevel>;
  channelRoles: RoleLists;
  categoryRoles: RoleLists;
};
// Só o proprietário passa por cima dos cargos; administrador segue os grupos como todo mundo.
function rolesOk(required: string[] | undefined, uid: string, data: AccessData) {
  if (!required?.length || data.roles[uid] === 'owner') return true;
  return required.some((roleId) => data.memberRoles[uid]?.[roleId]);
}

// Espelham as regras do banco (nível + cargos, canal + categoria). São só para a interface;
// quem garante o acesso são as regras do RTDB.
export function categoryAllowed(categoryId: string, uid: string, data: AccessData) {
  return (
    canAccess(data.categoryAccess[categoryId] || 'member', data.roles[uid] || 'member') &&
    rolesOk(data.categoryRoles[categoryId], uid, data)
  );
}
export function channelAllowed(channelId: string, uid: string, data: AccessData) {
  const channel = data.channels[channelId];
  if (!channel?.enabled) return false;
  return (
    canAccess(data.channelAccess[channelId] || 'member', data.roles[uid] || 'member') &&
    rolesOk(data.channelRoles[channelId], uid, data) &&
    categoryAllowed(channel.categoryId || DEFAULT_CATEGORY_ID, uid, data)
  );
}
// Nomes dos canais que uma pessoa enxerga, para o proprietário conferir os grupos de relance.
export function visibleChannelNames(memberId: string, data: AccessData) {
  return Object.entries(data.channels)
    .filter(([id]) => channelAllowed(id, memberId, data))
    .map(([, channel]) => channel.name)
    .sort((a, b) => a.localeCompare(b));
}

// invite/roleId: o pedido veio pelo convite de um cargo. name: o nome da conta Google.
export type AccessRequest = { email: string; createdAt: number; name?: string; invite?: string; roleId?: string };
export const watchApproval = (uid: string, cb: (approved: boolean) => void, onError: (e: Error) => void) =>
  onValue(ref(db, 'community/approved/' + uid), (s) => cb(s.val() === true), onError);
export const requestAccess = (uid: string, email: string) =>
  set(ref(db, 'community/requests/' + uid), { email, createdAt: Date.now() });
export const watchRequests = (cb: (v: Record<string, AccessRequest>) => void, onError: (e: Error) => void) =>
  onValue(ref(db, 'community/requests'), (s) => cb(s.val() || {}), onError);
export const watchApprovedMembers = (cb: (v: Record<string, boolean>) => void, onError: (e: Error) => void) =>
  onValue(ref(db, 'community/approved'), (s) => cb(s.val() || {}), onError);
// Aprova já nos grupos escolhidos. Quem entra começa do zero: nível e cargos que tenham sobrado de uma
// passagem anterior não voltam (o índice roleMembers é acertado pelo repairRoleMembers do proprietário).
export async function approveMember(uid: string, roleIds: string[] = [], requestedRole = '') {
  const changes: Record<string, unknown> = {
    [`approved/${uid}`]: true,
    [`roles/${uid}`]: null,
    [`memberRoles/${uid}`]: roleIds.length ? Object.fromEntries(roleIds.map((id) => [id, true])) : null,
  };
  for (const id of roleIds) changes[`roleMembers/${id}/${uid}`] = true;
  if (requestedRole) changes[`roleRequests/${requestedRole}/${uid}`] = null;
  await update(ref(db, 'community'), changes);
  await remove(ref(db, 'community/requests/' + uid)).catch(() => {});
}
export const rejectRequest = (uid: string, requestedRole = '') =>
  update(ref(db, 'community'), {
    [`requests/${uid}`]: null,
    ...(requestedRole ? { [`roleRequests/${requestedRole}/${uid}`]: null } : {}),
  });
// Revogar tira tudo o que dava acesso: aprovação, nível, cargos e a permissão de rede. Nome e foto ficam.
export const revokeMember = (uid: string, roles: Record<string, true> = {}) =>
  update(ref(db, 'community'), {
    [`approved/${uid}`]: null,
    [`roles/${uid}`]: null,
    [`netAdmins/${uid}`]: null,
    [`managers/${uid}`]: null,
    [`memberRoles/${uid}`]: null,
    ...Object.fromEntries(Object.keys(roles).map((id) => [`roleMembers/${id}/${uid}`, null])),
  });
// Prévias das lives de uma pessoa num canal (uma leitura só, quando o mouse passa em cima dela).
export const loadPreviews = (roomId: string, uid: string) =>
  get(ref(db, `rooms/${roomId}/previews/${uid}`)).then(
    (s) => (s.val() || {}) as Record<string, unknown>,
    () => ({}) as Record<string, unknown>,
  );
// Limpa uma sessão abandonada (ex.: navegador fechado antes do onDisconnect ser registrado).
export async function removeRoomSession(roomId: string, uid: string) {
  await remove(ref(db, `rooms/${roomId}/streams/${uid}`));
  await remove(ref(db, `rooms/${roomId}/watching/${uid}`)).catch(() => {});
  await remove(ref(db, `rooms/${roomId}/previews/${uid}`)).catch(() => {});
  await remove(ref(db, `rooms/${roomId}/members/${uid}`));
}

export const roleLabel: Record<CommunityRole, string> = {
  owner: 'Proprietário',
  admin: 'Administrador',
  member: 'Membro',
};

// ---------------------------------------------------------------------------------------------
// Pessoas, gerentes de cargo, convites e banimento.
//
// Um cargo funciona como um ambiente: quem está nele vê os canais e as pessoas dele, e nada dos
// outros. O proprietário escolhe gerentes para cada cargo, que cuidam só daquele grupo.
// Quem garante tudo isso são as regras do banco (scripts/build-rules.mjs); aqui é só o acesso.
// ---------------------------------------------------------------------------------------------

/** O que um gerente pode fazer num cargo: aceitar pedidos de entrada e/ou cuidar das pessoas dele. */
export type ManagerPerms = { accept?: true; members?: true };
/** Gerências por pessoa: `managers[uid][cargo]`. */
export type Managers = Record<string, Record<string, ManagerPerms>>;
export const watchManagers = (cb: (v: Managers) => void) =>
  onValue(
    ref(db, 'community/managers'),
    (s) => cb(s.val() || {}),
    () => cb({}),
  );
export const setManager = (uid: string, roleId: string, perms: ManagerPerms | null) => {
  const on = Boolean(perms && (perms.accept || perms.members));
  // Quem cuida de um grupo faz parte dele: sem o cargo, não veria os canais nem as pessoas que administra.
  return update(ref(db, 'community'), {
    [`managers/${uid}/${roleId}`]: on ? perms : null,
    ...(on ? { [`memberRoles/${uid}/${roleId}`]: true, [`roleMembers/${roleId}/${uid}`]: true } : {}),
  });
};

/** Presença de uma pessoa: está com o Nimbo aberto agora, e quando esteve por último. */
export type Presence = { online: boolean; seen: number; status?: 'idle' | 'dnd' };
type PresenceNode = { sessions?: Record<string, true>; seen?: number; status?: unknown } | null;
export const toPresence = (node: PresenceNode): Presence => ({
  online: Boolean(node?.sessions && Object.keys(node.sessions).length),
  seen: Number(node?.seen) || 0,
  status: node?.status === 'idle' || node?.status === 'dnd' ? node.status : undefined,
});

/**
 * Status que a pessoa escolhe para si. "Ausente" e "não perturbe" são públicos (uma marca na presença).
 * "Invisível" fica só em `prefs`, que só a própria conta lê: quem escolhe não marca presença nenhuma, e
 * para os outros é igual a estar com o Nimbo fechado.
 */
export type Status = 'online' | 'idle' | 'dnd' | 'invisible';
export const STATUS_LABEL: Record<Status, string> = {
  online: 'Online',
  idle: 'Ausente',
  dnd: 'Não perturbe',
  invisible: 'Invisível',
};
export const watchStatus = (uid: string, cb: (status: Status) => void) =>
  onValue(
    ref(db, `community/prefs/${uid}/status`),
    (s) => {
      const v = s.val();
      cb(v === 'idle' || v === 'dnd' || v === 'invisible' ? v : 'online');
    },
    () => cb('online'),
  );
/**
 * Grava a escolha e a marca pública de uma vez. Ficar invisível não mexe na marca pública: ela fica como
 * estava, igual a quando a pessoa fecha o Nimbo (apagá-la junto com a sessão denunciaria a troca).
 */
export const setStatus = (uid: string, status: Status) =>
  update(ref(db, 'community'), {
    [`prefs/${uid}/status`]: status === 'online' ? null : status,
    ...(status === 'invisible' ? {} : { [`presence/${uid}/status`]: status === 'online' ? null : status }),
  });
export const watchPresenceList = (cb: (v: Record<string, Presence>) => void) =>
  onValue(
    ref(db, 'community/presence'),
    (s) => cb(Object.fromEntries(Object.entries((s.val() || {}) as Record<string, PresenceNode>).map(([id, v]) => [id, toPresence(v)]))),
    () => cb({}),
  );
/** Marca esta sessão como online enquanto a conexão durar. Devolve como parar (sair da conta, ficar invisível). */
export function startPresence(uid: string) {
  const sid = Math.random().toString(36).slice(2, 12);
  const session = ref(db, `community/presence/${uid}/sessions/${sid}`);
  const seen = ref(db, `community/presence/${uid}/seen`);
  // Parou antes de a marca de online ser gravada (saiu da conta logo ao entrar): não grava mais.
  let stopped = false;
  const off = onValue(ref(db, '.info/connected'), (snap) => {
    if (snap.val() !== true) return;
    // Primeiro o que acontece ao cair; só depois a marca de online (ordem recomendada pelo Firebase).
    void onDisconnect(session)
      .remove()
      .then(() => (stopped ? undefined : onDisconnect(seen).set(serverTimestamp())))
      .then(() => (stopped ? undefined : set(session, true)))
      .then(() => (stopped ? undefined : set(seen, serverTimestamp())))
      .catch(() => {});
  });
  return () => {
    if (stopped) return;
    stopped = true;
    off();
    // Desfaz o que estava combinado para a queda da conexão: sem isto, quem ficou invisível teria o
    // "visto há…" regravado na hora em que fechasse o Nimbo, mostrando que esteve por aqui.
    void onDisconnect(seen).cancel().catch(() => {});
    void onDisconnect(session).cancel().catch(() => {});
    void remove(session).catch(() => {});
    void set(seen, serverTimestamp()).catch(() => {});
  };
}

/** Apelido dado pelo proprietário: aparece no lugar do nome que a pessoa escolheu. */
export const watchNicks = (cb: (v: Record<string, string>) => void) =>
  onValue(
    ref(db, 'community/nicks'),
    (s) => cb(s.val() || {}),
    () => cb({}),
  );
export const setNick = (uid: string, name: string | null) =>
  name && name.trim() ? set(ref(db, `community/nicks/${uid}`), name.trim()) : remove(ref(db, `community/nicks/${uid}`));

/** Banidos da comunidade (só o proprietário lê e grava). */
export type Ban = { at: number; name?: string };
export const watchBanned = (cb: (v: Record<string, Ban>) => void) =>
  onValue(
    ref(db, 'community/banned'),
    (s) => cb(s.val() || {}),
    () => cb({}),
  );
// Banir tira tudo o que dava acesso, como revogar, e impede a pessoa de pedir a entrada de novo.
export const banMember = (uid: string, name: string, roles: Record<string, true> = {}) =>
  update(ref(db, 'community'), {
    [`banned/${uid}`]: { at: Date.now(), ...(name ? { name: name.slice(0, 60) } : {}) },
    [`approved/${uid}`]: null,
    [`roles/${uid}`]: null,
    [`netAdmins/${uid}`]: null,
    [`managers/${uid}`]: null,
    [`memberRoles/${uid}`]: null,
    [`requests/${uid}`]: null,
    ...Object.fromEntries(Object.keys(roles).map((id) => [`roleMembers/${id}/${uid}`, null])),
  });
export const unbanMember = (uid: string) => remove(ref(db, `community/banned/${uid}`));
/** Tira a pessoa de um cargo e impede que ela peça para entrar nele de novo (gerente do cargo ou proprietário). */
export const blockFromRole = (uid: string, roleId: string) =>
  update(ref(db, 'community'), {
    [`memberRoles/${uid}/${roleId}`]: null,
    [`roleMembers/${roleId}/${uid}`]: null,
    [`roleBans/${roleId}/${uid}`]: Date.now(),
  });
export const unblockFromRole = (uid: string, roleId: string) => remove(ref(db, `community/roleBans/${roleId}/${uid}`));
export const watchRoleBlocks = (roleId: string, cb: (v: Record<string, number>) => void) =>
  onValue(
    ref(db, `community/roleBans/${roleId}`),
    (s) => cb(s.val() || {}),
    () => cb({}),
  );

/** Convite de um cargo: o código vai no link; o pedido de quem entra por ele cai na fila do cargo. */
const INVITE_KEY = 'nimbo.invite';
export const inviteLink = (code: string) => `${location.origin}/?convite=${encodeURIComponent(code)}`;
const newInviteCode = () => {
  const bytes = crypto.getRandomValues(new Uint8Array(12));
  return Array.from(bytes, (b) => 'abcdefghijkmnpqrstuvwxyz23456789'[b % 32]).join('');
};
export const watchRoleInvite = (roleId: string, cb: (code: string) => void) =>
  onValue(
    ref(db, `community/roleInvites/${roleId}`),
    (s) => cb(typeof s.val() === 'string' ? s.val() : ''),
    () => cb(''),
  );
// Gera um convite novo para o cargo; o anterior (se houver) deixa de valer na mesma gravação.
export async function renewInvite(roleId: string, uid: string, previous = '') {
  const code = newInviteCode();
  await update(ref(db, 'community'), {
    [`invites/${code}`]: { roleId, createdBy: uid, createdAt: Date.now() },
    [`roleInvites/${roleId}`]: code,
    ...(previous ? { [`invites/${previous}`]: null } : {}),
  });
  return code;
}
export const revokeInvite = (roleId: string, code: string) =>
  update(ref(db, 'community'), { [`invites/${code}`]: null, [`roleInvites/${roleId}`]: null });
// O convite que a pessoa abriu fica guardado até o pedido ser enviado (o login passa por outra página).
export function rememberInvite() {
  try {
    const code = new URLSearchParams(location.search).get('convite');
    if (code && /^[a-z0-9-]{12,40}$/i.test(code)) localStorage.setItem(INVITE_KEY, code);
    return localStorage.getItem(INVITE_KEY) || '';
  } catch {
    return '';
  }
}
export function forgetInvite() {
  try {
    localStorage.removeItem(INVITE_KEY);
  } catch {
    // Sem armazenamento: nada a apagar.
  }
}

/** Para qual cargo é um convite ('' se o código não vale mais). */
export const inviteRole = (code: string) =>
  get(ref(db, `community/invites/${code}/roleId`)).then(
    (s) => (typeof s.val() === 'string' ? (s.val() as string) : ''),
    () => '',
  );

/** Esta conta já tem o cargo? Lido direto do banco: é o que decide se um convite ainda vale um pedido. */
export const hasRoleNow = (uid: string, roleId: string) =>
  get(ref(db, `community/memberRoles/${uid}/${roleId}`)).then(
    (s) => s.val() === true,
    () => false,
  );

/** Pedido de entrada: sem convite só o proprietário vê; com convite, também a fila do cargo. */
export type RoleRequest = { email: string; createdAt: number; name?: string };
// plain: sem convite válido, o pedido vai só para o proprietário. Quem já é membro passa false: um
// convite recusado (grupo que bloqueou a pessoa, código velho) não vira pedido solto na fila do dono.
export async function requestAccessWith(uid: string, email: string, name: string, invite: string, plain = true) {
  const base = { email, createdAt: Date.now(), ...(name ? { name: name.slice(0, 60) } : {}) };
  if (invite) {
    const roleId = await inviteRole(invite);
    if (roleId) {
      // Convite válido: o pedido vai para o proprietário e para a fila do cargo, de uma vez.
      const sent = await update(ref(db, 'community'), {
        [`requests/${uid}`]: { ...base, invite, roleId },
        [`roleRequests/${roleId}/${uid}`]: base,
      }).then(
        () => true,
        () => false,
      );
      if (sent) return roleId;
    }
  }
  if (!plain) return '';
  // Sem convite nesta sessão: um pedido que já existe fica como está. O convite pode ter sido aberto
  // em outro lugar (no navegador, e agora a pessoa entrou pelo app): regravar apagaria o cargo pedido,
  // e quem cuida do grupo não conseguiria mais aprovar.
  const current = await get(ref(db, 'community/requests/' + uid)).then(
    (s) => s.val() as { roleId?: unknown } | null,
    () => null,
  );
  if (current) return typeof current.roleId === 'string' ? current.roleId : '';
  await set(ref(db, 'community/requests/' + uid), base);
  return '';
}
export const watchRoleRequests = (roleId: string, cb: (v: Record<string, RoleRequest>) => void) =>
  onValue(
    ref(db, `community/roleRequests/${roleId}`),
    (s) => cb(s.val() || {}),
    () => cb({}),
  );
// Aprovação por quem aceita pedidos de um cargo: a pessoa entra só naquele cargo.
export const approveIntoRole = (uid: string, roleId: string) =>
  update(ref(db, 'community'), {
    [`approved/${uid}`]: true,
    [`memberRoles/${uid}/${roleId}`]: true,
    [`roleMembers/${roleId}/${uid}`]: true,
    [`roleRequests/${roleId}/${uid}`]: null,
    [`requests/${uid}`]: null,
  });
export const rejectRoleRequest = (uid: string, roleId: string) =>
  update(ref(db, 'community'), { [`roleRequests/${roleId}/${uid}`]: null, [`requests/${uid}`]: null });

// Fecha a comunidade num cargo: quem já é membro entra nele, e toda categoria que estava aberta a
// todos passa a ser só dele. É o passo que deixa o que existe hoje invisível para quem chegar depois.
export async function lockIntoRole(
  roleId: string,
  memberIds: string[],
  categoryIds: string[],
  categoryRoles: RoleLists,
) {
  const changes: Record<string, unknown> = {};
  for (const uid of memberIds) {
    changes[`memberRoles/${uid}/${roleId}`] = true;
    changes[`roleMembers/${roleId}/${uid}`] = true;
  }
  for (const id of new Set([DEFAULT_CATEGORY_ID, ...categoryIds]))
    if (!categoryRoles[id]?.length) changes[`categoryRoles/${id}`] = [roleId];
  await update(ref(db, 'community'), changes);
}
