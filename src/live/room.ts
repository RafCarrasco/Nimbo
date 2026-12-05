import {
  get,
  onDisconnect,
  onValue,
  push,
  ref,
  remove,
  serverTimestamp,
  set,
  update,
  type Database,
} from 'firebase/database';
import { LEVELS, nextQuality, type QualityState } from './quality';
import { hardwareH264, MAX_HARDWARE_SENDERS, preferH264 } from './hwcodec';
import { addTurnUsage, loadTurn, loadTurnUsage, type TurnConfig } from '../community';
import {
  answerNative,
  isNativeLive,
  nativeHealth,
  nativeMedia,
  NativeReceiver,
  nativeGame,
  nativeSound,
  releaseNativePreview,
  stopNative,
  type NativeDiagnostics,
  type NativeSignal,
} from './native';
import type { StreamKind } from './capture';
import { PREVIEW_EVERY_MS, PREVIEW_FIRST_MS, snapshotOf, validPreview } from './preview';
import { APP_LABEL } from '../lib/version';
import {
  forcedOrder,
  HOLD_MAX_MS,
  HOLD_MIN_MS,
  iceUfrag,
  leaderOf,
  lesson,
  mustLead,
  orderFor,
  remember,
  ROUND_MAX_MS,
  SAME_ROUND_MS,
  WAIT_MS,
  withoutCandidates,
  type IceOrder,
  type IceSide,
} from './iceOrder';

// Sinalização: rooms/{room}/signals/{destinatário}/{remetente}/{id}
type Signal =
  | { type: 'offer' | 'answer'; sdp: RTCSessionDescriptionInit }
  | { type: 'ice'; candidate: RTCIceCandidateInit }
  // Live enviada pelo motor em Rust do app: oferta de quem assiste e resposta do motor (native.ts).
  | NativeSignal;

// Cada pessoa pode ter até duas lives: tela e câmera. streamId é o id do MediaStream anunciado na
// negociação; é como quem assiste sabe qual stream recebido é a tela e qual é a câmera.
// native: a live é enviada pelo motor do app; quem assiste abre uma conexão própria (native.ts).
// sound: a live nativa leva som (quem assiste só pede áudio nesse caso).
// game: nome do jogo transmitido. startedAt: na hora do servidor (ver clockOffset em LiveSnapshot).
// Uma linha por live enviada pelo app de alguém do canal: codificador, resolução, taxa e o que limita.
export type EngineHealth = { motores: Record<string, Record<string, string>> };
export type Broadcast = { startedAt: number; streamId: string; native?: boolean; sound?: boolean; game?: string };
export type Broadcasts = Record<string, Partial<Record<StreamKind, Broadcast>>>;
export const STREAM_KINDS: StreamKind[] = ['screen', 'camera'];

// Identificador de cada live na interface: "uid:screen" ou "uid:camera".
export const liveKey = (uid: string, kind: StreamKind) => `${uid}:${kind}`;
export const parseLiveKey = (key: string) => {
  const i = key.lastIndexOf(':');
  return { uid: key.slice(0, i), kind: key.slice(i + 1) as StreamKind };
};

export function parseBroadcasts(raw: unknown): Broadcasts {
  const result: Broadcasts = {};
  for (const [uid, value] of Object.entries((raw as Record<string, unknown>) || {})) {
    if (!value || typeof value !== 'object') continue;
    for (const kind of STREAM_KINDS) {
      const live = (value as Record<string, Broadcast | undefined>)[kind];
      if (live && typeof live === 'object' && live.streamId) (result[uid] ??= {})[kind] = live;
    }
  }
  return result;
}

export type LiveSnapshot = {
  room: string;
  joined: boolean;
  online: boolean;
  members: string[];
  broadcasts: Broadcasts;
  // Prévia local de cada live própria.
  local: Partial<Record<StreamKind, MediaStream>>;
  // Streams recebidos por participante, indexados pelo id anunciado.
  remote: Record<string, Record<string, MediaStream>>;
  // Participantes cuja conexão P2P falhou de vez (sem TURN, algumas redes bloqueiam).
  failed: string[];
  // Participantes cuja conexão P2P ainda está sendo negociada (sem caminho de rede ainda).
  connecting: string[];
  // Estado de cada live enviada pelo motor do app ("uid:tipo"). Ela tem conexão própria, então não
  // segue failed/connecting, que são da conexão do navegador com a pessoa.
  native?: Record<string, 'playing' | 'connecting' | 'failed'>;
  // Versão do app de cada pessoa no canal, como ela informou ao entrar ("0.5.2 (Rust)", "navegador").
  apps?: Record<string, string>;
  // Quem está assistindo cada live ("uid:tipo" → pessoas), como cada uma informou.
  watchers?: Record<string, string[]>;
  // Prévia (foto pequena) de cada live, "uid:tipo" → data URL. Só vem enquanto a interface pede.
  previews?: Record<string, string>;
  // Relógio do servidor menos o deste aparelho, em ms. As lives guardam o início na hora do servidor,
  // para o tempo no ar sair certo mesmo com o relógio de alguém errado.
  clockOffset?: number;
};

export type PeerDiagnostics = {
  peer: string;
  connection: RTCPeerConnectionState;
  ice: RTCIceConnectionState;
  signaling: RTCSignalingState;
  route: string;
  videoBytesIn: number;
  videoBytesOut: number;
  framesIn: number;
  localCandidates: string;
  remoteCandidates: string;
  pairs: string;
  iceRestarts: number;
  // Quem mandou o primeiro pacote na rodada atual de procura de caminho (ver iceOrder.ts).
  firstPacket: string;
  encoder: string;
};

type Peer = {
  pc: RTCPeerConnection;
  polite: boolean;
  makingOffer: boolean;
  ignoreOffer: boolean;
  candidates: RTCIceCandidateInit[];
  transceivers: Partial<Record<StreamKind, RTCRtpTransceiver[]>>;
  queue: Promise<void>;
  // Desde quando o ICE procura caminho sem achar, e quantas rotas novas já foram pedidas.
  checkingSince: number;
  iceRestarts: number;
  lastIceRestart: number;
  // Envios de vídeo que preferem o codificador da placa de vídeo.
  hardware: Set<RTCRtpTransceiver>;
  // Rodada atual de procura de caminho: quem manda o primeiro pacote (ver iceOrder.ts).
  order: IceOrder;
  roundAt: number;
  // Ordem 'me': os meus endereços ficam aqui até eu já ter mandado testes para os do outro lado.
  holding: boolean;
  held: RTCIceCandidateInit[];
  firstRemoteAt: number;
  // Ordem 'them': os endereços do outro lado esperam em `candidates` para ele mandar primeiro.
  waiting: boolean;
  remoteUfrag: string;
  timers: Array<ReturnType<typeof setTimeout>>;
};

type LocalLive = {
  // Stream atual (muda ao trocar de tela) e o anunciado na negociação (fixo por tipo enquanto você
  // estiver no canal, para a mesma conexão servir de novo quando a live recomeçar).
  stream: MediaStream;
  announced: MediaStream;
  bitrate: number;
  // Nome do jogo, quando a fonte é um jogo (só as lives do app sabem).
  game?: string;
  startedAt: number;
  // Jogo fora da frente: quem assiste recebe a tela de pausa no lugar do vídeo.
  paused?: boolean;
};

