import { useEffect, useRef, type RefObject } from 'react';
import { Check, LogOut, Pencil } from 'lucide-react';
import { STATUS_LABEL, type Status } from '../community';
import { Avatar } from './Avatar';
import { StatusDot } from './StatusDot';

const CHOICES: Array<{ id: Status; hint?: string }> = [
  { id: 'online' },
  { id: 'idle' },
  { id: 'dnd', hint: 'Sem os sons do Nimbo.' },
  { id: 'invisible', hint: 'Você aparece offline para todos.' },
];

// Cartão que abre ao clicar na própria foto, no rodapé da barra lateral (como o do Discord): quem é a
// conta, o status que ela mostra aos outros, editar o perfil e sair. Fecha com clique fora ou Esc.
export function ProfileCard({
  anchor,
  nickname,
  photo,
  roleLabel,
  status,
  onStatus,
  onProfile,
  onSignOut,
  onClose,
}: {
  // Botão que abre o cartão: clicar nele de novo não conta como "clique fora".
  anchor: RefObject<HTMLElement | null>;
  nickname: string;
  photo?: string;
  roleLabel: string;
  status: Status;
  onStatus: (status: Status) => void;
  onProfile: () => void;
  onSignOut: () => void;
  onClose: () => void;
}) {
  const box = useRef<HTMLDivElement>(null);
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
      <div className="profile-banner" />
      <div className="profile-head">
        <span className="person-avatar">
          <Avatar photo={photo} name={nickname} />
          <StatusDot online={status !== 'invisible'} status={status} big />
        </span>
        <strong>{nickname}</strong>
        <small className="muted">{roleLabel}</small>
      </div>
      <div className="profile-box">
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
