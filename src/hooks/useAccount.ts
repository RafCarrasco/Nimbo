import { createContext, useContext, useEffect, useMemo, useRef, useState } from 'react';
import { setStatus, startPresence, watchStatus, type Status } from '../community';
import type { NimboRequest } from '../nimbo';
import {
  forgetServer,
  watchCreator,
  watchMyServers,
  watchNimboOwner,
  watchOwnedLeft,
  watchServerIcon,
  watchServerMeta,
  type ServerInfo,
  type ServerMeta,
} from '../servers';

/** O que é da conta, e não de um servidor: os servidores dela e o que ela pode fazer no Nimbo. */
export type Account = {
  /** Os servidores em que a conta está, na ordem em que entrou. */
  servers: ServerInfo[];
  /** A conta é a dona do Nimbo (a plataforma). */
  nimboOwner: boolean;
  /** Pode criar servidores (o dono do Nimbo liberou), e quantos ainda cabem. */
  creator: boolean;
  createLeft: number;
  /** Administrador do Nimbo: aprova e recusa quem pede para entrar. `requests`: a fila que ele vê (os recusados continuam nela, marcados em `refusals`). */
  nimboAdmin: boolean;
  requests: Record<string, NimboRequest>;
  refusals: Record<string, true>;
  /** A tela Início está aberta (em vez de um servidor). */
  home: boolean;
  goHome: () => void;
  /** Troca o servidor aberto na tela. Sai do canal antes (e confirma, se houver live no ar). */
  open: (id: string) => void;
  /** Sai do canal em que a conta está (antes de sair de um servidor ou apagá-lo). false: a pessoa desistiu. */
  quit: (force?: boolean) => Promise<boolean>;
  /** O canal em que a conta está conectada, em qualquer servidor (navegar entre servidores não tira dele). */
  call: Call | null;
  /** Abre o painel de um servidor numa aba (troca para ele antes, se for outro). */
  manage: (id: string, tab: PanelTab) => void;
  /** O painel pedido por `manage`, até a comunidade daquele servidor abri-lo e chamar `managed`. */
  wanted: { server: string; tab: PanelTab } | null;
  managed: () => void;
};
/** O canal em que a conta está: servidor, canal, nome do canal e se ela está transmitindo. */
export type Call = { server: string; room: string; name: string; onAir: boolean };
/** As abas do painel que o menu de um servidor abre. */
export type PanelTab = 'server' | 'requests' | 'members' | 'channels' | 'roles';
const AccountContext = createContext<Account>({
  servers: [],
  nimboOwner: false,
  creator: false,
  createLeft: 0,
  nimboAdmin: false,
  requests: {},
  refusals: {},
  home: false,
  goHome: () => {},
  open: () => {},
  quit: async () => true,
  call: null,
  manage: () => {},
  wanted: null,
  managed: () => {},
});
export const AccountProvider = AccountContext.Provider;
export const useAccount = () => useContext(AccountContext);

/** Os servidores da conta, com nome e ícone. `loaded`: a lista chegou e cada servidor dela foi lido. */
export function useMyServers(uid: string) {
  const [order, setOrder] = useState<Record<string, number> | null>(null);
  const [metas, setMetas] = useState<Record<string, ServerMeta | null>>({});
  const [icons, setIcons] = useState<Record<string, string>>({});
  useEffect(() => {
    setOrder(null);
    return watchMyServers(uid, setOrder, () => setOrder({}));
  }, [uid]);
  const ids = useMemo(
    () => (order ? Object.keys(order).sort((a, b) => order[a] - order[b] || a.localeCompare(b)) : []),
    [order],
  );
  useEffect(() => {
    const offs = ids.flatMap((id) => [
      watchServerMeta(id, (meta) => setMetas((old) => ({ ...old, [id]: meta }))),
      watchServerIcon(id, (icon) => setIcons((old) => ({ ...old, [id]: icon }))),
    ]);
    return () => offs.forEach((off) => off());
  }, [ids]);
  // Servidor que foi apagado: a entrada que sobrou sai da lista da conta.
  useEffect(() => {
    for (const id of ids) if (metas[id] === null) void forgetServer(uid, id).catch(() => {});
  }, [uid, ids, metas]);
  const servers = useMemo(
    () =>
      ids.flatMap((id): ServerInfo[] => {
        const meta = metas[id];
        return meta ? [{ id, name: meta.name, icon: icons[id] || '', owner: meta.createdBy }] : [];
      }),
    [ids, metas, icons],
  );
  // Carregada uma vez, a lista não volta a "carregando": servidor que acabou de entrar nela (criado agora,
  // pedido aprovado) aparece quando o nome dele chega, sem a tela inteira piscar. (Quem usa
  // remonta a cada conta, então o valor não passa de uma conta para outra.)
  const loaded = useRef(false);
  if (order !== null && ids.every((id) => metas[id] !== undefined)) loaded.current = true;
  return { loaded: loaded.current, servers };
}

/** O que a conta pode fazer no Nimbo: é a dona dele, pode criar servidores, e quantos ainda. */
export function useAccountRights(uid: string) {
  const [nimboOwner, setNimboOwner] = useState(false);
  const [allowed, setAllowed] = useState(false);
  const [createLeft, setCreateLeft] = useState(0);
  useEffect(() => {
    const offs = [watchNimboOwner(uid, setNimboOwner), watchCreator(uid, setAllowed), watchOwnedLeft(uid, setCreateLeft)];
    return () => offs.forEach((off) => off());
  }, [uid]);
  // O dono do Nimbo cria sem precisar se liberar.
  return { nimboOwner, creator: nimboOwner || allowed, createLeft };
}

/**
 * O status escolhido pela conta e a marca de "online". Valem no Nimbo inteiro, então ficam acima do
 * servidor aberto: trocar de servidor não faz a pessoa piscar como offline. `enabled`: a conta já é
 * membro (antes disso o banco recusa a marca).
 */
export function useOwnPresence(uid: string, enabled: boolean) {
  // Começa sem valor: até ele chegar ninguém é marcado online, para quem está invisível não aparecer
  // por um instante ao abrir o Nimbo.
  const [status, setOwnStatus] = useState<Status | null>(null);
  useEffect(() => watchStatus(uid, setOwnStatus), [uid]);
  // Online enquanto o Nimbo estiver aberto nesta conta (é o que a barra de pessoas mostra), menos para
  // quem está invisível: aí nenhuma marca é gravada. Trocar entre online, ausente e não perturbe não
  // mexe na marca. Ao sair da conta ela é apagada antes do logout: depois dele o banco recusa a gravação.
  const shown = enabled && status !== null && status !== 'invisible';
  const stop = useRef(() => {});
  useEffect(() => {
    if (!shown) return;
    const end = startPresence(uid);
    stop.current = end;
    return end;
  }, [uid, shown]);
  return useMemo(
    () => ({ status, choose: (next: Status) => setStatus(uid, next), stop: () => stop.current() }),
    [uid, status],
  );
}
export type OwnPresence = ReturnType<typeof useOwnPresence>;
