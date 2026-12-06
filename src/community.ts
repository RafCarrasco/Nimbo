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
import { accountPath, MAIN_SERVER, memberOfPath, platformPath, userServerPath, type Server } from './lib/paths';
export type Category = { name: string; createdAt: number; createdBy: string; order: number; icon?: string };
export const DEFAULT_CATEGORY_ID = 'lives';
export const DEFAULT_CATEGORIES: Record<string, Category> = {
  lives: { name: 'Lives', createdAt: 0, createdBy: 'system', order: 0 },
};
// Categorias e canais: só o proprietário lê as listas inteiras. Os demais descobrem o que existe por
// índices só com ids, e cada índice só é lido por quem enxerga o que ele lista (regras do banco):
//   categoryIds/{categoria}: ordem        categorias abertas (sem cargo), todo aprovado lê;
//   roleCategories/{cargo}/{categoria}    categorias de um cargo, só quem tem ou cuida do cargo;
//   categoryChannels/{categoria}/{canal}  canais sem cargo próprio, só quem enxerga a categoria;
//   roleChannels/{cargo}/{canal}          canais com cargo próprio, só quem tem ou cuida do cargo.
// Assim quem não tem um cargo não descobre nem que existem categorias e canais dele. A leitura, item a
// item, fica em src/hooks/useCommunity.ts.
type Flags = Record<string, true>;
export type Indexes = {
  categoryIds: Record<string, number>;
  roleCategories: Record<string, Flags>;
  categoryChannels: Record<string, Flags>;
  roleChannels: Record<string, Flags>;
};
// Leitura de uma lista inteira, só para o proprietário. Uma recusa não vira "lista vazia": quem conserta
// os índices (repairIndexes) apagaria tudo se confundisse as duas coisas.
const watchList =
  <T>(list: string) =>
  (server: Server, cb: (v: Record<string, T>) => void) =>
    onValue(
      ref(db, `${server.root}/${list}`),
      (s) => cb(s.val() || {}),
      () => {},
    );
export const watchAllCategories = watchList<Category>('categories');
export const watchIndex = <K extends keyof Indexes>(server: Server, key: K, cb: (v: Indexes[K]) => void) =>
  watchList<Indexes[K][string]>(key)(server, (v) => cb(v as Indexes[K]));
// Carimbo de "alguma permissão mudou": quem está com o app aberto confere de novo o que pode ver.
export const watchAccessRev = (server: Server, cb: (rev: number) => void) =>
  onValue(
    ref(db, `${server.root}/accessRev`),
    (s) => cb(Number(s.val()) || 0),
    () => cb(0),
  );
const REV = { accessRev: serverTimestamp() };

type Changes = Record<string, unknown>;
// Os índices mudam em duas gravações: primeiro o que entra, depois o que sai. Cada pessoa acompanha um
// canal por um índice; se a saída chegasse antes da entrada, o canal sumiria por um instante e quem
// estivesse nele seria tirado da live.
async function enterThenLeave(server: Server, enter: Changes, leave: Changes) {
  if (Object.keys(enter).length) await update(ref(db, server.root), enter);
  if (Object.keys(leave).length) await update(ref(db, server.root), leave);
}
// Para gravar de uma vez em nós do servidor e de fora dele (conta, plataforma): os caminhos do servidor
// viram caminhos inteiros, a partir da raiz do banco.
const inServer = (server: Server, changes: Changes): Changes =>
  Object.fromEntries(Object.entries(changes).map(([path, value]) => [`${server.root}/${path}`, value]));

// roleIds: a categoria já nasce só desses cargos. Quem não é o proprietário é obrigado a informar um
// cargo de que cuida (as regras recusam categoria aberta a todos criada por outra pessoa).
export async function createCategory(server: Server, uid: string, name: string, roleIds: string[] = []) {
  const value = name.trim().slice(0, 32);
  if (value.length < 2) throw Error('Informe um nome de categoria');
  const id = push(ref(db, `${server.root}/categories`)).key;
  if (!id) throw Error('Falha ao criar categoria');
  const order = Date.now();
  const roles = roleIds.slice(0, ROLE_SLOTS);
  await update(ref(db, server.root), {
    [`categories/${id}`]: { name: value, createdAt: Date.now(), createdBy: uid, order },
    // Com cargo, a categoria entra só no índice do cargo; sem cargo, na lista aberta a todos.
    ...(roles.length
      ? {
          [`categoryRoles/${id}`]: roles,
          ...Object.fromEntries(roles.map((roleId) => [`roleCategories/${roleId}/${id}`, true])),
        }
      : { [`categoryIds/${id}`]: order }),
  });
  return id;
}
export async function renameCategory(server: Server, id: string, name: string) {
  if (id === DEFAULT_CATEGORY_ID) throw Error('Categoria padrão não pode ser renomeada');
  await update(ref(db, `${server.root}/categories/` + id), { name: name.trim().slice(0, 32) });
}
// roleIds: os cargos em cujo índice a categoria está, até onde esta conta sabe (CommunityData.categoryRoles).
export async function deleteCategory(server: Server, id: string, roleIds: string[] = []) {
  if (id === DEFAULT_CATEGORY_ID) throw Error('Categoria padrão não pode ser excluída');
  await update(ref(db, server.root), {
    [`categories/${id}`]: null,
    [`categoryIds/${id}`]: null,
    [`categoryChannels/${id}`]: null,
    ...Object.fromEntries(roleIds.map((roleId) => [`roleCategories/${roleId}/${id}`, null])),
  });
  await remove(ref(db, `${server.root}/categoryAccess/` + id)).catch(() => {});
  await remove(ref(db, `${server.root}/categoryRoles/` + id)).catch(() => {});
}
export type Channel = {
  categoryId?: string;
  name: string;
  description: string;
  createdBy: string;
  createdAt: number;
  visibility: 'public' | 'restricted';
  enabled: boolean;
  // Emoji ao lado do nome e posição dentro da categoria (sem ela, vale a data de criação).
  icon?: string;
  order?: number;
};
// Status personalizado: frase curta e/ou emoji, com prazo opcional (instante em que deixa de valer).
export type CustomStatus = { text?: string; emoji?: string; until?: number };
export type Profile = {
  displayName: string;
  createdAt: number;
  updatedAt: number;
  // Escolhidos pela própria pessoa: cor do topo do cartão, "sobre mim" e o status personalizado.
  accent?: string;
  about?: string;
  custom?: CustomStatus;
};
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
export const watchAllChannels = watchList<Channel>('channels');
// Listas inteiras (perfis, fotos, níveis, cargos): só o proprietário lê. Os demais usam watchOne,
// um item por vez; o que o servidor recusa chega como null.
export const watchOne = <T>(path: string, cb: (value: T | null) => void) =>
  onValue(
    ref(db, path),
    (s) => cb(s.exists() ? (s.val() as T) : null),
    () => cb(null),
  );
