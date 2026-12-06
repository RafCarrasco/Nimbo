import { useState } from 'react';
import { LoaderCircle, Trash2 } from 'lucide-react';
import { IconPicker, ServerIcon } from './ServerRail';
import { useAccount } from '../hooks/useAccount';
import { useServer } from '../hooks/useServer';
import { MAIN_SERVER } from '../lib/paths';
import { deleteServer, renameServer, serverNameError, setServerIcon } from '../servers';
import { useDialogs } from '../ui/Modal';
import { useToast } from '../ui/Toast';

/** Aba "Servidor" do painel: o dono muda o nome e a imagem, e apaga o servidor. */
export function ServerAdmin({ uid }: { uid: string }) {
  const server = useServer();
  const account = useAccount();
  const toast = useToast();
  const dialogs = useDialogs();
  const info = account.servers.find((s) => s.id === server.id);
  const [name, setName] = useState(info?.name || '');
  const [busy, setBusy] = useState('');
  if (!info) return null;
  const invalid = serverNameError(name);
  const changed = name.trim() !== info.name;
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
  const remove = async () => {
    const typed = await dialogs.prompt({
      title: `Apagar ${info.name}?`,
      label: 'Canais, cargos, convites e membros somem para todos, e não dá para desfazer. Digite o nome do servidor para confirmar',
      confirmLabel: 'Apagar servidor',
      validate: (v) => (v.trim() === info.name ? '' : 'O nome não confere.'),
    });
    if (typed === null) return;
    // Quem está num canal sai dele antes: depois de apagado, não há mais de onde sair.
    if (account.call?.server === server.id && !(await account.quit())) return;
    await run('delete', () => deleteServer(server, uid), 'Servidor apagado');
  };
  return (
    <div className="admin-list">
      <IconPicker
        icon={info.icon}
        busy={busy !== ''}
        preview={<ServerIcon id={info.id} name={info.name} icon={info.icon} />}
        onPick={(data) => setServerIcon(server, data).then(() => toast.success('Imagem atualizada'))}
        onRemove={() => void run('icon', () => setServerIcon(server, null), 'Imagem removida')}
      />
      <form
        className="server-name-form"
        onSubmit={(e) => {
          e.preventDefault();
          if (!invalid && changed) void run('name', () => renameServer(server, name), 'Nome atualizado');
        }}
      >
        <label className="field">
          <span>Nome do servidor</span>
          <input value={name} maxLength={32} onChange={(e) => setName(e.target.value)} />
        </label>
        <button className="button primary" disabled={busy !== '' || !changed || Boolean(invalid)}>
          {busy === 'name' ? <LoaderCircle size={16} className="spin" /> : null}
          Salvar
        </button>
      </form>
      {changed && invalid && <p className="field-error">{invalid}</p>}
      {server.id !== MAIN_SERVER && (
        <div className="admin-row server-danger">
          <div className="admin-row-text">
            <strong>Apagar servidor</strong>
            <small className="muted">Some para todos os membros, com canais, cargos e convites. Não dá para desfazer.</small>
          </div>
          <button className="button danger" disabled={busy !== ''} onClick={() => void remove()}>
            {busy === 'delete' ? <LoaderCircle size={16} className="spin" /> : <Trash2 size={16} />}
            Apagar
          </button>
        </div>
      )}
    </div>
  );
}
