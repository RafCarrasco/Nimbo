import { useEffect, useState } from 'react';
import {
  Check,
  FolderPlus,
  ImageOff,
  LoaderCircle,
  Pencil,
  Plus,
  Settings,
  Tag,
  Trash2,
  UserX,
  X,
} from 'lucide-react';
import { Avatar } from './Avatar';
import { NetworkSettings } from './NetworkSettings';
import { PlatformAdmin } from './PlatformAdmin';
import { ServerAdmin } from './ServerAdmin';
import {
  approveMember,
  assignRole,
  setMemberRole,
  createCategory,
  deleteCategory,
  deleteChannel,
  editChannel,
  moveChannel,
  isSystemChannel,
  rejectRequest,
  renameCategory,
  revokeMember,
  setAvatar,
  roleLabel,
  isStaff,
  visibleChannelNames,
  unbanMember,
  watchApprovedMembers,
  watchBanned,
  watchRequests,
  DEFAULT_CATEGORY_ID,
  type AccessRequest,
  type Ban,
  type CommunityRole,
  sortCategories,
  sortChannels,
} from '../community';
import { useAccount } from '../hooks/useAccount';
import { useServer } from '../hooks/useServer';
import { setCreator, watchCreators } from '../servers';
import { usePeople, type CommunityData } from '../hooks/useCommunity';
import type { SettingsTarget } from './ChannelSettings';
import { RoleEditor } from './RoleEditor';
import { GroupAdmin, InviteBox } from './GroupAdmin';
import { useDialogs } from '../ui/Modal';
import { useToast } from '../ui/Toast';

export type AdminTab = 'members' | 'requests' | 'roles' | 'channels' | 'network' | 'group' | 'server' | 'platform';
type Tab = AdminTab;
const nameRule = (v: string) =>
  v.trim().length < 2 || v.trim().length > 32 ? 'Use de 2 a 32 caracteres.' : '';