// Tela "Pausado · volta já" desenhada num canvas. Fica viva enquanto a sala existir; precisa ser
// redesenhada de tempos em tempos para o canvas continuar gerando quadros.
function createPauseTrack(): { track: MediaStreamTrack; stop(): void } {
  const canvas = document.createElement('canvas');
  canvas.width = 1280;
  canvas.height = 720;
  const ctx = canvas.getContext('2d')!;
  const icon = new Image();
  icon.src = '/nimbo-icon-256.png';
  const draw = () => {
    const bg = ctx.createRadialGradient(640, 250, 40, 640, 360, 760);
    bg.addColorStop(0, '#2a2266');
    bg.addColorStop(1, '#0b1020');
    ctx.fillStyle = bg;
    ctx.fillRect(0, 0, 1280, 720);
    if (icon.complete && icon.naturalWidth) ctx.drawImage(icon, 576, 170, 128, 128);
    ctx.textAlign = 'center';
    ctx.fillStyle = '#eef1ff';
    ctx.font = '700 54px Inter, "Segoe UI", system-ui, sans-serif';
    ctx.fillText('Pausado', 640, 380);
    ctx.fillStyle = '#9aa6c4';
    ctx.font = '400 28px Inter, "Segoe UI", system-ui, sans-serif';
    ctx.fillText('Saiu do jogo por um instante · volta já', 640, 430);
  };
  draw();
  const timer = setInterval(draw, 500);
  const track = canvas.captureStream(4).getVideoTracks()[0];
  track.contentHint = 'detail';
  return {
    track,
    stop: () => {
      clearInterval(timer);
      track.stop();
    },
  };
}

// TURN é opcional (VITE_TURN_URLS separado por vírgula, VITE_TURN_USERNAME, VITE_TURN_CREDENTIAL).
// Sem ele, redes com NAT restritivo não conseguem conexão direta.
// Só entra se estiver completo: TURN sem usuário ou senha faz o navegador recusar a conexão inteira.
const turnUrls =
  import.meta.env.VITE_TURN_USERNAME && import.meta.env.VITE_TURN_CREDENTIAL
    ? (import.meta.env.VITE_TURN_URLS || '')
        .split(',')
        .map((u: string) => u.trim())
        .filter(Boolean)
    : [];
const ICE: RTCConfiguration = {
  iceServers: [
    { urls: ['stun:stun.l.google.com:19302', 'stun:stun1.l.google.com:19302'] },
    { urls: 'stun:stun.cloudflare.com:3478' },
    ...(turnUrls.length
      ? [
          {
            urls: turnUrls,
            username: import.meta.env.VITE_TURN_USERNAME,
            credential: import.meta.env.VITE_TURN_CREDENTIAL,
          },
        ]
      : []),
  ],
};

export const MAX_MEMBERS = 20;

// Servidores ICE com o TURN salvo pelo proprietário (aba "Rede"), quando houver.
function iceWith(turn: TurnConfig | null): RTCConfiguration {
  if (!turn?.urls || !turn.username || !turn.credential) return ICE;
  return {
    iceServers: [
      ...(ICE.iceServers || []),
      { urls: turn.urls.split(',').filter(Boolean), username: turn.username, credential: turn.credential },
    ],
  };
}

// Confere se um TURN responde: força uma conexão só por relay e espera um candidato dele. Sem
// servidores informados, testa o configurado no build (VITE_TURN_*).
export async function testTurn(servers?: RTCIceServer[], timeoutMs = 8000) {
  if (!servers && !turnUrls.length) return { configured: false, works: false };
  const pc = new RTCPeerConnection({ ...(servers ? { iceServers: servers } : ICE), iceTransportPolicy: 'relay' });
  pc.createDataChannel('turn-test');
  const works = await new Promise<boolean>((resolve) => {
    const timer = setTimeout(() => resolve(false), timeoutMs);
    pc.onicecandidate = ({ candidate }) => {
      if (candidate?.type === 'relay') {
        clearTimeout(timer);
        resolve(true);
      }
    };
    void pc.createOffer().then((offer) => pc.setLocalDescription(offer));
  });
  pc.close();
  return { configured: true, works };
}

const clean = <T>(value: T): T => JSON.parse(JSON.stringify(value));

// Ordem da equipe para esta conta, no canal em que ela está: sair (sem `to`) ou ir para outro canal.
export type RoomOrder = { by: string; to?: string };

export class LiveRoom {
  private peers = new Map<string, Peer>();
  private remote: Record<string, Record<string, MediaStream>> = {};
  private failed = new Set<string>();
  private members: string[] = [];
  // joinedAt identifica a sessão de cada participante: muda quando a pessoa recarrega ou reconecta.
  private sessions: Record<string, unknown> = {};
  private membersLoaded = false;
  private pendingInbox: Record<string, Record<string, Signal>> | null = null;
  private broadcasts: Broadcasts = {};
  private locals = new Map<StreamKind, LocalLive>();
  private announced = new Map<StreamKind, MediaStream>();
  private pause: { track: MediaStreamTrack; stop(): void } | null = null;
  private quality = new WeakMap<RTCRtpSender, QualityState>();
  private ice: RTCConfiguration = ICE;
  private unsubs: Array<() => void> = [];
  private seen = new Set<string>();
  private joined = false;
  private online = true;
  private closed = false;
  // Desde quando cada live anunciada está sem chegar, e quando foi a última reconexão completa.
  private missingSince: Record<string, number> = {};
  private lastResync = 0;
  private autoResyncs = 0;
  // Quando esta sessão entrou no canal (ou reconectou): nos primeiros 30 s a live presa é
  // percebida mais cedo, porque é aí que a conexão com quem transmite está sendo refeita.
  private sessionStart = 0;
  // Identifica esta sessão na presença do canal. A sinalização é por conta (uma caixa de entrada e
  // uma vaga em cada transmissor), então a mesma conta em dois lugares disputa as mesmas mensagens:
  // medido em 15/11/2026, app e navegador juntos derrubavam a live um do outro a cada ~20 s.
  private sid = crypto.randomUUID().slice(0, 12);
  // Outra sessão desta conta entrou no canal: esta sai sem mexer na presença, que agora é da outra.
  private replaced = false;
  // Lives nativas que chegam (lado de quem assiste) e conexões abertas no motor para quem nos
  // assiste (lado de quem transmite), por "participante:tipo".
  private nativeIn = new NativeReceiver({
    ice: () => this.ice,
    send: (to, msg) => this.send(to, msg),
    onChange: () => this.emit(),
  });
  private nativeOut = new Map<string, number>();
  // Versão do app de cada pessoa no canal, como ela mesma informou ao entrar.
  private apps: Record<string, string> = {};
  // Ofertas da mesma pessoa para a mesma live são atendidas uma de cada vez.
  private nativeQueue = new Map<string, Promise<void>>();
  // Plateia: o que esta sessão está assistindo (avisado aos outros) e o que cada um assiste.
  private watching: string[] = [];
  private watchers: Record<string, string[]> = {};
  private clockOffset = 0;
  // Prévias das lives do canal, lidas só enquanto a interface pede (cartões do palco).
  private previews: Record<string, string> = {};
  private previewsOff: (() => void) | null = null;
  // Procura de caminho com cada pessoa: quantas rodadas já começaram desde a última conexão que deu
  // certo, e quem mandou primeiro nas que falharam (ver iceOrder.ts).
  private iceAttempts: Record<string, number> = {};
  private iceFailed: Record<string, Set<IceSide>> = {};

  constructor(
    private db: Database,
    private uid: string,
    // Onde ficam as salas do servidor deste canal (Server.rooms).
    private rooms: string,
    readonly room: string,
    private onChange: (snapshot: LiveSnapshot) => void,
    // fatal = o acesso ao canal foi perdido (permissão revogada ou canal removido).
    private onIssue: (message: string, fatal?: boolean) => void,
    // A equipe mandou esta conta sair do canal ou ir para outro: quem troca de sala é quem criou esta.
    private onOrder: (order: RoomOrder) => void = () => {},
  ) {}

  private path(suffix: string) {
    return ref(this.db, `${this.rooms}/${this.room}/${suffix}`);
  }
  private get memberRef() {
    return this.path(`members/${this.uid}`);
  }
  private get streamsRef() {
    return this.path(`streams/${this.uid}`);
  }
  private get watchingRef() {
    return this.path(`watching/${this.uid}`);
  }

