import { useEffect, useMemo, useRef, useState } from 'react';
import { onValue, ref } from 'firebase/database';
import { db } from '../firebase';
import {
  DEFAULT_CATEGORIES,
  DEFAULT_CATEGORY_ID,
  SYSTEM_CHANNELS,
  repairIndexes,
  repairRoleMembers,
  watchAccessRev,
  watchSystemIcons,
  watchAllCategories,
  watchAllChannels,
  watchCategoryAccess,
  watchChannelAccess,
  watchIndex,
  watchOne,
  watchRoles,
  watchCategoryRoles,
  watchChannelRoles,
  watchMemberRoles,
  watchNetAdmins,
  watchRoleDefs,
  watchRoleMembers,
  watchApprovedMembers,
  watchManagers,
  watchNicks,
  toPresence,
  type AccessData,
  type ManagerPerms,
  type Managers,
  type Presence,
  type Indexes,
  type AccessLevel,
  type Category,
  type Channel,
  type CommunityRole,
  type Profile,
  type RoleDef,
  type RoleLists,
} from '../community';
import { parseBroadcasts, type Broadcasts } from '../live/room';
import { accountPath, platformPath, type Server } from '../lib/paths';

export type CommunityData = AccessData & {
  loaded: boolean;
  // Só o proprietário recebe a comunidade inteira; os demais, o que é deles e dos grupos deles.
  owner: boolean;
  categories: Record<string, Category>;
  profiles: Record<string, Profile>;
  roleDefs: Record<string, RoleDef>;
  avatars: Record<string, string>;
  netAdmins: Record<string, true>;
  // Pessoas cujo perfil ainda está sendo buscado (ver usePeople).
  resolving: Record<string, true>;
  // Quem cuida de qual cargo. Proprietário: todos. Demais: só a própria entrada.
  managers: Managers;
  // Apelidos dados pelo proprietário (já aplicados em `profiles` pelo App; aqui ficam para a edição).
  nicks: Record<string, string>;
  // Cargo → pessoas, só dos cargos que esta conta consegue ler (os dela e os de que cuida).
  roleMembers: Record<string, Record<string, true>>;
  // Quem aparece na barra de pessoas: todos os aprovados (proprietário) ou os colegas dos cargos dela.
  directory: string[];
  // Presença de cada pessoa. Vem de usePeople, como os perfis e as fotos dos outros (o App junta).
  presenceOf: Record<string, Presence>;
};

// Lê vários caminhos de uma vez, um por chave, acompanhando a lista de chaves (entram e saem leituras).
// O que o servidor recusa chega como null.
function useWatchMany<T>(keys: string[], pathOf: (key: string) => string) {
  const [values, setValues] = useState<Record<string, T | null>>({});
  const subs = useRef(new Map<string, () => void>());
  const signature = [...new Set(keys)].sort().join('|');
  const path = useRef(pathOf);
  path.current = pathOf;
  useEffect(() => {
    const wanted = new Set(signature ? signature.split('|') : []);
    for (const [key, off] of [...subs.current]) {
      if (wanted.has(key)) continue;
      off();
      subs.current.delete(key);
      setValues((old) => patch(old, key, null));
    }
    for (const key of wanted) {
      if (subs.current.has(key)) continue;
      subs.current.set(
        key,
        watchOne<T>(path.current(key), (value) => setValues((old) => ({ ...old, [key]: value }))),
      );
    }
  }, [signature]);
  useEffect(() => {
    const active = subs.current;
    return () => {
      active.forEach((off) => off());
      active.clear();
    };
  }, []);
  return values;
}

type Flags = Record<string, true>;
const NOBODY: Flags = {};
const NO_MANAGERS: Record<string, ManagerPerms> = {};
const NO_PRESENCE: Record<string, Presence> = {};

