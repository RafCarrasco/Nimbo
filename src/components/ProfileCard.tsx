import { useEffect, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from 'react';
import { Bell, BellOff, Check, Crown, Eye, LogOut, Moon, MoreHorizontal, Pencil, Radio, Shield, Smile, UserPen, X } from 'lucide-react';
import { STATUS_LABEL, roleLabel, type CommunityRole, type CustomStatus, type Status } from '../community';
import { autoIdleEnabled, IDLE_MINUTES, setAutoIdleEnabled } from '../hooks/useAutoIdle';
import { px } from '../lib/appearance';
import { BELL_LABEL } from '../lib/liveAlerts';
import { Avatar } from './Avatar';
import { ago, type Person } from './MemberList';
import { StatusDot } from './StatusDot';

const CHOICES: Array<{ id: Status; hint?: string }> = [
  { id: 'online' },
  { id: 'idle' },
  { id: 'dnd', hint: 'Sem os sons do Nimbo.' },
  { id: 'invisible', hint: 'Você aparece offline para todos. Num canal, só quem vê o canal vê você nele.' },
];

// Topo de um cartão de perfil (o da própria conta e o das outras pessoas): faixa com a cor que a pessoa
// escolheu, foto grande com a bolinha de status, nome e o status personalizado.
export function ProfileHead({
  name,
  photo,
  accent,
  online,
  status,
  you,
  sub,
  custom,
  badge,
}: {
  name: string;
  photo?: string;
  accent?: string;
  online: boolean;
  status?: string;
  you?: boolean;
  // Linha pequena embaixo do nome (onde a pessoa está, ou o nível dela).
  sub?: ReactNode;
  custom?: CustomStatus;
  // Selo ao lado da foto (proprietário, administrador).
  badge?: ReactNode;
}) {
  return (
    <>
      <div className="profile-banner" style={accent ? { background: accent } : undefined} />
      <div className="profile-head">
        <span className="profile-top">
          <span className="person-avatar">
            <Avatar photo={photo} name={name} />
            <StatusDot online={online} status={status} big />
          </span>
          {badge}
        </span>
        <strong>
          {name}
          {you && <span className="muted"> (você)</span>}
        </strong>
        {sub && <small className="muted">{sub}</small>}
        {custom && (
          <p className="profile-custom">
            {custom.emoji && (
              <span className="profile-emoji" aria-hidden>
                {custom.emoji}
              </span>
            )}
            {custom.text}
          </p>
        )}
      </div>
    </>
  );
}

// Selo de nível: só aparece para quem recebe o nível da pessoa (o proprietário, e cada um o seu).
export function LevelBadge({ level }: { level?: CommunityRole }) {
  if (level !== 'owner' && level !== 'admin') return null;
  const Icon = level === 'owner' ? Crown : Shield;
  return (
    <span className={'level-badge level-' + level}>
      <Icon size={12} aria-hidden />
      {roleLabel[level]}
    </span>
  );
}

// Cartão que abre ao clicar na própria foto, no rodapé da barra lateral (como o do Discord): quem é a
// conta, o status que ela mostra aos outros, editar o perfil e sair. Fecha com clique fora ou Esc.
export function ProfileCard({
  anchor,
  nickname,
  photo,
  accent,
  custom,
  roleLabel: level,
  status,
  onStatus,
  onCustom,
  onClearCustom,
  onProfile,
  onSignOut,
  onClose,
}: {
  // Botão que abre o cartão: clicar nele de novo não conta como "clique fora".
  anchor: RefObject<HTMLElement | null>;
  nickname: string;
  photo?: string;
  accent?: string;
  // Status personalizado em vigor.
  custom?: CustomStatus;
  roleLabel: string;
  status: Status;
  onStatus: (status: Status) => void;
  onCustom: () => void;
  onClearCustom: () => void;
  onProfile: () => void;
  onSignOut: () => void;
  onClose: () => void;
}) {
  const box = useRef<HTMLDivElement>(null);
  const [autoIdle, setAutoIdle] = useState(autoIdleEnabled);
  useEffect(() => {
    const away = (e: Event) => {
      const target = e.target as Node;
      if (!box.current?.contains(target) && !anchor.current?.contains(target)) onClose();
    };
    const key = (e: KeyboardEvent) => e.key === 'Escape' && onClose();
    document.addEventListener('mousedown', away, true);
    window.addEventListener('keydown', key);
    return () => {
      document.removeEventListener('mousedown', away, true);
      window.removeEventListener('keydown', key);
    };
  }, [anchor, onClose]);
  // O foco entra no cartão: dá para escolher o status só com o teclado.
  useEffect(() => {
    box.current?.querySelector<HTMLButtonElement>('[aria-checked="true"]')?.focus({ preventScroll: true });
  }, []);
  const move = (e: React.KeyboardEvent) => {
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    e.preventDefault();
    const buttons = [...(box.current?.querySelectorAll<HTMLButtonElement>('button') || [])];
    const at = buttons.indexOf(document.activeElement as HTMLButtonElement);
    const next = e.key === 'ArrowDown' ? (at + 1) % buttons.length : (at - 1 + buttons.length) % buttons.length;
    buttons[next]?.focus();
  };
  return (
    <div ref={box} className="profile-card" role="dialog" aria-label="Seu perfil e status" onKeyDown={move}>
      <ProfileHead
        name={nickname}
        photo={photo}
        accent={accent}
        online={status !== 'invisible'}
        status={status}
        sub={level}
        custom={custom}
      />
      <div className="profile-box">
        <div className="custom-row">
          <button
            className="menu-item"
            onClick={() => {
              onClose();
              onCustom();
            }}
          >
            <span className="menu-icon">
              <Smile size={15} />
            </span>
            <span className="menu-text">{custom ? 'Editar status personalizado' : 'Definir status personalizado'}</span>
          </button>
          {custom && (
            <button
              className="icon-button tiny"
              title="Limpar o status personalizado"
              aria-label="Limpar o status personalizado"
              onClick={onClearCustom}
            >
              <X size={14} />
            </button>
          )}
        </div>
        <button
          className="menu-item"
          onClick={() => {
            onClose();
            onProfile();
          }}
        >
          <span className="menu-icon">
            <Pencil size={15} />
          </span>
          <span className="menu-text">Editar perfil</span>
        </button>
        <div className="menu-separator" role="separator" />
        <div role="radiogroup" aria-label="Status">
          {CHOICES.map(({ id, hint }) => (
            <button
              key={id}
              role="radio"
              aria-checked={status === id}
              className="menu-item status-choice"
              onClick={() => onStatus(id)}
            >
              <span className="menu-icon">
                <StatusDot online={id !== 'invisible'} status={id} />
              </span>
              <span className="status-text">
                <span>{STATUS_LABEL[id]}</span>
                {hint && <small>{hint}</small>}
              </span>
              {status === id && <Check size={15} aria-hidden />}
            </button>
          ))}
        </div>
        <div className="menu-separator" role="separator" />
        <button
          role="menuitemcheckbox"
          aria-checked={autoIdle}
          className="menu-item status-choice"
          onClick={() => {
            setAutoIdleEnabled(!autoIdle);
            setAutoIdle(!autoIdle);
          }}
        >
          <span className="menu-icon">
            <Moon size={15} />
          </span>
          <span className="status-text">
            <span>Ausente automático</span>
            <small>Depois de {IDLE_MINUTES} min sem mexer no Nimbo.</small>
          </span>
          <span className={'menu-check' + (autoIdle ? ' on' : '')}>{autoIdle && <Check size={13} />}</span>
        </button>
      </div>
      <div className="profile-box">
        <button
          className="menu-item danger"
          onClick={() => {
            onClose();
            onSignOut();
          }}
        >
          <span className="menu-icon">
            <LogOut size={15} />
          </span>
          <span className="menu-text">Sair da conta</span>
        </button>
      </div>
    </div>
  );
}

// Onde o cartão de uma pessoa abre: o retângulo do que foi clicado (a linha dela na barra de pessoas).
export type CardAnchor = { left: number; right: number; top: number; bottom: number };

// Data de entrada por extenso. Perfis sem data de verdade (antigos, de teste) ficam sem a linha.
const since = (at: number) =>
  at > 1e12 ? new Date(at).toLocaleDateString('pt-BR', { day: 'numeric', month: 'long', year: 'numeric' }) : '';

// Cartão de outra pessoa (ou o próprio, visto como os outros veem): abre ao clicar nela na barra de
// pessoas ou por "Ver perfil" no menu. Mostra só o que quem olha já recebe do banco: cargos e nível
// aparecem apenas para quem pode vê-los. Fecha com clique fora, Esc ou ao redimensionar a janela.
export function PersonCard({
  anchor,
  person,
  accent,
  about,
  createdAt,
  level,
  roles,
  you,
  bell,
  onBell,
  onWatch,
  onNick,
  onMore,
  onEdit,
  onClose,
}: {
  anchor: CardAnchor;
  person: Person;
  accent?: string;
  about?: string;
  createdAt: number;
  level?: CommunityRole;
  roles: Array<{ id: string; name: string; color: string }>;
  you: boolean;
  // O sino da pessoa (avisar das lives dela) e a troca dele; no próprio cartão não há sino.
  bell: boolean;
  onBell?: () => void;
  // Ações: cada uma só vem quando faz sentido para quem está olhando.
  onWatch?: () => void;
  onNick?: () => void;
  onMore?: (at: { x: number; y: number }) => void;
  onEdit?: () => void;
  onClose: () => void;
}) {
  const box = useRef<HTMLDivElement>(null);
  const [place, setPlace] = useState({ left: 0, top: 0, ready: false });
  // Ao lado de onde clicou, do lado que tiver espaço (a barra de pessoas fica na direita); em tela
  // estreita, no meio. Recalcula a cada desenho: o cartão cresce quando o perfil termina de chegar.
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const { width, height } = el.getBoundingClientRect();
    let left = anchor.left - width - 10;
    if (left < 8) left = anchor.right + 10;
    if (left + width > innerWidth - 8) left = Math.max(8, (innerWidth - width) / 2);
    const top = Math.max(8, Math.min(anchor.top - 24, innerHeight - height - 8));
    setPlace((old) => (old.ready && old.left === left && old.top === top ? old : { left, top, ready: true }));
  });
  useEffect(() => {
    const away = (e: Event) => {
      const target = e.target as Element;
      // Clicar em outra pessoa troca o cartão (e na mesma, fecha): quem trata é a própria linha.
      if (!box.current?.contains(target) && !target.closest?.('[data-person]')) onClose();
    };
    const key = (e: KeyboardEvent) => e.key === 'Escape' && onClose();
    document.addEventListener('mousedown', away, true);
    window.addEventListener('keydown', key);
    window.addEventListener('resize', onClose);
    return () => {
      document.removeEventListener('mousedown', away, true);
      window.removeEventListener('keydown', key);
      window.removeEventListener('resize', onClose);
    };
  }, [onClose]);
  useEffect(() => {
    (box.current?.querySelector<HTMLButtonElement>('button') || box.current)?.focus({ preventScroll: true });
  }, [person.id]);

  const where = person.online && person.channel ? (
    <span className={person.live ? 'person-live' : undefined}>
      {person.live && <Radio size={11} aria-hidden />}
      {person.live ? 'ao vivo em ' : 'em '}
      {person.channel}
    </span>
  ) : person.invisible ? (
    'invisível para os outros'
  ) : person.online ? (
    STATUS_LABEL[person.status || 'online']
  ) : person.seen > 0 ? (
    `visto ${ago(person.seen)}`
  ) : (
    'Offline'
  );
  const joined = since(createdAt);
  return (
    <div
      ref={box}
      className="profile-card person-card"
      role="dialog"
      aria-label={'Perfil de ' + person.name}
      tabIndex={-1}
      style={{ left: px(place.left), top: px(place.top), visibility: place.ready ? 'visible' : 'hidden' }}
    >
      <ProfileHead
        name={person.name}
        photo={person.photo}
        accent={accent}
        online={person.online}
        status={person.status}
        you={you}
        sub={where}
        custom={person.custom}
        badge={<LevelBadge level={level} />}
      />
      {(about || joined || roles.length > 0) && (
        <div className="profile-box profile-info">
          {about && (
            <>
              <h3>SOBRE MIM</h3>
              <p className="profile-about">{about}</p>
            </>
          )}
          {joined && (
            <>
              <h3>MEMBRO DESDE</h3>
              <p>{joined}</p>
            </>
          )}
          {roles.length > 0 && (
            <>
              <h3>CARGOS</h3>
              <div className="role-chips">
                {roles.map((role) => (
                  <span key={role.id} className="role-chip on" style={{ '--role': role.color } as React.CSSProperties}>
                    <span className="role-dot" />
                    {role.name}
                  </span>
                ))}
              </div>
            </>
          )}
        </div>
      )}
      {(onWatch || onBell || onNick || onMore || onEdit) && (
        <div className="profile-box">
          {onWatch && (
            <button className="menu-item" onClick={onWatch}>
              <span className="menu-icon">
                <Eye size={15} />
              </span>
              <span className="menu-text">Assistir live</span>
            </button>
          )}
          {onBell && (
            <button role="menuitemcheckbox" aria-checked={bell} className="menu-item status-choice" onClick={onBell}>
              <span className="menu-icon">{bell ? <Bell size={15} /> : <BellOff size={15} />}</span>
              <span className="status-text">
                <span>{BELL_LABEL}</span>
                <small>
                  {bell
                    ? 'Você é avisado quando esta pessoa começa uma live na categoria em que você está conectado.'
                    : 'Sino desligado: as lives desta pessoa não geram aviso para você.'}
                </small>
              </span>
              <span className={'menu-check' + (bell ? ' on' : '')}>{bell && <Check size={13} />}</span>
            </button>
          )}
          {onEdit && (
            <button className="menu-item" onClick={onEdit}>
              <span className="menu-icon">
                <Pencil size={15} />
              </span>
              <span className="menu-text">Editar perfil</span>
            </button>
          )}
          {onNick && (
            <button className="menu-item" onClick={onNick}>
              <span className="menu-icon">
                <UserPen size={15} />
              </span>
              <span className="menu-text">Apelido…</span>
            </button>
          )}
          {onMore && (
            <button
              className="menu-item"
              onClick={(e) => {
                const rect = e.currentTarget.getBoundingClientRect();
                onMore({ x: rect.left, y: rect.bottom + 4 });
              }}
            >
              <span className="menu-icon">
                <MoreHorizontal size={15} />
              </span>
              <span className="menu-text">Mais opções…</span>
            </button>
          )}
        </div>
      )}
    </div>
  );
}