  snapshot(): LiveSnapshot {
    return {
      room: this.room,
      joined: this.joined,
      online: this.online,
      members: this.members,
      broadcasts: this.broadcasts,
      local: Object.fromEntries([...this.locals].map(([kind, live]) => [kind, live.stream])),
      remote: this.allRemote(),
      native: this.nativeIn.states(this.broadcasts, this.uid),
      apps: this.apps,
      watchers: this.watchers,
      previews: this.previews,
      clockOffset: this.clockOffset,
      failed: [...this.failed],
      connecting: [...this.peers.entries()]
        .filter(([, p]) => p.pc.connectionState !== 'connected' && p.pc.connectionState !== 'failed')
        .map(([id]) => id),
    };
  }
  // Streams recebidos pelo navegador e pelas conexões com motores nativos, juntos.
  private allRemote() {
    const all: Record<string, Record<string, MediaStream>> = {};
    for (const [id, streams] of Object.entries(this.remote)) all[id] = { ...streams };
    for (const [id, streams] of Object.entries(this.nativeIn.streams())) all[id] = { ...all[id], ...streams };
    return all;
  }
  private emit() {
    if (!this.closed) this.onChange(this.snapshot());
  }

  async join() {
    const members = (await get(this.path('members'))).val() as Record<string, unknown> | null;
    if (Object.keys(members || {}).length >= MAX_MEMBERS && !members?.[this.uid]) throw Error('Canal cheio');
    // Trava de gasto: com o uso do mês no limite definido, o servidor de retransmissão fica de fora.
    const [turn, usage] = await Promise.all([loadTurn(), loadTurnUsage()]);
    const limit = (turn?.monthlyLimitGb || 0) * 1e9;
    const capped = Boolean(limit) && usage >= limit;
    if (capped) console.info('[nimbo] servidor de retransmissão no limite do mês; usando só conexão direta');
    this.ice = iceWith(capped ? null : turn);
    await this.clearInbox();
    // Ordem antiga (de uma sessão que caiu antes de cumprir) não vale para esta entrada.
    await remove(this.path(`orders/${this.uid}`)).catch(() => {});
    await this.registerPresence();
    this.joined = true;
    this.listen();
    this.emit();
  }

  // Mensagens antigas de outra sessão quebrariam a negociação nova.
  private async clearInbox() {
    const inbox = (await get(this.path(`signals/${this.uid}`))).val() as Record<
      string,
      Record<string, unknown>
    > | null;
    const removals: Record<string, null> = {};
    for (const [sender, msgs] of Object.entries(inbox || {}))
      for (const id of Object.keys(msgs || {})) removals[`signals/${this.uid}/${sender}/${id}`] = null;
    if (Object.keys(removals).length) await update(ref(this.db, `${this.rooms}/${this.room}`), removals);
  }

  // O onDisconnect é registrado antes da escrita para que uma queda logo após entrar não deixe sessão órfã.
  private async registerPresence(reset = false) {
    // Depois de uma queda os outros recriam as conexões com a gente; as antigas daqui não servem mais.
    if (reset) for (const id of [...this.peers.keys()]) this.closePeer(id);
    // As conexões com motores nativos também: as ofertas feitas durante a queda se perderam, e sem
    // isto quem assiste ficaria sem tentar de novo até a live recomeçar.
    if (reset) this.nativeIn.reset();
    await onDisconnect(this.memberRef).remove();
    // A versão do app vai junto: quando uma live não conecta, mostra quem ainda não atualizou.
    await set(this.memberRef, { joinedAt: serverTimestamp(), app: APP_LABEL, sid: this.sid });
    this.sessionStart = Date.now();
    if (reset) this.nativeIn.sync(this.broadcasts, this.members, this.uid);
    for (const kind of this.locals.keys()) await this.publishStream(kind);
    await this.publishWatching().catch(() => {});
  }

  // Quais lives esta sessão está assistindo, para quem transmite (e os demais) verem a plateia.
  setWatching(keys: string[]) {
    const next = [...new Set(keys)].filter((key) => parseLiveKey(key).uid !== this.uid).sort();
    if (next.join('|') === this.watching.join('|')) return;
    this.watching = next;
    if (this.joined && !this.replaced) void this.publishWatching().catch(() => {});
  }

  private async publishWatching() {
    const value: Record<string, Partial<Record<StreamKind, true>>> = {};
    for (const key of this.watching) {
      const { uid, kind } = parseLiveKey(key);
      (value[uid] ??= {})[kind] = true;
    }
    await onDisconnect(this.watchingRef).remove();
    await set(this.watchingRef, Object.keys(value).length ? value : null);
  }

  // Como o motor do app está mandando cada live própria, numa linha de texto: o que aparece no
  // diagnóstico de quem assiste, para saber por que a imagem está como está.
  private healthSent: Partial<Record<StreamKind, string>> = {};
  private async publishHealth(kind: StreamKind) {
    const live = this.locals.get(kind);
    if (!live || !this.joined || this.replaced || !isNativeLive(live.stream)) return;
    const line = nativeHealth(live.stream);
    if (!line || line === this.healthSent[kind]) return;
    this.healthSent[kind] = line;
    await onDisconnect(this.path(`health/${this.uid}`)).remove();
    await set(this.path(`health/${this.uid}/${kind}`), line);
  }

  // Renova a prévia de uma live própria: uma foto pequena do que está sendo transmitido.
  private async publishPreview(kind: StreamKind) {
    const live = this.locals.get(kind);
    if (!live || !this.joined || this.replaced || live.paused) return;
    const track = live.stream.getVideoTracks()[0];
    const data = track ? await snapshotOf(track).catch(() => null) : null;
    if (!data || this.locals.get(kind) !== live || !this.joined) return;
    await onDisconnect(this.path(`previews/${this.uid}`)).remove();
    await set(this.path(`previews/${this.uid}/${kind}`), data);
  }

  // A interface pede as prévias só enquanto vai mostrá-las: ninguém baixa foto que não vai ver.
  watchPreviews(on: boolean) {
    if (on === Boolean(this.previewsOff) || (on && !this.joined)) return;
    if (!on) {
      this.previewsOff?.();
      this.previewsOff = null;
      this.previews = {};
      this.emit();
      return;
    }
    this.previewsOff = onValue(
      this.path('previews'),
      (snap) => {
        const next: Record<string, string> = {};
        for (const [uid, kinds] of Object.entries((snap.val() as Record<string, Record<string, unknown>>) || {}))
          for (const kind of STREAM_KINDS) {
            const value = kinds?.[kind];
            if (validPreview(value)) next[liveKey(uid, kind)] = value;
          }
        this.previews = next;
        this.emit();
      },
      () => {},
    );
  }

  private onWatching(raw: Record<string, Record<string, Record<string, unknown>>> | null) {
    const next: Record<string, string[]> = {};
    for (const [viewer, lives] of Object.entries(raw || {}))
      for (const [uid, kinds] of Object.entries(lives || {}))
        for (const kind of STREAM_KINDS) if (kinds?.[kind]) (next[liveKey(uid, kind)] ??= []).push(viewer);
    this.watchers = next;
    this.emit();
  }

  private async publishStream(kind: StreamKind) {
    const live = this.locals.get(kind);
    if (!live) return;
    await onDisconnect(this.streamsRef).remove();
    await set(this.path(`streams/${this.uid}/${kind}`), {
      // Na hora do servidor: quem assiste calcula o tempo no ar sem depender do relógio de ninguém.
      startedAt: Math.round(live.startedAt + this.clockOffset),
      streamId: live.announced.id,
      ...(live.game ? { game: live.game } : {}),
      ...(isNativeLive(live.stream) ? { native: true, ...(nativeSound(live.stream) ? { sound: true } : {}) } : {}),
    });
  }

