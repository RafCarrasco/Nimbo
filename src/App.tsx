import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { desktop, type NativeSource } from './desktop';
import {
  activeCustom,
  banMember,
  disconnectMember,
  orderMember,
  blockFromRole,
  forgetInvite,
  hasRoleNow,
  inviteRole,
  rememberInvite,
  requestByInvite,
  saveInvite,
  channelAllowed,
  createChannel,
  isStaff,
  nicknameError,
  placeCategory,
  placeChannel,
  removeRoomSession,
  revokeMember,
  roleLabel,
  saveProfile,
  setMemberRole,
  setCustomStatus,
  setNick,
  DEFAULT_CATEGORY_ID,
  type Status,
} from './community';
import { ServerProvider, useServer } from './hooks/useServer';
import { useAuth } from './hooks/useAuth';
import {
  AccountProvider,
  useAccount,
  useAccountRights,
  useMyServers,
  useOwnPresence,
  type Account as AccountData,
  type Call,
  type PanelTab,
  type OwnPresence,
} from './hooks/useAccount';
import { useCommunity, usePeople, useRoomsPresence } from './hooks/useCommunity';
import { LoaderCircle, Menu, PanelLeftClose, PanelLeftOpen, Users } from 'lucide-react';
import { Home } from './components/Home';
import { useAutoIdle } from './hooks/useAutoIdle';
import { useNimboAdmin, useNimboEntry } from './hooks/useNimbo';
import { useLiveRoom } from './hooks/useLiveRoom';
import { useRoomSounds } from './hooks/useRoomSounds';
import { loadCaptureSettings, saveCaptureSettings, type StreamKind } from './live/capture';
import { frontSource, nativeSource, switchesTo } from './live/native';
import { liveKey, parseLiveKey, type RoomOrder } from './live/room';
import { signOutAccount } from './session';
import { CaptureCancelled } from './lib/errors';
import { addressOf, addressServer, rememberServer, startServer } from './lib/address';
import { MAIN_SERVER, serverOf } from './lib/paths';
import {
  BELL_LABEL,
  bellOn,
  bellStore,
  firstInAWhile,
  liveAlertsEnabled,
  notifyAway,
  setBell,
  startedLives,
} from './lib/liveAlerts';
import { startShortcuts, whyPicker, type ShortcutAction } from './lib/shortcuts';
import { playSound } from './lib/sounds';
import { WaitingScreen, LoadingScreen, LoginScreen, NicknameScreen } from './components/AuthScreens';
import { Sidebar } from './components/Sidebar';
import { ServerRail } from './components/ServerRail';
import { DownloadApp } from './components/DownloadApp';
import { MemberList, type Person } from './components/MemberList';
import { UserPanel } from './components/UserPanel';
import { PersonCard, type CardAnchor } from './components/ProfileCard';
import { CustomStatusEditor } from './components/ProfileEditor';
import { UserSettings, type SettingsTab } from './components/UserSettings';
import { Welcome } from './components/Welcome';
import { UpdateBanner } from './components/UpdateBanner';
import { Stage } from './components/Stage';
import { AdminPanel, type AdminTab } from './components/AdminPanel';
import { ChannelSettings, type SettingsTarget } from './components/ChannelSettings';
import { menuItems, type MenuActions, type MenuTarget } from './components/Menus';
import { ContextMenu, menuAt, type MenuAt } from './ui/ContextMenu';
import { useDialogs } from './ui/Modal';
import { useToast } from './ui/Toast';

const BROWSER_GAME_TIP = 'nimbo.browserGameTip';
const readFlag = (key: string) => {
  try {
    return localStorage.getItem(key) === '1';
  } catch {
    return false;
  }
};
const writeFlag = (key: string) => {
  try {
    localStorage.setItem(key, '1');
  } catch {
    // Sem armazenamento: a dica pode reaparecer.
  }
};

export default function App() {
  const auth = useAuth();
  if (!auth.ready) return <LoadingScreen />;
  if (!auth.uid) return <LoginScreen error={auth.error} />;
  // key: trocar de conta remonta tudo, sem herdar servidor, sala, perfis ou cargos da conta anterior.
  return <Account key={auth.uid} uid={auth.uid} email={auth.email} name={auth.name} />;
}

// Sair do canal antes de trocar de servidor (ou de sair dele, ou de apagá-lo). Quem responde é a
// comunidade aberta; sem nenhuma aberta, não há canal de que sair.
// Tira a conta do canal em que ela está. Com live no ar pergunta antes, a não ser com `force`.
type Guard = (force?: boolean) => Promise<boolean>;
const NO_ROOM: Guard = async () => true;

