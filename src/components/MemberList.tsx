import { useEffect, useState } from 'react';
import { Crown, Radio, Shield, X } from 'lucide-react';
import { activeCustom, type CommunityRole, type CustomStatus } from '../community';
import { Avatar } from './Avatar';
import { StatusDot } from './StatusDot';

// Uma pessoa na barra da direita.
export type Person = {
  id: string;
  name: string;
  photo?: string;
  online: boolean;
  // Ausente ou não perturbe (só vale para quem está online).
  status?: 'idle' | 'dnd';
  // Só na própria linha: a conta está invisível (os outros a veem offline).
  invisible?: boolean;
  // Última vez online (0 = nunca visto), para quem está offline.
  seen: number;
  // Canal em que a pessoa está agora (só canais que quem olha enxerga) e se ela está ao vivo nele.
  // A barra e o cartão só mostram o canal de quem está online: quem está invisível aparece no canal
  // (para quem vê o canal) e continua offline aqui.
  channel?: string;
  channelId?: string;
  live?: boolean;
  // Cor do cargo: só o proprietário e quem cuida do cargo recebem.
  color?: string;
  // Status personalizado (frase e emoji), como está gravado: quem mostra confere o prazo.
  custom?: CustomStatus;
  // Nível da pessoa, quando quem olha o recebe (o proprietário vê o de todos; cada um, o seu).
  level?: CommunityRole;
};

const MINUTE = 60 * 1000;
// "há 5 min", "há 3 h", "há 2 dias": o bastante para saber se a pessoa anda por aqui.
export function ago(at: number, now = Date.now()) {
  if (!at) return '';
  const minutes = Math.max(1, Math.round((now - at) / MINUTE));
  if (minutes < 60) return `há ${minutes} min`;
  const hours = Math.round(minutes / 60);
  if (hours < 24) return `há ${hours} h`;
  const days = Math.round(hours / 24);
  return days === 1 ? 'há 1 dia' : `há ${days} dias`;
}

/** Ordem da barra: quem está ao vivo, quem está num canal, o resto dos online; depois os offline. Dentro de cada grupo, por nome. */
export function sortPeople(people: Person[]) {
  const rank = (p: Person) => (p.online ? (p.live ? 0 : p.channel ? 1 : 2) : 3);
  return [...people].sort((a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name, 'pt-BR'));
}

// Barra de pessoas, como a do Discord: quem está online e quem está offline, entre as pessoas que esta
// conta pode ver (os colegas dos cargos dela; o proprietário vê todos). Clicar abre o cartão da pessoa;
// o botão direito, o menu dela.
export function MemberList({
  uid,
  people,
  badges,
  onOpen,
  onMenu,
  onClose,
}: {
  uid: string;
  people: Person[];
  // Selo de proprietário e administrador ao lado do nome: só na lista de quem recebe os níveis.
  badges: boolean;
  onOpen: (person: Person, anchor: DOMRect) => void;
  onMenu: (event: React.MouseEvent, person: Person) => void;
  onClose: () => void;
}) {
  // "visto há 5 min" anda sozinho: sem isto o texto só mudava quando outra coisa redesenhava a barra.
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), MINUTE);
    return () => clearInterval(timer);
  }, []);
  const sorted = sortPeople(people);
  const online = sorted.filter((p) => p.online);
  const offline = sorted.filter((p) => !p.online);
  const row = (person: Person) => {
    // A frase só aparece para quem está online, como a marca de ausente.
    const custom = person.online ? activeCustom(person.custom, now) : undefined;
    const Badge = !badges ? null : person.level === 'owner' ? Crown : person.level === 'admin' ? Shield : null;
    return (
      <li key={person.id}>
        <button
          className={'person' + (person.online ? '' : ' off')}
          data-person={person.id}
          onClick={(event) => onOpen(person, event.currentTarget.getBoundingClientRect())}
          onContextMenu={(event) => onMenu(event, person)}
          title={person.name}
        >
          <span className="person-avatar">
            <Avatar photo={person.photo} name={person.name} small />
            <StatusDot online={person.online} status={person.status} />
          </span>
          <span className="person-text">
            <strong style={{ color: person.color }}>
              <span className="person-name">{person.name}</span>
              {person.id === uid && <span className="muted"> (você)</span>}
              {Badge && (
                <span
                  className={'person-badge level-' + person.level}
                  title={person.level === 'owner' ? 'Proprietário' : 'Administrador'}
                >
                  <Badge size={12} aria-hidden />
                </span>
              )}
            </strong>
            {person.online && person.channel ? (
              <small className={person.live ? 'person-live' : 'muted'}>
                {person.live && <Radio size={11} aria-hidden />}
                {person.live ? 'ao vivo em ' : 'em '}
                {person.channel}
              </small>
            ) : person.invisible ? (
              <small className="muted">invisível para os outros</small>
            ) : custom ? (
              <small className="muted person-custom" title={custom.text}>
                {custom.emoji && <span aria-hidden>{custom.emoji}</span>}
                <span>{custom.text}</span>
              </small>
            ) : person.online ? (
              person.status && <small className="muted">{person.status === 'idle' ? 'ausente' : 'não perturbe'}</small>
            ) : (
              person.seen > 0 && <small className="muted">visto {ago(person.seen, now)}</small>
            )}
          </span>
        </button>
      </li>
    );
  };
  return (
    <aside className="members" aria-label="Pessoas">
      <header className="members-head">
        <strong>Pessoas</strong>
        <button className="icon-button tiny members-close" aria-label="Fechar a lista de pessoas" onClick={onClose}>
          <X size={16} />
        </button>
      </header>
      <div className="members-scroll">
        {people.length <= 1 && (
          <p className="muted members-empty">
            Aqui aparecem as pessoas dos seus grupos, online e offline. Ainda não há mais ninguém.
          </p>
        )}
        {online.length > 0 && (
          <>
            <h2 className="members-title">ONLINE — {online.length}</h2>
            <ul>{online.map(row)}</ul>
          </>
        )}
        {offline.length > 0 && (
          <>
            <h2 className="members-title">OFFLINE — {offline.length}</h2>
            <ul>{offline.map(row)}</ul>
          </>
        )}
      </div>
    </aside>
  );
}
