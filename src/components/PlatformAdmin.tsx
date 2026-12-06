import { useEffect, useMemo, useState } from 'react';
import { LoaderCircle, Trash2 } from 'lucide-react';
import { Avatar } from './Avatar';
import { useAccount } from '../hooks/useAccount';
import { usePeople } from '../hooks/useCommunity';
import { useServer } from '../hooks/useServer';
import { MAIN_SERVER, serverOf } from '../lib/paths';
import { deleteServer, setCreator, watchCreators, watchServerIndex, type ServerEntry } from '../servers';
import { useDialogs } from '../ui/Modal';
import { useToast } from '../ui/Toast';

/**
 * Aba "Nimbo" do painel, só para a dona do Nimbo: os servidores que existem (nome e dono, nada de
 * dentro), apagar um deles, e quem pode criar servidores.
 */
export function PlatformAdmin({ uid }: { uid: string }) {
  const server = useServer();
  const account = useAccount();
  const toast = useToast();
  const dialogs = useDialogs();
  const [index, setIndex] = useState<Record<string, ServerEntry>>({});
  const [creators, setCreators] = useState<Record<string, true>>({});
  const [busy, setBusy] = useState('');
  useEffect(() => {
    const offs = [watchServerIndex(setIndex), watchCreators(setCreators)];
    return () => offs.forEach((off) => off());
  }, []);
  const entries = useMemo(() => Object.entries(index).sort((a, b) => a[1].createdAt - b[1].createdAt), [index]);
  const alive = entries.filter(([, entry]) => !entry.deletedAt);
  const gone = entries.filter(([, entry]) => entry.deletedAt);
  // Nome e foto dos donos e de quem pode criar: perfis são da conta, lidos um a um.
  const ids = useMemo(
    () => [...new Set([...Object.values(index).map((entry) => entry.createdBy), ...Object.keys(creators)])],
    [index, creators],
  );
  const people = usePeople(server, ids, true);
  const nameOf = (id: string) => (id === uid ? 'Você' : people.profiles[id]?.displayName || 'Conta sem nome');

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
  const remove = async (id: string, entry: ServerEntry) => {
    const typed = await dialogs.prompt({
      title: `Apagar ${entry.name}?`,
      label: `O servidor de ${nameOf(entry.createdBy)} some para todos os membros, com canais, cargos e convites, e não dá para desfazer. Digite o nome do servidor para confirmar`,
      confirmLabel: 'Apagar servidor',
      validate: (v) => (v.trim() === entry.name ? '' : 'O nome não confere.'),
    });
    if (typed === null) return;
    // Apagando o servidor em que está num canal: antes, sai do canal.
    if (id === account.call?.server && !(await account.quit())) return;
    await run('delete:' + id, () => deleteServer(serverOf(id), uid), 'Servidor apagado');
  };

  return (
    <div className="admin-list">
      <span className="option-label">SERVIDORES ({alive.length})</span>
      <p className="muted admin-note">
        Você vê o nome e o dono de cada servidor, não o que há dentro dele. Apagar tira o servidor de todos os membros.
      </p>
      {alive.map(([id, entry]) => (
        <div className="admin-row" key={id}>
          <Avatar photo={people.avatars[entry.createdBy]} name={nameOf(entry.createdBy)} />
          <div className="admin-row-text">
            <strong>{entry.name}</strong>
            <small className="muted">
              Dono: {nameOf(entry.createdBy)} · criado em {new Date(entry.createdAt).toLocaleDateString('pt-BR')}
            </small>
          </div>
          {id !== MAIN_SERVER && (
            <button className="button ghost danger-text" disabled={busy !== ''} onClick={() => void remove(id, entry)}>
              {busy === 'delete:' + id ? <LoaderCircle size={15} className="spin" /> : <Trash2 size={15} />} Apagar
            </button>
          )}
        </div>
      ))}

      <span className="option-label platform-section">PODEM CRIAR SERVIDORES ({Object.keys(creators).length})</span>
      <p className="muted admin-note">
        Cada conta liberada cria até 3 servidores. Para liberar alguém, marque "Cria servidores" na aba Membros. Tirar
        daqui não apaga os servidores que a pessoa já criou.
      </p>
      {Object.keys(creators).length === 0 && <p className="empty muted">Ninguém além de você.</p>}
      {Object.keys(creators).map((id) => (
        <div className="admin-row" key={id}>
          <Avatar photo={people.avatars[id]} name={nameOf(id)} />
          <div className="admin-row-text">
            <strong>{nameOf(id)}</strong>
            <small className="muted">
              {alive.filter(([, entry]) => entry.createdBy === id).length} servidor(es) no ar
            </small>
          </div>
          <button
            className="button ghost"
            disabled={busy !== ''}
            onClick={() => void run('creator:' + id, () => setCreator(id, false), `${nameOf(id)} não pode mais criar servidores`)}
          >
            Tirar
          </button>
        </div>
      ))}

      {gone.length > 0 && (
        <>
          <span className="option-label platform-section">APAGADOS ({gone.length})</span>
          {gone.map(([id, entry]) => (
            <div className="admin-row" key={id}>
              <div className="admin-row-text">
                <strong className="muted">{entry.name}</strong>
                <small className="muted">
                  Era de {nameOf(entry.createdBy)} · apagado em {new Date(entry.deletedAt!).toLocaleDateString('pt-BR')}
                </small>
              </div>
            </div>
          ))}
        </>
      )}
    </div>
  );
}