export const watchProfiles = (cb: (profiles: Record<string, Profile>) => void) =>
  onValue(ref(db, accountPath('profiles')), (s) => cb(s.val() || {}));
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
    ref(db, platformPath(`turnUsage/${usageMonth()}`)),
    (s) => cb(Number(s.val()) || 0),
    () => cb(0),
  );
export const loadTurnUsage = () =>
  get(ref(db, platformPath(`turnUsage/${usageMonth()}`))).then(
    (s) => Number(s.val()) || 0,
    () => 0,
  );
// Soma ao contador do mês (transação: vários apps somando ao mesmo tempo não se perdem).
export const addTurnUsage = (bytes: number) =>
  runTransaction(ref(db, platformPath(`turnUsage/${usageMonth()}`)), (v) => (Number(v) || 0) + Math.min(bytes, 5e9)).then(
    () => undefined,
  );
export const watchNetAdmins = (cb: (ids: Record<string, true>) => void) =>
  onValue(
    ref(db, platformPath('netAdmins')),
    (s) => cb(s.val() || {}),
    () => cb({}),
  );
export const setNetAdmin = (uid: string, on: boolean) =>
  on ? set(ref(db, platformPath(`netAdmins/${uid}`)), true) : remove(ref(db, platformPath(`netAdmins/${uid}`)));
export const watchTurn = (cb: (turn: TurnConfig | null) => void) =>
  onValue(
    ref(db, platformPath('turn')),
    (s) => cb(s.val()),
    () => cb(null),
  );
export const loadTurn = () =>
  get(ref(db, platformPath('turn'))).then(
    (s) => s.val() as TurnConfig | null,
    () => null,
  );
export const saveTurn = (turn: Omit<TurnConfig, 'updatedAt'>) =>
  set(ref(db, platformPath('turn')), { ...turn, updatedAt: Date.now() });
export const removeTurn = () => remove(ref(db, platformPath('turn')));

// Fotos de perfil (data URL pequena ou foto da conta Google), por uid.
export const watchAvatars = (cb: (avatars: Record<string, string>) => void) =>
  onValue(ref(db, accountPath('avatars')), (s) => cb(s.val() || {}));
export const setAvatar = (uid: string, photo: string | null) =>
  photo ? set(ref(db, accountPath(`avatars/${uid}`)), photo) : remove(ref(db, accountPath(`avatars/${uid}`)));
export const watchRoles = (server: Server, cb: (roles: Record<string, CommunityRole>) => void) =>
  onValue(ref(db, `${server.root}/roles`), (s) => cb(s.val() || {}));
export const NICKNAME_MIN = 3;
export const NICKNAME_MAX = 24;
export function nicknameError(name: string) {
  const length = name.trim().length;
  return length < NICKNAME_MIN || length > NICKNAME_MAX
    ? `Use de ${NICKNAME_MIN} a ${NICKNAME_MAX} caracteres.`
    : '';
}
export const ABOUT_MAX = 190;
export const CUSTOM_MAX = 60;
// Cores do topo do cartão de perfil (a primeira é a do Nimbo, usada por quem não escolheu).
export const ACCENTS = ['#6857f2', '#3aa0ff', '#2bb673', '#e0a21b', '#f0475a', '#e0489c', '#64748b'];
/**
 * Grava o nome e, quando `extra` vem, a cor e o "sobre mim" (vazio apaga). Só os campos citados mudam:
 * o status personalizado e o que mais houver no perfil ficam como estão.
 */
export async function saveProfile(uid: string, name: string, extra?: { accent?: string; about?: string }) {
  const displayName = name.trim();
  const invalid = nicknameError(displayName);
  if (invalid) throw Error(invalid);
  const p = ref(db, accountPath('profiles/') + uid);
  const old = await get(p);
  await update(p, {
    displayName,
    createdAt: old.val()?.createdAt || Date.now(),
    updatedAt: Date.now(),
    ...(extra
      ? {
          accent: /^#[0-9a-f]{6}$/.test(extra.accent || '') ? extra.accent : null,
          about: extra.about?.trim().slice(0, ABOUT_MAX) || null,
        }
      : {}),
  });
}
/** Status personalizado que ainda vale. O prazo é conferido por quem mostra: ninguém precisa apagar. */
export const activeCustom = (custom?: CustomStatus | null, now = Date.now()): CustomStatus | undefined =>
  custom && (custom.text || custom.emoji) && (!custom.until || custom.until > now) ? custom : undefined;