  private listen() {
    let wasOffline = false;
    const watchdog = setInterval(() => this.checkMissing(), 2000);
    const adapt = setInterval(() => void this.adaptQuality(), 3000);
    const relay = setInterval(() => void this.reportRelayUsage(), 60000);
    const previews = setInterval(() => {
      for (const kind of this.locals.keys()) void this.publishPreview(kind).catch(() => {});
    }, PREVIEW_EVERY_MS);
    const health = setInterval(() => {
      for (const kind of this.locals.keys()) void this.publishHealth(kind).catch(() => {});
    }, 10000);
    this.unsubs.push(
      () => clearInterval(health),
      () => clearInterval(watchdog),
      () => clearInterval(adapt),
      () => clearInterval(relay),
      () => clearInterval(previews),
    );
    this.unsubs.push(
      onValue(ref(this.db, '.info/connected'), (snap) => {
        const connected = snap.val() === true;
        this.online = connected;
        if (!connected) wasOffline = true;
        else if (wasOffline && this.joined) {
          // O servidor já executou o onDisconnect durante a queda: registra a presença de novo.
          wasOffline = false;
          void this.registerPresence(true).catch((e) => this.onIssue(String(e)));
        }
        this.emit();
      }),
    );
    this.unsubs.push(
      onValue(
        this.path('members'),
        (snap) => this.onMembers(snap.val() || {}),
        () => this.onIssue('Você perdeu o acesso a este canal', true),
      ),
    );
    this.unsubs.push(
      onValue(
        this.path(`orders/${this.uid}`),
        (snap) => {
          const order = snap.val() as { by?: unknown; to?: unknown } | null;
          if (!order || typeof order.by !== 'string') return;
          // Cumpre uma vez só: apaga a ordem e passa adiante.
          void remove(snap.ref).catch(() => {});
          this.onOrder({ by: order.by, to: typeof order.to === 'string' ? order.to : undefined });
        },
        () => {},
      ),
    );
    this.unsubs.push(
      onValue(
        this.path('streams'),
        (snap) => this.onBroadcasts(snap.val() || {}),
        () => {},
      ),
    );
    this.unsubs.push(
      onValue(
        this.path('watching'),
        (snap) => this.onWatching(snap.val()),
        () => {},
      ),
    );
    this.unsubs.push(
      onValue(ref(this.db, '.info/serverTimeOffset'), (snap) => {
        this.clockOffset = Number(snap.val()) || 0;
        this.emit();
      }),
    );
    this.unsubs.push(
      onValue(
        this.path(`signals/${this.uid}`),
        (snap) => this.onInbox(snap.val() as Record<string, Record<string, Signal>> | null),
        () => {},
      ),
    );
  }

  private onMembers(entries: Record<string, { joinedAt?: unknown; app?: unknown; sid?: unknown }>) {
    // A presença desta conta foi escrita por outra sessão (outra aba, o navegador, outro aparelho):
    // a mais nova fica com o canal. Sem registro nenhum é só uma queda de rede, que se refaz sozinha.
    const mine = entries[this.uid];
    if (this.joined && !this.replaced && mine && mine.sid !== this.sid) {
      this.replaced = true;
      this.onIssue('Você entrou neste canal em outro lugar (outra aba, navegador ou aparelho). Esta sessão saiu do canal.', true);
      return;
    }
    const ids = Object.keys(entries);
    this.apps = Object.fromEntries(ids.map((id) => [id, typeof entries[id]?.app === 'string' ? (entries[id].app as string) : '']));
    for (const id of ids) {
      const session = entries[id]?.joinedAt;
      // Mesma conta numa sessão nova (recarregou a página): a conexão antiga não serve mais, porque a
      // criptografia do vídeo é negociada por sessão e ficaria preta mesmo com a sinalização em dia.
      if (id !== this.uid && id in this.sessions && this.sessions[id] !== session) this.closePeer(id);
      this.sessions[id] = session;
    }
    for (const id of Object.keys(this.sessions)) if (!(id in entries)) delete this.sessions[id];
    this.members = ids;
    const firstLoad = !this.membersLoaded;
    this.membersLoaded = true;
    const present = new Set(ids);
    for (const id of [...this.peers.keys()]) if (!present.has(id)) this.closePeer(id);
    for (const id of [...this.failed]) if (!present.has(id)) this.failed.delete(id);
    this.closeNativeOut((uid) => !present.has(uid));
    this.nativeIn.sync(this.broadcasts, ids, this.uid);
    // Quem transmite inicia a conexão com quem chega; quem só assiste espera a oferta.
    if ([...this.locals.values()].some((live) => !isNativeLive(live.stream)))
      for (const id of ids) if (id !== this.uid) this.ensurePeer(id);
    // Sinais que chegaram antes da lista de membros ficam guardados até aqui.
    if (firstLoad && this.pendingInbox) this.onInbox(this.pendingInbox);
    this.emit();
  }

  private onBroadcasts(raw: unknown) {
    const next = parseBroadcasts(raw);
    // As faixas remotas não são descartadas aqui: elas podem chegar antes do registro da live.
    // A interface só exibe quem está em broadcasts, e o removetrack/closePeer limpa o resto.
    this.broadcasts = next;
    this.nativeIn.sync(next, this.members, this.uid);
    this.emit();
  }

  private onInbox(data: Record<string, Record<string, Signal>> | null) {
    if (!this.membersLoaded) {
      this.pendingInbox = data;
      return;
    }
    this.pendingInbox = null;
    for (const [sender, msgs] of Object.entries(data || {}))
      for (const [id, msg] of Object.entries(msgs || {})) {
        const key = sender + '/' + id;
        if (this.seen.has(key)) continue;
        this.seen.add(key);
        const target = this.path(`signals/${this.uid}/${sender}/${id}`);
        const discard = () =>
          remove(target).then(
            () => this.seen.delete(key),
            () => {},
          );
        // Sobras de quem já saiu do canal não devem recriar uma conexão.
        if (!this.members.includes(sender)) {
          void discard();
          continue;
        }
        if ('native' in msg) {
          void this.handleNative(sender, msg)
            .catch((e) => console.warn('[nimbo] sinal do app', sender, e))
            .finally(() => void discard());
          continue;
        }
        const peer = this.ensurePeer(sender);
        // Uma fila por participante: oferta, resposta e candidatos são aplicados na ordem de chegada.
        peer.queue = peer.queue
          .then(() => this.handle(sender, peer, msg))
          .catch((e) => console.warn('[nimbo] sinal', sender, e))
          .finally(() => void discard());
      }
  }

  // Oferta de quem quer assistir a nossa live nativa, ou resposta do motor de quem assistimos.
  private handleNative(sender: string, msg: NativeSignal): Promise<void> {
    if (msg.type === 'answer') return this.nativeIn.onAnswer(sender, msg.native, msg.sdp, msg.nonce);
    const key = sender + ':' + msg.native;
    const run = (this.nativeQueue.get(key) ?? Promise.resolve()).catch(() => {}).then(() => this.answerOffer(sender, msg, key));
    this.nativeQueue.set(key, run);
    return run.finally(() => {
      if (this.nativeQueue.get(key) === run) this.nativeQueue.delete(key);
    });
  }

  private async answerOffer(sender: string, msg: NativeSignal, key: string) {
    const native = () => {
      const live = this.locals.get(msg.native);
      return Boolean(live && isNativeLive(live.stream) && this.members.includes(sender));
    };
    if (!native()) return;
    const previous = this.nativeOut.get(key);
    if (previous !== undefined) {
      this.nativeOut.delete(key);
      void nativeMedia?.close(previous)?.catch(() => {});
    }
    const { id, answer } = await answerNative(msg.sdp);
    // A live pode ter acabado (ou a pessoa saído) enquanto o motor respondia.
    if (!native()) {
      void nativeMedia?.close(id)?.catch(() => {});
      return;
    }
    this.nativeOut.set(key, id);
    await this.send(sender, { type: 'answer', sdp: answer, native: msg.native, nonce: msg.nonce });
  }