// O que o servidor respondeu a um pedido: o valor (null quando não existe) ou a recusa. Um pedido ainda
// sem resposta não aparece.
type Served<T> = { ok: true; value: T | null } | { ok: false };
const valueOf = <T>(item: Served<T> | undefined) => (item?.ok ? item.value : null);
const answered = (keys: string[], served: Record<string, unknown>) => keys.every((key) => served[key]);
// Uma lista de ids vazia sempre igual, para não refazer o que depende dela a cada desenho.
const NONE: string[] = [];

// Lê vários caminhos, um por chave, guardando o que o servidor entrega e o que ele recusa. É assim que
// quem não é o proprietário descobre categorias e canais: só existe, para a pessoa, o que foi entregue.
// Quando `again` muda (nível, cargos ou o carimbo de permissões), todos os pedidos são refeitos: o que
// tinha sido recusado pode ter sido liberado, e o que era entregue pode ter sido fechado. O valor
// antigo fica até chegar a resposta nova, para nada sumir por um instante (sumir tira a pessoa da live).
function useServed<T>(keys: string[], pathOf: (key: string) => string, again: string) {
  const [served, setServed] = useState<Record<string, Served<T>>>({});
  const subs = useRef(new Map<string, () => void>());
  const signature = [...new Set(keys)].sort().join('|');
  const path = useRef(pathOf);
  path.current = pathOf;
  const asked = useRef(again);
  useEffect(() => {
    const wanted = new Set(signature ? signature.split('|') : []);
    const redo = asked.current !== again;
    asked.current = again;
    for (const [key, off] of [...subs.current]) {
      if (wanted.has(key) && !redo) continue;
      off();
      subs.current.delete(key);
      if (!wanted.has(key)) setServed((old) => patch(old, key, null));
    }
    for (const key of wanted) {
      if (subs.current.has(key)) continue;
      subs.current.set(
        key,
        onValue(
          ref(db, path.current(key)),
          (snap) =>
            setServed((old) => ({ ...old, [key]: { ok: true, value: snap.exists() ? (snap.val() as T) : null } })),
          () => setServed((old) => ({ ...old, [key]: { ok: false } })),
        ),
      );
    }
  }, [signature, again]);
  useEffect(() => {
    const active = subs.current;
    return () => {
      active.forEach((off) => off());
      active.clear();
    };
  }, []);
  return served;
}
const patch = <T>(old: Record<string, T>, id: string, value: T | null) => {
  const next = { ...old };
  if (value === null) delete next[id];
  else next[id] = value;
  return next;
};

// Os lugares que vêm com o Nimbo não têm nó no banco: o emoji deles vem de `systemIcons`.
function withIcons<T extends { icon?: string }>(items: Record<string, T>, icons: Record<string, string>) {
  const fixed = Object.keys(icons).filter((id) => items[id]);
  if (!fixed.length) return items;
  const next = { ...items };
  for (const id of fixed) next[id] = { ...next[id], icon: icons[id] };
  return next;
}

