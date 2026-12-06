import { useEffect, useMemo, useState } from 'react';
import { Check, Copy, LoaderCircle, RefreshCw, Search, Trash2, UserMinus, X } from 'lucide-react';
import { Avatar } from './Avatar';
import {
  approveIntoRole,
  inviteLink,
  rejectRoleRequest,
  renewInvite,
  revokeInvite,
  setManager,
  unblockFromRole,
  watchRoleBlocks,
  watchRoleInvite,
  watchRoleRequests,
  type ManagerPerms,
  type RoleRequest,
} from '../community';
import { useServer } from '../hooks/useServer';
import { usePeople, type CommunityData } from '../hooks/useCommunity';
import { useDialogs } from '../ui/Modal';
import { useToast } from '../ui/Toast';

type Run = (key: string, action: () => Promise<unknown>, done?: string) => Promise<void>;
function useRun(): [string, Run] {
  const toast = useToast();
  const [busy, setBusy] = useState('');
  const run: Run = async (key, action, done) => {
    setBusy(key);
    try {
      await action();
      if (done) toast.success(done);
    } catch (e) {
      toast.error(e);
    } finally {
      setBusy('');
    }
  };
  return [busy, run];
}

// Convite: um link. Quem entra pelo de um cargo cai na fila deste cargo (e na do proprietário); pelo do
// servidor (sem `roleId`), só na do proprietário. Gerar um novo faz o anterior parar de valer.
export function InviteBox({ roleId = '', uid }: { roleId?: string; uid: string }) {
  const server = useServer();
  const toast = useToast();
  const dialogs = useDialogs();
  const [code, setCode] = useState('');
  const [busy, run] = useRun();
  useEffect(() => watchRoleInvite(server, roleId, setCode), [server, roleId]);
  const link = code ? inviteLink(server, code) : '';
  return (
    <div className="invite-box">
      <span className="option-label">{roleId ? 'CONVITE DESTE GRUPO' : 'CONVITE DO SERVIDOR'}</span>
      {code ? (
        <>
          <div className="invite-row">
            <input readOnly value={link} aria-label="Link do convite" onFocus={(e) => e.target.select()} />
            <button
              className="button primary"
              onClick={() =>
                void navigator.clipboard.writeText(link).then(
                  () => toast.success('Link copiado'),
                  (e) => toast.error(e),
                )
              }
            >
              <Copy size={15} /> Copiar
            </button>
          </div>
          <small className="muted">
            {roleId
              ? 'Quem abrir este link e entrar com o Google pede para participar deste grupo. A pessoa só entra depois de aprovada, e só vê o que é deste grupo.'
              : 'Quem abrir este link e entrar com o Google pede para entrar no servidor. O pedido aparece aqui, e a pessoa só entra depois que você aprovar.'}
          </small>
          <div className="invite-actions">
            <button
              className="button ghost"
              disabled={busy !== ''}
              onClick={async () => {
                const ok = await dialogs.confirm({
                  title: 'Gerar um link novo?',
                  message: 'O link atual para de funcionar. Quem já pediu continua na fila.',
                  confirmLabel: 'Gerar novo',
                });
                if (ok) await run('renew', () => renewInvite(server, roleId, uid, code), 'Link novo gerado');
              }}
            >
              <RefreshCw size={15} /> Gerar novo
            </button>
            <button
              className="button ghost danger-text"
              disabled={busy !== ''}
              onClick={() => void run('revoke', () => revokeInvite(server, roleId, code), 'Convite desligado')}
            >
              <Trash2 size={15} /> Desligar convite
            </button>
          </div>
        </>
      ) : (
        <>
          <small className="muted">
            {roleId
              ? 'Sem convite ligado. Com o link, as pessoas pedem para entrar direto neste grupo.'
              : 'Sem convite ligado. Com o link, quem já é do Nimbo entra direto no servidor, sem aprovação.'}
          </small>
          <button
            className="button primary align-start"
            disabled={busy !== ''}
            onClick={() => void run('renew', () => renewInvite(server, roleId, uid), 'Convite criado')}
          >
            {busy === 'renew' ? <LoaderCircle size={15} className="spin" /> : <Copy size={15} />} Criar link de convite
          </button>
        </>
      )}
    </div>
  );
}