  // Fecha no motor as conexões de quem nos assistia (um participante, um tipo de live, ou todos).
  private closeNativeOut(match: (uid: string, kind: string) => boolean) {
    for (const [key, id] of [...this.nativeOut]) {
      const i = key.lastIndexOf(':');
      if (!match(key.slice(0, i), key.slice(i + 1))) continue;
      this.nativeOut.delete(key);
      void nativeMedia?.close(id)?.catch(() => {});
    }
  }

  private send(to: string, msg: Signal) {
    return push(this.path(`signals/${to}/${this.uid}`), clean(msg)).then(() => undefined);
  }

  private ensurePeer(id: string): Peer {
    const existing = this.peers.get(id);
    if (existing) return existing;
    const pc = new RTCPeerConnection(this.ice);
    // "Perfect negotiation": em colisão de ofertas, o lado educado cede e o outro mantém a sua.
    const peer: Peer = {
      pc,
      polite: this.uid > id,
      makingOffer: false,
      ignoreOffer: false,
      candidates: [],
      transceivers: {},
      queue: Promise.resolve(),
      checkingSince: 0,
      iceRestarts: 0,
      lastIceRestart: 0,
      hardware: new Set(),
      order: 'natural',
      roundAt: 0,
      holding: false,
      held: [],
      firstRemoteAt: 0,
      waiting: false,
      remoteUfrag: '',
      timers: [],
    };
    this.peers.set(id, peer);
    this.beginRound(id, peer);
    pc.onnegotiationneeded = async () => {
      try {
        peer.makingOffer = true;
        await pc.setLocalDescription();
        const desc = pc.localDescription!;
        await this.send(id, { type: desc.type as 'offer', sdp: this.outgoing(peer, desc) });
      } catch (e) {
        console.warn('[nimbo] oferta', id, e);
      } finally {
        peer.makingOffer = false;
      }
    };
    pc.onicecandidate = ({ candidate }) => {
      if (!candidate?.candidate) return;
      // Ordem 'me': o outro lado só recebe os meus endereços depois que eu já mandei para os dele.
      if (peer.holding) peer.held.push(candidate.toJSON());
      else void this.send(id, { type: 'ice', candidate: candidate.toJSON() }).catch(() => {});
    };
    pc.oniceconnectionstatechange = () => {
      console.info('[nimbo] ICE', id.slice(0, 5), pc.iceConnectionState);
      if (pc.iceConnectionState === 'connected' || pc.iceConnectionState === 'completed') peer.iceRestarts = 0;
      if (pc.iceConnectionState === 'failed') this.newRoute(id, peer);
    };
    pc.onconnectionstatechange = () => {
      console.info('[nimbo] conexão', id.slice(0, 5), pc.connectionState);
      if (pc.connectionState === 'connected') {
        this.failed.delete(id);
        this.roundConnected(id, peer);
      } else if (pc.connectionState === 'failed') this.failed.add(id);
      this.emit();
    };
    pc.ontrack = ({ track, streams }) => {
      const stream = streams[0] || new MediaStream([track]);
      const byId = (this.remote[id] ??= {});
      byId[stream.id] = stream;
      stream.onremovetrack = () => {
        if (!stream.getTracks().length && this.remote[id]?.[stream.id] === stream)
          delete this.remote[id][stream.id];
        this.emit();
      };
      track.onunmute = () => this.emit();
      this.emit();
    };
    for (const kind of this.locals.keys()) this.syncSenders(peer, kind);
    return peer;
  }

  // Começa uma rodada de procura de caminho com alguém (conexão nova ou "rota nova") e decide quem
  // manda o primeiro pacote nela. Ver iceOrder.ts.
  private beginRound(id: string, peer: Peer) {
    const now = Date.now();
    // Os dois lados pediram rota nova quase juntos: é a mesma rodada.
    if (peer.roundAt && now - peer.roundAt < SAME_ROUND_MS) return;
    this.roundFailed(id, peer);
    const attempt = this.iceAttempts[id] ?? 0;
    this.iceAttempts[id] = attempt + 1;
    for (const timer of peer.timers.splice(0)) clearTimeout(timer);
    // Endereços guardados da rodada anterior não servem para a nova.
    if (peer.roundAt) peer.candidates = [];
    peer.order = forcedOrder() ?? orderFor(attempt, this.uid < id, mustLead());
    peer.roundAt = now;
    peer.held = [];
    peer.firstRemoteAt = 0;
    peer.holding = peer.order === 'me';
    peer.waiting = peer.order === 'them';
    if (peer.order === 'natural') return;
    console.info('[nimbo] caminho com', id.slice(0, 5), 'tentativa', attempt + 1, 'primeiro pacote:', peer.order);
    // Teto: nenhuma espera passa daqui (por exemplo, os dois lados segurando os endereços).
    peer.timers.push(
      setTimeout(() => {
        this.releaseHeld(id, peer);
        this.stopWaiting(peer);
      }, ROUND_MAX_MS),
    );
  }

  // A rodada anterior acabou sem conectar: anota quem tinha mandado primeiro nela.
  private roundFailed(id: string, peer: Peer) {
    if (!peer.roundAt || peer.pc.connectionState === 'connected' || !peer.pc.remoteDescription) return;
    (this.iceFailed[id] ??= new Set()).add(leaderOf(peer.order, peer.pc.localDescription?.type === 'answer'));
  }

  private roundConnected(id: string, peer: Peer) {
    const leader = leaderOf(peer.order, peer.pc.localDescription?.type === 'answer');
    remember(lesson(leader, this.iceFailed[id] ?? new Set()));
    this.iceAttempts[id] = 0;
    delete this.iceFailed[id];
    this.releaseHeld(id, peer);
    this.stopWaiting(peer);
  }

  // "Rota nova": o navegador refaz a procura de caminho, com portas novas, numa rodada nova.
  private newRoute(id: string, peer: Peer) {
    this.beginRound(id, peer);
    peer.pc.restartIce();
  }

  // Oferta ou resposta que sai: sem os meus endereços enquanto eu os estiver segurando.
  private outgoing(peer: Peer, desc: RTCSessionDescription) {
    return peer.holding ? withoutCandidates(desc.toJSON()) : desc.toJSON();
  }

  // Um endereço do outro lado foi aplicado. Segurando os meus (ordem 'me'), a partir daqui o
  // navegador já manda testes para ele: quando todos os pares tiverem saído, entrego os meus.
  private remoteAdded(id: string, peer: Peer) {
    if (!peer.holding || peer.firstRemoteAt) return;
    const round = (peer.firstRemoteAt = Date.now());
    const check = async () => {
      if (!peer.holding || peer.firstRemoteAt !== round || peer.pc.signalingState === 'closed') return;
      const waited = Date.now() - round;
      let sent = false;
      if (waited >= HOLD_MIN_MS && waited < HOLD_MAX_MS) {
        const stats = await peer.pc.getStats().catch(() => null);
        let pairs = 0;
        let pending = 0;
        stats?.forEach((r: Record<string, unknown>) => {
          if (r.type !== 'candidate-pair') return;
          pairs++;
          if (!r.requestsSent) pending++;
        });
        sent = pairs > 0 && pending === 0;
      }
      if (sent || waited >= HOLD_MAX_MS) this.releaseHeld(id, peer);
      else peer.timers.push(setTimeout(() => void check(), 150));
    };
    peer.timers.push(setTimeout(() => void check(), HOLD_MIN_MS));
  }

  private releaseHeld(id: string, peer: Peer) {
    if (!peer.holding) return;
    peer.holding = false;
    console.info('[nimbo] endereços entregues a', id.slice(0, 5), 'após', Date.now() - peer.roundAt, 'ms:', peer.held.length);
    for (const candidate of peer.held.splice(0)) void this.send(id, { type: 'ice', candidate }).catch(() => {});
  }