/** `nimboOwner`: a conta é a dona do Nimbo (só ela lê a lista de quem cuida da rede). */
export function useCommunity(server: Server, uid: string, nimboOwner = false): CommunityData {
  // Nível da própria conta: decide se o resto é lido em lista (proprietário) ou item a item.
  const [level, setLevel] = useState<CommunityRole | undefined>(undefined);
  const owner = level === 'owner';
  const [accessRev, setAccessRev] = useState<number | null>(null);
  // Emoji dos canais e da categoria que vêm com o Nimbo: todo aprovado lê.
  const [systemIcons, setSystemIcons] = useState<Record<string, string>>({});
  const [profiles, setProfiles] = useState<Record<string, Profile> | null>(null);
  const [avatars, setAvatars] = useState<Record<string, string>>({});
  const [netAdmins, setNetAdmins] = useState<Flags>({});
  // Proprietário: árvores inteiras. Demais: só os próprios cargos (ids).
  const [allCategories, setAllCategories] = useState<Record<string, Category> | null>(null);
  const [allChannels, setAllChannels] = useState<Record<string, Channel> | null>(null);
  const [allChannelAccess, setAllChannelAccess] = useState<Record<string, AccessLevel>>({});
  const [allCategoryAccess, setAllCategoryAccess] = useState<Record<string, AccessLevel>>({});
  const [allCategoryRoles, setAllCategoryRoles] = useState<RoleLists | null>(null);
  const [allChannelRoles, setAllChannelRoles] = useState<RoleLists | null>(null);
  const [indexes, setIndexes] = useState<Partial<Indexes>>({});
  const [allRoles, setAllRoles] = useState<Record<string, CommunityRole>>({});
  const [allDefs, setAllDefs] = useState<Record<string, RoleDef>>({});
  const [allMemberRoles, setAllMemberRoles] = useState<Record<string, Flags> | null>(null);
  const [roleMembers, setRoleMembers] = useState<Record<string, Flags> | null>(null);
  const [ownRolesRead, setOwnRoles] = useState<Flags | null>(null);
  const [ownManagersRead, setOwnManagers] = useState<Record<string, ManagerPerms> | null>(null);
  const ownRoles = ownRolesRead || NOBODY;
  const ownManagers = ownManagersRead || NO_MANAGERS;
  const [allManagers, setAllManagers] = useState<Managers>({});
  const [allNicks, setAllNicks] = useState<Record<string, string>>({});
  const [approvedAll, setApprovedAll] = useState<Record<string, boolean>>({});

  useEffect(() => {
    const unsubs = [
      watchOne<CommunityRole>(`${server.root}/roles/${uid}`, (v) => setLevel(v || 'member')),
      watchAccessRev(server, setAccessRev),
      watchSystemIcons(server, setSystemIcons),
    ];
    return () => unsubs.forEach((u) => u());
  }, [server, uid]);

  useEffect(() => {
    if (level === undefined) return;
    const index = <K extends keyof Indexes>(key: K) =>
      watchIndex(server, key, (value) => setIndexes((old) => ({ ...old, [key]: value })));
    // Perfil e foto da própria conta. Os das outras pessoas são lidos um a um (usePeople), também pelo
    // proprietário: perfis, fotos e presença são das contas, não do servidor.
    const own = [
      watchOne<Profile>(accountPath(`profiles/${uid}`), (v) => setProfiles(v ? { [uid]: v } : {})),
      watchOne<string>(accountPath(`avatars/${uid}`), (v) => setAvatars(v ? { [uid]: v } : {})),
    ];
    const unsubs = owner
      ? [
          ...own,
          watchRoles(server, setAllRoles),
          watchRoleDefs(server, setAllDefs),
          watchMemberRoles(server, setAllMemberRoles),
          watchRoleMembers(server, setRoleMembers),
          watchManagers(server, setAllManagers),
          watchNicks(server, setAllNicks),
          watchApprovedMembers(server, setApprovedAll, () => setApprovedAll({})),
          watchAllCategories(server, setAllCategories),
          watchAllChannels(server, setAllChannels),
          watchCategoryAccess(server, setAllCategoryAccess),
          watchChannelAccess(server, setAllChannelAccess),
          watchCategoryRoles(server, setAllCategoryRoles),
          watchChannelRoles(server, setAllChannelRoles),
          index('categoryIds'),
          index('roleCategories'),
          index('categoryChannels'),
          index('roleChannels'),
        ]
      : [
          ...own,
          watchOne<Flags>(`${server.root}/memberRoles/${uid}`, (v) => setOwnRoles(v || {})),
          watchOne<Record<string, ManagerPerms>>(`${server.root}/managers/${uid}`, (v) => setOwnManagers(v || {})),
        ];
    return () => unsubs.forEach((u) => u());
  }, [server, uid, level, owner]);

  // Quem cuida da rede (TURN) é da plataforma, não do servidor: a dona do Nimbo lê a lista, os demais
  // só a própria marca.
  useEffect(
    () =>
      nimboOwner
        ? watchNetAdmins(setNetAdmins)
        : watchOne<true>(platformPath(`netAdmins/${uid}`), (v) => setNetAdmins(v ? { [uid]: true } : {})),
    [uid, nimboOwner],
  );

  // Proprietário: mantém o índice cargo → pessoas igual aos cargos de cada um.
  useEffect(() => {
    if (owner && allMemberRoles && roleMembers)
      void repairRoleMembers(server, allMemberRoles, roleMembers).catch(() => {});
  }, [server, owner, allMemberRoles, roleMembers]);
  // E os índices de categorias e canais iguais ao que existe. Só com tudo lido, e um instante depois da
  // última mudança: no meio de uma gravação em duas etapas os dados ainda não fecham.
  useEffect(() => {
    if (!owner || !allCategories || !allChannels || !allCategoryRoles || !allChannelRoles) return;
    const { categoryIds, roleCategories, categoryChannels, roleChannels } = indexes;
    if (!categoryIds || !roleCategories || !categoryChannels || !roleChannels) return;
    const timer = setTimeout(
      () =>
        void repairIndexes(server, allCategories, allChannels, allCategoryRoles, allChannelRoles, {
          categoryIds,
          roleCategories,
          categoryChannels,
          roleChannels,
        }).catch(() => {}),
      1500,
    );
    return () => clearTimeout(timer);
  }, [server, owner, allCategories, allChannels, allCategoryRoles, allChannelRoles, indexes]);

  const roles = useMemo(
    () => (owner ? allRoles : level ? { [uid]: level } : {}),
    [owner, allRoles, level, uid],
  );
  // Nomes, cores e colegas dos cargos: só o proprietário lê (regras do banco). Os demais sabem só os
  // próprios cargos (ids), que servem para a interface decidir o que mostrar, e nada disso aparece na tela.
  // Quem não é o proprietário lê, um a um: a lista de pessoas dos cargos que tem ou de que cuida (é a
  // barra de pessoas) e o nome e a cor só dos cargos de que cuida. O resto o servidor recusa.
  const managedIds = useMemo(() => (owner ? [] : Object.keys(ownManagers)), [owner, ownManagers]);
  const circleIds = useMemo(
    () => (owner ? [] : [...new Set([...Object.keys(ownRoles), ...managedIds])]),
    [owner, ownRoles, managedIds],
  );
  const circle = useWatchMany<Flags>(circleIds, (roleId) => `${server.root}/roleMembers/${roleId}`);
  const managedDefs = useWatchMany<RoleDef>(managedIds, (roleId) => `${server.root}/roleDefs/${roleId}`);
  const roleDefs = useMemo(() => {
    if (owner) return allDefs;
    const defs: Record<string, RoleDef> = {};
    for (const [roleId, def] of Object.entries(managedDefs)) if (def) defs[roleId] = def;
    return defs;
  }, [owner, allDefs, managedDefs]);
  const readableRoleMembers = useMemo(() => {
    if (owner) return roleMembers || {};
    const lists: Record<string, Flags> = {};
    for (const [roleId, members] of Object.entries(circle)) if (members) lists[roleId] = members;
    return lists;
  }, [owner, roleMembers, circle]);
  const memberRoles = useMemo(() => {
    if (owner) return allMemberRoles || {};
    // O que dá para saber dos outros: quem está nos cargos que esta conta lê.
    const known: Record<string, Flags> = {};
    for (const [roleId, members] of Object.entries(readableRoleMembers))
      for (const member of Object.keys(members)) (known[member] ??= {})[roleId] = true;
    if (Object.keys(ownRoles).length) known[uid] = ownRoles;
    return known;
  }, [owner, allMemberRoles, ownRoles, uid, readableRoleMembers]);
  const managers = useMemo<Managers>(
    () => (owner ? allManagers : Object.keys(ownManagers).length ? { [uid]: ownManagers } : {}),
    [owner, allManagers, ownManagers, uid],
  );
  const directory = useMemo(() => {
    if (owner) return Object.keys(approvedAll).filter((id) => approvedAll[id]);
    const ids = new Set<string>([uid]);
    for (const members of Object.values(readableRoleMembers)) for (const id of Object.keys(members)) ids.add(id);
    return [...ids];
  }, [owner, approvedAll, readableRoleMembers, uid]);

  // Quem não é o proprietário descobre categorias e canais pelos índices que consegue ler: a lista
  // aberta a todos, os índices dos cargos que tem (ou de que cuida) e, de cada categoria que enxerga, a
  // lista de canais dela. A categoria padrão e os canais do sistema não ficam em índice: o app pergunta
  // por eles direto. Só existe para a pessoa o que o servidor entregou.
  const others = level !== undefined && !owner && ownRolesRead !== null && ownManagersRead !== null && accessRev !== null;
  const again = JSON.stringify([level, Object.keys(ownRoles).sort(), [...managedIds].sort(), accessRev]);
  const openIndex = useServed<Record<string, number>>(others ? OPEN : NONE, () => `${server.root}/categoryIds`, again);
  const roleCategories = useServed<Flags>(others ? circleIds : NONE, (id) => `${server.root}/roleCategories/${id}`, again);
  const roleChannels = useServed<Flags>(others ? circleIds : NONE, (id) => `${server.root}/roleChannels/${id}`, again);
  const categoryKeys = useMemo(() => {
    if (!others) return NONE;
    const ids = new Set([DEFAULT_CATEGORY_ID, ...Object.keys(valueOf(openIndex.open) || {})]);
    for (const roleId of circleIds) for (const id of Object.keys(valueOf(roleCategories[roleId]) || {})) ids.add(id);
    return [...ids];
  }, [others, openIndex, roleCategories, circleIds]);
  const categoryItems = useServed<Category>(categoryKeys, (id) => `${server.root}/categories/${id}`, again);
  const servedCategories = useMemo(() => {
    const seen: Record<string, Category> = {};
    for (const id of categoryKeys) {
      const item = categoryItems[id];
      if (!item?.ok) continue;
      if (id === DEFAULT_CATEGORY_ID) seen[id] = DEFAULT_CATEGORIES[id];
      else if (item.value) seen[id] = item.value;
    }
    return seen;
  }, [categoryKeys, categoryItems]);
  const seenCategoryIds = useMemo(() => Object.keys(servedCategories), [servedCategories]);
  const categoryChannels = useServed<Flags>(seenCategoryIds, (id) => `${server.root}/categoryChannels/${id}`, again);
  const channelKeys = useMemo(() => {
    if (!others) return NONE;
    const ids = new Set(Object.keys(SYSTEM_CHANNELS));
    for (const id of seenCategoryIds) for (const channel of Object.keys(valueOf(categoryChannels[id]) || {})) ids.add(channel);
    for (const roleId of circleIds) for (const channel of Object.keys(valueOf(roleChannels[roleId]) || {})) ids.add(channel);
    return [...ids];
  }, [others, seenCategoryIds, categoryChannels, circleIds, roleChannels]);
  const channelItems = useServed<Channel>(channelKeys, (id) => `${server.root}/channels/${id}`, again);
  const servedChannels = useMemo(() => {
    const seen: Record<string, Channel> = {};
    for (const id of channelKeys) {
      const item = channelItems[id];
      if (!item?.ok) continue;
      if (id in SYSTEM_CHANNELS) seen[id] = SYSTEM_CHANNELS[id];
      else if (item.value) seen[id] = item.value;
    }
    return seen;
  }, [channelKeys, channelItems]);
  const seenChannelIds = useMemo(() => Object.keys(servedChannels), [servedChannels]);
  // Nível de cada lugar: só a equipe precisa (é o que aparece nas configurações do canal).
  const staffOnly = others && level === 'admin';
  const categoryLevels = useServed<AccessLevel>(staffOnly ? seenCategoryIds : NONE, (id) => `${server.root}/categoryAccess/${id}`, again);
  const channelLevels = useServed<AccessLevel>(staffOnly ? seenChannelIds : NONE, (id) => `${server.root}/channelAccess/${id}`, again);

  const categories = useMemo(
    () => withIcons(owner ? { ...DEFAULT_CATEGORIES, ...allCategories } : servedCategories, systemIcons),
    [owner, allCategories, servedCategories, systemIcons],
  );
  const channels = useMemo(
    () => withIcons(owner ? { ...SYSTEM_CHANNELS, ...allChannels } : servedChannels, systemIcons),
    [owner, allChannels, servedChannels, systemIcons],
  );
  const categoryAccess = useMemo(
    () => (owner ? allCategoryAccess : levelsOf(seenCategoryIds, categoryLevels)),
    [owner, allCategoryAccess, seenCategoryIds, categoryLevels],
  );
  const channelAccess = useMemo(
    () => (owner ? allChannelAccess : levelsOf(seenChannelIds, channelLevels)),
    [owner, allChannelAccess, seenChannelIds, channelLevels],
  );
  // Quais cargos veem cada lugar: só o proprietário lê as listas. Os demais sabem, pelos índices dos
  // próprios cargos, quais lugares são de cada um deles, e nada dos cargos que não têm.
  const categoryRoles = useMemo(
    () => (owner ? allCategoryRoles || {} : listsOf(circleIds, roleCategories)),
    [owner, allCategoryRoles, circleIds, roleCategories],
  );
  const channelRoles = useMemo(
    () => (owner ? allChannelRoles || {} : listsOf(circleIds, roleChannels)),
    [owner, allChannelRoles, circleIds, roleChannels],
  );

  // Pronto quando a primeira descoberta fechou: cada pedido teve resposta. Dali em diante fica pronto,
  // mesmo enquanto um canal novo ainda está sendo buscado.
  const settled =
    level !== undefined &&
    profiles !== null &&
    (owner
      ? allCategories !== null && allChannels !== null
      : others &&
        answered(OPEN, openIndex) &&
        answered(circleIds, roleCategories) &&
        answered(circleIds, roleChannels) &&
        answered(categoryKeys, categoryItems) &&
        answered(seenCategoryIds, categoryChannels) &&
        answered(channelKeys, channelItems));
  const [loaded, setLoaded] = useState(false);
  useEffect(() => {
    if (settled) setLoaded(true);
  }, [settled]);

  return useMemo(
    () => ({
      loaded,
      owner,
      channels,
      categories,
      channelAccess,
      categoryAccess,
      profiles: profiles || {},
      roles,
      roleDefs,
      avatars,
      netAdmins,
      memberRoles,
      categoryRoles,
      channelRoles,
      resolving: NOBODY,
      managers,
      nicks: allNicks,
      roleMembers: readableRoleMembers,
      directory,
      presenceOf: NO_PRESENCE,
    }),
    [
      loaded,
      owner,
      channels,
      categories,
      channelAccess,
      categoryAccess,
      profiles,
      roles,
      roleDefs,
      avatars,
      netAdmins,
      memberRoles,
      categoryRoles,
      channelRoles,
      managers,
      allNicks,
      readableRoleMembers,
      directory,
    ],
  );
}