// Pedidos de entrada feitos para um cargo (pelo convite dele).
export function RoleRequestList({ roleId, roleName }: { roleId: string; roleName: string }) {
  const server = useServer();
  const [requests, setRequests] = useState<Record<string, RoleRequest>>({});
  const [busy, run] = useRun();
  useEffect(() => watchRoleRequests(server, roleId, setRequests), [roleId]);
  const pending = Object.entries(requests).sort((a, b) => a[1].createdAt - b[1].createdAt);
  return (
    <div className="admin-list compact">
      <span className="option-label">
        {pending.length ? `PEDIDOS DE ENTRADA (${pending.length})` : 'NENHUM PEDIDO DE ENTRADA'}
      </span>
      {pending.map(([id, request]) => (
        <div className="admin-row" key={id}>
          <span className="avatar">{(request.name || request.email).slice(0, 1).toUpperCase()}</span>
          <div className="admin-row-text">
            <strong>{request.name || request.email}</strong>
            <small className="muted">
              {request.name ? request.email + ' · ' : ''}
              pediu em {new Date(request.createdAt).toLocaleString('pt-BR')}
            </small>
          </div>
          <button
            className="button ghost"
            disabled={busy !== ''}
            onClick={() => void run('no' + id, () => rejectRoleRequest(server, id, roleId), 'Pedido recusado')}
          >
            Recusar
          </button>
          <button
            className="button primary"
            disabled={busy !== ''}
            onClick={() => void run('ok' + id, () => approveIntoRole(server, id, roleId), `Entrou em ${roleName}`)}
          >
            {busy === 'ok' + id ? <LoaderCircle size={16} className="spin" /> : <Check size={16} />} Aprovar
          </button>
        </div>
      ))}
    </div>
  );
}

// Quem foi bloqueado num cargo (não consegue pedir para entrar nele de novo).
export function BlockedList({ roleId, data }: { roleId: string; data: CommunityData }) {
  const server = useServer();
  const [blocked, setBlocked] = useState<Record<string, number>>({});
  const [busy, run] = useRun();
  useEffect(() => watchRoleBlocks(server, roleId, setBlocked), [roleId]);
  const ids = useMemo(() => Object.keys(blocked), [blocked]);
  // Quem saiu do grupo não está mais na lista de pessoas: o nome é buscado pelo id.
  const people = usePeople(server, ids, ids.length > 0);
  if (!ids.length) return null;
  return (
    <div className="admin-list compact">
      <span className="option-label">BLOQUEADOS NESTE GRUPO ({ids.length})</span>
      {ids.map((id) => {
        const name = data.profiles[id]?.displayName || people.profiles[id]?.displayName || 'Pessoa';
        return (
          <div className="member-row" key={id}>
            <Avatar photo={data.avatars[id] || people.avatars[id]} name={name} small />
            <span>{name}</span>
            <button
              className="button ghost push-right"
              disabled={busy !== ''}
              onClick={() => void run('un' + id, () => unblockFromRole(server, id, roleId), `${name} pode pedir para entrar de novo`)}
            >
              Desbloquear
            </button>
          </div>
        );
      })}
    </div>
  );
}