  // Ordem 'them': a oferta e a resposta já estão aplicadas; o outro lado tem um tempo para mandar
  // primeiro antes de os endereços dele valerem aqui.
  private scheduleWaitEnd(peer: Peer) {
    if (!peer.waiting || !peer.pc.remoteDescription || !peer.pc.localDescription) return;
    peer.timers.push(setTimeout(() => this.stopWaiting(peer), WAIT_MS));
  }

  private stopWaiting(peer: Peer) {
    if (!peer.waiting) return;
    peer.waiting = false;
    console.info('[nimbo] endereços do outro lado aplicados após', Date.now() - peer.roundAt, 'ms:', peer.candidates.length);
    // Na fila da conexão, para não passar na frente de uma oferta ou resposta ainda sendo aplicada.
    peer.queue = peer.queue
      .then(async () => {
        if (peer.pc.signalingState === 'closed' || !peer.pc.remoteDescription) return;
        for (const c of peer.candidates.splice(0)) await peer.pc.addIceCandidate(c).catch(() => {});
      })
      .catch(() => {});
  }

  // Põe nos envios desta conexão as faixas atuais da live (ou nada, se ela parou). Os canais de envio
  // nunca são desmontados: parar, recomeçar ou trocar de tela só troca a faixa, sem renegociar.
  // Desmontar (transceiver.stop) podia mudar o transporte da conexão inteira e congelar também as
  // lives que chegam pela mesma conexão.
  private syncSenders(peer: Peer, kind: StreamKind) {
    // Live nativa não passa pelo navegador: aqui ela conta como "sem faixas para enviar".
    const local = this.locals.get(kind);
    const live = local && !isNativeLive(local.stream) ? local : undefined;
    const transceivers = peer.transceivers[kind] || [];
    for (const trackKind of ['video', 'audio'] as const) {
      let track = live?.stream.getTracks().find((t) => t.kind === trackKind) || null;
      if (track && live?.paused && trackKind === 'video') track = (this.pause ??= createPauseTrack()).track;
      const existing = transceivers.find(
        (t) => t.receiver.track.kind === trackKind && t.currentDirection !== 'stopped',
      );
      if (existing) {
        if (existing.sender.track !== track) void existing.sender.replaceTrack(track).catch(() => {});
        if (track && live && trackKind === 'video') void this.applyQuality(existing.sender, live.bitrate);
      } else if (track && live) {
        const added = peer.pc.addTransceiver(track, {
          direction: 'sendonly',
          streams: [live.announced],
          sendEncodings: trackKind === 'video' ? [{ maxBitrate: live.bitrate }] : undefined,
        });
        if (trackKind === 'video' && this.hardware && this.hardwareSenders() < MAX_HARDWARE_SENDERS && preferH264(added))
          peer.hardware.add(added);
        transceivers.push(added);
      }
    }
    if (transceivers.length) peer.transceivers[kind] = transceivers;
  }

  // Envios de vídeo que hoje preferem o codificador da placa de vídeo, somando todas as conexões.
  private hardwareSenders() {
    let n = 0;
    for (const peer of this.peers.values()) n += peer.hardware.size;
    return n;
  }

  // Aplica no envio o nível de qualidade atual desta conexão sobre o bitrate escolhido.
  private async applyQuality(sender: RTCRtpSender, bitrate: number) {
    const level = LEVELS[this.quality.get(sender)?.level ?? 0];
    const params = sender.getParameters();
    const encoding = params.encodings?.[0];
    if (!encoding) return;
    const maxBitrate = Math.round(bitrate * level.bitrate);
    if (
      encoding.maxBitrate === maxBitrate &&
      (encoding.scaleResolutionDownBy ?? 1) === level.scale &&
      encoding.maxFramerate === level.maxFps
    )
      return;
    encoding.maxBitrate = maxBitrate;
    encoding.scaleResolutionDownBy = level.scale;
    if (level.maxFps) encoding.maxFramerate = level.maxFps;
    else delete encoding.maxFramerate;
    await sender.setParameters(params).catch(() => {});
  }

  // Bytes já contados por conexão que passa pelo servidor de retransmissão.
  private relayCounted = new WeakMap<RTCPeerConnection, number>();
  // A máquina codifica H.264 pela placa de vídeo (descoberto ao abrir a primeira live).
  private hardware = false;

  // A cada minuto, soma ao contador do mês o que chegou por TURN (é o que o serviço cobra: dados
  // saindo do servidor para cada app). Conexões diretas não contam.
  private async reportRelayUsage() {
    if (!this.joined || this.closed) return;
    let total = 0;
    const connections = [...this.peers.values()].map((p) => p.pc).concat(this.nativeIn.connections());
    for (const pc of connections) {
      const peer = { pc };
      const stats = await peer.pc.getStats().catch(() => null);
      if (!stats) continue;
      const byId = new Map<string, Record<string, unknown>>();
      stats.forEach((r) => byId.set(r.id, r as Record<string, unknown>));
      let received = 0;
      stats.forEach((r: Record<string, unknown>) => {
        if (r.type !== 'candidate-pair' || r.state !== 'succeeded') return;
        const local = byId.get(r.localCandidateId as string);
        if (local?.candidateType === 'relay') received += Number(r.bytesReceived || 0);
      });
      if (!received) continue;
      const before = this.relayCounted.get(peer.pc) || 0;
      if (received > before) total += received - before;
      this.relayCounted.set(peer.pc, received);
    }
    if (total > 0) await addTurnUsage(total).catch(() => {});
  }

  // A cada 3 s, mede cada envio de vídeo (perda relatada por quem assiste e se falta banda) e
  // ajusta o nível só daquela conexão. Os primeiros 15 s de cada live ficam de fora: a estimativa
  // de banda ainda está subindo.
  private async adaptQuality() {
    if (!this.joined || this.closed) return;
    for (const peer of this.peers.values()) {
      if (peer.pc.connectionState !== 'connected') continue;
      const senders: Array<{ sender: RTCRtpSender; live: LocalLive }> = [];
      for (const [kind, transceivers] of Object.entries(peer.transceivers)) {
        const live = this.locals.get(kind as StreamKind);
        const video = transceivers?.find((t) => t.sender.track?.kind === 'video');
        if (live && video && !live.paused && Date.now() - live.startedAt > 15000) senders.push({ sender: video.sender, live });
      }
      for (const { sender, live } of senders) {
        const stats = await sender.getStats().catch(() => null);
        if (!stats) continue;
        let loss = 0;
        let limited = false;
        let available = 0;
        stats.forEach((r) => {
          if (r.type === 'remote-inbound-rtp' && typeof r.fractionLost === 'number') loss = r.fractionLost;
          if (r.type === 'outbound-rtp') limited = r.qualityLimitationReason === 'bandwidth';
          if (r.type === 'candidate-pair' && r.nominated && r.availableOutgoingBitrate)
            available = r.availableOutgoingBitrate / senders.length;
        });
        const state = this.quality.get(sender) ?? { level: 0, bad: 0, good: 0 };
        const current = live.bitrate * LEVELS[state.level].bitrate;
        const next = nextQuality(state, { loss, limited, available, current });
        this.quality.set(sender, next);
        if (next.level !== state.level) {
          console.info('[nimbo] qualidade', next.level, 'perda', loss.toFixed(3), 'banda', Math.round(available / 1000), 'kbps');
          await this.applyQuality(sender, live.bitrate);
        }
      }
    }
  }