/** Define ou limpa (null) o status personalizado da própria conta. */
export const setCustomStatus = (uid: string, custom: CustomStatus | null) => {
  const text = custom?.text?.trim().slice(0, CUSTOM_MAX);
  const node = ref(db, accountPath(`profiles/${uid}/custom`));
  if (!custom || (!text && !custom.emoji)) return remove(node);
  return set(node, {
    ...(text ? { text } : {}),
    ...(custom.emoji ? { emoji: custom.emoji } : {}),
    ...(custom.until ? { until: custom.until } : {}),
  });
};
export async function createChannel(
  server: Server,
  uid: string,
  name: string,
  description: string,
  categoryId = DEFAULT_CATEGORY_ID,
) {
  const normalized = name.trim().slice(0, 32);
  if (normalized.length < 2) throw Error('Nome do canal muito curto');
  const id = push(ref(db, `${server.root}/channels`)).key;
  if (!id) throw Error('Não foi possível gerar o canal');
  await update(ref(db, server.root), {
    [`channels/${id}`]: {
      name: normalized,
      categoryId,
      description: description.trim().slice(0, 160),
      createdBy: uid,
      createdAt: Date.now(),
      visibility: 'public',
      enabled: true,
    },
    [`categoryChannels/${categoryId}/${id}`]: true,
  });
  return id;
}
export async function editChannel(
  server: Server,
  id: string,
  fields: Partial<Pick<Channel, 'name' | 'description' | 'enabled'>>,
) {
  await update(ref(db, `${server.root}/channels/` + id), fields);
}
// Leva o canal para outra categoria. ownRoles: o canal tem cargo próprio (fica no índice do cargo, não
// no da categoria, e por isso só o campo muda).
export async function moveChannel(server: Server, id: string, from: string, to: string, ownRoles = false) {
  if (from === to) return;
  const field = { [`channels/${id}/categoryId`]: to };
  if (ownRoles) return update(ref(db, server.root), field);
  try {
    await update(ref(db, server.root), { ...field, [`categoryChannels/${to}/${id}`]: true });
  } catch {
    // Índice fora do lugar (o app do proprietário acerta sozinho): muda só o canal.
    return update(ref(db, server.root), field);
  }
  await update(ref(db, server.root), { [`categoryChannels/${from}/${id}`]: null }).catch(() => {});
}
export const isSystemChannel = (id: string) => id in SYSTEM_CHANNELS;
/** Canais na ordem da barra: os que vêm com o Nimbo primeiro, depois pela posição (ou pela criação). */
export const sortChannels = <T extends Pick<Channel, 'order' | 'createdAt'>>(entries: Array<[string, T]>) =>
  [...entries].sort(
    (a, b) =>
      Number(isSystemChannel(b[0])) - Number(isSystemChannel(a[0])) ||
      (a[1].order ?? a[1].createdAt) - (b[1].order ?? b[1].createdAt) ||
      (a[0] < b[0] ? -1 : 1),
  );
/**
 * Emoji de um canal ou de uma categoria (vazio tira). Os que vêm com o Nimbo não têm nó próprio: o emoji
 * deles fica em `systemIcons`, que só o proprietário grava.
 */
export const setIcon = (server: Server, kind: 'channel' | 'category', id: string, icon: string) => {
  const fixed = kind === 'channel' ? isSystemChannel(id) : id === DEFAULT_CATEGORY_ID;
  const node = ref(db, fixed ? `${server.root}/systemIcons/${id}` : `${server.root}/${kind === 'channel' ? 'channels' : 'categories'}/${id}/icon`);
  return icon ? set(node, icon) : remove(node);
};
export const watchSystemIcons = (server: Server, cb: (icons: Record<string, string>) => void) =>
  onValue(
    ref(db, `${server.root}/systemIcons`),
    (s) => cb(s.val() || {}),
    () => cb({}),
  );
/** Categorias na ordem da barra: a padrão em cima, depois pela posição. */
export const sortCategories = <T extends Pick<Category, 'order'>>(entries: Array<[string, T]>) =>
  [...entries].sort(
    (a, b) =>
      Number(b[0] === DEFAULT_CATEGORY_ID) - Number(a[0] === DEFAULT_CATEGORY_ID) || a[1].order - b[1].order,
  );
/** Posição de um canal na categoria: a que foi dada ao arrastar ou, sem ela, a hora em que foi criado. */
export const channelSlot = (channel: Pick<Channel, 'order' | 'createdAt'>) => channel.order ?? channel.createdAt;
export type Slot = [id: string, position: number];
/**
 * Depois de arrastar: `others` são os vizinhos (sem quem foi arrastado), já na ordem, e `index` é onde o
 * item caiu entre eles. Só ele muda de posição, para um valor entre os dois vizinhos: assim o que esta
 * conta não enxerga (canal ou categoria de um cargo que ela não tem) fica onde estava. Sem espaço entre
 * os vizinhos, todos são renumerados.
 */
function placed(others: Slot[], id: string, index: number): Record<string, number> {
  const before = others[index - 1]?.[1];
  const after = others[index]?.[1];
  const slot =
    before === undefined ? (after === undefined ? 1000 : after - 1000) : after === undefined ? before + 1000 : (before + after) / 2;
  if ((before === undefined || slot > before) && (after === undefined || slot < after)) return { [id]: slot };
  const ids = others.map(([other]) => other);
  ids.splice(index, 0, id);
  return Object.fromEntries(ids.map((other, i) => [other, (i + 1) * 1000]));
}
/** Põe o canal na posição `index` da categoria. `from`: veio de outra, e muda de categoria antes. */
export async function placeChannel(
  server: Server,
  id: string,
  categoryId: string,
  others: Slot[],
  index: number,
  from?: { categoryId: string; ownRoles: boolean },
) {
  if (from && from.categoryId !== categoryId) await moveChannel(server, id, from.categoryId, categoryId, from.ownRoles);
  const slots = Object.entries(placed(others, id, index));
  await update(ref(db, server.root), Object.fromEntries(slots.map(([channel, slot]) => [`channels/${channel}/order`, slot])));
}
/** Põe a categoria na posição `index` (a padrão fica sempre em cima). As abertas levam a ordem no índice. */
export async function placeCategory(server: Server, id: string, others: Slot[], index: number, categoryRoles: RoleLists) {
  const changes: Changes = {};
  for (const [category, slot] of Object.entries(placed(others, id, index))) {
    changes[`categories/${category}/order`] = slot;
    if (!categoryRoles[category]?.length) changes[`categoryIds/${category}`] = slot;
  }
  await update(ref(db, server.root), changes);
}
// categoryId e roleIds: onde o canal está nos índices (a categoria dele e os cargos próprios, até onde
// esta conta sabe).
export async function deleteChannel(server: Server, id: string, categoryId = DEFAULT_CATEGORY_ID, roleIds: string[] = []) {
  if (isSystemChannel(id)) throw Error('Canais padrão não podem ser excluídos');
  await update(ref(db, server.root), {
    [`channels/${id}`]: null,
    [`categoryChannels/${categoryId}/${id}`]: null,
    ...Object.fromEntries(roleIds.map((roleId) => [`roleChannels/${roleId}/${id}`, null])),
  });
  await remove(ref(db, `${server.root}/channelAccess/` + id)).catch(() => {});
  await remove(ref(db, `${server.root}/channelRoles/` + id)).catch(() => {});
  // A sala do canal (presença, lives, sinalização) não tem mais dono: sem isso as sessões ficam presas.
  await remove(ref(db, `${server.rooms}/` + id)).catch(() => {});
}
export async function assignRole(server: Server, uid: string, role: CommunityRole) {
  await set(ref(db, `${server.root}/roles/` + uid), role);
}