const OPEN = ['open'];
// Níveis entregues pelo servidor, só dos lugares pedidos.
function levelsOf(ids: string[], served: Record<string, Served<AccessLevel>>) {
  const levels: Record<string, AccessLevel> = {};
  for (const id of ids) {
    const level = valueOf(served[id]);
    if (level) levels[id] = level;
  }
  return levels;
}
// Índices cargo → lugares, virados para lugar → cargos.
function listsOf(roleIds: string[], served: Record<string, Served<Flags>>) {
  const lists: RoleLists = {};
  for (const roleId of roleIds) for (const id of Object.keys(valueOf(served[roleId]) || {})) (lists[id] ??= []).push(roleId);
  return lists;
}

// Perfis e fotos de quem aparece nos canais visíveis, um pedido por pessoa. Fora o proprietário,
// ninguém consegue listar a comunidade: só dá para ler quem a pessoa já encontra num canal.
export function usePeople(server: Server, ids: string[], enabled: boolean) {
  const [profiles, setProfiles] = useState<Record<string, Profile | null>>({});
  const [avatars, setAvatars] = useState<Record<string, string>>({});
  const [nicks, setNicks] = useState<Record<string, string>>({});
  const [presence, setPresence] = useState<Record<string, Presence>>({});
  const subs = useRef(new Map<string, () => void>());
  const key = enabled ? [...new Set(ids)].sort().join('|') : '';
  useEffect(() => {
    const wanted = new Set(key ? key.split('|') : []);
    for (const [id, off] of [...subs.current]) {
      if (wanted.has(id)) continue;
      off();
      subs.current.delete(id);
    }
    for (const id of wanted) {
      if (subs.current.has(id)) continue;
      const offs = [
        watchOne<Profile>(accountPath(`profiles/${id}`), (v) => setProfiles((old) => ({ ...old, [id]: v }))),
        watchOne<string>(accountPath(`avatars/${id}`), (v) => setAvatars((old) => patch(old, id, v))),
        watchOne<string>(`${server.root}/nicks/${id}`, (v) => setNicks((old) => patch(old, id, v))),
        watchOne<Parameters<typeof toPresence>[0]>(accountPath(`presence/${id}`), (v) =>
          setPresence((old) => ({ ...old, [id]: toPresence(v) })),
        ),
      ];
      subs.current.set(id, () => offs.forEach((off) => off()));
    }
  }, [server, key]);
  useEffect(() => {
    const active = subs.current;
    return () => {
      active.forEach((off) => off());
      active.clear();
    };
  }, []);
  // Quem saiu dos canais deixa de ser acompanhado; o que ficou guardado dele não é mais mostrado.
  return useMemo(() => {
    const known: Record<string, Profile> = {};
    const photos: Record<string, string> = {};
    const resolving: Flags = {};
    const names: Record<string, string> = {};
    const online: Record<string, Presence> = {};
    for (const id of key ? key.split('|') : []) {
      const profile = profiles[id];
      if (profile) known[id] = profile;
      else if (profile === undefined) resolving[id] = true;
      if (avatars[id]) photos[id] = avatars[id];
      if (nicks[id]) names[id] = nicks[id];
      if (presence[id]) online[id] = presence[id];
    }
    return { profiles: known, avatars: photos, resolving, nicks: names, presence: online };
  }, [profiles, avatars, nicks, presence, key]);
}

