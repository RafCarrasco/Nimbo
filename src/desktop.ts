// Ponte com o app Nimbo para Windows (desktop/preload.cjs). No navegador `desktop` é undefined.
export type Result<T> = { ok: true; value: T } | { ok: false; error: string };

// Uma tela ou janela que o app em Rust consegue transmitir (seletor em components/SourcePicker.tsx).
export type NativeSource = {
  // Opaco; não muda enquanto o seletor está aberto.
  id: string;
  kind: 'screen' | 'window';
  // "Tela 1" ou o título da janela.
  title: string;
  // Nome do executável sem extensão; vazio para telas.
  app: string;
  minimized: boolean;
  fullscreen: boolean;
  // Parece um jogo: aparece primeiro na lista.
  game: boolean;
  // O que entregar ao media.start.
  source: { monitor: number } | { window: number };
  // Processo dono da janela, para o áudio do jogo.
  pid?: number;
};

type DesktopBridge = {
  version: number;
  signIn(): Promise<Result<{ idToken: string; accessToken: string }>>;
  cancelSignIn(): Promise<void>;
  setCaptureAudio(wanted: boolean): Promise<void>;
  startAudio(): Promise<Result<{ id: string; label: string } | null>>;
  stopAudio(id: string): Promise<void>;
  onAudio(id: string, onData: (chunk: Uint8Array) => void, onEnd: (error: string) => void): () => void;
  // A partir do app 0.3.2: aviso de atualização baixada, mostrado pelo site.
  watchUpdate?(onReady: (info: { version: string }) => void): Promise<Result<{ version: string } | null>>;
  // App em Rust: `false` quando não havia atualização baixada para instalar. Electron: nada.
  installUpdate?(): Promise<Result<boolean> | void>;
  // App em Rust 0.5.7+: confere agora e devolve a versão baixada, se houver.
  checkUpdate?(): Promise<Result<{ version: string } | null>>;
  // A partir do app 0.3.8: progresso do download da atualização (0 a 100).
  onUpdateProgress?(onProgress: (percent: number) => void): () => void;
  // A partir do app 0.3.4: avisa quando o jogo transmitido sai ou volta para a frente.
  startGameWatch?(): Promise<Result<{ id: string; label: string } | null>>;
  stopGameWatch?(id: string): Promise<void>;
  onGameState?(id: string, onChange: (active: boolean) => void): () => void;
  // A partir do app 0.4.1: o processo do jogo terminou.
  onGameEnded?(id: string, onEnded: () => void): () => void;
  // Só no app em Rust: o motor nativo captura, codifica uma vez e envia para todos (live/native.ts).
  engine?: 'rust';
  // Versão do app em Rust (o user agent dele não informa).
  appVersion?: string;
  // App em Rust 0.6.0+: atalhos que valem com o Nimbo atrás de outro programa (lib/shortcuts.ts).
  shortcuts?: {
    // Troca todos os atalhos de uma vez: ação → "Ctrl+Shift+F9" (teclas pelo `KeyboardEvent.code`).
    // Devolve, por ação, null (valendo) ou o motivo de não ter dado. `onPressed` recebe cada toque.
    // `shared` (app 0.6.1+): ações cujo atalho o app só escuta, porque o Windows não deixa registrar
    // (o F12, ou uma combinação que outro programa já pegou); a tecla vale nos dois programas.
    set(
      bindings: Record<string, string>,
      onPressed: (action: string) => void,
    ): Promise<Result<Record<string, string | null>> & { shared?: string[] }>;
    // Traz a janela do Nimbo para a frente.
    show(): Promise<Result<null>>;
  };
  // App em Rust 0.6.0+: segundos sem tocar no teclado ou no mouse, em qualquer programa.
  idleSeconds?(): Promise<Result<number>>;
  media?: {
    // source nulo = tela principal. Chamar de novo troca a fonte sem derrubar quem assiste.
    start(
      source: { monitor: number } | { window: number } | null,
      quality: { fps: number; bitrate: number; maxHeight: number },
      // audio: "system" = tudo menos o próprio Nimbo; { app: pid } = só aquele programa; sem o campo, sem som.
      // watch: processo do jogo, para saber quando ele sai da frente ou fecha (ver state).
      options?: { audio?: 'system' | { app: number }; watch?: number },
      // App 0.6.4+: `monitor` diz se a captura acabou sendo de um monitor inteiro (a janela pedida cobre a
      // tela, como um jogo que estava minimizado e voltou em tela cheia). Antes disso, não vem valor.
    ): Promise<Result<{ monitor?: boolean } | null>>;
    // Live pausada: quem assiste vê uma tela escura no lugar da captura.
    pause?(paused: boolean): Promise<Result<null>>;
    // capturing: a fonte ainda existe. foreground: o jogo vigiado está na frente (null = não se sabe
    // ou não há jogo vigiado). ended: o processo do jogo terminou.
    // O resto é o motor contando como está mandando: quantos assistem, codificador e resolução,
    // taxa pedida e produzida (bits por segundo) e, do app 0.5.9 em diante, o que limita a taxa.
    state?(): Promise<
      Result<{
        capturing: boolean;
        foreground: boolean | null;
        ended: boolean;
        viewers?: number;
        encoder?: string;
        targetBitrate?: number;
        producedBitrate?: number;
        lowestEstimate?: number;
        lossLimit?: number;
      }>
    >;
    // Oferta WebRTC de um espectador (JSON) → identificador da conexão e resposta (JSON).
    accept(offer: string): Promise<Result<{ id: number; answer: string }>>;
    close(id: number): Promise<void>;
    stop(): Promise<void>;
    // Seletor do que transmitir. Sem `sources` (app mais antigo) a live usa a tela principal.
    sources?(): Promise<Result<NativeSource[]>>;
    // Imagens em data URL, pedidas uma a uma. Miniatura nula = não deu para capturar (minimizada etc.).
    thumbnail?(id: string): Promise<Result<string | null>>;
    icon?(id: string): Promise<Result<string | null>>;
    // App 0.6.1+: a janela em que a pessoa está (a da frente no toque de um atalho global). Null
    // quando é o próprio Nimbo ou a área de trabalho.
    front?(): Promise<Result<NativeSource | null>>;
  };
};
export type NativeMedia = NonNullable<DesktopBridge['media']>;

