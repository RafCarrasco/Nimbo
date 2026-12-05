import {
  ArrowRightLeft,
  Ban,
  Bell,
  Eye,
  FolderPlus,
  Pencil,
  PhoneOff,
  Shield,
  Tag,
  Trash2,
  UserMinus,
  UserPen,
  UserRound,
  UserX,
} from 'lucide-react';
import { Avatar } from './Avatar';
import {
  assignRole,
  channelAllowed,
  isStaff,
  isSystemChannel,
  roleLabel,
  setMemberRole,
  sortChannels,
  DEFAULT_CATEGORY_ID,
  type CommunityRole,
} from '../community';
import type { CommunityData } from '../hooks/useCommunity';
import { BELL_LABEL } from '../lib/liveAlerts';
import type { Server } from '../lib/paths';
import type { MenuItem } from '../ui/ContextMenu';
import type { SettingsTarget } from './ChannelSettings';

// O que foi clicado com o botão direito.
export type MenuTarget =
  | { kind: 'member'; memberId: string; channelId?: string; live?: boolean }
  | { kind: 'channel'; id: string }
  | { kind: 'category'; id: string };

export type MenuActions = {
  watch: (channelId: string, memberId: string) => void;
  settings: (target: SettingsTarget) => void;
  createChannel: (categoryId: string) => void;
  removeSession: (channelId: string, memberId: string) => void;
  // A equipe tira alguém do canal em que a pessoa está, ou a leva para outro.
  disconnect: (channelId: string, memberId: string) => void;
  move: (channelId: string, memberId: string, to: string) => void;
  revoke: (memberId: string) => void;
  manageRoles: () => void;
  // Apelido dado pelo proprietário e banimento da comunidade.
  rename: (memberId: string) => void;
  ban: (memberId: string) => void;
  // Gerente de um cargo: tirar a pessoa do cargo, ou tirar e impedir a volta.
  kick: (memberId: string, roleId: string) => void;
  block: (memberId: string, roleId: string) => void;
  // Abre o cartão de perfil da pessoa onde o menu estava.
  profile?: (memberId: string) => void;
  // O sino da pessoa: avisar ou não das lives dela (lib/liveAlerts.ts).
  bell: { on: (memberId: string) => boolean; toggle: (memberId: string) => void };
  toast: { success: (text: string) => void; error: (e: unknown) => void };
};

// Itens do menu, montados a cada desenho com os dados atuais (marcar um cargo atualiza a caixa sem
// fechar o menu). Cargos só existem para o proprietário: para os demais, nada sobre eles aparece.
export function menuItems(
  server: Server,
  target: MenuTarget,
  uid: string,
  data: CommunityData,
  act: MenuActions,
): MenuItem[] {
  const owner = data.roles[uid] === 'owner';
  const staff = isStaff(data.roles[uid] || 'member');
  if (target.kind === 'member') return memberItems(server, target, uid, data, act, owner, staff);
  if (!staff) return [];
  if (target.kind === 'channel') {
    const channel = data.channels[target.id];
    if (!channel) return [];
    const fixed = isSystemChannel(target.id);
    return [
      { kind: 'label', label: channel.name },
      { label: 'Editar canal', icon: <Pencil size={15} />, onSelect: () => act.settings({ kind: 'channel', id: target.id }) },
      {
        label: 'Permissões',
        icon: <Shield size={15} />,
        onSelect: () => act.settings({ kind: 'channel', id: target.id, tab: 'permissions' }),
      },
      ...(fixed
        ? []
        : ([
            { kind: 'separator' },
            {
              label: 'Excluir canal',
              icon: <Trash2 size={15} />,
              danger: true,
              onSelect: () => act.settings({ kind: 'channel', id: target.id, tab: 'overview' }),
              hint: 'Abre as configurações do canal, com o botão de excluir',
            },
          ] as MenuItem[])),
    ];
  }
  const category = data.categories[target.id];
  if (!category) return [];
  return [
    { kind: 'label', label: category.name },
    { label: 'Editar categoria', icon: <Pencil size={15} />, onSelect: () => act.settings({ kind: 'category', id: target.id }) },
    { label: 'Criar canal', icon: <FolderPlus size={15} />, onSelect: () => act.createChannel(target.id) },
    {
      label: 'Permissões',
      icon: <Shield size={15} />,
      onSelect: () => act.settings({ kind: 'category', id: target.id, tab: 'permissions' }),
    },
    ...(target.id === DEFAULT_CATEGORY_ID
      ? []
      : ([
          { kind: 'separator' },
          {
            label: 'Excluir categoria',
            icon: <Trash2 size={15} />,
            danger: true,
            onSelect: () => act.settings({ kind: 'category', id: target.id }),
            hint: 'Abre as configurações da categoria, com o botão de excluir',
          },
        ] as MenuItem[])),
  ];
}