// known: a lista de lives do canal já chegou do banco (antes disso, vazio não quer dizer "sem lives").
export type RoomPresence = { members: string[]; streams: Broadcasts; known?: boolean };

// Presença de cada canal visível na barra lateral. Escuta apenas members e streams (nunca a sala
// inteira, que incluiria a sinalização). Canais sem permissão são recusados pelas regras e ficam vazios.
export function useRoomsPresence(server: Server, channelIds: string[]) {
  const [presence, setPresence] = useState<Record<string, RoomPresence>>({});
  const key = [...channelIds].sort().join('|');
  useEffect(() => {
    const ids = key ? key.split('|') : [];
    const patch = (id: string, changes: Partial<RoomPresence>) =>
      setPresence((prev) => ({
        ...prev,
        [id]: { ...(prev[id] ?? { members: [], streams: {} }), ...changes },
      }));
    const unsubs = ids.flatMap((id) => [
      onValue(
        ref(db, `${server.rooms}/${id}/members`),
        (s) => patch(id, { members: Object.keys(s.val() || {}) }),
        () => patch(id, { members: [] }),
      ),
      onValue(
        ref(db, `${server.rooms}/${id}/streams`),
        (s) => patch(id, { streams: parseBroadcasts(s.val()), known: true }),
        // Leitura recusada (acesso retirado): se o canal voltar, o que estiver no ar não é novidade.
        () => patch(id, { streams: {}, known: false }),
      ),
    ]);
    return () => unsubs.forEach((u) => u());
  }, [server, key]);
  return presence;
}
