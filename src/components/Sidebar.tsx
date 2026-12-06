import { useEffect, useRef, useState } from 'react';
import {
  ChevronDown,
  ChevronRight,
  Lock,
  MonitorPlay,
  PhoneOff,
  Plus,
  Radio,
  Settings,
  Trash2,
  Video,
} from 'lucide-react';
import { Avatar } from './Avatar';
import { ServerIcon, ServerRail } from './ServerRail';
import {
  categoryAllowed,
  channelAllowed,
  channelSlot,
  isStaff,
  isSystemChannel,
  loadPreviews,
  sortCategories,
  sortChannels,
  DEFAULT_CATEGORY_ID,
  type AccessLevel,
  type Slot,
} from '../community';
import { useAccount } from '../hooks/useAccount';
import { useServer } from '../hooks/useServer';
import { MAIN_SERVER } from '../lib/paths';
import { px, uiZoom } from '../lib/appearance';
import { validPreview } from '../live/preview';
import type { CommunityData, RoomPresence } from '../hooks/useCommunity';
import type { SettingsTarget } from './ChannelSettings';
import type { MenuTarget } from './Menus';

// Categorias recolhidas, por servidor (a comunidade do Nimbo ficou com a chave que já existia).
const collapseKey = (serverId: string) => (serverId === MAIN_SERVER ? 'nimbo.collapsed' : `nimbo.collapsed.${serverId}`);

/** Onde um canal ou uma categoria foi solto: os vizinhos (sem ele), na ordem, e a posição entre eles. */
export type Placement =
  | { kind: 'channel'; id: string; categoryId: string; others: Slot[]; index: number }
  | { kind: 'category'; id: string; others: Slot[]; index: number };
type Drag = { kind: 'channel' | 'category'; id: string; name: string };
type Drop = { categoryId: string; others: Slot[]; index: number; top: number; left: number; width: number };

// Prévia da live ao lado da barra, enquanto o mouse está em cima de quem transmite (como no Discord).
// A foto é lida do banco só nessa hora.
function LivePeek({ channelId, memberId, name, anchor }: { channelId: string; memberId: string; name: string; anchor: DOMRect }) {
  const server = useServer();
  const [images, setImages] = useState<string[] | null>(null);
  useEffect(() => {
    let alive = true;
    void loadPreviews(server, channelId, memberId).then((kinds) => {
      if (alive) setImages(['screen', 'camera'].map((kind) => kinds[kind]).filter(validPreview));
    });
    return () => {
      alive = false;
    };
  }, [channelId, memberId]);
  if (!images?.length) return null;
  return (
    <div
      className="live-peek"
      style={{
        left: px(anchor.right + 10),
        top: px(Math.max(8, Math.min(anchor.top - 8, innerHeight - 190 * uiZoom() * images.length))),
      }}
    >
      {images.map((src) => (
        <img key={src.slice(-24)} src={src} alt="" />
      ))}
      <small>{name} · clique para assistir</small>
    </div>
  );
}

/**
 * A conta está num canal de um servidor que não é o que está na tela (`here`; vazio no Início): a faixa
 * leva de volta para lá, ou desconecta.
 */
export function CallStrip({ here }: { here: string }) {
  const account = useAccount();
  const away = account.call && account.call.server !== here ? account.call : null;
  if (!away) return null;
  const name = account.servers.find((s) => s.id === away.server)?.name || '';
  return (
    <div className="call-away">
      <button className="call-back" title="Voltar para o canal" onClick={() => account.open(away.server)}>
        <span className={'connection ' + (away.onAir ? 'live' : 'ok')}>
          <Radio size={16} />
        </span>
        <span className="connection-text">
          <strong>{away.onAir ? 'Ao vivo' : 'Conectado'}</strong>
          <small>{[away.name, name].filter(Boolean).join(' · ')}</small>
        </span>
      </button>
      <button className="icon-button danger" title="Sair do canal" aria-label="Sair do canal" onClick={() => void account.quit()}>
        <PhoneOff size={16} />
      </button>
    </div>
  );
}