function memberItems(
  server: Server,
  target: Extract<MenuTarget, { kind: 'member' }>,
  uid: string,
  data: CommunityData,
  act: MenuActions,
  owner: boolean,
  staff: boolean,
): MenuItem[] {
  const { memberId, channelId, live } = target;
  const name = data.profiles[memberId]?.displayName;
  const level: CommunityRole | undefined = data.roles[memberId];
  const self = memberId === uid;
  // Cor do nome: só o proprietário vê. Os cargos aparecem como caixas de marcar logo abaixo (etiquetas no
  // cabeçalho mudariam a altura do menu a cada clique e o próximo clique cairia no cargo errado).
  const mine = owner ? Object.keys(data.memberRoles[memberId] || {}).filter((r) => data.roleDefs[r]) : [];
  const color = owner && mine.length ? data.roleDefs[mine[0]].color : undefined;
  const items: MenuItem[] = [
    {
      kind: 'custom',
      node: (
        <div className="menu-profile">
          <Avatar photo={data.avatars[memberId]} name={name || '?'} />
          <span className="menu-profile-text">
            <strong style={{ color }}>
              {name || 'Sessão sem perfil'}
              {self && <span className="muted"> (você)</span>}
            </strong>
            {level && <small className="muted">{roleLabel[level]}</small>}
          </span>
        </div>
      ),
    },
  ];
  const profile = act.profile;
  if (name && profile)
    items.push({ label: 'Ver perfil', icon: <UserRound size={15} />, onSelect: () => profile(memberId) });
  if (live && channelId && !self)
    items.push({ label: 'Assistir live', icon: <Eye size={15} />, onSelect: () => act.watch(channelId, memberId) });
  if (name && !self)
    items.push({
      label: BELL_LABEL,
      icon: <Bell size={15} />,
      checked: act.bell.on(memberId),
      hint: 'O sino desta pessoa: sem ele, as lives dela não geram aviso para você',
      onSelect: () => act.bell.toggle(memberId),
    });

  // A pessoa está num canal que a equipe enxerga: mover para outro canal ou desconectar. O proprietário
  // não recebe ordem (o banco recusa); o nível dele só o próprio proprietário conhece.
  if (staff && channelId && !self && name && level !== 'owner') {
    const others = sortChannels(Object.entries(data.channels)).filter(
      ([id, channel]) => id !== channelId && channel.enabled && channelAllowed(id, uid, data),
    );
    items.push({ kind: 'separator' });
    if (others.length) items.push({ kind: 'label', label: 'MOVER PARA' });
    for (const [id, channel] of others)
      items.push({
        label: channel.name,
        icon: <ArrowRightLeft size={15} />,
        onSelect: () => act.move(channelId, memberId, id),
      });
    items.push({
      label: 'Desconectar do canal',
      icon: <PhoneOff size={15} />,
      danger: true,
      onSelect: () => act.disconnect(channelId, memberId),
    });
  }

  const manageable = owner && !self && level !== 'owner' && Boolean(name);
  if (manageable) {
    const roles = Object.entries(data.roleDefs).sort((a, b) => a[1].createdAt - b[1].createdAt);
    items.push({ kind: 'separator' }, { kind: 'label', label: 'CARGOS' });
    if (roles.length === 0)
      items.push({ label: 'Criar o primeiro cargo', icon: <Tag size={15} />, onSelect: act.manageRoles });
    for (const [roleId, def] of roles) {
      const on = Boolean(data.memberRoles[memberId]?.[roleId]);
      items.push({
        label: def.name,
        color: def.color,
        checked: on,
        onSelect: () =>
          void setMemberRole(server, memberId, roleId, !on).then(
            () => act.toast.success(on ? `${def.name} removido de ${name}` : `${name} agora é ${def.name}`),
            act.toast.error,
          ),
      });
    }
    if (roles.length > 0)
      items.push({ label: 'Gerenciar cargos…', icon: <Tag size={15} />, onSelect: act.manageRoles });
    items.push({ kind: 'separator' }, { kind: 'label', label: 'NÍVEL' });
    for (const [value, label] of [
      ['member', 'Membro'],
      ['admin', 'Administrador'],
    ] as Array<[CommunityRole, string]>)
      items.push({
        label,
        checked: (level || 'member') === value,
        onSelect: () =>
          (level || 'member') !== value &&
          void assignRole(server, memberId, value).then(() => act.toast.success(`${name} agora é ${label.toLowerCase()}`), act.toast.error),
      });
    items.push(
      { kind: 'separator' },
      { label: 'Apelido…', icon: <UserPen size={15} />, onSelect: () => act.rename(memberId) },
      { kind: 'separator' },
      {
        label: 'Expulsar',
        icon: <UserX size={15} />,
        danger: true,
        hint: 'Tira o acesso; a pessoa pode pedir para entrar de novo',
        onSelect: () => act.revoke(memberId),
      },
      {
        label: 'Banir',
        icon: <Ban size={15} />,
        danger: true,
        hint: 'Tira o acesso e impede novos pedidos',
        onSelect: () => act.ban(memberId),
      },
    );
  }
  // Gerente de um cargo (sem ser o proprietário): cuida só das pessoas dos cargos dele.
  if (!owner && !self && name && level !== 'owner') {
    const mine = Object.entries(data.managers[uid] || {})
      .filter(([roleId, perms]) => perms.members && data.memberRoles[memberId]?.[roleId] && data.roleDefs[roleId])
      .map(([roleId]) => roleId);
    for (const roleId of mine) {
      const role = data.roleDefs[roleId];
      items.push(
        { kind: 'separator' },
        { kind: 'label', label: role.name.toUpperCase() },
        {
          label: `Tirar de ${role.name}`,
          icon: <UserMinus size={15} />,
          danger: true,
          onSelect: () => act.kick(memberId, roleId),
        },
        {
          label: `Bloquear em ${role.name}`,
          icon: <Ban size={15} />,
          danger: true,
          hint: 'Tira do grupo e impede a volta',
          onSelect: () => act.block(memberId, roleId),
        },
      );
    }
  }
  // Sessão sem perfil (abandonada): a equipe pode tirar do canal.
  if (staff && !name && channelId)
    items.push(
      { kind: 'separator' },
      {
        label: 'Remover sessão',
        icon: <UserMinus size={15} />,
        danger: true,
        onSelect: () => act.removeSession(channelId, memberId),
      },
    );
  return items;
}