  private async handle(id: string, peer: Peer, msg: Signal) {
    const { pc } = peer;
    if (pc.signalingState === 'closed') return;
    if (msg.type === 'ice') {
      // Sem a oferta/resposta aplicada ainda, ou esperando o outro lado mandar primeiro (ordem 'them').
      if (!pc.remoteDescription || peer.waiting) {
        peer.candidates.push(msg.candidate);
        return;
      }
      try {
        await pc.addIceCandidate(msg.candidate);
        this.remoteAdded(id, peer);
      } catch (e) {
        if (!peer.ignoreOffer) throw e;
      }
      return;
    }
    const collision = msg.type === 'offer' && (peer.makingOffer || pc.signalingState !== 'stable');
    peer.ignoreOffer = !peer.polite && collision;
    if (peer.ignoreOffer) return;
    // Oferta com rodada de rotas nova (o outro lado pediu "rota nova"): começa a rodada aqui também.
    const ufrag = iceUfrag(msg.sdp.sdp);
    if (msg.type === 'offer' && peer.remoteUfrag && ufrag && ufrag !== peer.remoteUfrag) this.beginRound(id, peer);
    if (ufrag) peer.remoteUfrag = ufrag;
    await pc.setRemoteDescription(msg.sdp); // rollback implícito quando há colisão
    if (!peer.waiting) {
      const pending = peer.candidates.splice(0);
      for (const c of pending) await pc.addIceCandidate(c).catch(() => {});
      if (pending.length || /^a=candidate:/m.test(msg.sdp.sdp || '')) this.remoteAdded(id, peer);
    }
    if (msg.type === 'offer') {
      await pc.setLocalDescription();
      const desc = pc.localDescription!;
      await this.send(id, { type: 'answer', sdp: this.outgoing(peer, desc) });
    }
    this.scheduleWaitEnd(peer);
  }

  private closePeer(id: string) {
    const peer = this.peers.get(id);
    if (!peer) return;
    peer.pc.onnegotiationneeded = null;
    this.roundFailed(id, peer);
    for (const timer of peer.timers.splice(0)) clearTimeout(timer);
    peer.pc.close();
    this.peers.delete(id);
    delete this.remote[id];
    if (!this.members.includes(id)) this.closeNativeOut((uid) => uid === id);
  }

  // Botão "Tentar de novo": se o vídeo já chegou e só a rota caiu, pede uma rota nova; se nunca
  // chegou, reconecta do zero.
  retry(id: string) {
    // Lives enviadas pelo motor do app têm conexão própria: refaz essas primeiro.
    this.nativeIn.reset(id);
    this.nativeIn.sync(this.broadcasts, this.members, this.uid);
    const lives = Object.values(this.broadcasts[id] || {});
    if (lives.length && lives.every((live) => live?.native)) {
      this.emit();
      return;
    }
    const peer = this.peers.get(id);
    this.failed.delete(id);
    if (peer && Object.keys(this.remote[id] || {}).length) {
      this.newRoute(id, peer);
      this.emit();
      return;
    }
    void this.resync();
  }

  // Reconexão completa, igual a recarregar a página: uma sessão nova faz cada pessoa que está
  // transmitindo descartar a conexão antiga com a gente e mandar uma oferta nova. Resolve o caso
  // em que uma das pontas caiu e voltou e a conexão ficou perdida sem ninguém refazer.
  private async resync() {
    if (!this.joined || this.closed || !this.online) return;
    this.lastResync = Date.now();
    this.missingSince = {};
    console.info('[nimbo] reconectando o canal');
    await this.registerPresence(true).catch((e) => this.onIssue(String(e)));
    this.emit();
  }

  // Live anunciada que não chega em 20 s dispara uma reconexão (no máximo uma a cada 45 s e três
  // seguidas). Conexões que falharam de vez (rede bloqueando P2P) ficam com o botão manual.
  private checkMissing() {
    if (!this.joined || !this.online) return;
    const now = Date.now();
    // Caminho de rede que não aparece em 8 s: pede uma rota nova (até 3 vezes, a cada 12 s), em
    // vez de esperar o navegador desistir de vez, o que pode levar mais de 30 s.
    for (const [id, peer] of this.peers) {
      // Conta a partir de quando já existe oferta/resposta e a conexão ainda não achou caminho
      // (com a rede travada ela pode ficar em "new" sem nem passar para "checking").
      const negotiating =
        peer.pc.remoteDescription && (peer.pc.connectionState === 'new' || peer.pc.connectionState === 'connecting');
      if (!negotiating) peer.checkingSince = 0;
      else peer.checkingSince ||= now;
      const stuck = peer.checkingSince && now - peer.checkingSince > 8000;
      if (stuck && now - peer.lastIceRestart > 12000 && peer.iceRestarts < 3) {
        peer.iceRestarts++;
        peer.lastIceRestart = now;
        peer.checkingSince = now;
        console.info('[nimbo] rota nova para', id.slice(0, 5), 'tentativa', peer.iceRestarts);
        this.newRoute(id, peer);
      }
    }
    const waiting = Object.keys(this.broadcasts).filter(
      (id) =>
        id !== this.uid &&
        this.members.includes(id) &&
        !this.failed.has(id) &&
        !Object.keys(this.remote[id] || {}).length &&
        // Refazer as conexões do navegador não ajuda uma live nativa (ela tem as próprias tentativas)
        // e faria piscar as outras lives do canal.
        Object.values(this.broadcasts[id] || {}).some((live) => live && !live.native),
    );
    if (!waiting.length) this.autoResyncs = 0;
    for (const id of Object.keys(this.missingSince)) if (!waiting.includes(id)) delete this.missingSince[id];
    for (const id of waiting) this.missingSince[id] ??= now;
    // Logo depois de entrar: 6 s sem a live e a primeira reconexão não espera o intervalo.
    const early = now - this.sessionStart < 30000;
    const stuck = waiting.some((id) => now - this.missingSince[id] > (early ? 6000 : 20000));
    const gap = early && this.autoResyncs === 0 ? 0 : 45000;
    if (stuck && now - this.lastResync > gap && this.autoResyncs < 3) {
      this.autoResyncs++;
      void this.resync();
    }
  }

  // Para suporte: no console do navegador, rode nimboDebug().
  async diagnostics(): Promise<Array<PeerDiagnostics | NativeDiagnostics | EngineHealth>> {
    const native = this.nativeIn.diagnostics((uid) => this.apps[uid] || 'não informado (site antigo)');
    const peers = await Promise.all(
      [...this.peers.entries()].map(async ([id, { pc }]) => {
        const stats = await pc.getStats();
        const byId = new Map<string, Record<string, unknown>>();
        stats.forEach((r) => byId.set(r.id, r as Record<string, unknown>));
        let route = 'nenhuma';
        let videoBytesIn = 0;
        let videoBytesOut = 0;
        let framesIn = 0;
        // Tipos de caminho que cada lado ofereceu (host = rede local, srflx = internet direta,
        // relay = servidor TURN) e como foram os testes de pares: mostram se a rede bloqueia P2P.
        const localTypes = new Set<string>();
        const remoteTypes = new Set<string>();
        const pairs: Record<string, number> = {};
        const encoders = new Set<string>();
        stats.forEach((r: Record<string, unknown>) => {
          if (r.type === 'local-candidate') localTypes.add(`${r.candidateType}/${r.protocol}`);
          if (r.type === 'remote-candidate') remoteTypes.add(`${r.candidateType}/${r.protocol}`);
          if (r.type === 'candidate-pair') pairs[String(r.state)] = (pairs[String(r.state)] || 0) + 1;
        });
        stats.forEach((r: Record<string, unknown>) => {
          if (r.type === 'candidate-pair' && r.state === 'succeeded' && r.nominated) {
            const local = byId.get(r.localCandidateId as string);
            const remote = byId.get(r.remoteCandidateId as string);
            route = `${local?.candidateType}/${local?.protocol} -> ${remote?.candidateType}`;
          }
          if (r.kind === 'video' && r.type === 'inbound-rtp') {
            videoBytesIn += Number(r.bytesReceived || 0);
            framesIn += Number(r.framesDecoded || 0);
          }
          if (r.kind === 'video' && r.type === 'outbound-rtp') {
            videoBytesOut += Number(r.bytesSent || 0);
            if (r.encoderImplementation) encoders.add(`${String(r.encoderImplementation).slice(0, 40)}${r.powerEfficientEncoder ? ' (placa de vídeo)' : ''}`);
          }
        });
        return {
          peer: id.slice(0, 5),
          connection: pc.connectionState,
          ice: pc.iceConnectionState,
          signaling: pc.signalingState,
          route,
          videoBytesIn,
          videoBytesOut,
          framesIn,
          localCandidates: [...localTypes].join(' ') || 'nenhum',
          remoteCandidates: [...remoteTypes].join(' ') || 'nenhum',
          pairs: Object.entries(pairs).map(([k, v]) => `${k}:${v}`).join(' ') || 'nenhum',
          iceRestarts: this.peers.get(id)?.iceRestarts || 0,
          firstPacket: `${this.peers.get(id)?.order || 'natural'} (rodada ${this.iceAttempts[id] ?? 0})${mustLead() ? ', esta rede manda primeiro' : ''}`,
          encoder: [...encoders].join(', ') || 'nenhum',
        };
      }),
    );
    // Como o motor de cada pessoa que transmite pelo app está mandando a live (ver publishHealth).
    const health = await get(this.path('health')).then(
      (snap) => (snap.val() || {}) as Record<string, Record<string, string>>,
      () => ({}) as Record<string, Record<string, string>>,
    );
    const motores = Object.fromEntries(Object.entries(health).map(([uid, lives]) => [uid.slice(0, 5), lives]));
    return [...peers, ...native, ...(Object.keys(motores).length ? [{ motores }] : [])];
  }