export type AccessLevel = 'member' | 'admin' | 'owner';
export const accessLabel: Record<AccessLevel, string> = {
  member: 'Todos os membros',
  admin: 'Administradores e proprietário',
  owner: 'Somente proprietário',
};
export const watchCategoryAccess = watchList<AccessLevel>('categoryAccess');
export const watchChannelAccess = watchList<AccessLevel>('channelAccess');
// O nível não mexe em índice nenhum: quem perde ou ganha o acesso só fica sabendo pelo carimbo.
export const setCategoryAccess = (server: Server, id: string, level: AccessLevel) =>
  update(ref(db, server.root), { [`categoryAccess/${id}`]: level, ...REV });
export const setChannelAccess = (server: Server, id: string, level: AccessLevel) =>
  update(ref(db, server.root), { [`channelAccess/${id}`]: level, ...REV });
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
export const watchRoleDefs = (server: Server, cb: (v: Record<string, RoleDef>) => void) =>
  onValue(ref(db, `${server.root}/roleDefs`), (s) => cb(s.val() || {}));
export const watchMemberRoles = (server: Server, cb: (v: Record<string, Record<string, true>>) => void) =>
  onValue(ref(db, `${server.root}/memberRoles`), (s) => cb(s.val() || {}));
const watchRoleLists = (list: string) => (server: Server, cb: (v: RoleLists) => void) =>
  watchList<unknown>(list)(server, (lists) =>
    cb(Object.fromEntries(Object.entries(lists).map(([id, v]) => [id, asList(v)]))),
  );
export const watchCategoryRoles = watchRoleLists('categoryRoles');
export const watchChannelRoles = watchRoleLists('channelRoles');

export async function createRole(server: Server, name: string, color: string) {
  const id = push(ref(db, `${server.root}/roleDefs`)).key!;
  await set(ref(db, `${server.root}/roleDefs/` + id), { name: name.trim(), color, createdAt: Date.now() });
  return id;
}
export const updateRole = (server: Server, id: string, fields: Partial<Pick<RoleDef, 'name' | 'color'>>) =>
  update(ref(db, `${server.root}/roleDefs/` + id), fields);
// O cargo de alguém fica em dois lugares, gravados juntos: memberRoles (o que as regras consultam) e
// roleMembers (cargo → pessoas, que os colegas do mesmo grupo leem).
export const setMemberRole = (server: Server, uid: string, roleId: string, on: boolean) =>
  update(ref(db, server.root), {
    [`memberRoles/${uid}/${roleId}`]: on ? true : null,
    [`roleMembers/${roleId}/${uid}`]: on ? true : null,
  });
export const watchRoleMembers = (server: Server, cb: (v: Record<string, Record<string, true>>) => void) =>
  onValue(ref(db, `${server.root}/roleMembers`), (s) => cb(s.val() || {}));