/** O que é da conta e fica acima do servidor aberto: os servidores dela, o status e qual está na tela. */
function Account({ uid, email, name }: { uid: string; email: string; name: string }) {
  const mine = useMyServers(uid);
  const rights = useAccountRights(uid);
  // A conta no Nimbo: só membro (aprovado por um administrador do Nimbo) usa o app.
  const nimbo = useNimboEntry(uid, email, name);
  const member = nimbo.member === true;
  const staffing = useNimboAdmin(uid, rights.nimboOwner, member);
  const [chosen, setChosen] = useState(startServer);
  // Início aberto em vez de um servidor (quem não está em nenhum servidor também cai nele).
  const [home, setHome] = useState(false);
  // O escolhido, se a conta está nele; senão o que já estava aberto (o escolhido acabou de ser criado e
  // ainda não chegou à lista); senão a comunidade do Nimbo; senão o primeiro da lista. Sem servidor
  // nenhum, o que aparece é a tela de entrar por convite.
  const opened = useRef('');
  const current =
    mine.servers.find((s) => s.id === chosen) ||
    mine.servers.find((s) => s.id === opened.current) ||
    mine.servers.find((s) => s.id === MAIN_SERVER) ||
    mine.servers[0];
  opened.current = current?.id || '';
  const server = serverOf(current?.id || MAIN_SERVER);
  const own = useOwnPresence(uid, member);
  // O endereço acompanha o servidor aberto. O primeiro fica como veio: pode trazer um canal (?room=).
  const shown = useRef('');
  // O canal em que a conta está, em qualquer servidor: quem avisa é a comunidade daquele servidor.
  const [call, setCall] = useState<Call | null>(null);
  const onCall = useCallback(
    (id: string, next: Omit<Call, 'server'> | null) =>
      setCall((old) => {
        if (!next) return old?.server === id ? null : old;
        const same = old && old.server === id && old.room === next.room && old.name === next.name && old.onAir === next.onAir;
        return same ? old : { server: id, ...next };
      }),
    [],
  );
  const callRoom = call?.server === server.id ? call.room : '';
  useEffect(() => {
    if (!mine.loaded) return;
    if (shown.current) history.replaceState(null, '', addressOf(server.id, callRoom));
    shown.current = server.id;
  }, [mine.loaded, server, callRoom]);
  // Convite aberto (pelo link, ou colado no Início) para um servidor em que a conta ainda não está: com o
  // convite do servidor ela entra direto; com o de um cargo, o pedido vai para quem cuida dele. Só membro
  // do Nimbo usa convite: o de quem ainda espera aprovação fica guardado até lá. Convite de cargo de um
  // servidor em que ela já está é com a comunidade aberta (mais abaixo).
  const toast = useToast();
  const [invite, setInvite] = useState(rememberInvite);
  const inside = mine.servers.some((s) => s.id === invite.server);
  useEffect(() => {
    if (!mine.loaded || !member || !invite.code || inside || !email) return;
    let live = true;
    void requestByInvite(serverOf(invite.server), uid, email, name, invite.code).then((kind) => {
      if (!live) return;
      if (kind === 'joined') {
        // O servidor entra na barra num instante; ele já fica escolhido para abrir.
        rememberServer(invite.server);
        setChosen(invite.server);
        setHome(false);
        toast.success('Você entrou no servidor');
      } else if (kind) toast.success('Pedido de entrada no grupo enviado. O servidor aparece na barra quando aprovarem.');
      else {
        forgetInvite();
        toast.info('Este convite não vale mais, ou não está disponível para a sua conta.');
      }
    });
    return () => {
      live = false;
    };
  }, [mine.loaded, member, invite, inside, uid, email, name, toast]);
  const guard = useRef<Guard>(NO_ROOM);
  // Painel pedido pelo menu de um servidor: quem abre é a comunidade daquele servidor, quando estiver na tela.
  const [wanted, setWanted] = useState<{ server: string; tab: PanelTab } | null>(null);
  const showHome = home || !current;
  const account = useMemo<AccountData>(() => {
    // Trocar de servidor não tira a conta do canal: a comunidade do canal continua viva por trás.
    const open = (id: string, then?: () => void) => {
      rememberServer(id);
      setChosen(id);
      setHome(false);
      then?.();
    };
    return {
      servers: mine.servers,
      ...rights,
      ...staffing,
      home: showHome,
      goHome: () => setHome(true),
      open: (id) => open(id),
      quit: (force) => guard.current(force),
      call,
      manage: (id, tab) => open(id, () => setWanted({ server: id, tab })),
      wanted,
      managed: () => setWanted(null),
    };
  }, [mine.servers, rights, staffing, showHome, wanted, call]);

  // Servidor da lista em que a aprovação ainda não chegou (acabou de ser aberto, criado ou apagado): é
  // questão de um instante, não um pedido pendente. Quem já foi confirmado como membro nesta sessão nem
  // espera: a lista de servidores só tem servidor em que a conta está aprovada, e a comunidade abre direto
  // (sem a tela de carregando piscar a cada troca).
  if (nimbo.member === null || !mine.loaded) return <LoadingScreen />;
  if (!member) return <WaitingScreen email={email} refused={nimbo.refused} invited={Boolean(invite.code)} />;
  // Na tela: o Início ou um servidor. A comunidade do servidor em que a conta está num canal continua
  // montada mesmo fora da tela.
  const visible = showHome ? '' : server.id;
  const inCall = call && mine.servers.some((s) => s.id === call.server) ? call.server : '';
  const views = [...new Set([inCall, visible].filter(Boolean))];
  return (
    <AccountProvider value={account}>
      {showHome && (
        <ServerProvider value={server}>
          <Home
            uid={uid}
            own={own}
            onInvite={(next) => {
              saveInvite(next);
              setInvite(next);
            }}
          />
        </ServerProvider>
      )}
      {/* Uma comunidade por servidor (key), sem herdar canal, cargos ou pessoas de outro. A do servidor
          em que a conta está num canal continua montada, escondida, enquanto ela navega por outro. */}
      {views.map((id) => (
        <ServerProvider key={id} value={serverOf(id)}>
          <div className="server-view" hidden={id !== visible}>
            <Community uid={uid} email={email} own={own} guard={guard} background={id !== visible} onCall={onCall} />
          </div>
        </ServerProvider>
      ))}
    </AccountProvider>
  );
}

