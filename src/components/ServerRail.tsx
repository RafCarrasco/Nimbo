import { useRef, useState } from 'react';
import { FolderTree, ImageUp, LoaderCircle, LogOut, Plus, Settings, Trash2, UserPlus, Users } from 'lucide-react';
import { AvatarCropper, loadImage } from './Avatar';
import { forgetInvite, leaveServer, rememberInvite } from '../community';
import { useAccount } from '../hooks/useAccount';
import { useServer } from '../hooks/useServer';
import { errorMessage } from '../lib/errors';
import { MAIN_SERVER, serverOf } from '../lib/paths';
import { createServer, deleteServer, MAX_OWNED, serverNameError, setServerIcon, type ServerInfo } from '../servers';
import { ContextMenu, menuAt, type MenuAt, type MenuItem } from '../ui/ContextMenu';
import { Modal, useDialogs } from '../ui/Modal';
import { useToast } from '../ui/Toast';

// Cor do servidor sem imagem: sai do id, então é sempre a mesma para todo mundo.
const hueOf = (id: string) => [...id].reduce((sum, ch) => (sum * 31 + ch.charCodeAt(0)) % 360, 7);
const initialsOf = (name: string) =>
  name
    .trim()
    .split(/\s+/)
    .slice(0, 2)
    .map((word) => word.slice(0, 1).toUpperCase())
    .join('') || '?';

/** O ícone de um servidor: a imagem que o dono pôs ou, sem ela, as iniciais numa cor própria. */
export function ServerIcon({ id, name, icon }: { id: string; name: string; icon?: string }) {
  if (icon) return <img className="server-icon" src={icon} alt="" />;
  return (
    <span className="server-icon" style={{ background: `hsl(${hueOf(id)} 55% 42%)` }}>
      {initialsOf(name)}
    </span>
  );
}

/** Escolher a imagem de um servidor: abre o recorte e devolve a imagem já pequena. */
export function IconPicker({
  icon,
  preview,
  busy,
  onPick,
  onRemove,
}: {
  icon: string;
  preview: React.ReactNode;
  busy?: boolean;
  onPick: (data: string) => Promise<void>;
  onRemove: () => void;
}) {
  const input = useRef<HTMLInputElement>(null);
  const [editing, setEditing] = useState<HTMLImageElement | null>(null);
  const [message, setMessage] = useState('');
  const close = () => {
    if (editing) URL.revokeObjectURL(editing.src);
    setEditing(null);
  };
  return (
    <div className="avatar-picker">
      <div className="avatar-preview server-preview">{preview}</div>
      <div className="avatar-actions">
        <button type="button" className="button ghost small" disabled={busy} onClick={() => input.current?.click()}>
          <ImageUp size={15} /> {icon ? 'Trocar imagem' : 'Escolher imagem'}
        </button>
        {icon && (
          <button type="button" className="button ghost small" disabled={busy} onClick={onRemove}>
            <Trash2 size={15} /> Remover
          </button>
        )}
        <small className="muted">Opcional. Sem imagem, o servidor aparece com as iniciais do nome.</small>
        {message && <p className="field-error">{message}</p>}
      </div>
      <input
        ref={input}
        type="file"
        accept="image/*"
        hidden
        onChange={(e) => {
          const file = e.target.files?.[0];
          e.target.value = '';
          setMessage('');
          if (file) void loadImage(file).then(setEditing, (err) => setMessage(errorMessage(err)));
        }}
      />
      {editing && (
        <AvatarCropper
          image={editing}
          kicker="IMAGEM DO SERVIDOR"
          onCancel={close}
          onApply={async (data) => {
            await onPick(data);
            close();
          }}
        />
      )}
    </div>
  );
}

export function CreateServer({ uid, onClose, onCreated }: { uid: string; onClose: () => void; onCreated: (id: string) => void }) {
  const [name, setName] = useState('');
  const [icon, setIcon] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const submit = async () => {
    const invalid = serverNameError(name);
    if (invalid) return setError(invalid);
    setBusy(true);
    setError('');
    try {
      const id = await createServer(uid, name);
      // A imagem vai depois: o servidor já existe mesmo que ela não entre.
      if (icon) await setServerIcon(serverOf(id), icon).catch(() => {});
      onCreated(id);
    } catch (e) {
      setError(errorMessage(e));
      setBusy(false);
    }
  };
  return (
    <Modal
      title="Criar servidor"
      kicker="SEU ESPAÇO NO NIMBO"
      size="sm"
      onClose={onClose}
      footer={
        <>
          <button className="button ghost" onClick={onClose} disabled={busy}>
            Cancelar
          </button>
          <button className="button primary" onClick={() => void submit()} disabled={busy}>
            {busy ? <LoaderCircle size={16} className="spin" /> : null}
            Criar
          </button>
        </>
      }
    >
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
      >
        <IconPicker
          icon={icon}
          busy={busy}
          preview={<ServerIcon id="novo" name={name || '?'} icon={icon} />}
          onPick={async (data) => setIcon(data)}
          onRemove={() => setIcon('')}
        />
        <label className="field">
          <span>Nome do servidor</span>
          <input
            autoFocus
            value={name}
            maxLength={32}
            onChange={(e) => {
              setName(e.target.value);
              setError('');
            }}
          />
        </label>
        {error && <p className="field-error">{error}</p>}
        <p className="muted server-create-note">
          Você vira o dono: cria canais, cargos e convites, e decide quem entra. Cada conta pode ter até {MAX_OWNED}{' '}
          servidores.
        </p>
      </form>
    </Modal>
  );
}