// Acerta roleMembers quando ele sai do lugar (cargo dado por uma versão antiga do app ou direto no
// console do Firebase). Só o proprietário consegue gravar.
export async function repairRoleMembers(
  server: Server,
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
  if (Object.keys(changes).length) await update(ref(db, server.root), changes);
}
// Cargos de uma categoria (só o proprietário grava). previous: os cargos de antes; order: a ordem da
// categoria, para ela voltar à lista aberta quando ficar sem cargo. O índice acompanha: com cargo, a
// categoria fica só no índice de cada cargo; sem cargo, na lista aberta a todos.
export async function setCategoryRoles(server: Server, id: string, roleIds: string[], previous: string[] = [], order = 0) {
  const next = roleIds.slice(0, ROLE_SLOTS);
  const enter: Changes = { [`categoryRoles/${id}`]: next.length ? next : null };
  const leave: Changes = {};
  for (const roleId of next) enter[`roleCategories/${roleId}/${id}`] = true;
  for (const roleId of previous) if (!next.includes(roleId)) leave[`roleCategories/${roleId}/${id}`] = null;
  // A categoria padrão não fica na lista aberta: o app pergunta por ela direto, então avisa pelo carimbo.
  if (id === DEFAULT_CATEGORY_ID) Object.assign(enter, REV);
  else if (next.length) leave[`categoryIds/${id}`] = null;
  else enter[`categoryIds/${id}`] = order;
  await enterThenLeave(server, enter, leave);
}
// Cargos próprios de um canal. categoryId: a categoria dele, de cujo índice ele sai ao ganhar um cargo.
export async function setChannelRoles(
  server: Server,
  id: string,
  roleIds: string[],
  previous: string[] = [],
  categoryId = DEFAULT_CATEGORY_ID,
) {
  const next = roleIds.slice(0, ROLE_SLOTS);
  const enter: Changes = { [`channelRoles/${id}`]: next.length ? next : null };
  const leave: Changes = {};
  for (const roleId of next) enter[`roleChannels/${roleId}/${id}`] = true;
  for (const roleId of previous) if (!next.includes(roleId)) leave[`roleChannels/${roleId}/${id}`] = null;
  if (isSystemChannel(id)) Object.assign(enter, REV);
  else if (next.length) leave[`categoryChannels/${categoryId}/${id}`] = null;
  else enter[`categoryChannels/${categoryId}/${id}`] = true;
  await enterThenLeave(server, enter, leave);
}
// Acerta os índices quando eles saem do lugar (algo gravado por uma versão antiga do app ou direto no
// console do Firebase). Só o proprietário lê tudo e consegue gravar. Recebe o que está no banco:
// categorias e canais sem os padrões do app.
export async function repairIndexes(
  server: Server,
  categories: Record<string, Category>,
  channels: Record<string, Channel>,
  categoryRoles: RoleLists,
  channelRoles: RoleLists,
  now: Indexes,
) {
  const want: Changes = {};
  for (const [id, category] of Object.entries(categories))
    if (!categoryRoles[id]?.length) want[`categoryIds/${id}`] = category.order;
  for (const [id, list] of Object.entries(categoryRoles))
    if (id === DEFAULT_CATEGORY_ID || categories[id]) for (const roleId of list) want[`roleCategories/${roleId}/${id}`] = true;
  for (const [id, channel] of Object.entries(channels))
    if (!channelRoles[id]?.length) want[`categoryChannels/${channel.categoryId || DEFAULT_CATEGORY_ID}/${id}`] = true;
  for (const [id, list] of Object.entries(channelRoles))
    if (isSystemChannel(id) || channels[id]) for (const roleId of list) want[`roleChannels/${roleId}/${id}`] = true;
  const have = new Set(Object.keys(now.categoryIds).map((id) => `categoryIds/${id}`));
  for (const key of ['roleCategories', 'categoryChannels', 'roleChannels'] as const)
    for (const [group, list] of Object.entries(now[key])) for (const id of Object.keys(list)) have.add(`${key}/${group}/${id}`);
  const enter: Changes = {};
  const leave: Changes = {};
  for (const [path, value] of Object.entries(want)) if (!have.has(path)) enter[path] = value;
  for (const path of have) if (!(path in want)) leave[path] = null;
  await enterThenLeave(server, enter, leave);
}
// Excluir um cargo também o tira das pessoas e das categorias/canais. O que era só dele volta a ficar
// aberto, e por isso entra nos índices abertos antes de o cargo sair (ver enterThenLeave).
export async function deleteRole(
  server: Server,
  id: string,
  memberRoles: Record<string, Record<string, true>>,
  categoryRoles: RoleLists,
  channelRoles: RoleLists,
  managers: Managers = {},
  categories: Record<string, Category> = {},
  channels: Record<string, Channel> = {},
) {
  const enter: Changes = {};
  const changes: Record<string, unknown> = {
    [`roleDefs/${id}`]: null,
    [`roleMembers/${id}`]: null,
    [`roleRequests/${id}`]: null,
    [`roleBans/${id}`]: null,
    [`roleInvites/${id}`]: null,
    [`roleCategories/${id}`]: null,
    [`roleChannels/${id}`]: null,
  };
  // O convite do cargo e as gerências dele saem junto.
  const invite = await get(ref(db, `${server.root}/roleInvites/${id}`)).then(
    (s) => (typeof s.val() === 'string' ? (s.val() as string) : ''),
    () => '',
  );
  if (invite) changes[`invites/${invite}`] = null;
  for (const [uid, roles] of Object.entries(managers)) if (roles[id]) changes[`managers/${uid}/${id}`] = null;
  for (const [uid, roles] of Object.entries(memberRoles))
    if (roles[id]) changes[`memberRoles/${uid}/${id}`] = null;
  for (const [target, list] of Object.entries(categoryRoles)) {
    if (!list.includes(id)) continue;
    const rest = list.filter((r) => r !== id);
    enter[`categoryRoles/${target}`] = rest.length ? rest : null;
    if (target === DEFAULT_CATEGORY_ID) Object.assign(enter, REV);
    else if (!rest.length && categories[target]) enter[`categoryIds/${target}`] = categories[target].order;
  }
  for (const [target, list] of Object.entries(channelRoles)) {
    if (!list.includes(id)) continue;
    const rest = list.filter((r) => r !== id);
    enter[`channelRoles/${target}`] = rest.length ? rest : null;
    if (isSystemChannel(target)) Object.assign(enter, REV);
    else if (!rest.length && channels[target])
      enter[`categoryChannels/${channels[target].categoryId || DEFAULT_CATEGORY_ID}/${target}`] = true;
  }
  await enterThenLeave(server, enter, changes);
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
export const watchApproval = (server: Server, uid: string, cb: (approved: boolean) => void, onError: (e: Error) => void) =>
  onValue(ref(db, `${server.root}/approved/` + uid), (s) => cb(s.val() === true), onError);
// "Membro do Nimbo" é quem aponta, em memberOf/{uid}, para um servidor em que está aprovado: é o que abre
// perfis, fotos, presença e o servidor de retransmissão, que são do Nimbo inteiro. A própria conta grava,
// depois de aprovada, e as regras conferem a aprovação a cada leitura.
export async function proveMembership(server: Server, uid: string) {
  const at = ref(db, memberOfPath(uid));
  const current: unknown = await get(at).then(
    (s) => s.val(),
    () => null,
  );
  if (current !== server.id) await set(at, server.id);
}
export const requestAccess = (server: Server, uid: string, email: string) =>
  set(ref(db, `${server.root}/requests/` + uid), { email, createdAt: Date.now() });
export const watchRequests = (server: Server, cb: (v: Record<string, AccessRequest>) => void, onError: (e: Error) => void) =>
  onValue(ref(db, `${server.root}/requests`), (s) => cb(s.val() || {}), onError);
export const watchApprovedMembers = (server: Server, cb: (v: Record<string, boolean>) => void, onError: (e: Error) => void) =>
  onValue(ref(db, `${server.root}/approved`), (s) => cb(s.val() || {}), onError);
// Aprova já nos grupos escolhidos. Quem entra começa do zero: nível e cargos que tenham sobrado de uma
// passagem anterior não voltam (o índice roleMembers é acertado pelo repairRoleMembers do proprietário).
export async function approveMember(server: Server, uid: string, roleIds: string[] = [], requestedRole = '') {
  const changes: Record<string, unknown> = {
    [`approved/${uid}`]: true,
    [`roles/${uid}`]: null,
    [`memberRoles/${uid}`]: roleIds.length ? Object.fromEntries(roleIds.map((id) => [id, true])) : null,
  };
  for (const id of roleIds) changes[`roleMembers/${id}/${uid}`] = true;
  if (requestedRole) changes[`roleRequests/${requestedRole}/${uid}`] = null;
  // O servidor entra na lista da pessoa na mesma gravação (as regras exigem), e o pedido dela ainda tem
  // de existir neste momento: por isso ele é apagado depois.
  await update(ref(db), { ...inServer(server, changes), [userServerPath(uid, server.id)]: Date.now() });
  await remove(ref(db, `${server.root}/requests/` + uid)).catch(() => {});
}
export const rejectRequest = (server: Server, uid: string, requestedRole = '') =>
  update(ref(db, server.root), {
    [`requests/${uid}`]: null,
    ...(requestedRole ? { [`roleRequests/${requestedRole}/${uid}`]: null } : {}),
  });
// A permissão de rede é do Nimbo, não de um servidor: só o dono do Nimbo a tira, e ele é o dono da
// comunidade que já existia. Vai numa gravação à parte: junto, o dono de outro servidor teria tudo negado.
const dropNetAdmin = (server: Server, uid: string) =>
  server.id === MAIN_SERVER ? remove(ref(db, platformPath(`netAdmins/${uid}`))).catch(() => {}) : Promise.resolve();
// Revogar tira tudo o que dava acesso: aprovação, nível, cargos e a permissão de rede. Nome e foto ficam.
export const revokeMember = (server: Server, uid: string, roles: Record<string, true> = {}) =>
  update(ref(db), {
    ...inServer(server, {
      [`approved/${uid}`]: null,
      [`roles/${uid}`]: null,
      [`managers/${uid}`]: null,
      [`memberRoles/${uid}`]: null,
      ...Object.fromEntries(Object.keys(roles).map((id) => [`roleMembers/${id}/${uid}`, null])),
    }),
    [userServerPath(uid, server.id)]: null,
  }).then(() => dropNetAdmin(server, uid));
/**
 * A própria conta sai do servidor, levando nível, cargos e gerência (o banco só aceita tudo junto). O
 * dono não sai: apaga o servidor. `roles`: os cargos que a conta tem.
 */
export async function leaveServer(server: Server, uid: string) {
  // Os cargos da conta neste servidor: cada um tem a conta numa lista, que precisa sair junto.
  const roles: Record<string, true> = await get(ref(db, `${server.root}/memberRoles/${uid}`)).then(
    (s) => s.val() || {},
    () => ({}),
  );
  await update(ref(db), {
    ...inServer(server, {
      [`approved/${uid}`]: null,
      [`roles/${uid}`]: null,
      [`managers/${uid}`]: null,
      [`memberRoles/${uid}`]: null,
      ...Object.fromEntries(Object.keys(roles).map((id) => [`roleMembers/${id}/${uid}`, null])),
    }),
    [userServerPath(uid, server.id)]: null,
  });
}
// Prévias das lives de uma pessoa num canal (uma leitura só, quando o mouse passa em cima dela).
export const loadPreviews = (server: Server, roomId: string, uid: string) =>
  get(ref(db, `${server.rooms}/${roomId}/previews/${uid}`)).then(
    (s) => (s.val() || {}) as Record<string, unknown>,
    () => ({}) as Record<string, unknown>,
  );
// Limpa uma sessão abandonada (ex.: navegador fechado antes do onDisconnect ser registrado).
export async function removeRoomSession(server: Server, roomId: string, uid: string) {
  await remove(ref(db, `${server.rooms}/${roomId}/streams/${uid}`));
  await remove(ref(db, `${server.rooms}/${roomId}/watching/${uid}`)).catch(() => {});
  await remove(ref(db, `${server.rooms}/${roomId}/previews/${uid}`)).catch(() => {});
  await remove(ref(db, `${server.rooms}/${roomId}/members/${uid}`));
}

/**
 * Ordem da equipe a quem está num canal: sair dele (sem `to`) ou ir para outro. Quem cumpre é o app da
 * própria pessoa (LiveRoom), que só entra onde ela tem acesso.
 */
export const orderMember = (server: Server, roomId: string, uid: string, by: string, to?: string) =>
  set(ref(db, `${server.rooms}/${roomId}/orders/${uid}`), { by, at: serverTimestamp(), ...(to ? { to } : {}) });
/** Desconecta alguém do canal. Se o app da pessoa não sair em 3 s (sessão travada), a sessão é removida. */
export async function disconnectMember(server: Server, roomId: string, uid: string, by: string) {
  await orderMember(server, roomId, uid, by);
  await new Promise((done) => setTimeout(done, 3000));
  const still = await get(ref(db, `${server.rooms}/${roomId}/members/${uid}`)).then(
    (s) => s.exists(),
    () => false,
  );
  if (still) await removeRoomSession(server, roomId, uid);
  await remove(ref(db, `${server.rooms}/${roomId}/orders/${uid}`)).catch(() => {});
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
export const watchManagers = (server: Server, cb: (v: Managers) => void) =>
  onValue(
    ref(db, `${server.root}/managers`),
    (s) => cb(s.val() || {}),
    () => cb({}),
  );
export const setManager = (server: Server, uid: string, roleId: string, perms: ManagerPerms | null) => {
  const on = Boolean(perms && (perms.accept || perms.members));
  // Quem cuida de um grupo faz parte dele: sem o cargo, não veria os canais nem as pessoas que administra.
  return update(ref(db, server.root), {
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
    ref(db, accountPath(`prefs/${uid}/status`)),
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
  update(ref(db), {
    [accountPath(`prefs/${uid}/status`)]: status === 'online' ? null : status,
    ...(status === 'invisible' ? {} : { [accountPath(`presence/${uid}/status`)]: status === 'online' ? null : status }),
  });
/**
 * Marca de ausente posta pelo "ausente automático" (hooks/useAutoIdle): só a marca pública muda, a escolha
 * da pessoa em `prefs` continua "online".
 */
export const setAutoIdle = (uid: string, idle: boolean) => {
  const mark = ref(db, accountPath(`presence/${uid}/status`));
  return idle ? set(mark, 'idle') : remove(mark);
};
export const watchIdleMark = (uid: string, cb: (idle: boolean) => void) =>
  onValue(
    ref(db, accountPath(`presence/${uid}/status`)),
    (s) => cb(s.val() === 'idle'),
    () => cb(false),
  );
export const watchPresenceList = (cb: (v: Record<string, Presence>) => void) =>
  onValue(
    ref(db, accountPath('presence')),
    (s) => cb(Object.fromEntries(Object.entries((s.val() || {}) as Record<string, PresenceNode>).map(([id, v]) => [id, toPresence(v)]))),
    () => cb({}),
  );
/** Marca esta sessão como online enquanto a conexão durar. Devolve como parar (sair da conta, ficar invisível). */
export function startPresence(uid: string) {
  const sid = Math.random().toString(36).slice(2, 12);
  const session = ref(db, accountPath(`presence/${uid}/sessions/${sid}`));
  const seen = ref(db, accountPath(`presence/${uid}/seen`));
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
export const watchNicks = (server: Server, cb: (v: Record<string, string>) => void) =>
  onValue(
    ref(db, `${server.root}/nicks`),
    (s) => cb(s.val() || {}),
    () => cb({}),
  );
export const setNick = (server: Server, uid: string, name: string | null) =>
  name && name.trim()
    ? set(ref(db, `${server.root}/nicks/${uid}`), name.trim())
    : remove(ref(db, `${server.root}/nicks/${uid}`));

/** Banidos da comunidade (só o proprietário lê e grava). */
export type Ban = { at: number; name?: string };
export const watchBanned = (server: Server, cb: (v: Record<string, Ban>) => void) =>
  onValue(
    ref(db, `${server.root}/banned`),
    (s) => cb(s.val() || {}),
    () => cb({}),
  );
// Banir tira tudo o que dava acesso, como revogar, e impede a pessoa de pedir a entrada de novo.
export const banMember = (server: Server, uid: string, name: string, roles: Record<string, true> = {}) =>
  update(ref(db), {
    ...inServer(server, {
      [`banned/${uid}`]: { at: Date.now(), ...(name ? { name: name.slice(0, 60) } : {}) },
      [`approved/${uid}`]: null,
      [`roles/${uid}`]: null,
      [`managers/${uid}`]: null,
      [`memberRoles/${uid}`]: null,
      [`requests/${uid}`]: null,
      ...Object.fromEntries(Object.keys(roles).map((id) => [`roleMembers/${id}/${uid}`, null])),
    }),
    [userServerPath(uid, server.id)]: null,
  }).then(() => dropNetAdmin(server, uid));
export const unbanMember = (server: Server, uid: string) => remove(ref(db, `${server.root}/banned/${uid}`));
/** Tira a pessoa de um cargo e impede que ela peça para entrar nele de novo (gerente do cargo ou proprietário). */
export const blockFromRole = (server: Server, uid: string, roleId: string) =>
  update(ref(db, server.root), {
    [`memberRoles/${uid}/${roleId}`]: null,
    [`roleMembers/${roleId}/${uid}`]: null,
    [`roleBans/${roleId}/${uid}`]: Date.now(),
  });
export const unblockFromRole = (server: Server, uid: string, roleId: string) =>
  remove(ref(db, `${server.root}/roleBans/${roleId}/${uid}`));
export const watchRoleBlocks = (server: Server, roleId: string, cb: (v: Record<string, number>) => void) =>
  onValue(
    ref(db, `${server.root}/roleBans/${roleId}`),
    (s) => cb(s.val() || {}),
    () => cb({}),
  );

/**
 * Convite: o código vai no link, com o servidor (`s`) quando não é a comunidade do Nimbo. O convite do
 * servidor leva o pedido ao proprietário; o de um cargo, também à fila daquele cargo.
 */
const INVITE_KEY = 'nimbo.invite';
const INVITE_CODE = /^[a-z0-9-]{12,40}$/i;
const INVITE_SERVER = /^(nimbo|-[A-Za-z0-9_-]{19})$/;
export type Invite = { server: string; code: string };
const NO_INVITE: Invite = { server: MAIN_SERVER, code: '' };
export const inviteLink = (server: Server, code: string) =>
  `${location.origin}/?convite=${encodeURIComponent(code)}` + (server.id === MAIN_SERVER ? '' : `&s=${server.id}`);
/** Lê um convite de um link colado (ou do código sozinho, que vale para a comunidade do Nimbo). */
export function parseInvite(text: string): Invite | null {
  const typed = text.trim();
  let params = new URLSearchParams();
  try {
    params = new URL(typed).searchParams;
  } catch {
    // Não é um link: pode ser só o código.
  }
  const code = params.get('convite') || typed;
  const server = params.get('s') || MAIN_SERVER;
  return INVITE_CODE.test(code) && INVITE_SERVER.test(server) ? { server, code } : null;
}
const newInviteCode = () => {
  const bytes = crypto.getRandomValues(new Uint8Array(12));
  return Array.from(bytes, (b) => 'abcdefghijkmnpqrstuvwxyz23456789'[b % 32]).join('');
};
// Onde fica o código em vigor: o de um cargo, ou (sem cargo) o do servidor.
const invitePath = (roleId: string) => (roleId ? `roleInvites/${roleId}` : 'serverInvite');
export const watchRoleInvite = (server: Server, roleId: string, cb: (code: string) => void) =>
  onValue(
    ref(db, `${server.root}/${invitePath(roleId)}`),
    (s) => cb(typeof s.val() === 'string' ? s.val() : ''),
    () => cb(''),
  );
// Gera um convite novo para o cargo (ou, sem cargo, para o servidor); o anterior (se houver) deixa de
// valer na mesma gravação.
export async function renewInvite(server: Server, roleId: string, uid: string, previous = '') {
  const code = newInviteCode();
  await update(ref(db, server.root), {
    [`invites/${code}`]: { ...(roleId ? { roleId } : {}), createdBy: uid, createdAt: Date.now() },
    [invitePath(roleId)]: code,
    ...(previous ? { [`invites/${previous}`]: null } : {}),
  });
  return code;
}
export const revokeInvite = (server: Server, roleId: string, code: string) =>
  update(ref(db, server.root), { [`invites/${code}`]: null, [invitePath(roleId)]: null });
// O convite que a pessoa abriu fica guardado até o pedido ser enviado (o login passa por outra página).
export function rememberInvite(): Invite {
  try {
    const fromLink = parseInvite(location.href);
    if (fromLink && new URLSearchParams(location.search).has('convite')) saveInvite(fromLink);
    const saved = localStorage.getItem(INVITE_KEY) || '';
    // Guardado antes de haver servidores: só o código, da comunidade do Nimbo.
    if (INVITE_CODE.test(saved)) return { server: MAIN_SERVER, code: saved };
    const invite = JSON.parse(saved || 'null') as Partial<Invite> | null;
    return invite && INVITE_CODE.test(invite.code || '') && INVITE_SERVER.test(invite.server || '')
      ? { server: invite.server!, code: invite.code! }
      : NO_INVITE;
  } catch {
    return NO_INVITE;
  }
}
export function saveInvite(invite: Invite) {
  try {
    localStorage.setItem(INVITE_KEY, JSON.stringify(invite));
  } catch {
    // Sem armazenamento: o convite vale só nesta página.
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
export const inviteRole = (server: Server, code: string) =>
  get(ref(db, `${server.root}/invites/${code}/roleId`)).then(
    (s) => (typeof s.val() === 'string' ? (s.val() as string) : ''),
    () => '',
  );

/** Esta conta já tem o cargo? Lido direto do banco: é o que decide se um convite ainda vale um pedido. */
export const hasRoleNow = (server: Server, uid: string, roleId: string) =>
  get(ref(db, `${server.root}/memberRoles/${uid}/${roleId}`)).then(
    (s) => s.val() === true,
    () => false,
  );

export type RoleRequest = { email: string; createdAt: number; name?: string };
/**
 * Pedido de entrada por um convite. Devolve para onde ele foi: 'server' (convite do servidor: só o
 * proprietário vê), 'role' (convite de um cargo: também a fila do cargo) ou '' quando o convite não vale
 * mais ou o banco recusou (conta banida do servidor ou bloqueada no cargo).
 */
export async function requestByInvite(server: Server, uid: string, email: string, name: string, code: string) {
  const invite = await get(ref(db, `${server.root}/invites/${code}`)).then(
    (s) => s.val() as { roleId?: unknown } | null,
    () => null,
  );
  if (!invite) return '';
  const base = { email, createdAt: Date.now(), ...(name ? { name: name.slice(0, 60) } : {}) };
  const roleId = typeof invite.roleId === 'string' ? invite.roleId : '';
  // Com cargo, o pedido vai para o proprietário e para a fila do cargo, de uma vez.
  return update(ref(db, server.root), {
    [`requests/${uid}`]: { ...base, invite: code, ...(roleId ? { roleId } : {}) },
    ...(roleId ? { [`roleRequests/${roleId}/${uid}`]: base } : {}),
  }).then(
    () => (roleId ? ('role' as const) : ('server' as const)),
    () => '' as const,
  );
}
export const watchRoleRequests = (server: Server, roleId: string, cb: (v: Record<string, RoleRequest>) => void) =>
  onValue(
    ref(db, `${server.root}/roleRequests/${roleId}`),
    (s) => cb(s.val() || {}),
    () => cb({}),
  );
// Aprovação por quem aceita pedidos de um cargo: a pessoa entra só naquele cargo.
export const approveIntoRole = (server: Server, uid: string, roleId: string) =>
  update(ref(db), {
    ...inServer(server, {
      [`approved/${uid}`]: true,
      [`memberRoles/${uid}/${roleId}`]: true,
      [`roleMembers/${roleId}/${uid}`]: true,
      [`roleRequests/${roleId}/${uid}`]: null,
      [`requests/${uid}`]: null,
    }),
    [userServerPath(uid, server.id)]: Date.now(),
  });
export const rejectRoleRequest = (server: Server, uid: string, roleId: string) =>
  update(ref(db, server.root), { [`roleRequests/${roleId}/${uid}`]: null, [`requests/${uid}`]: null });

// Fecha a comunidade num cargo: quem já é membro entra nele, e toda categoria que estava aberta a
// todos passa a ser só dele. É o passo que deixa o que existe hoje invisível para quem chegar depois.
export async function lockIntoRole(
  server: Server,
  roleId: string,
  memberIds: string[],
  categoryIds: string[],
  categoryRoles: RoleLists,
) {
  const enter: Changes = {};
  const leave: Changes = {};
  for (const uid of memberIds) {
    enter[`memberRoles/${uid}/${roleId}`] = true;
    enter[`roleMembers/${roleId}/${uid}`] = true;
  }
  for (const id of new Set([DEFAULT_CATEGORY_ID, ...categoryIds])) {
    if (categoryRoles[id]?.length) continue;
    enter[`categoryRoles/${id}`] = [roleId];
    enter[`roleCategories/${roleId}/${id}`] = true;
    if (id === DEFAULT_CATEGORY_ID) Object.assign(enter, REV);
    else leave[`categoryIds/${id}`] = null;
  }
  await enterThenLeave(server, enter, leave);
}
