import { useEffect, useMemo, useState } from 'react';
import { Check, Clock, LogOut, ShieldCheck, Undo2, UserCheck, Users, X } from 'lucide-react';
import { Avatar } from './Avatar';
import { NicknameScreen } from './AuthScreens';
import { ServerRail } from './ServerRail';
import { CallStrip } from './Sidebar';
import { StatusDot } from './StatusDot';
import { parseInvite, saveProfile, type Invite } from '../community';
import { useAccount, type OwnPresence } from '../hooks/useAccount';
import { usePeople } from '../hooks/useCommunity';
import { useServer } from '../hooks/useServer';
import {
  approveNimbo,
  refuseNimbo,
  setNimboAdmin,
  unrefuseNimbo,
  watchNimboAdmins,
  watchNimboMembers,
} from '../nimbo';
import { signOutAccount } from '../session';
import { useToast } from '../ui/Toast';

const STATUS_TEXT = { idle: 'Ausente', dnd: 'Não perturbe' } as const;

/**
 * Início: a tela de fora dos servidores. Mostra as pessoas do Nimbo e, para os administradores do Nimbo,
 * quem está pedindo para entrar. É onde cai quem foi aprovado e ainda não está em nenhum servidor.
 */
export function Home({ uid, own, onInvite }: { uid: string; own: OwnPresence; onInvite: (invite: Invite) => void }) {
  const account = useAccount();
  const server = useServer();
  const toast = useToast();
  const [tab, setTab] = useState<'people' | 'requests'>('people');
  const [members, setMembers] = useState<Record<string, true> | null>(null);
  const [admins, setAdmins] = useState<Record<string, true>>({});
  const [busy, setBusy] = useState('');
  const [link, setLink] = useState('');
  const [linkError, setLinkError] = useState('');
  useEffect(() => watchNimboMembers(setMembers), []);
  useEffect(() => (account.nimboOwner ? watchNimboAdmins(setAdmins) : setAdmins({})), [account.nimboOwner]);
  const ids = useMemo(() => [...new Set([uid, ...Object.keys(members || {})])], [uid, members]);
  const people = usePeople(server, ids, true);
  const nameOf = (id: string) => people.profiles[id]?.displayName || '';
  const sorted = useMemo(
    () =>
      ids
        .filter((id) => people.profiles[id])
        .sort(
          (a, b) =>
            Number(Boolean(people.presence[b]?.online)) - Number(Boolean(people.presence[a]?.online)) ||
            (people.profiles[a]?.displayName || '').localeCompare(people.profiles[b]?.displayName || ''),
        ),
    [ids, people],
  );
  const online = sorted.filter((id) => people.presence[id]?.online).length;
  const requests = Object.entries(account.requests).sort((a, b) => a[1].createdAt - b[1].createdAt);
  const waiting = requests.filter(([id]) => !account.refusals[id]);
  const turnedDown = requests.filter(([id]) => account.refusals[id]);
  const showRequests = account.nimboAdmin && tab === 'requests';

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
  const signOut = () => {
    own.stop();
    void account.quit(true).then(() => signOutAccount());
  };

  // Aprovada agora: antes de aparecer para os outros, escolhe o nome.
  if (!people.resolving[uid] && !people.profiles[uid])
    return (
      <NicknameScreen
        onSave={async (name) => {
          await saveProfile(uid, name);
        }}
      />
    );

  return (
    <div className="app">
      <nav className="sidebar" aria-label="Início">
        <ServerRail uid={uid} />
        <div className="sidebar-main">
          <header className="sidebar-head">
            <img className="brand-mark" src="/nimbo-icon-128.png" alt="" />
            <strong>Início</strong>
          </header>
          <div className="home-nav">
            <button className={'home-nav-item' + (!showRequests ? ' active' : '')} onClick={() => setTab('people')}>
              <Users size={17} /> Pessoas
            </button>
            {account.nimboAdmin && (
              <button className={'home-nav-item' + (showRequests ? ' active' : '')} onClick={() => setTab('requests')}>
                <UserCheck size={17} /> Pedidos de entrada
                {waiting.length > 0 && <span className="count-badge">{waiting.length}</span>}
              </button>
            )}
          </div>
          <CallStrip here="" />
          <footer className="user-panel home-user">
            <span className="person-avatar">
              <Avatar photo={people.avatars[uid]} name={nameOf(uid) || '?'} small />
            </span>
            <strong>{nameOf(uid)}</strong>
            <button className="icon-button" title="Sair da conta" aria-label="Sair da conta" onClick={signOut}>
              <LogOut size={16} />
            </button>
          </footer>
        </div>
      </nav>
      <main className="content">
        <div className="home-page">
          {showRequests ? (
            <div className="admin-list">
              <span className="option-label">AGUARDANDO APROVAÇÃO ({waiting.length})</span>
              <p className="muted admin-note">
                Quem entra com o Google pede para usar o Nimbo. Aprovada, a pessoa escolhe um nome e passa a poder
                entrar em servidores por convite. Recusada, não consegue pedir de novo até você desfazer.
              </p>
              {waiting.length === 0 && <p className="empty muted">Ninguém esperando.</p>}
              {waiting.map(([id, request]) => (
                <div className="admin-row" key={id}>
                  <Avatar name={request.name || request.email} />
                  <div className="admin-row-text">
                    <strong>{request.name || 'Sem nome'}</strong>
                    <small className="muted">
                      {request.email} · pediu em {new Date(request.createdAt).toLocaleDateString('pt-BR')}
                    </small>
                  </div>
                  <button
                    className="button primary"
                    disabled={busy !== ''}
                    onClick={() => void run('ok:' + id, () => approveNimbo(id), `${request.name || request.email} entrou no Nimbo`)}
                  >
                    <Check size={15} /> Aprovar
                  </button>
                  <button
                    className="button ghost danger-text"
                    disabled={busy !== ''}
                    onClick={() => void run('no:' + id, () => refuseNimbo(id), 'Pedido recusado')}
                  >
                    <X size={15} /> Recusar
                  </button>
                </div>
              ))}
              {turnedDown.length > 0 && (
                <>
                  <span className="option-label platform-section">RECUSADOS ({turnedDown.length})</span>
                  {turnedDown.map(([id, request]) => (
                    <div className="admin-row" key={id}>
                      <Avatar name={request.name || request.email} />
                      <div className="admin-row-text">
                        <strong className="muted">{request.name || 'Sem nome'}</strong>
                        <small className="muted">{request.email}</small>
                      </div>
                      <button
                        className="button ghost"
                        disabled={busy !== ''}
                        onClick={() => void run('undo:' + id, () => unrefuseNimbo(id), 'Recusa desfeita: o pedido voltou para a fila')}
                      >
                        <Undo2 size={15} /> Desfazer
                      </button>
                    </div>
                  ))}
                </>
              )}
            </div>
          ) : (
            <div className="admin-list">
              {account.servers.length === 0 && (
                <div className="pending">
                  <Clock size={20} />
                  <div>
                    <strong>Você ainda não está em nenhum servidor</strong>
                    <span className="muted">
                      Peça o link de convite a quem cuida de um servidor e cole aqui embaixo: com ele você entra na hora.
                    </span>
                  </div>
                </div>
              )}
              <form
                className="join-form"
                onSubmit={(e) => {
                  e.preventDefault();
                  const invite = parseInvite(link);
                  if (!invite) return setLinkError('Não parece um link de convite do Nimbo. Confira e cole de novo.');
                  setLink('');
                  onInvite(invite);
                }}
              >
                <input
                  value={link}
                  placeholder="Tem um convite de servidor? Cole o link"
                  aria-label="Link do convite"
                  onChange={(e) => {
                    setLink(e.target.value);
                    setLinkError('');
                  }}
                />
                <button className="button primary" disabled={!link.trim()}>
                  Entrar
                </button>
              </form>
              {linkError && <p className="field-error">{linkError}</p>}
              <span className="option-label platform-section">
                PESSOAS DO NIMBO ({sorted.length}) · {online} online
              </span>
              {members === null && <p className="empty muted">Carregando…</p>}
              {sorted.map((id) => {
                const presence = people.presence[id];
                const isOnline = Boolean(presence?.online);
                return (
                  <div className="admin-row" key={id}>
                    <span className="person-avatar">
                      <Avatar photo={people.avatars[id]} name={nameOf(id)} />
                      <StatusDot online={isOnline} status={presence?.status} />
                    </span>
                    <div className="admin-row-text">
                      <strong>
                        {nameOf(id)}
                        {id === uid ? ' (você)' : ''}
                      </strong>
                      <small className="muted">
                        {!isOnline ? 'Offline' : presence?.status ? STATUS_TEXT[presence.status] : 'Online'}
                        {admins[id] ? ' · administra o Nimbo' : ''}
                      </small>
                    </div>
                    {account.nimboOwner && id !== uid && (
                      <button
                        className="button ghost"
                        disabled={busy !== ''}
                        title="Administrador do Nimbo aprova e recusa quem pede para entrar. Não vê os servidores dos outros."
                        onClick={() =>
                          void run(
                            'adm:' + id,
                            () => setNimboAdmin(id, !admins[id]),
                            admins[id] ? `${nameOf(id)} não administra mais o Nimbo` : `${nameOf(id)} agora administra o Nimbo`,
                          )
                        }
                      >
                        <ShieldCheck size={15} /> {admins[id] ? 'Tirar de adm' : 'Tornar adm do Nimbo'}
                      </button>
                    )}
                  </div>
                );
              })}
            </div>
          )}
        </div>
      </main>
    </div>
  );
}