  async startBroadcast(stream: MediaStream, kind: StreamKind, bitrate: number): Promise<void> {
    const running = this.locals.get(kind);
    // De uma live nativa para outra, a captura nova já está no motor: parar a antiga derrubaria as duas.
    if (running && isNativeLive(running.stream) && isNativeLive(stream))
      return this.replaceSource(kind, stream, bitrate);
    if (running) await this.stopBroadcast(kind);
    let announced = this.announced.get(kind);
    if (!announced) this.announced.set(kind, (announced = new MediaStream()));
    // Com a captura já ativa, descobre se dá para codificar pela placa de vídeo (ver hwcodec.ts).
    // A resposta fica guardada: só a primeira live da semana espera o teste (até ~4 s).
    if (!isNativeLive(stream)) this.hardware = await hardwareH264();
    this.locals.set(kind, { stream, announced, bitrate, game: nativeGame(stream) || undefined, startedAt: Date.now() });
    this.watchEnded(stream, kind);
    setTimeout(() => void this.publishPreview(kind).catch(() => {}), PREVIEW_FIRST_MS);
    try {
      await this.publishStream(kind);
    } catch (e) {
      await this.stopBroadcast(kind);
      throw e;
    }
    // Live nativa não usa a conexão do navegador: quem assiste é que procura o motor.
    if (!isNativeLive(stream))
      for (const id of this.members) if (id !== this.uid) this.syncSenders(this.ensurePeer(id), kind);
    this.emit();
  }

  // O usuário clicou em "Parar compartilhamento" na barra do navegador.
  private watchEnded(stream: MediaStream, kind: StreamKind) {
    stream.getVideoTracks()[0]?.addEventListener('ended', () => {
      if (this.locals.get(kind)?.stream === stream) void this.stopBroadcast(kind);
    });
  }

  // Troca a fonte (outra tela ou janela) sem encerrar a live: só a faixa enviada muda, então quem
  // assiste continua no mesmo player, sem renegociar o vídeo.
  async replaceSource(kind: StreamKind, stream: MediaStream, bitrate: number): Promise<void> {
    const live = this.locals.get(kind);
    if (!live) return this.startBroadcast(stream, kind, bitrate);
    const old = live.stream;
    live.stream = stream;
    live.bitrate = bitrate;
    live.game = nativeGame(stream) || undefined;
    live.paused = false;
    this.watchEnded(stream, kind);
    setTimeout(() => void this.publishPreview(kind).catch(() => {}), PREVIEW_FIRST_MS);
    for (const peer of this.peers.values()) this.syncSenders(peer, kind);
    // Live nativa: a captura já trocou de fonte no motor; só a prévia antiga é fechada. O anúncio é
    // refeito porque a fonte nova pode ter (ou não ter) som.
    releaseNativePreview(old);
    if (isNativeLive(stream)) void this.publishStream(kind).catch(() => {});
    old.getTracks().forEach((t) => t.stop());
    this.emit();
  }

  // Encerra a live só se ela ainda for desta captura (o jogo fechou depois de uma troca de fonte).
  async stopIfCurrent(kind: StreamKind, stream: MediaStream) {
    if (this.locals.get(kind)?.stream === stream) await this.stopBroadcast(kind);
  }

  // O jogo transmitido saiu (ou voltou) para a frente. Vale só para a live atual desse tipo.
  setPaused(kind: StreamKind, stream: MediaStream, paused: boolean) {
    const live = this.locals.get(kind);
    if (!live || live.stream !== stream || Boolean(live.paused) === paused) return;
    live.paused = paused;
    // Live nativa: quem pausa é o motor, que manda uma tela escura para todos.
    if (isNativeLive(live.stream)) void nativeMedia?.pause?.(paused)?.catch(() => {});
    for (const peer of this.peers.values()) this.syncSenders(peer, kind);
    this.emit();
  }

  async stopBroadcast(kind?: StreamKind) {
    const kinds = kind ? [kind] : [...this.locals.keys()];
    for (const k of kinds) {
      const live = this.locals.get(k);
      if (!live) continue;
      this.locals.delete(k);
      for (const peer of this.peers.values()) this.syncSenders(peer, k);
      if (isNativeLive(live.stream)) {
        this.closeNativeOut((_uid, kind) => kind === k);
        stopNative(live.stream);
      }
      live.stream.getTracks().forEach((t) => t.stop());
      this.emit();
      await remove(this.path(`streams/${this.uid}/${k}`)).catch(() => {});
      await remove(this.path(`previews/${this.uid}/${k}`)).catch(() => {});
      delete this.healthSent[k];
      await remove(this.path(`health/${this.uid}/${k}`)).catch(() => {});
    }
  }

  async leave() {
    await this.stopBroadcast();
    this.pause?.stop();
    this.pause = null;
    this.joined = false;
    this.unsubs.forEach((u) => u());
    this.unsubs = [];
    this.previewsOff?.();
    this.previewsOff = null;
    for (const id of [...this.peers.keys()]) this.closePeer(id);
    this.nativeIn.closeAll();
    await onDisconnect(this.streamsRef)
      .cancel()
      .catch(() => {});
    await onDisconnect(this.memberRef)
      .cancel()
      .catch(() => {});
    await onDisconnect(this.watchingRef)
      .cancel()
      .catch(() => {});
    await onDisconnect(this.path(`previews/${this.uid}`))
      .cancel()
      .catch(() => {});
    await onDisconnect(this.path(`health/${this.uid}`))
      .cancel()
      .catch(() => {});
    this.healthSent = {};
    await remove(this.path(`health/${this.uid}`)).catch(() => {});
    if (!this.replaced) await remove(this.watchingRef).catch(() => {});
    // Trocada por outra sessão da mesma conta: o registro de presença agora é dela.
    if (!this.replaced) await remove(this.memberRef).catch(() => {});
    this.emit();
    this.closed = true;
  }

  // Encerramento síncrono para fechamento da aba: o onDisconnect cuida do banco.
  dispose() {
    this.closed = true;
    this.pause?.stop();
    this.unsubs.forEach((u) => u());
    for (const live of this.locals.values()) {
      if (isNativeLive(live.stream)) stopNative(live.stream);
      live.stream.getTracks().forEach((t) => t.stop());
    }
    this.nativeIn.closeAll();
    for (const peer of this.peers.values()) peer.pc.close();
    this.peers.clear();
  }
}