function Community({
  uid,
  email,
  own,
  guard,
  background,
  onCall,
}: {
  uid: string;
  email: string;
  own: OwnPresence;
  guard: React.MutableRefObject<Guard>;
  // A conta está num canal daqui, mas com outro servidor na tela: esta comunidade fica escondida.
  background: boolean;
  onCall: (server: string, call: Omit<Call, 'server'> | null) => void;
}) {
  const server = useServer();
  const account = useAccount();
  const community = useCommunity(server, uid, account.nimboOwner);
  const toast = useToast();
  const dialogs = useDialogs();
  const role = community.roles[uid] || 'member';
  const staff = isStaff(role);
  const nickname = community.profiles[uid]?.displayName || '';
  // Status escolhido pela pessoa (null até chegar) e a marca de online: são da conta, vêm de cima.
  const { status } = own;
  const chooseStatus = (next: Status) => void own.choose(next).catch((e) => toast.error(e));
  // Status personalizado (frase e emoji). Vencido o prazo, o app da própria pessoa apaga; os dos outros
  // já deixam de mostrar sozinhos.
  const ownCustom = community.profiles[uid]?.custom;
  const ownUntil = ownCustom?.until || 0;
  useEffect(() => {
    if (!ownUntil) return;
    const clear = () => void setCustomStatus(uid, null).catch(() => {});
    const wait = ownUntil - Date.now();
    if (wait <= 0) return clear();
    if (wait > 2 ** 31 - 1) return;
    const timer = setTimeout(clear, wait);
    return () => clearTimeout(timer);
  }, [uid, ownUntil]);
  // Quem já é membro deste servidor e abre o convite de um grupo dele: o pedido vai para a fila daquele
  // grupo. (Convite de outro servidor fica guardado até a conta entrar nele.)
  const inviteSent = useRef(false);
  useEffect(() => {
    if (!community.loaded || inviteSent.current) return;
    inviteSent.current = true;
    const { server: target, code } = rememberInvite();
    if (!code || target !== server.id) return;
    forgetInvite();
    void inviteRole(server, code)
      .then(async (roleId) => {
        // Convite do servidor, convite que não vale mais, ou de um grupo em que a pessoa já está: nada a
        // pedir. O cargo é conferido no banco: a lista que a tela monta pode ainda não ter chegado.
        if (!roleId || (await hasRoleNow(server, uid, roleId))) return;
        const sent = await requestByInvite(server, uid, email, nickname, code);
        if (sent) toast.success('Pedido de entrada no grupo enviado. Você entra quando aprovarem.');
        else toast.info('Este convite não está disponível para a sua conta.');
      })
      .catch(() => {});
  }, [server, community.loaded, uid, email, nickname, toast]);

  // O que fazer quando a equipe desconecta ou move esta conta (definido mais abaixo, depois de `join`).
  const obey = useRef<(order: RoomOrder) => void>(() => {});
  const live = useLiveRoom(server, uid, {
    onIssue: (message) => toast.info(message),
    onKicked: (message) => toast.error(message),
    onOrder: (order) => obey.current(order),
    background,
  });
  const { snapshot } = live;
  useRoomSounds(snapshot, status === 'dnd');
  // Quem está num canal daqui é quem sabe tirar a conta dele (para entrar num canal de outro servidor,
  // sair do servidor, apagá-lo ou sair da conta). Com live no ar, pergunta antes.
  const onAir = Object.keys(snapshot.local).length > 0;
  const { leave: leaveRoom } = live;
  const inRoom = Boolean(snapshot.room);
  useEffect(() => {
    if (!inRoom) return;
    const quit: Guard = async (force) => {
      if (
        onAir &&
        !force &&
        !(await dialogs.confirm({
          title: 'Encerrar a live?',
          message: 'Você está transmitindo. Ao sair do canal a live é encerrada.',
          confirmLabel: 'Encerrar e sair',
          danger: true,
        }))
      )
        return false;
      await leaveRoom();
      return true;
    };
    guard.current = quit;
    return () => {
      if (guard.current === quit) guard.current = NO_ROOM;
    };
  }, [guard, inRoom, onAir, leaveRoom, dialogs]);
  const elsewhere = Boolean(account.call && account.call.server !== server.id);
  // Atalhos globais do app (definido mais abaixo, depois de `toggleBroadcast`). Valem enquanto há conta
  // dentro; ao sair da conta, o app solta as teclas.
  const shortcut = useRef<(action: ShortcutAction) => void>(() => {});
  useEffect(() => startShortcuts((action) => shortcut.current(action)), []);
  // Ausente automático: só para quem está "online"; transmitindo, ninguém fica ausente.
  useAutoIdle(uid, status === 'online' && !background, onAir || Boolean(account.call?.onAir));
  const room = snapshot.room;

  // Lives abertas no palco, por chave "uid:screen" / "uid:camera".
  const [visible, setVisible] = useState<string[]>([]);
  const keysOf = useCallback(
    (member?: string) =>
      Object.entries(snapshot.broadcasts).flatMap(([id, kinds]) =>
        id === uid || (member && id !== member)
          ? []
          : (Object.keys(kinds) as StreamKind[]).map((kind) => liveKey(id, kind)),
      ),
    [snapshot.broadcasts, uid],
  );
  // Logo depois de entrar, as lives que já estavam no ar (ou as da pessoa escolhida) abrem sozinhas.
  // A lista do canal chega um instante depois da entrada, por isso a janela de alguns segundos.
  const autoOpen = useRef<{ until: number; member?: string }>({ until: 0 });
  useEffect(() => {
    if (Date.now() > autoOpen.current.until) return;
    const keys = keysOf(autoOpen.current.member);
    if (!keys.length) return;
    autoOpen.current.until = 0;
    setVisible((ids) => [...new Set([...ids, ...keys])].slice(0, 4));
  }, [keysOf]);
  // A plateia de cada live: avisa ao canal o que está aberto no palco (só lives que estão no ar).
  const { watch } = live;
  useEffect(() => {
    watch(snapshot.joined ? visible.filter((key) => keysOf().includes(key)) : []);
  }, [watch, snapshot.joined, visible, keysOf]);
  const [adminOpen, setAdminOpen] = useState(false);
  const [menuOpen, setMenuOpen] = useState(false);
  // Barra lateral escondida (no computador), para a live ocupar a janela inteira. Fica guardado.
  const [sidebarHidden, setSidebarHidden] = useState(() => {
    try {
      return localStorage.getItem('nimbo.sidebarHidden') === '1';
    } catch {
      return false;
    }
  });
  const toggleSidebar = () =>
    setSidebarHidden((hidden) => {
      try {
        localStorage.setItem('nimbo.sidebarHidden', hidden ? '' : '1');
      } catch {
        // Sem armazenamento: vale só até recarregar.
      }
      return !hidden;
    });
  const sidebarToggle = (
    <button
      className="icon-button sidebar-toggle"
      aria-label={sidebarHidden ? 'Mostrar barra lateral' : 'Ocultar barra lateral'}
      title={sidebarHidden ? 'Mostrar barra lateral' : 'Ocultar barra lateral'}
      aria-pressed={sidebarHidden}
      onClick={toggleSidebar}
    >
      {sidebarHidden ? <PanelLeftOpen size={18} /> : <PanelLeftClose size={18} />}
    </button>
  );
  // Configurações de canal ou categoria abertas, menu do botão direito aberto e a aba inicial do painel.
  const [settings, setSettings] = useState<SettingsTarget | null>(null);
  const [menu, setMenu] = useState<{ at: MenuAt; target: MenuTarget } | null>(null);
  const [adminTab, setAdminTab] = useState<AdminTab | undefined>(undefined);
  // O menu do servidor (botão direito na barra) pediu o painel numa aba.
  const { wanted: panelWanted, managed } = account;
  useEffect(() => {
    if (!community.loaded || panelWanted?.server !== server.id) return;
    setAdminTab(panelWanted.tab);
    setAdminOpen(true);
    managed();
  }, [community.loaded, panelWanted, managed, server]);
  // Configurações da pessoa abertas (e em qual aba), editor do status e as boas-vindas de quem acabou de
  // escolher o nome.
  const [userSettings, setUserSettings] = useState<SettingsTab | null>(null);
  const [showCustom, setShowCustom] = useState(false);
  const [welcome, setWelcome] = useState(false);
  // Cartão de uma pessoa aberto (clique na barra de pessoas ou "Ver perfil" no menu) e onde ele abre.
  const [card, setCard] = useState<{ memberId: string; anchor: CardAnchor } | null>(null);
  const closeCard = useCallback(() => setCard(null), []);
  const openCard = (memberId: string, anchor: CardAnchor) =>
    setCard((open) => (open?.memberId === memberId ? null : { memberId, anchor }));
  const [capture, setCapture] = useState(loadCaptureSettings);

  const allowedChannels = useMemo(
    () => Object.keys(community.channels).filter((id) => channelAllowed(id, uid, community)),
    [community, uid],
  );
  const presence = useRoomsPresence(server, community.loaded ? allowedChannels : []);
  // Ninguém recebe a lista de perfis: cada conta busca, um a um, quem aparece nos canais que enxerga.
  // É o que impede um grupo de listar o outro.
  const seen = useMemo(
    () => [...new Set(Object.values(presence).flatMap((p) => [...p.members, ...Object.keys(p.streams)]))],
    [presence],
  );
  // Além de quem está nos canais, os colegas dos cargos desta conta (a barra de pessoas). Para o
  // proprietário são todos os aprovados.
  const wanted = useMemo(() => [...new Set([...seen, ...community.directory])], [seen, community.directory]);
  const people = usePeople(server, wanted, community.loaded);
  const data = useMemo(() => {
    const base = {
      ...community,
      profiles: { ...people.profiles, ...community.profiles },
      avatars: { ...people.avatars, ...community.avatars },
      resolving: people.resolving,
      // O proprietário lê a lista inteira de apelidos (é ele quem os dá); os demais, o de cada pessoa.
      nicks: community.owner ? community.nicks : people.nicks,
      presenceOf: people.presence,
    };
    // Apelido dado pelo proprietário: aparece no lugar do nome, em toda a interface.
    if (!Object.keys(base.nicks).length) return base;
    const profiles = { ...base.profiles };
    for (const [id, nick] of Object.entries(base.nicks))
      if (profiles[id]) profiles[id] = { ...profiles[id], displayName: nick };
    return { ...base, profiles };
  }, [community, people]);
  // Barra de pessoas (direita): aberta ou fechada fica guardado; em tela estreita começa fechada.
  const [membersHidden, setMembersHidden] = useState(() => {
    try {
      const saved = localStorage.getItem('nimbo.membersHidden');
      return saved === null ? window.innerWidth <= 1040 : saved === '1';
    } catch {
      return false;
    }
  });
  const toggleMembers = () =>
    setMembersHidden((hidden) => {
      try {
        localStorage.setItem('nimbo.membersHidden', hidden ? '' : '1');
      } catch {
        // Sem armazenamento: vale só até recarregar.
      }
      return !hidden;
    });
  const membersToggle = (
    <button
      className={'icon-button members-toggle' + (membersHidden ? '' : ' on')}
      aria-label={membersHidden ? 'Mostrar a lista de pessoas' : 'Ocultar a lista de pessoas'}
      title={membersHidden ? 'Mostrar pessoas' : 'Ocultar pessoas'}
      aria-pressed={!membersHidden}
      onClick={toggleMembers}
    >
      <Users size={18} />
    </button>
  );
  // Em que canal cada pessoa está agora, entre os canais que esta conta enxerga.
  const where = useMemo(() => {
    const at: Record<string, { channelId: string; channel: string; live: boolean }> = {};
    for (const [channelId, room] of Object.entries(presence)) {
      const channel = data.channels[channelId]?.name || channelId;
      for (const id of room.members) at[id] ??= { channelId, channel, live: false };
      for (const id of Object.keys(room.streams)) at[id] = { channelId, channel, live: true };
    }
    return at;
  }, [presence, data.channels]);
  // Uma pessoa como a barra e o cartão a mostram (só com o que esta conta recebe do banco).
  const personOf = useCallback(
    (id: string): Person => {
      const role = Object.keys(data.memberRoles[id] || {}).find((r) => data.roleDefs[r]);
      const self = id === uid;
      // A própria conta se vê como os outros a veem: invisível aparece entre os offline.
      const hidden = self && status === 'invisible';
      return {
        id,
        name: data.profiles[id]?.displayName || 'Participante',
        photo: data.avatars[id],
        // Online é quem está com o Nimbo aberto e não está invisível. Estar num canal não conta:
        // quem está invisível aparece no canal, para quem vê o canal, e continua offline aqui.
        online: self ? !hidden : Boolean(data.presenceOf[id]?.online),
        // A marca de ausente / não perturbe só vale com o Nimbo aberto (ela continua gravada depois).
        status: self
          ? status === 'idle' || status === 'dnd'
            ? status
            : undefined
          : data.presenceOf[id]?.online
            ? data.presenceOf[id]?.status
            : undefined,
        invisible: hidden,
        seen: data.presenceOf[id]?.seen || 0,
        channel: where[id]?.channel,
        channelId: where[id]?.channelId,
        live: where[id]?.live,
        color: role ? data.roleDefs[role].color : undefined,
        custom: data.profiles[id]?.custom,
        level: data.roles[id],
      };
    },
    [data, where, uid, status],
  );
  const persons = useMemo<Person[]>(
    () => data.directory.filter((id) => data.profiles[id]).map(personOf),
    [data.directory, data.profiles, personOf],
  );
  const nameOf = useCallback(
    (id: string) => data.profiles[id]?.displayName || 'Participante',
    [data.profiles],
  );

  // Aviso de uma live que começou: na tela, com o botão Assistir, e como notificação do sistema quando o
  // Nimbo está atrás de outro programa. O sino desligado no cartão da pessoa tira os avisos dela. Devolve
  // se avisou.
  const quiet = status === 'dnd';
  const alertLive = useCallback(
    (key: string, channelId: string, watch: () => void) => {
      const { uid: id, kind } = parseLiveKey(key);
      if (!bellOn(uid, id)) return false;
      const what = kind === 'camera' ? `${nameOf(id)} ligou a webcam` : `${nameOf(id)} começou uma live`;
      const text = channelId === room ? what : `${what} em ${data.channels[channelId]?.name || 'outro canal'}`;
      toast.show(text, 'info', { label: 'Assistir', run: watch });
      // Não perturbe: só o aviso da tela.
      if (!quiet)
        notifyAway(text, 'nimbo-live-' + key, () => {
          void desktop?.shortcuts?.show();
          watch();
        });
      return true;
    },
    [uid, nameOf, room, data.channels, toast, quiet],
  );

  // Live que começa com você já no canal não abre sozinha: um aviso com o botão Assistir.
  const announced = useRef<{ room: string; lives: Set<string>; since: number } | null>(null);
  useEffect(() => {
    if (!snapshot.joined) {
      announced.current = null;
      return;
    }
    const lives = new Set(keysOf());
    const before = announced.current;
    if (!before || before.room !== snapshot.room) {
      announced.current = { room: snapshot.room, lives, since: Date.now() };
      return;
    }
    announced.current = { ...before, lives };
    // Logo depois de entrar, as lives que já estavam no ar chegam aos poucos (e abrem sozinhas).
    if (Date.now() - before.since < 4000) return;
    for (const key of lives) {
      if (before.lives.has(key)) continue;
      alertLive(key, snapshot.room, () => setVisible((ids) => [...new Set([...ids, key])]));
    }
  }, [snapshot.joined, snapshot.room, keysOf, alertLive]);

  const join = useCallback(
    async (channelId: string, watch?: string) => {
      setAdminOpen(false);
      // Movida ou chamada para uma live com outro servidor na tela: este vem para a frente.
      if (background) account.open(server.id);
      if (room === channelId) {
        if (watch) setVisible((ids) => [...new Set([...ids, ...keysOf(watch)])]);
        return;
      }
      try {
        // Um canal por vez: entrar aqui sai do canal do outro servidor.
        if (elsewhere && !(await account.quit())) return;
        await live.join(channelId);
        setVisible([]);
        autoOpen.current = { until: Date.now() + 5000, member: watch };
      } catch (e) {
        toast.error(e);
      }
    },
    [live, room, keysOf, toast, background, elsewhere, account, server],
  );

  // Aviso de live dos outros canais da categoria em que esta conta está conectada (pedido do dono: só
  // conectado nela). Fora de um canal não há aviso, e o que já estava no ar ao entrar não é novidade.
  // "Assistir" leva a conta para o canal da live.
  const category = snapshot.joined && room ? data.channels[room]?.categoryId || DEFAULT_CATEGORY_ID : '';
  const nearby = useMemo(
    () =>
      category
        ? allowedChannels.filter(
            (id) => id !== room && (data.channels[id]?.categoryId || DEFAULT_CATEGORY_ID) === category,
          )
        : [],
    [category, allowedChannels, room, data.channels],
  );
  const heard = useRef<{ room: string; lives: Map<string, Set<string>> } | null>(null);
  useEffect(() => {
    if (!category) {
      heard.current = null;
      return;
    }
    if (heard.current?.room !== room) heard.current = { room, lives: new Map() };
    const started = startedLives(
      heard.current.lives,
      Object.fromEntries(nearby.map((id) => [id, presence[id]?.known ? presence[id].streams : undefined])),
    );
    if (!liveAlertsEnabled()) return;
    let alerted = false;
    for (const { channelId, uid: id, kind } of started) {
      const key = liveKey(id, kind);
      if (id === uid || !firstInAWhile(`${channelId}/${key}`)) continue;
      if (alertLive(key, channelId, () => void join(channelId, id))) alerted = true;
    }
    if (alerted && !quiet) playSound('live');
  }, [category, room, nearby, presence, uid, alertLive, join, quiet]);
  // O sino de cada pessoa: a tela acompanha a troca.
  useSyncExternalStore(bellStore.subscribe, bellStore.get);
  const toggleBell = (memberId: string) => setBell(uid, memberId, !bellOn(uid, memberId));

  // Desconectado ou movido pela equipe. Só entra em canal a que esta conta tem acesso: uma ordem para
  // outro lugar é ignorada (o banco também não deixaria entrar).
  obey.current = (order) => {
    const who = data.profiles[order.by]?.displayName || 'A equipe';
    if (!order.to) {
      void live.leave();
      toast.info(`${who} desconectou você do canal.`);
    } else if (allowedChannels.includes(order.to)) {
      toast.info(`${who} moveu você para ${data.channels[order.to]?.name || 'outro canal'}.`);
      void join(order.to);
    }
  };

  // Avisa a conta do canal em que ela está aqui (a barra de servidores e a faixa "conectado" dos outros
  // servidores saem daí). Durante a troca de canal não há canal por um instante: aí vale o último aviso.
  const roomName = room ? data.channels[room]?.name || 'Canal' : '';
  const joining = live.busy === 'joining';
  useEffect(() => {
    if (room) onCall(server.id, { room, name: roomName, onAir });
    else if (!joining) onCall(server.id, null);
  }, [onCall, server, room, roomName, onAir, joining]);
  useEffect(() => () => onCall(server.id, null), [onCall, server]);

  // Link de convite (?room=) e reabertura da página.
  const [autoJoined, setAutoJoined] = useState(false);
  useEffect(() => {
    if (autoJoined || !data.loaded || !nickname) return;
    setAutoJoined(true);
    // O canal do link só vale no servidor do link (a conta pode ter caído em outro).
    const target = addressServer() === server.id ? new URLSearchParams(location.search).get('room') : null;
    if (target && allowedChannels.includes(target)) void join(target);
    else if (target) toast.error('Você não tem acesso a este canal.');
  }, [server, autoJoined, data.loaded, nickname, allowedChannels, join, toast]);

  // Permissão retirada enquanto conectado: sai do canal (o servidor também já bloqueia a leitura).
  // Só depois de 3 s sem acesso: enquanto cargos e permissões estão sendo gravados, os dados chegam
  // aos pedaços e o canal pode parecer fechado por um instante.
  const roomAllowed = !room || !data.loaded || allowedChannels.includes(room);
  useEffect(() => {
    if (roomAllowed) return;
    const timer = setTimeout(() => {
      void live.leave();
      toast.error('Você não tem mais acesso a este canal.');
    }, 3000);
    return () => clearTimeout(timer);
  }, [roomAllowed, live, toast]);

  // `front`: no app, a janela que o atalho global mandou transmitir (sem abrir a escolha).
  const toggleBroadcast = async (kind: StreamKind, front?: NativeSource) => {
    try {
      if (snapshot.local[kind]) {
        await live.stop(kind);
        toast.info(kind === 'camera' ? 'Webcam desligada' : 'Transmissão encerrada');
        return;
      }
      // No navegador, quem escolhe a fonte é o próprio navegador: jogo em tela cheia só aparece em
      // "Tela inteira". Avisa uma vez, porque é aí que muita gente procura o jogo e não acha.
      if (kind === 'screen' && !desktop && !readFlag(BROWSER_GAME_TIP)) {
        const ok = await dialogs.confirm({
          title: 'Vai transmitir um jogo?',
          message:
            'No navegador, jogo em tela cheia (Valorant, CS) não aparece na lista de janelas: escolha a aba "Tela inteira". No app do Nimbo para Windows o jogo aparece pelo nome, com o som só dele: baixe em golive-ad118.web.app/baixar.',
          confirmLabel: 'Entendi, continuar',
        });
        writeFlag(BROWSER_GAME_TIP);
        if (!ok) return;
      }
      await live.start(kind, capture, false, front);
      const key = liveKey(uid, kind);
      setVisible((ids) => (ids.includes(key) ? ids : [...ids, key]));
      toast.success(kind === 'camera' ? 'Webcam ao vivo' : front ? `Transmitindo ${front.title.slice(0, 60)}` : 'Transmissão iniciada');
    } catch (e) {
      // Fechar o seletor do app sem escolher não é erro.
      if (e instanceof CaptureCancelled) return;
      toast.error(e);
      // A live pelo atalho não começou e a pessoa está em outro programa: o Nimbo vem mostrar o motivo.
      if (front) void desktop?.shortcuts?.show();
    }
  };

  // Escolhe outra tela ou janela sem encerrar a live (como o "Trocar" do Discord). `front`: no app, a
  // janela para a qual o atalho global mandou a live passar (sem abrir a escolha).
  const swapScreen = async (front?: NativeSource) => {
    try {
      await live.start('screen', capture, true, front);
      toast.success(front ? `Transmitindo ${front.title.slice(0, 60)}` : 'Transmissão trocada');
    } catch (e) {
      if (e instanceof CaptureCancelled) return;
      toast.error(e);
      // A troca pelo atalho não deu e a pessoa está em outro programa: o Nimbo vem mostrar o motivo.
      if (front) void desktop?.shortcuts?.show();
    }
  };

  // Um atalho global foi apertado, talvez com o Nimbo atrás de um jogo. Nada tira a pessoa do jogo: a
  // live começa pela janela em que ela está. O Nimbo só vem para a frente quando precisa de uma escolha
  // (não há janela para transmitir: o próprio Nimbo ou a área de trabalho na frente) ou de explicação.
  const shortcutBusy = useRef(false);
  shortcut.current = (action) => {
    // Com a conta num canal de outro servidor, o atalho é com a comunidade de lá.
    if (elsewhere) return;
    const show = () => void desktop?.shortcuts?.show();
    if (action === 'show') return show();
    // Transmitir pode abrir uma escolha: ela aparece aqui, então este servidor vem para a frente.
    if (background && action !== 'leave') account.open(server.id);
    if (!room) {
      show();
      toast.info('Entre em um canal para usar este atalho.');
      return;
    }
    if (action === 'leave') return void live.leave();
    // Apertado de novo enquanto a live começa, o seletor está aberto ou a câmera liga: uma vez só.
    if (shortcutBusy.current) return;
    shortcutBusy.current = true;
    const onAir = Boolean(snapshot.local.screen);
    const starting = action === 'screen' && !onAir;
    // Lido já: se a escolha abrir, o Nimbo vem para a frente e o foco deixa de dizer onde a pessoa estava.
    const focused = document.hasFocus();
    void (async () => {
      // Live no ar e a pessoa em outra janela: a live passa para ela, sem encerrar. Na janela que já está
      // sendo transmitida, ou no próprio Nimbo, o atalho encerra como sempre.
      if (action === 'screen' && onAir && !focused) {
        const next = await frontSource();
        if (next && switchesTo(nativeSource(), next)) return swapScreen(next);
      }
      const front = starting ? await frontSource() : null;
      if (starting && !front) {
        show();
        // Quem aperta o atalho espera a live, não uma lista: o motivo vai junto.
        const why = whyPicker(focused);
        if (why) toast.info(why);
      }
      await toggleBroadcast(action, front ?? undefined);
    })().finally(() => (shortcutBusy.current = false));
  };

  const createChannelIn = async (categoryId: string) => {
    const name = await dialogs.prompt({
      title: 'Novo canal',
      label: 'Nome do canal',
      confirmLabel: 'Criar',
      validate: (v) => (v.trim().length < 2 || v.trim().length > 32 ? 'Use de 2 a 32 caracteres.' : ''),
    });
    if (!name) return;
    try {
      await createChannel(server, uid, name, '', categoryId);
      toast.success('Canal criado');
    } catch (e) {
      toast.error(e);
    }
  };

  // Enquanto o servidor carrega, a moldura fica: a barra de servidores não some a cada troca.
  if (!data.loaded)
    return (
      <div className={'app' + (sidebarHidden ? ' sidebar-hidden' : '')}>
        <nav className="sidebar" aria-label="Comunidade">
          <ServerRail uid={uid} />
          <div className="sidebar-main" />
        </nav>
        <main className="content">
          <div className="home">
            <LoaderCircle className="spin muted" size={28} />
          </div>
        </main>
      </div>
    );
  if (!nickname)
    return (
      <NicknameScreen
        onSave={async (name) => {
          await saveProfile(uid, name);
          setWelcome(true);
        }}
      />
    );

  const signOut = () => {
    own.stop();
    // O canal pode ser de outro servidor: sai dele antes, enquanto o banco ainda aceita a gravação.
    void account
      .quit(true)
      .then(() => live.leave())
      .then(() => signOutAccount());
  };
  // O que os itens do menu de uma pessoa, canal ou categoria fazem.
  const actions: MenuActions = {
    watch: (channelId, memberId) => {
      setMenu(null);
      void join(channelId, memberId);
    },
    settings: (target) => {
      setMenu(null);
      setSettings(target);
    },
    createChannel: (categoryId) => {
      setMenu(null);
      void createChannelIn(categoryId);
    },
    removeSession: (channelId, memberId) => {
      setMenu(null);
      void removeRoomSession(server, channelId, memberId).then(
        () => toast.success('Sessão removida'),
        (e) => toast.error(e),
      );
    },
    disconnect: (channelId, memberId) => {
      setMenu(null);
      const name = data.profiles[memberId]?.displayName || 'A pessoa';
      void disconnectMember(server, channelId, memberId, uid).then(
        () => toast.success(`Você desconectou ${name} do canal`),
        (e) => toast.error(e),
      );
    },
    move: (channelId, memberId, to) => {
      setMenu(null);
      const name = data.profiles[memberId]?.displayName || 'A pessoa';
      void orderMember(server, channelId, memberId, uid, to).then(
        () => toast.info(`Movendo ${name} para ${data.channels[to]?.name || 'o outro canal'}`),
        (e) => toast.error(e),
      );
    },
    revoke: async (memberId) => {
      setMenu(null);
      const name = data.profiles[memberId]?.displayName || 'Esta pessoa';
      const ok = await dialogs.confirm({
        title: 'Revogar acesso?',
        message: `${name} sai da comunidade imediatamente, perde o nível e os cargos e precisará de uma nova aprovação.`,
        confirmLabel: 'Revogar',
        danger: true,
      });
      if (ok)
        await revokeMember(server, memberId, data.memberRoles[memberId]).then(
          () => toast.success('Acesso revogado'),
          (e) => toast.error(e),
        );
    },
    manageRoles: () => {
      setMenu(null);
      setAdminTab('roles');
      setAdminOpen(true);
    },
    rename: async (memberId) => {
      setMenu(null);
      const chosen = community.profiles[memberId]?.displayName || people.profiles[memberId]?.displayName || '';
      const current = data.nicks[memberId] || '';
      const name = await dialogs.prompt({
        title: 'Apelido',
        label: chosen ? `Como ${chosen} aparece para todo mundo (vazio volta ao nome que a pessoa escolheu)` : 'Apelido',
        initial: current,
        confirmLabel: 'Salvar',
        validate: (v) => (v.trim() ? nicknameError(v) : ''),
      });
      if (name === null) return;
      await setNick(server, memberId, name.trim() || null).then(
        () => toast.success(name.trim() ? 'Apelido salvo' : 'Apelido removido'),
        (e) => toast.error(e),
      );
    },
    ban: async (memberId) => {
      setMenu(null);
      const name = data.profiles[memberId]?.displayName || 'Esta pessoa';
      const ok = await dialogs.confirm({
        title: `Banir ${name}?`,
        message: `${name} sai da comunidade agora, perde o nível e os cargos, e não consegue pedir para entrar de novo. Dá para desfazer em Gerenciar comunidade → Membros → Banidos.`,
        confirmLabel: 'Banir',
        danger: true,
      });
      if (ok)
        await banMember(server, memberId, name, data.memberRoles[memberId]).then(
          () => toast.success(`${name} foi banido`),
          (e) => toast.error(e),
        );
    },
    kick: async (memberId, roleId) => {
      setMenu(null);
      const name = data.profiles[memberId]?.displayName || 'Esta pessoa';
      const role = data.roleDefs[roleId]?.name || 'o grupo';
      const ok = await dialogs.confirm({
        title: `Tirar ${name} de ${role}?`,
        message: `${name} deixa de ver os canais e as pessoas de ${role}. Pode pedir para entrar de novo pelo convite.`,
        confirmLabel: 'Tirar',
        danger: true,
      });
      if (ok)
        await setMemberRole(server, memberId, roleId, false).then(
          () => toast.success(`${name} saiu de ${role}`),
          (e) => toast.error(e),
        );
    },
    block: async (memberId, roleId) => {
      setMenu(null);
      const name = data.profiles[memberId]?.displayName || 'Esta pessoa';
      const role = data.roleDefs[roleId]?.name || 'o grupo';
      const ok = await dialogs.confirm({
        title: `Bloquear ${name} em ${role}?`,
        message: `${name} sai de ${role} e não consegue pedir para entrar nele de novo.`,
        confirmLabel: 'Bloquear',
        danger: true,
      });
      if (ok)
        await blockFromRole(server, memberId, roleId).then(
          () => toast.success(`${name} foi bloqueado em ${role}`),
          (e) => toast.error(e),
        );
    },
    bell: { on: (memberId) => bellOn(uid, memberId), toggle: toggleBell },
    toast,
  };
  const channelName = data.channels[room]?.name || room;
  // A pessoa do cartão aberto e o menu dela ("Mais opções" só aparece se o menu tiver o que fazer além
  // do que o cartão já oferece).
  const cardPerson = card ? personOf(card.memberId) : null;
  const cardTarget: MenuTarget | null =
    card && cardPerson
      ? { kind: 'member', memberId: card.memberId, channelId: cardPerson.channelId, live: cardPerson.live }
      : null;
  const cardMore =
    cardTarget !== null &&
    menuItems(server, cardTarget, uid, data, actions).some(
      (item) =>
        item.kind !== 'separator' &&
        item.kind !== 'label' &&
        item.kind !== 'custom' &&
        item.label !== 'Assistir live' &&
        item.label !== 'Apelido…' &&
        item.label !== BELL_LABEL,
    );
  return (
    <div
      className={
        'app' +
        (menuOpen ? ' menu-open' : '') +
        (sidebarHidden ? ' sidebar-hidden' : '') +
        (membersHidden ? '' : ' members-open')
      }
    >
      <UpdateBanner live={onAir || Boolean(account.call?.onAir)} />
      {/* No celular a barra lateral vira um menu que abre por cima. */}
      <button className="menu-backdrop" aria-label="Fechar menu" onClick={() => setMenuOpen(false)} />
      <Sidebar
        uid={uid}
        data={data}
        presence={presence}
        room={room}
        disabled={live.busy === 'joining'}
        adminOpen={adminOpen}
        onJoin={(id) => {
          setMenuOpen(false);
          void join(id);
        }}
        onWatch={(id, member) => {
          setMenuOpen(false);
          void join(id, member);
        }}
        onOpenAdmin={() => {
          setMenuOpen(false);
          setAdminOpen((v) => !v);
        }}
        onSettings={setSettings}
        onMenu={(event, target) => setMenu({ at: menuAt(event), target })}
        onCreateChannel={(id) => void createChannelIn(id)}
        onRemoveSession={(id, member) =>
          void removeRoomSession(server, id, member).then(
            () => toast.success('Sessão removida'),
            (e) => toast.error(e),
          )
        }
        onPlace={(placement) => {
          const { id, others, index } = placement;
          const from = {
            categoryId: data.channels[id]?.categoryId || DEFAULT_CATEGORY_ID,
            ownRoles: Boolean(data.channelRoles[id]?.length),
          };
          void (placement.kind === 'channel'
            ? placeChannel(server, id, placement.categoryId, others, index, from)
            : placeCategory(server, id, others, index, data.categoryRoles)
          ).catch((e) => toast.error(e));
        }}
        footer={
          <UserPanel
            channelName={channelName}
            joined={snapshot.joined}
            online={snapshot.online}
            liveKinds={{ screen: Boolean(snapshot.local.screen), camera: Boolean(snapshot.local.camera) }}
            onSwap={() => void swapScreen()}
            busy={live.busy}
            nickname={nickname}
            photo={data.avatars[uid]}
            accent={community.profiles[uid]?.accent}
            custom={activeCustom(ownCustom)}
            roleLabel={roleLabel[role]}
            status={status}
            onStatus={chooseStatus}
            onCustom={() => setShowCustom(true)}
            onClearCustom={() => void setCustomStatus(uid, null).catch((e) => toast.error(e))}
            onLeave={() => void live.leave()}
            onToggle={(kind) => void toggleBroadcast(kind)}
            onStreamSettings={() => setUserSettings('stream')}
            onInvite={() =>
              void navigator.clipboard.writeText(location.origin + addressOf(server.id, room)).then(
                () => toast.success('Convite copiado'),
                (e) => toast.error(e),
              )
            }
            onProfile={() => setUserSettings('profile')}
            onSignOut={signOut}
          />
        }
      />
      <main className="content">
        <header className="mobile-bar">
          <button className="icon-button" aria-label="Abrir menu" onClick={() => setMenuOpen(true)}>
            <Menu size={20} />
          </button>
          <img src="/nimbo-icon-64.png" alt="" />
          <strong>{room ? channelName : account.servers.find((s) => s.id === server.id)?.name || 'Nimbo'}</strong>
          {Object.keys(snapshot.local).length > 0 && <span className="live-pill">AO VIVO</span>}
        </header>
        {adminOpen && (staff || data.netAdmins[uid] || Object.keys(data.managers[uid] || {}).length > 0) ? (
          <AdminPanel
            key={adminTab || 'admin'}
            uid={uid}
            data={data}
            initialTab={adminTab}
            onClose={() => {
              setAdminOpen(false);
              setAdminTab(undefined);
            }}
            onSettings={setSettings}
            onMemberMenu={(event, memberId) => setMenu({ at: menuAt(event), target: { kind: 'member', memberId } })}
            onCreateChannel={(id) => void createChannelIn(id)}
          />
        ) : snapshot.joined ? (
          <Stage
            uid={uid}
            channelName={channelName}
            live={snapshot}
            visible={visible}
            setVisible={setVisible}
            nameOf={nameOf}
            photoOf={(id) => data.avatars[id]}
            onPreviews={live.previews}
            onRetry={live.retry}
            lead={sidebarToggle}
            tail={membersToggle}
          />
        ) : (
          <div className="home">
            {sidebarHidden && <div className="home-lead">{sidebarToggle}</div>}
            <div className="home-tail">{membersToggle}</div>
            <img src="/nimbo-icon-256.png" alt="" />
            <h1>Olá, {nickname}</h1>
            <p className="muted">
              {allowedChannels.length || staff
                ? 'Escolha um canal na barra lateral para assistir às lives ou transmitir.'
                : 'Você ainda não participa de nenhum grupo. Peça o link de convite a quem cuida do grupo.'}
            </p>
            <DownloadApp hint />
          </div>
        )}
      </main>
      <button className="members-backdrop" aria-label="Fechar a lista de pessoas" onClick={toggleMembers} />
      <MemberList
        uid={uid}
        people={persons}
        badges={data.owner}
        onOpen={(person, anchor) => openCard(person.id, anchor)}
        onMenu={(event, person) => {
          setCard(null);
          setMenu({
            at: menuAt(event),
            target: { kind: 'member', memberId: person.id, channelId: person.channelId, live: person.live },
          });
        }}
        onClose={toggleMembers}
      />
      {card && data.profiles[card.memberId] && (
        <PersonCard
          key={card.memberId}
          anchor={card.anchor}
          person={{ ...cardPerson!, custom: cardPerson!.online ? activeCustom(cardPerson!.custom) : undefined }}
          accent={data.profiles[card.memberId].accent}
          about={data.profiles[card.memberId].about}
          createdAt={data.profiles[card.memberId].createdAt}
          level={cardPerson!.level}
          // Cargos: o proprietário vê todos os da pessoa; quem cuida de um cargo, só os que cuida. Para
          // os demais nada sobre cargos aparece, como no resto do Nimbo.
          roles={Object.keys(data.memberRoles[card.memberId] || {})
            .filter((r) => data.roleDefs[r] && (data.owner || data.managers[uid]?.[r]))
            .map((r) => ({ id: r, name: data.roleDefs[r].name, color: data.roleDefs[r].color }))}
          you={card.memberId === uid}
          bell={bellOn(uid, card.memberId)}
          onBell={card.memberId !== uid ? () => toggleBell(card.memberId) : undefined}
          onWatch={
            cardPerson!.live && cardPerson!.channelId && card.memberId !== uid
              ? () => {
                  setCard(null);
                  void join(cardPerson!.channelId!, card.memberId);
                }
              : undefined
          }
          onEdit={
            card.memberId === uid
              ? () => {
                  setCard(null);
                  setUserSettings('profile');
                }
              : undefined
          }
          onNick={
            data.owner && card.memberId !== uid
              ? () => {
                  setCard(null);
                  actions.rename(card.memberId);
                }
              : undefined
          }
          onMore={
            cardMore
              ? (at) => {
                  setCard(null);
                  setMenu({ at, target: cardTarget! });
                }
              : undefined
          }
          onClose={closeCard}
        />
      )}

      {settings && (
        <ChannelSettings
          key={settings.kind + settings.id + (settings.tab || '')}
          uid={uid}
          data={data}
          target={settings}
          onClose={() => setSettings(null)}
        />
      )}
      {menu && (
        <ContextMenu
          {...menu.at}
          onClose={() => setMenu(null)}
          items={menuItems(server, menu.target, uid, data, {
            ...actions,
            // "Ver perfil" abre o cartão onde o menu estava.
            profile: (memberId) => {
              const { x, y } = menu.at;
              setMenu(null);
              openCard(memberId, { left: x, right: x, top: y, bottom: y });
            },
          })}
        />
      )}
      {userSettings && community.profiles[uid] && (
        <UserSettings
          uid={uid}
          profile={community.profiles[uid]}
          photo={data.avatars[uid]}
          custom={activeCustom(ownCustom)}
          initial={userSettings}
          covered={showCustom}
          capture={capture}
          live={Object.keys(snapshot.local).length > 0}
          onCapture={(next) => {
            setCapture(next);
            saveCaptureSettings(next);
          }}
          onCustom={() => setShowCustom(true)}
          onSignOut={signOut}
          onClose={() => setUserSettings(null)}
        />
      )}
      {welcome && (
        <Welcome
          name={nickname}
          onProfile={() => {
            setWelcome(false);
            setUserSettings('profile');
          }}
          onClose={() => setWelcome(false)}
        />
      )}
      {showCustom && (
        <CustomStatusEditor
          uid={uid}
          current={activeCustom(ownCustom)}
          onSaved={(text) => {
            toast.success(text);
            setShowCustom(false);
          }}
          onClose={() => setShowCustom(false)}
        />
      )}
    </div>
  );
}