export function AdminPanel({
  uid,
  data,
  onClose,
  onSettings,
  onMemberMenu,
  onCreateChannel,
  initialTab,
}: {
  uid: string;
  data: CommunityData;
  onClose: () => void;
  onSettings: (target: SettingsTarget) => void;
  // Menu da pessoa (o mesmo do botão direito na barra lateral).
  onMemberMenu: (event: React.MouseEvent, memberId: string) => void;
  onCreateChannel: (categoryId: string) => void;
  initialTab?: Tab;
}) {
  const server = useServer();
  const owner = data.roles[uid] === 'owner';
  const staff = isStaff(data.roles[uid] || 'member');
  // A rede (TURN) e quem pode criar servidores são do Nimbo inteiro: quem decide é a dona do Nimbo, não
  // o dono de cada servidor.
  const { nimboOwner } = useAccount();
  const network = nimboOwner || Boolean(data.netAdmins[uid]);
  const [creators, setCreators] = useState<Record<string, true>>({});
  useEffect(() => {
    if (nimboOwner) return watchCreators(setCreators);
  }, [nimboOwner]);
  // Quem cuida de algum cargo sem ser o proprietário: vê só o painel dos grupos dele.
  const managed = owner ? [] : Object.keys(data.managers[uid] || {}).filter((roleId) => data.roleDefs[roleId]);
  const manager = managed.length > 0;
  const [tab, setTab] = useState<Tab>(
    initialTab ?? (owner ? 'requests' : manager ? 'group' : staff ? 'channels' : 'network'),
  );
  const [requests, setRequests] = useState<Record<string, AccessRequest>>({});
  const [approved, setApproved] = useState<Record<string, boolean>>({});
  const [banned, setBanned] = useState<Record<string, Ban>>({});
  const [busy, setBusy] = useState('');
  // Grupos marcados em cada solicitação, para aprovar a pessoa já dentro deles.
  const [picked, setPicked] = useState<Record<string, Record<string, true>>>({});
  const toast = useToast();
  const dialogs = useDialogs();

  useEffect(() => {
    if (!owner) return;
    const offs = [
      watchRequests(server, setRequests, toast.error),
      watchApprovedMembers(server, setApproved, toast.error),
      watchBanned(server, setBanned),
    ];
    return () => offs.forEach((off) => off());
  }, [server, owner, toast]);
  // Nome e foto de quem foi banido: a tela só acompanha as pessoas aprovadas e as que estão nos canais.
  const outsiders = usePeople(server, Object.keys(banned), owner);

  const run = async (key: string, action: () => Promise<unknown>, success: string) => {
    setBusy(key);
    try {
      await action();
      toast.success(success);
    } catch (e) {
      toast.error(e);
    } finally {
      setBusy('');
    }
  };

  // Quem ainda não entrou, e quem já é membro mas pediu, por convite, um grupo que ainda não tem.
  const pending = Object.entries(requests).filter(
    ([id, request]) => !approved[id] || Boolean(request.roleId && !data.memberRoles[id]?.[request.roleId]),
  );
  // Só quem está aprovado: quem teve o acesso revogado sai da lista (o nome e a foto ficam guardados).
  const memberIds = Object.keys(approved).filter((id) => approved[id]);
  const tabs: Array<[Tab, string, number?]> = [
    ...(manager ? ([['group', managed.length > 1 ? 'Meus grupos' : 'Meu grupo']] as Array<[Tab, string]>) : []),
    ...(owner ? ([['requests', 'Solicitações', pending.length]] as Array<[Tab, string, number]>) : []),
    ...(owner ? ([['members', 'Membros']] as Array<[Tab, string]>) : []),
    ...(owner ? ([['roles', 'Cargos']] as Array<[Tab, string]>) : []),
    ...(staff ? ([['channels', 'Canais']] as Array<[Tab, string]>) : []),
    ...(network ? ([['network', 'Rede']] as Array<[Tab, string]>) : []),
    ...(owner ? ([['server', 'Servidor']] as Array<[Tab, string]>) : []),
    ...(nimboOwner ? ([['platform', 'Nimbo']] as Array<[Tab, string]>) : []),
  ];
  const roleEntries = Object.entries(data.roleDefs).sort((a, b) => a[1].createdAt - b[1].createdAt);
  const nameOfMember = (id: string) =>
    data.profiles[id]?.displayName || requests[id]?.email || 'Ainda sem nickname';
  const sortedMembers = [...memberIds].sort((a, b) => nameOfMember(a).localeCompare(nameOfMember(b)));
  return (
    <section className="admin">
      <header className="admin-head">
        <div>
          <span className="kicker">ADMINISTRAÇÃO</span>
          <h1>Gerenciar comunidade</h1>
        </div>
        <button className="icon-button" aria-label="Fechar administração" onClick={onClose}>
          <X size={20} />
        </button>
      </header>
      <div className="tabs" role="tablist">
        {tabs.map(([id, label, count]) => (
          <button
            key={id}
            role="tab"
            aria-selected={tab === id}
            className={tab === id ? 'on' : ''}
            onClick={() => setTab(id)}
          >
            {label}
            {count ? <span className="badge">{count}</span> : null}
          </button>
        ))}
      </div>

      {tab === 'group' && manager && <GroupAdmin uid={uid} data={data} onMemberMenu={onMemberMenu} />}

      {tab === 'requests' && (
        <div className="admin-list">
          {owner && <InviteBox uid={uid} />}
          {pending.length === 0 && <p className="empty muted">Nenhuma solicitação pendente.</p>}
          {pending.length > 0 && roleEntries.length > 0 && (
            <p className="muted admin-note">
              Marque os grupos antes de aprovar: a pessoa já entra vendo os canais deles. Sem nenhum marcado,
              ela vê só os canais abertos a todos.
            </p>
          )}
          {pending.map(([id, request]) => {
            // Quem veio por convite já chega com o cargo do convite marcado (dá para desmarcar).
            const marks = picked[id] ?? (request.roleId && data.roleDefs[request.roleId] ? { [request.roleId]: true as const } : {});
            const chosen = roleEntries.filter(([roleId]) => marks[roleId]);
            return (
            <div className="admin-row" key={id}>
              <span className="avatar">{(request.name || request.email).slice(0, 1).toUpperCase()}</span>
              <div className="admin-row-text">
                <strong>{request.name || request.email}</strong>
                <small className="muted">
                  {request.name ? request.email + ' · ' : ''}
                  Pediu acesso em {new Date(request.createdAt).toLocaleString('pt-BR')}
                  {request.roleId && data.roleDefs[request.roleId]
                    ? ` · pelo convite de ${data.roleDefs[request.roleId].name}`
                    : ''}
                </small>
                {roleEntries.length > 0 && (
                  <div className="role-chips">
                    {roleEntries.map(([roleId, def]) => {
                      const on = Boolean(marks[roleId]);
                      return (
                        <button
                          key={roleId}
                          className={'role-chip' + (on ? ' on' : '')}
                          style={{ '--role': def.color } as React.CSSProperties}
                          disabled={busy !== ''}
                          aria-pressed={on}
                          title={on ? 'Não entrar neste grupo' : 'Entrar já neste grupo'}
                          onClick={() =>
                            setPicked((old) => {
                              const mine = { ...marks };
                              if (on) delete mine[roleId];
                              else mine[roleId] = true;
                              return { ...old, [id]: mine };
                            })
                          }
                        >
                          <span className="role-dot" />
                          {def.name}
                        </button>
                      );
                    })}
                  </div>
                )}
              </div>
              <button
                className="button ghost"
                disabled={busy !== ''}
                onClick={() => void run('reject:' + id, () => rejectRequest(server, id, request.roleId), 'Solicitação recusada')}
              >
                Recusar
              </button>
              <button
                className="button primary"
                disabled={busy !== ''}
                onClick={() =>
                  void run(
                    'approve:' + id,
                    () =>
                      approveMember(
                        server,
                        id,
                        chosen.map(([roleId]) => roleId),
                        request.roleId,
                      ),
                    chosen.length
                      ? 'Acesso liberado em ' + chosen.map(([, def]) => def.name).join(', ')
                      : 'Acesso liberado',
                  )
                }
              >
                {busy === 'approve:' + id ? <LoaderCircle size={16} className="spin" /> : <Check size={16} />}
                Aprovar
              </button>
            </div>
            );
          })}
        </div>
      )}

      {tab === 'members' && owner && (
        <div className="admin-list">
          <p className="muted admin-note">
            Só você vê tudo. <strong>Administrador</strong> cria e organiza os canais que enxerga, mas não entra
            em grupo do qual não faz parte. Quem vê o quê é decidido pelos <strong>cargos</strong>: clique num
            cargo abaixo do nome para dar ou tirar.
          </p>
          {roleEntries.length === 0 && (
            <button className="button ghost align-start" onClick={() => setTab('roles')}>
              <Tag size={16} /> Criar o primeiro cargo (grupo)
            </button>
          )}
          {sortedMembers.map((id) => {
            const role: CommunityRole = data.roles[id] || 'member';
            const name = nameOfMember(id);
            const sees = visibleChannelNames(id, data);
            return (
              <div className="admin-row" key={id} onContextMenu={(e) => onMemberMenu(e, id)}>
                <Avatar photo={data.avatars[id]} name={name} />
                <div className="admin-row-text">
                  <strong>
                    {name}
                    {id === uid && <span className="muted"> (você)</span>}
                  </strong>
                  <small className="muted">{roleLabel[role]}</small>
                  <small className="muted sees" title={sees.join(', ')}>
                    {role === 'owner'
                      ? 'Vê tudo'
                      : sees.length
                        ? 'Vê: ' + sees.join(', ')
                        : 'Não vê nenhum canal'}
                  </small>
                  {roleEntries.length > 0 && role !== 'owner' && (
                    <div className="role-chips">
                      {roleEntries.map(([roleId, def]) => {
                          const on = Boolean(data.memberRoles[id]?.[roleId]);
                          return (
                            <button
                              key={roleId}
                              className={'role-chip' + (on ? ' on' : '')}
                              style={{ '--role': def.color } as React.CSSProperties}
                              disabled={busy !== ''}
                              aria-pressed={on}
                              title={on ? 'Tirar cargo' : 'Dar cargo'}
                              onClick={() =>
                                void run(
                                  'mrole:' + id,
                                  () => setMemberRole(server, id, roleId, !on),
                                  on ? `${def.name} removido de ${name}` : `${name} agora é ${def.name}`,
                                )
                              }
                            >
                              <span className="role-dot" />
                              {def.name}
                            </button>
                          );
                        })}
                    </div>
                  )}
                </div>
                {id !== uid && (
                  <>
                    <select
                      aria-label={'Nível de ' + name}
                      title="Nível de administração"
                      value={role}
                      disabled={busy !== ''}
                      onChange={(e) =>
                        void run(
                          'role:' + id,
                          () => assignRole(server, id, e.target.value as CommunityRole),
                          'Nível atualizado',
                        )
                      }
                    >
                      <option value="member">Membro</option>
                      <option value="admin">Administrador</option>
                    </select>
                    <button
                      className="icon-button danger"
                      title="Revogar acesso"
                      aria-label={'Revogar acesso de ' + name}
                      disabled={busy !== ''}
                      onClick={async () => {
                        const ok = await dialogs.confirm({
                          title: 'Revogar acesso?',
                          message: `${name} sai da comunidade imediatamente, perde o nível e os cargos e precisará de uma nova aprovação.`,
                          confirmLabel: 'Revogar',
                          danger: true,
                        });
                        if (ok)
                          await run(
                            'revoke:' + id,
                            () => revokeMember(server, id, data.memberRoles[id]),
                            'Acesso revogado',
                          );
                      }}
                    >
                      <UserX size={16} />
                    </button>
                  </>
                )}
                {nimboOwner && id !== uid && (
                  <label className="creator-toggle" title="Deixa esta pessoa criar até 3 servidores próprios">
                    <input
                      type="checkbox"
                      checked={Boolean(creators[id])}
                      disabled={busy !== ''}
                      onChange={(e) =>
                        void run(
                          'creator:' + id,
                          () => setCreator(id, e.target.checked),
                          e.target.checked ? `${name} pode criar servidores` : `${name} não pode mais criar servidores`,
                        )
                      }
                    />
                    Cria servidores
                  </label>
                )}
                {nimboOwner && id !== uid && data.avatars[id] && (
                  <button
                    className="icon-button"
                    title="Remover foto"
                    aria-label={'Remover a foto de ' + name}
                    disabled={busy !== ''}
                    onClick={() => void run('photo:' + id, () => setAvatar(id, null), 'Foto removida')}
                  >
                    <ImageOff size={16} />
                  </button>
                )}
              </div>
            );
          })}
        </div>
      )}

      {tab === 'members' && owner && Object.keys(banned).length > 0 && (
        <div className="admin-list">
          <span className="option-label">BANIDOS ({Object.keys(banned).length})</span>
          <p className="muted admin-note">Quem está aqui não consegue pedir para entrar. Desbanir só devolve o direito de pedir.</p>
          {Object.entries(banned).map(([id, ban]) => {
            const name = (data.profiles[id] || outsiders.profiles[id])?.displayName || ban.name || 'Pessoa';
            return (
              <div className="admin-row" key={id}>
                <Avatar photo={data.avatars[id] || outsiders.avatars[id]} name={name} />
                <div className="admin-row-text">
                  <strong>{name}</strong>
                  <small className="muted">Banido em {new Date(ban.at).toLocaleString('pt-BR')}</small>
                </div>
                <button
                  className="button ghost"
                  disabled={busy !== ''}
                  onClick={() => void run('unban:' + id, () => unbanMember(server, id), `${name} pode pedir para entrar de novo`)}
                >
                  Desbanir
                </button>
              </div>
            );
          })}
        </div>
      )}

      {tab === 'network' && network && <NetworkSettings uid={uid} owner={nimboOwner} data={data} />}

      {tab === 'server' && owner && <ServerAdmin uid={uid} />}

      {tab === 'platform' && nimboOwner && <PlatformAdmin uid={uid} />}

      {tab === 'roles' && owner && (
        <RoleEditor
          uid={uid}
          data={data}
          members={sortedMembers.filter((id) => (data.roles[id] || 'member') !== 'owner')}
          nameOf={nameOfMember}
        />
      )}

      {tab === 'channels' && staff && (
        <div className="admin-list">
          <button
            className="button ghost align-start"
            onClick={async () => {
              const name = await dialogs.prompt({
                title: 'Nova categoria',
                label: 'Nome',
                validate: nameRule,
                confirmLabel: 'Criar',
              });
              // Quem não é o proprietário cria a categoria já dentro de um grupo de que cuida.
              if (name) await run('cat', () => createCategory(server, uid, name, owner ? [] : managed.slice(0, 1)), 'Categoria criada');
            }}
            disabled={!owner && !manager}
            title={!owner && !manager ? 'Só quem cuida de um grupo cria categorias' : undefined}
          >
            <FolderPlus size={16} /> Nova categoria{!owner && manager ? ` em ${data.roleDefs[managed[0]].name}` : ''}
          </button>
          {sortCategories(Object.entries(data.categories)).map(([categoryId, category]) => {
              const channels = sortChannels(
                Object.entries(data.channels).filter(([, c]) => (c.categoryId || DEFAULT_CATEGORY_ID) === categoryId),
              );
              // Quem enxerga a categoria: os cargos marcados nela, ou todo mundo que foi aprovado.
              const seenBy = (data.categoryRoles[categoryId] || []).map((r) => data.roleDefs[r]?.name).filter(Boolean);
              const hasRoles = Object.keys(data.roleDefs).length > 0;
              return (
                <div className="admin-group" key={categoryId}>
                  <div className="admin-group-head">
                    <span className="admin-group-title">
                      <strong>{category.name}</strong>
                      {seenBy.length > 0 ? (
                        <small className="scope-tag">só {seenBy.join(', ')}</small>
                      ) : (
                        hasRoles &&
                        !(data.categoryRoles[categoryId] || []).length && (
                          <small
                            className="scope-tag warn"
                            title="Qualquer pessoa aprovada vê esta categoria, de qualquer grupo. Para fechar, abra Cargos → Acesso."
                          >
                            aberta a todos
                          </small>
                        )
                      )}
                    </span>
                    <span className="row-actions visible">
                      <button
                        className="icon-button tiny"
                        title="Novo canal"
                        aria-label="Novo canal"
                        onClick={() => onCreateChannel(categoryId)}
                      >
                        <Plus size={14} />
                      </button>
                      <button
                        className="icon-button tiny"
                        title="Permissões"
                        aria-label={'Permissões de ' + category.name}
                        onClick={() => onSettings({ kind: 'category', id: categoryId })}
                      >
                        <Settings size={14} />
                      </button>
                      {categoryId !== DEFAULT_CATEGORY_ID && (
                        <>
                          <button
                            className="icon-button tiny"
                            title="Renomear"
                            aria-label={'Renomear ' + category.name}
                            onClick={async () => {
                              const name = await dialogs.prompt({
                                title: 'Renomear categoria',
                                label: 'Nome',
                                initial: category.name,
                                validate: nameRule,
                              });
                              if (name)
                                await run(
                                  'rcat',
                                  () => renameCategory(server, categoryId, name),
                                  'Categoria atualizada',
                                );
                            }}
                          >
                            <Pencil size={14} />
                          </button>
                          <button
                            className="icon-button tiny danger"
                            title={channels.length ? 'Mova ou exclua os canais antes' : 'Excluir'}
                            aria-label={'Excluir ' + category.name}
                            disabled={channels.length > 0}
                            onClick={async () => {
                              const ok = await dialogs.confirm({
                                title: 'Excluir categoria?',
                                message: category.name,
                                confirmLabel: 'Excluir',
                                danger: true,
                              });
                              if (ok)
                                await run(
                                  'dcat',
                                  () => deleteCategory(server, categoryId, data.categoryRoles[categoryId]),
                                  'Categoria excluída',
                                );
                            }}
                          >
                            <Trash2 size={14} />
                          </button>
                        </>
                      )}
                    </span>
                  </div>
                  {channels.length === 0 && <p className="empty muted">Sem canais.</p>}
                  {channels.map(([id, channel]) => (
                    <div className="admin-row" key={id}>
                      <div className="admin-row-text">
                        <strong>{channel.name}</strong>
                        {!channel.enabled && <small className="muted">Desativado</small>}
                      </div>
                      {!isSystemChannel(id) && (
                        <select
                          aria-label={'Categoria de ' + channel.name}
                          value={channel.categoryId || DEFAULT_CATEGORY_ID}
                          onChange={(e) =>
                            void run(
                              'move',
                              () =>
                                moveChannel(
                                  server,
                                  id,
                                  channel.categoryId || DEFAULT_CATEGORY_ID,
                                  e.target.value,
                                  Boolean(data.channelRoles[id]?.length),
                                ),
                              'Canal movido',
                            )
                          }
                        >
                          {Object.entries(data.categories).map(([cid, cat]) => (
                            <option key={cid} value={cid}>
                              {cat.name}
                            </option>
                          ))}
                        </select>
                      )}
                      <button
                        className="icon-button tiny"
                        title="Permissões"
                        aria-label={'Permissões de ' + channel.name}
                        onClick={() => onSettings({ kind: 'channel', id })}
                      >
                        <Settings size={14} />
                      </button>
                      {!isSystemChannel(id) && (
                        <>
                          <button
                            className="icon-button tiny"
                            title="Renomear"
                            aria-label={'Renomear ' + channel.name}
                            onClick={async () => {
                              const name = await dialogs.prompt({
                                title: 'Renomear canal',
                                label: 'Nome',
                                initial: channel.name,
                                validate: nameRule,
                              });
                              if (name) await run('rch', () => editChannel(server, id, { name }), 'Canal atualizado');
                            }}
                          >
                            <Pencil size={14} />
                          </button>
                          <button
                            className="icon-button tiny danger"
                            title="Excluir"
                            aria-label={'Excluir ' + channel.name}
                            onClick={async () => {
                              const ok = await dialogs.confirm({
                                title: 'Excluir canal?',
                                message: `${channel.name} some para todos. Quem estiver nele será desconectado.`,
                                confirmLabel: 'Excluir',
                                danger: true,
                              });
                              if (ok)
                                await run(
                                  'dch',
                                  () => deleteChannel(server, id, channel.categoryId || DEFAULT_CATEGORY_ID, data.channelRoles[id]),
                                  'Canal excluído',
                                );
                            }}
                          >
                            <Trash2 size={14} />
                          </button>
                        </>
                      )}
                    </div>
                  ))}
                </div>
              );
            })}
        </div>
      )}
    </section>
  );
}