export const desktop = (window as { nimboDesktop?: DesktopBridge }).nimboDesktop;

export async function desktopSignIn() {
  if (!desktop) throw new Error('Disponível só no app.');
  const result = await desktop.signIn();
  if (!result.ok) throw new Error(result.error);
  return result.value;
}

// Toca o PCM recebido do capturador nativo (48 kHz, estéreo, 16 bits) com até ~200 ms de fila:
// começa com 40 ms de folga e descarta o excesso para a latência não crescer.
const WORKLET = `
class NimboPcm extends AudioWorkletProcessor {
  constructor() {
    super();
    this.queue = [];
    this.offset = 0;
    this.frames = 0;
    this.playing = false;
    this.port.onmessage = (e) => {
      this.queue.push(e.data);
      this.frames += e.data.length / 2;
      while (this.frames > 9600 && this.queue.length > 1) {
        this.frames -= this.queue.shift().length / 2 - this.offset;
        this.offset = 0;
      }
    };
  }
  process(_inputs, outputs) {
    const [left, right] = outputs[0];
    if (!this.playing && this.frames >= 1920) this.playing = true;
    for (let i = 0; i < left.length; i++) {
      const head = this.queue[0];
      if (!this.playing || !head) {
        left[i] = right[i] = 0;
        continue;
      }
      left[i] = head[this.offset * 2] / 32768;
      right[i] = head[this.offset * 2 + 1] / 32768;
      this.frames--;
      if (++this.offset * 2 >= head.length) {
        this.queue.shift();
        this.offset = 0;
      }
    }
    if (!this.queue.length) this.playing = false;
    return true;
  }
}
registerProcessor('nimbo-pcm', NimboPcm);
`;