// Proprietário: quem cuida deste cargo e com qual permissão.
export function ManagersEditor({
  roleId,
  data,
  members,
  nameOf,
}: {
  roleId: string;
  data: CommunityData;
  // Pessoas aprovadas (sem o proprietário), em ordem alfabética.
  members: string[];
  nameOf: (id: string) => string;
}) {
  const server = useServer();
  const [query, setQuery] = useState('');
  const [busy, run] = useRun();
  const current = members.filter((m) => data.managers[m]?.[roleId]);
  const fold = (text: string) =>
    text
      .normalize('NFD')
      .replace(/\p{Diacritic}/gu, '')
      .toLowerCase();
  const candidates = members.filter((m) => !data.managers[m]?.[roleId] && fold(nameOf(m)).includes(fold(query.trim())));
  const toggle = (member: string, perm: keyof ManagerPerms) => {
    const now = data.managers[member]?.[roleId] || {};
    const next: ManagerPerms = { ...now };
    if (next[perm]) delete next[perm];
    else next[perm] = true;
    return run('m' + member + perm, () => setManager(server, member, roleId, next));
  };
  return (
    <div className="admin-list compact">
      <span className="option-label">QUEM CUIDA DESTE GRUPO</span>
      <small className="muted">
        Quem cuida de um grupo vê só ele: não sabe dos outros cargos, das outras pessoas nem dos outros canais.{' '}
        <strong>Aceitar pedidos</strong> aprova quem pediu a entrada pelo convite. <strong>Gerenciar pessoas</strong>{' '}
        tira gente do grupo e bloqueia a volta.
      </small>
      {current.map((m) => {
        const perms = data.managers[m]?.[roleId] || {};
        return (
          <div className="member-row manager-row" key={m}>
            <Avatar photo={data.avatars[m]} name={nameOf(m)} small />
            <span>{nameOf(m)}</span>
            <label className="check-inline push-right">
              <input
                type="checkbox"
                checked={Boolean(perms.accept)}
                disabled={busy !== ''}
                onChange={() => void toggle(m, 'accept')}
              />
              Aceitar pedidos
            </label>
            <label className="check-inline">
              <input
                type="checkbox"
                checked={Boolean(perms.members)}
                disabled={busy !== ''}
                onChange={() => void toggle(m, 'members')}
              />
              Gerenciar pessoas
            </label>
            <button
              className="icon-button tiny"
              title={'Tirar a gerência de ' + nameOf(m)}
              aria-label={'Tirar a gerência de ' + nameOf(m)}
              disabled={busy !== ''}
              onClick={() => void run('rm' + m, () => setManager(server, m, roleId, null), `${nameOf(m)} não cuida mais deste grupo`)}
            >
              <X size={14} />
            </button>
          </div>
        );
      })}
      <label className="search-field">
        <Search size={15} />
        <input placeholder="Escolher alguém para cuidar: procure pelo nome" value={query} onChange={(e) => setQuery(e.target.value)} />
      </label>
      {query.trim() !== '' && (
        <div className="member-pick">
          {candidates.length === 0 && <small className="muted">Ninguém com esse nome.</small>}
          {candidates.slice(0, 8).map((m) => (
            <button
              key={m}
              className="member-row"
              disabled={busy !== ''}
              onClick={() =>
                void run('add' + m, () => setManager(server, m, roleId, { accept: true }), `${nameOf(m)} agora aceita pedidos deste grupo`).then(
                  () => setQuery(''),
                )
              }
            >
              <Avatar photo={data.avatars[m]} name={nameOf(m)} small />
              <span>{nameOf(m)}</span>
              <Check size={15} className="push-right" />
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

// Painel de quem cuida de um ou mais grupos sem ser o proprietário: convite, pedidos, pessoas e
// bloqueados, só dos grupos dele. Os outros cargos nem aparecem (o servidor não entrega).
export function GroupAdmin({
  uid,
  data,
  onMemberMenu,
}: {
  uid: string;
  data: CommunityData;
  onMemberMenu: (event: React.MouseEvent, memberId: string) => void;
}) {
  const mine = Object.entries(data.managers[uid] || {}).filter(([roleId]) => data.roleDefs[roleId]);
  const [selected, setSelected] = useState('');
  const current = mine.find(([roleId]) => roleId === selected) || mine[0];
  if (!current) return <p className="empty muted">Você não cuida de nenhum grupo.</p>;
  const [roleId, perms] = current;
  const role = data.roleDefs[roleId];
  const people = Object.keys(data.roleMembers[roleId] || {}).sort((a, b) =>
    (data.profiles[a]?.displayName || '').localeCompare(data.profiles[b]?.displayName || '', 'pt-BR'),
  );
  return (
    <div className="group-admin">
      {mine.length > 1 && (
        <div className="segmented">
          {mine.map(([id]) => (
            <button key={id} className={id === roleId ? 'on' : ''} onClick={() => setSelected(id)}>
              {data.roleDefs[id].name}
            </button>
          ))}
        </div>
      )}
      <h3 style={{ color: role.color }}>{role.name}</h3>
      {perms.accept && (
        <>
          <RoleRequestList roleId={roleId} roleName={role.name} />
          <InviteBox roleId={roleId} uid={uid} />
        </>
      )}
      <div className="admin-list compact">
        <span className="option-label">PESSOAS DO GRUPO ({people.length})</span>
        {perms.members && (
          <small className="muted">Clique numa pessoa para tirar do grupo ou bloquear.</small>
        )}
        {people.map((id) => {
          const name = data.profiles[id]?.displayName || 'Sem nickname ainda';
          return (
            <button
              className="member-row"
              key={id}
              onClick={(e) => onMemberMenu(e, id)}
              onContextMenu={(e) => onMemberMenu(e, id)}
            >
              <Avatar photo={data.avatars[id]} name={name} small />
              <span>
                {name}
                {id === uid && <span className="muted"> (você)</span>}
              </span>
              {perms.members && id !== uid && <UserMinus size={14} className="push-right muted" />}
            </button>
          );
        })}
      </div>
      {perms.members && <BlockedList roleId={roleId} data={data} />}
    </div>
  );
}