export function Sidebar({
  uid,
  data,
  presence,
  room,
  disabled,
  adminOpen,
  onJoin,
  onWatch,
  onOpenAdmin,
  onSettings,
  onMenu,
  onCreateChannel,
  onRemoveSession,
  onPlace,
  footer,
}: {
  uid: string;
  data: CommunityData;
  presence: Record<string, RoomPresence>;
  room: string;
  disabled: boolean;
  adminOpen: boolean;
  onJoin: (channelId: string) => void;
  onWatch: (channelId: string, memberId: string) => void;
  onOpenAdmin: () => void;
  onSettings: (target: SettingsTarget) => void;
  // Botão direito numa pessoa, canal ou categoria.
  onMenu: (event: React.MouseEvent, target: MenuTarget) => void;
  onCreateChannel: (categoryId: string) => void;
  onRemoveSession: (channelId: string, memberId: string) => void;
  // A equipe arrastou um canal ou uma categoria para outro lugar.
  onPlace: (placement: Placement) => void;
  footer: React.ReactNode;
}) {
  const server = useServer();
  const account = useAccount();
  const here = account.servers.find((s) => s.id === server.id);
  const role = data.roles[uid] || 'member';
  const staff = isStaff(role);
  const owner = role === 'owner';
  const [collapsed, setCollapsed] = useState<Record<string, boolean>>(() => {
    try {
      return JSON.parse(localStorage.getItem(collapseKey(server.id)) || '{}');
    } catch {
      return {};
    }
  });
  // Quem está com o mouse em cima (e ao vivo), para mostrar a prévia depois de um instante.
  const [peek, setPeek] = useState<{ channelId: string; memberId: string; name: string; anchor: DOMRect } | null>(null);
  const peekTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const hover = (target: typeof peek) => {
    clearTimeout(peekTimer.current);
    if (!target) setPeek(null);
    else peekTimer.current = setTimeout(() => setPeek(target), 350);
  };
  useEffect(() => () => clearTimeout(peekTimer.current), []);
  const toggle = (id: string) =>
    setCollapsed((old) => {
      const next = { ...old, [id]: !old[id] };
      try {
        localStorage.setItem(collapseKey(server.id), JSON.stringify(next));
      } catch {
        // Preferência apenas local.
      }
      return next;
    });

  const categories = sortCategories(Object.entries(data.categories));

  // Arrastar para reordenar (só a equipe, só com o mouse). É feito com eventos de ponteiro, e não com o
  // arrastar e soltar do navegador, que a janela do app no Windows pode tomar para si.
  const [drag, setDrag] = useState<Drag | null>(null);
  const [drop, setDrop] = useState<Drop | null>(null);
  const list = useRef<HTMLDivElement>(null);
  const ghost = useRef<HTMLDivElement | null>(null);
  const pointer = useRef({ x: 0, y: 0 });
  const follow = () => {
    if (ghost.current)
      ghost.current.style.transform = `translate(${px(pointer.current.x + 14)}px, ${px(pointer.current.y + 12)}px)`;
  };
  // O que está na barra neste desenho: categorias e, de cada uma, os canais que dá para arrastar.
  const layout = useRef<{ categories: Slot[]; channels: Record<string, Slot[]> }>({ categories: [], channels: {} });
  layout.current = { categories: [], channels: {} };
  const stopDrag = useRef<() => void>(() => {});
  useEffect(() => () => stopDrag.current(), []);
  const place = useRef(onPlace);
  place.current = onPlace;

  // Onde o item cairia se fosse solto com o ponteiro nesta altura. null: lugar nenhum, ou o mesmo lugar.
  const locate = (item: Drag, y: number): Drop | null => {
    const root = list.current;
    if (!root) return null;
    const frame = root.getBoundingClientRect();
    const line = (top: number) =>
      top < frame.top || top > frame.bottom
        ? null
        : { top, left: frame.left + 8 * uiZoom(), width: frame.width - 16 * uiZoom() };
    // O meio da linha do nome: quem está no canal (a lista embaixo dele) não conta.
    const middle = (el: Element) => {
      const box = (el.querySelector('.channel-row, .category-row') || el).getBoundingClientRect();
      return (box.top + box.bottom) / 2;
    };
    const before = (all: Slot[]) => all.findIndex(([id]) => id === item.id);
    if (item.kind === 'category') {
      const others = layout.current.categories.filter(([id]) => id !== item.id);
      const rows = [...root.querySelectorAll<HTMLElement>('[data-sortable-category]')].filter(
        (el) => el.dataset.sortableCategory !== item.id,
      );
      if (rows.length !== others.length || !rows.length) return null;
      const index = rows.filter((el) => middle(el) < y).length;
      if (index === before(layout.current.categories)) return null;
      const at = line(
        index < rows.length ? rows[index].getBoundingClientRect().top - 6 : rows[rows.length - 1].getBoundingClientRect().bottom + 6,
      );
      return at && { categoryId: '', others, index, ...at };
    }
    // Canal: a categoria debaixo do ponteiro (ou a mais perto) e, nela, entre quais canais.
    let home: HTMLElement | undefined;
    let nearest = Infinity;
    for (const el of root.querySelectorAll<HTMLElement>('[data-category]')) {
      const box = el.getBoundingClientRect();
      const distance = y < box.top ? box.top - y : y > box.bottom ? y - box.bottom : 0;
      if (distance < nearest) [home, nearest] = [el, distance];
    }
    const categoryId = home?.dataset.category;
    const all = categoryId ? layout.current.channels[categoryId] : undefined;
    if (!home || !categoryId || !all) return null;
    const others = all.filter(([id]) => id !== item.id);
    const rows = [...home.querySelectorAll<HTMLElement>('[data-sortable]')].filter((el) => el.dataset.sortable !== item.id);
    // Categoria recolhida: os canais não estão na tela, e o que cai nela vai para o fim.
    const index = rows.length === others.length ? rows.filter((el) => middle(el) < y).length : others.length;
    if (others.length !== all.length && index === before(all)) return null;
    const at = line(
      index < rows.length
        ? rows[index].getBoundingClientRect().top - 1
        : (rows[rows.length - 1] || home).getBoundingClientRect().bottom + 1,
    );
    return at && { categoryId, others, index, ...at };
  };

  const startDrag = (event: React.PointerEvent, item: Drag) => {
    if (event.button !== 0 || event.pointerType !== 'mouse') return;
    if ((event.target as HTMLElement).closest('.row-actions')) return;
    stopDrag.current();
    const from = { x: event.clientX, y: event.clientY };
    let active = false;
    let cancelled = false;
    let target: Drop | null = null;
    const move = (e: PointerEvent) => {
      if (cancelled) return;
      if (!active) {
        // Só vira arrasto depois de sair do lugar: um clique comum continua sendo clique.
        if (Math.hypot(e.clientX - from.x, e.clientY - from.y) < 6) return;
        active = true;
        hover(null);
        setDrag(item);
        document.body.classList.add('dragging-place');
      }
      const root = list.current;
      if (root) {
        const frame = root.getBoundingClientRect();
        if (e.clientY < frame.top + 28) root.scrollTop -= 14;
        else if (e.clientY > frame.bottom - 28) root.scrollTop += 14;
      }
      pointer.current = { x: e.clientX, y: e.clientY };
      follow();
      target = locate(item, e.clientY);
      setDrop((old) =>
        old?.categoryId === target?.categoryId && old?.index === target?.index && old?.top === target?.top ? old : target,
      );
    };
    const clear = () => {
      document.body.classList.remove('dragging-place');
      setDrag(null);
      setDrop(null);
    };
    const stop = () => {
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
      window.removeEventListener('pointercancel', stop);
      window.removeEventListener('keydown', key, true);
      stopDrag.current = () => {};
      clear();
    };
    const up = () => {
      stop();
      if (!active) return;
      // O clique que o navegador manda ao soltar não é para entrar no canal nem recolher a categoria.
      const swallow = (e: MouseEvent) => {
        e.stopPropagation();
        e.preventDefault();
      };
      window.addEventListener('click', swallow, { capture: true, once: true });
      setTimeout(() => window.removeEventListener('click', swallow, { capture: true }), 100);
      if (cancelled || !target) return;
      const { categoryId, others, index } = target;
      place.current(item.kind === 'channel' ? { kind: 'channel', id: item.id, categoryId, others, index } : { kind: 'category', id: item.id, others, index });
    };
    const key = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || !active) return;
      e.stopPropagation();
      cancelled = true;
      clear();
    };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
    window.addEventListener('pointercancel', stop);
    window.addEventListener('keydown', key, true);
    stopDrag.current = stop;
  };
  // Texto do cadeado. O proprietário vê todos os cargos; os demais só conhecem o nome dos que têm.
  const restrictedLabel = (level?: AccessLevel, roleIds?: string[]) => {
    if (!owner) return '';
    const names = (roleIds || []).map((r) => data.roleDefs[r]?.name || (owner ? 'removido' : '')).filter(Boolean);
    return [
      level === 'owner' ? 'Somente proprietário' : level === 'admin' ? 'Somente administradores' : '',
      names.length ? 'Cargos: ' + names.join(', ') : roleIds?.length ? 'Restrito por cargo' : '',
    ]
      .filter(Boolean)
      .join(' · ');
  };
  // Cor do primeiro cargo da pessoa, como no Discord.
  const colorOf = (memberId: string) => {
    if (!owner) return undefined;
    const first = Object.keys(data.memberRoles[memberId] || {}).find((r) => data.roleDefs[r]);
    return first ? data.roleDefs[first].color : undefined;
  };

  return (
    <nav className="sidebar" aria-label="Comunidade">
      <ServerRail uid={uid} />
      <div className="sidebar-main">
      <header className="sidebar-head">
        {here && (here.icon || here.id !== MAIN_SERVER) ? (
          <ServerIcon id={here.id} name={here.name} icon={here.icon} />
        ) : (
          <img className="brand-mark" src="/nimbo-icon-128.png" alt="" />
        )}
        <strong title={here?.name}>{here?.name || 'Nimbo'}</strong>
        {(staff || data.netAdmins[uid] || Object.keys(data.managers[uid] || {}).length > 0) && (
          <button
            className={'icon-button' + (adminOpen ? ' on' : '')}
            aria-label="Gerenciar comunidade"
            title="Gerenciar comunidade"
            onClick={onOpenAdmin}
          >
            <Settings size={18} />
          </button>
        )}
      </header>
      <div className="channel-list" ref={list}>
        {categories.map(([categoryId, category]) => {
          const channels = sortChannels(
            Object.entries(data.channels).filter(
              ([, c]) => c.enabled && (c.categoryId || DEFAULT_CATEGORY_ID) === categoryId,
            ),
          );
          // Só o proprietário vê o que está trancado para ele mesmo. Administrador vê a categoria
          // vazia (para criar canais nela), desde que tenha acesso a ela.
          const visibleChannels = channels.filter(([id]) => owner || channelAllowed(id, uid, data));
          if (!owner && (!categoryAllowed(categoryId, uid, data) || (!staff && !visibleChannels.length)))
            return null;
          const isCollapsed = collapsed[categoryId];
          // A equipe arrasta o que pode editar: os canais a que tem acesso (menos os que vêm com o Nimbo)
          // e as categorias (menos a padrão, que fica sempre em cima).
          const movable = staff && categoryId !== DEFAULT_CATEGORY_ID;
          if (movable) layout.current.categories.push([categoryId, category.order]);
          const sortable = (id: string) => staff && !isSystemChannel(id) && channelAllowed(id, uid, data);
          layout.current.channels[categoryId] = visibleChannels
            .filter(([id]) => sortable(id))
            .map(([id, channel]) => [id, channelSlot(channel)]);
          const categoryRestriction = restrictedLabel(
            data.categoryAccess[categoryId],
            data.categoryRoles[categoryId],
          );
          return (
            <div
              className={'category' + (drag?.kind === 'category' && drag.id === categoryId ? ' dragging' : '')}
              key={categoryId}
              data-category={categoryId}
              data-sortable-category={movable ? categoryId : undefined}
            >
              <div
                className="category-row"
                onContextMenu={(e) => staff && onMenu(e, { kind: 'category', id: categoryId })}
                onPointerDown={(e) => movable && startDrag(e, { kind: 'category', id: categoryId, name: category.name })}
              >
                <button
                  className="category-toggle"
                  aria-expanded={!isCollapsed}
                  onClick={() => toggle(categoryId)}
                >
                  {isCollapsed ? <ChevronRight size={14} /> : <ChevronDown size={14} />}
                  {category.icon && <span className="place-emoji">{category.icon}</span>}
                  <span>{category.name}</span>
                  {categoryRestriction && <Lock size={11} aria-label={categoryRestriction} />}
                </button>
                {staff && (
                  <span className="row-actions">
                    <button
                      className="icon-button tiny"
                      title={'Criar canal em ' + category.name}
                      aria-label={'Criar canal em ' + category.name}
                      onClick={() => onCreateChannel(categoryId)}
                    >
                      <Plus size={14} />
                    </button>
                    <button
                      className="icon-button tiny"
                      title={'Editar categoria ' + category.name}
                      aria-label={'Editar categoria ' + category.name}
                      onClick={() => onSettings({ kind: 'category', id: categoryId })}
                    >
                      <Settings size={13} />
                    </button>
                  </span>
                )}
              </div>
              {!isCollapsed &&
                visibleChannels.map(([id, channel]) => {
                  const allowed = channelAllowed(id, uid, data);
                  const here = (allowed && presence[id]) || { members: [], streams: {} };
                  const streams = here.streams;
                  // Sem perfil: sessão abandonada, que só a equipe vê (para remover). Enquanto o
                  // perfil ainda está sendo buscado, a pessoa não aparece como abandonada.
                  const members = here.members.filter(
                    (m) => m === uid || data.profiles[m] || (staff && !data.resolving[m]),
                  );
                  const liveCount = members.filter((m) => streams[m]).length;
                  const restriction = restrictedLabel(data.channelAccess[id], data.channelRoles[id]);
                  return (
                    <div
                      className={'channel' + (drag?.kind === 'channel' && drag.id === id ? ' dragging' : '')}
                      key={id}
                      data-sortable={sortable(id) ? id : undefined}
                    >
                      <div
                        className={
                          'channel-row' + (room === id ? ' active' : '') + (allowed ? '' : ' locked')
                        }
                        onContextMenu={(e) => staff && onMenu(e, { kind: 'channel', id })}
                        onPointerDown={(e) => sortable(id) && startDrag(e, { kind: 'channel', id, name: channel.name })}
                      >
                        <button
                          className="channel-button"
                          disabled={disabled || !allowed}
                          title={allowed ? 'Entrar em ' + channel.name : 'Você não tem acesso a este canal'}
                          onClick={() => onJoin(id)}
                        >
                          {!allowed ? (
                            <Lock size={15} />
                          ) : channel.icon ? (
                            <span className="place-emoji">{channel.icon}</span>
                          ) : (
                            <MonitorPlay size={16} />
                          )}
                          <span className="channel-name">{channel.name}</span>
                          {restriction && allowed && (
                            <Lock size={11} aria-label={restriction} className="muted" />
                          )}
                          {liveCount > 0 && (
                            <span className="live-count" title={`${liveCount} ao vivo`}>
                              <Radio size={11} />
                              {liveCount}
                            </span>
                          )}
                        </button>
                        {staff && (
                          <button
                            className="icon-button tiny row-actions"
                            title={'Editar canal ' + channel.name}
                            aria-label={'Editar canal ' + channel.name}
                            onClick={() => onSettings({ kind: 'channel', id })}
                          >
                            <Settings size={13} />
                          </button>
                        )}
                      </div>
                      {members.length > 0 && (
                        <ul className="participants">
                          {members.map((memberId) => {
                            const profileName = data.profiles[memberId]?.displayName;
                            const name =
                              memberId === uid && profileName ? profileName + ' (você)' : profileName;
                            const kinds = streams[memberId] || {};
                            const stream = Boolean(kinds.screen || kinds.camera);
                            return (
                              <li
                                key={memberId}
                                onContextMenu={(e) => {
                                  hover(null);
                                  onMenu(e, { kind: 'member', memberId, channelId: id, live: stream && allowed });
                                }}
                              >
                                <button
                                  className={'participant' + (stream ? ' is-live' : '')}
                                  disabled={!stream || !allowed}
                                  title={stream ? 'Assistir' : undefined}
                                  onClick={() => {
                                    hover(null);
                                    onWatch(id, memberId);
                                  }}
                                  onMouseEnter={(e) =>
                                    stream &&
                                    allowed &&
                                    hover({
                                      channelId: id,
                                      memberId,
                                      name: profileName || 'Participante',
                                      anchor: e.currentTarget.getBoundingClientRect(),
                                    })
                                  }
                                  onMouseLeave={() => hover(null)}
                                >
                                  <Avatar photo={data.avatars[memberId]} name={name} small />
                                  <span className="participant-name" style={{ color: colorOf(memberId) }}>
                                    {name || 'Sessão sem perfil'}
                                  </span>
                                  {stream && (
                                    <span className="live-pill">
                                      {kinds.screen && <Radio size={10} />}
                                      {kinds.camera && <Video size={10} />}
                                      AO VIVO
                                    </span>
                                  )}
                                </button>
                                {staff && !name && (
                                  <button
                                    className="icon-button tiny"
                                    title="Remover sessão abandonada"
                                    aria-label="Remover sessão abandonada"
                                    onClick={() => onRemoveSession(id, memberId)}
                                  >
                                    <Trash2 size={12} />
                                  </button>
                                )}
                              </li>
                            );
                          })}
                        </ul>
                      )}
                    </div>
                  );
                })}
            </div>
          );
        })}
      </div>
      <CallStrip here={server.id} />
      {footer}
      </div>
      {peek && !drag && <LivePeek {...peek} />}
      {drop && <div className="drop-line" style={{ top: px(drop.top), left: px(drop.left), width: px(drop.width) }} />}
      {drag && (
        <div
          className="drag-ghost"
          ref={(el) => {
            ghost.current = el;
            follow();
          }}
        >
          {drag.name}
        </div>
      )}
    </nav>
  );
}