/** A coluna com os servidores da conta, à esquerda dos canais. Clicar troca o servidor aberto. */
export function ServerRail({ uid }: { uid: string }) {
  const server = useServer();
  const account = useAccount();
  const toast = useToast();
  const dialogs = useDialogs();
  const [creating, setCreating] = useState(false);
  const [menu, setMenu] = useState<{ at: MenuAt; target: ServerInfo } | null>(null);
  // O servidor na tela (nenhum, com o Início aberto) e quantos pedidos de entrada no Nimbo esperam.
  const shown = account.home ? '' : server.id;
  const pending = account.nimboAdmin ? Object.keys(account.requests).filter((id) => !account.refusals[id]).length : 0;

  const leave = async (target: ServerInfo) => {
    const ok = await dialogs.confirm({
      title: `Sair de ${target.name}?`,
      message: 'Você deixa de ver os canais e as pessoas deste servidor e perde os cargos que tem nele. Para voltar, só com um novo convite.',
      confirmLabel: 'Sair do servidor',
      danger: true,
    });
    if (!ok) return;
    // Saindo do servidor em que está num canal: antes, sai do canal.
    if (target.id === account.call?.server && !(await account.quit())) return;
    // O convite guardado deste servidor não vale um pedido novo: quem saiu só volta por outro link.
    if (rememberInvite().server === target.id) forgetInvite();
    await leaveServer(serverOf(target.id), uid).then(
      () => toast.success(`Você saiu de ${target.name}`),
      (e) => toast.error(e),
    );
  };

  const remove = async (target: ServerInfo) => {
    const typed = await dialogs.prompt({
      title: `Apagar ${target.name}?`,
      label: 'Canais, cargos, convites e membros somem para todos, e não dá para desfazer. Digite o nome do servidor para confirmar',
      confirmLabel: 'Apagar servidor',
      validate: (v) => (v.trim() === target.name ? '' : 'O nome não confere.'),
    });
    if (typed === null) return;
    if (target.id === account.call?.server && !(await account.quit())) return;
    await deleteServer(serverOf(target.id), uid).then(
      () => toast.success('Servidor apagado'),
      (e) => toast.error(e),
    );
  };
  // O menu do botão direito: o dono chega às configurações do servidor; os demais, a sair dele.
  const itemsFor = (target: ServerInfo): MenuItem[] => {
    const pick = (run: () => void) => () => {
      setMenu(null);
      run();
    };
    if (target.owner !== uid)
      return [{ label: 'Sair do servidor', icon: <LogOut size={15} />, danger: true, onSelect: pick(() => void leave(target)) }];
    return [
      { label: 'Convidar pessoas', icon: <UserPlus size={15} />, onSelect: pick(() => account.manage(target.id, 'requests')) },
      { kind: 'separator' },
      { label: 'Configurações do servidor', icon: <Settings size={15} />, onSelect: pick(() => account.manage(target.id, 'server')) },
      { label: 'Membros', icon: <Users size={15} />, onSelect: pick(() => account.manage(target.id, 'members')) },
      { label: 'Canais e categorias', icon: <FolderTree size={15} />, onSelect: pick(() => account.manage(target.id, 'channels')) },
      ...(target.id === MAIN_SERVER
        ? []
        : ([
            { kind: 'separator' },
            { label: 'Apagar servidor', icon: <Trash2 size={15} />, danger: true, onSelect: pick(() => void remove(target)) },
          ] as MenuItem[])),
    ];
  };

  return (
    <div className="server-rail" aria-label="Servidores">
      <button
        className={'server-button server-home' + (account.home ? ' active' : '')}
        title="Início"
        aria-label="Início"
        aria-current={account.home}
        onClick={account.goHome}
      >
        <img className="server-icon" src="/nimbo-icon-128.png" alt="" />
        {pending > 0 && <span className="count-badge">{pending}</span>}
      </button>
      <span className="rail-divider" />
      {account.servers.map((item) => (
        <button
          key={item.id}
          className={
            'server-button' + (item.id === shown ? ' active' : '') + (item.id === account.call?.server ? ' in-call' : '')
          }
          title={item.id === account.call?.server ? `${item.name} · você está em ${account.call.name}` : item.name}
          aria-label={item.name}
          aria-current={item.id === shown}
          onClick={() => item.id !== shown && account.open(item.id)}
          onContextMenu={(e) => setMenu({ at: menuAt(e), target: item })}
        >
          <ServerIcon id={item.id} name={item.name} icon={item.icon} />
        </button>
      ))}
      {account.creator && (
        <button
          className="server-button server-add"
          title={account.createLeft > 0 ? 'Criar servidor' : `Você já tem ${MAX_OWNED} servidores`}
          aria-label="Criar servidor"
          disabled={account.createLeft <= 0}
          onClick={() => setCreating(true)}
        >
          <span className="server-icon">
            <Plus size={22} />
          </span>
        </button>
      )}
      {creating && (
        <CreateServer
          uid={uid}
          onClose={() => setCreating(false)}
          onCreated={(id) => {
            setCreating(false);
            toast.success('Servidor criado');
            account.open(id);
          }}
        />
      )}
      {menu && (
        <ContextMenu
          {...menu.at}
          onClose={() => setMenu(null)}
          items={itemsFor(menu.target)}
        />
      )}
    </div>
  );
}