// Faixa de áudio da fonte escolhida no seletor do app (computador sem o próprio Nimbo, ou só o
// aplicativo escolhido). Null quando a pessoa desmarcou o áudio.
export async function desktopAudioTrack(): Promise<MediaStreamTrack | null> {
  if (!desktop) return null;
  const started = await desktop.startAudio();
  if (!started.ok) throw new Error(started.error);
  if (!started.value) return null;
  const { id } = started.value;
  const context = new AudioContext({ sampleRate: 48000, latencyHint: 'interactive' });
  const url = URL.createObjectURL(new Blob([WORKLET], { type: 'text/javascript' }));
  try {
    await context.audioWorklet.addModule(url);
  } finally {
    URL.revokeObjectURL(url);
  }
  const node = new AudioWorkletNode(context, 'nimbo-pcm', { numberOfInputs: 0, outputChannelCount: [2] });
  const destination = context.createMediaStreamDestination();
  node.connect(destination);
  const unsubscribe = desktop.onAudio(
    id,
    (chunk) => {
      const pcm = new Int16Array(chunk.slice().buffer);
      node.port.postMessage(pcm, [pcm.buffer]);
    },
    (error) => {
      if (error) console.warn('[nimbo] áudio do app parou:', error);
    },
  );
  const track = destination.stream.getAudioTracks()[0];
  const stop = track.stop.bind(track);
  track.stop = () => {
    stop();
    unsubscribe();
    void desktop?.stopAudio(id);
    node.disconnect();
    void context.close();
  };
  return track;
}

// Jogo em tela cheia transmitido pelo monitor: avisa quando ele sai da frente (Alt+Tab) para o
// site mostrar a tela de pausa no lugar da área de trabalho.
export type GameWatch = {
  label: string;
  onChange(cb: (active: boolean) => void): void;
  onEnded(cb: () => void): void;
  stop(): void;
};
const gameWatches = new WeakMap<MediaStream, GameWatch>();
export const gameWatchOf = (stream: MediaStream) => gameWatches.get(stream);

// Liga a vigia à live: o resto do app a encontra por gameWatchOf, e ela para junto com o vídeo.
export function attachGameWatch(stream: MediaStream, watch: GameWatch) {
  gameWatches.set(stream, watch);
  const video = stream.getVideoTracks()[0];
  if (video) {
    const stop = video.stop.bind(video);
    video.stop = () => {
      stop();
      watch.stop();
    };
    video.addEventListener('ended', watch.stop);
  }
}

export async function watchGameFor(stream: MediaStream) {
  if (!desktop?.startGameWatch || !desktop.onGameState) return;
  const started = await desktop.startGameWatch();
  if (!started.ok || !started.value) return;
  const { id, label } = started.value;
  const listeners: Array<(active: boolean) => void> = [];
  let current: boolean | null = null;
  const unsubscribeState = desktop.onGameState(id, (active) => {
    current = active;
    listeners.forEach((cb) => cb(active));
  });
  const endedListeners: Array<() => void> = [];
  let ended = false;
  const unsubscribeEnded = desktop.onGameEnded?.(id, () => {
    ended = true;
    endedListeners.forEach((cb) => cb());
  });
  const unsubscribe = () => {
    unsubscribeState();
    unsubscribeEnded?.();
  };
  let stopped = false;
  const watch: GameWatch = {
    label,
    // Quem se inscreve depois recebe na hora o último estado conhecido.
    onChange: (cb) => {
      listeners.push(cb);
      if (current !== null) cb(current);
    },
    onEnded: (cb) => {
      endedListeners.push(cb);
      if (ended) cb();
    },
    stop: () => {
      if (stopped) return;
      stopped = true;
      unsubscribe();
      void desktop?.stopGameWatch?.(id);
    },
  };
  attachGameWatch(stream, watch);
}
