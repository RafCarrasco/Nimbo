// Aviso de live. Quem está conectado num canal é avisado quando alguém começa uma live em outro canal
// da mesma categoria; sem estar conectado, o Nimbo não avisa de nada (pedido do dono: "só para quando
// estou na categoria"). O sino de cada pessoa, no cartão dela, tira ou devolve os avisos das lives dela.
// As escolhas ficam guardadas neste aparelho.
import type { StreamKind } from '../live/capture';
import type { Broadcasts } from '../live/room';

export type LiveStart = { channelId: string; uid: string; kind: StreamKind };

// As lives que começaram desde a última olhada. `seen` guarda, por canal, as que já estavam no ar. Na
// primeira vez que um canal aparece ele só é anotado (o que já estava no ar não é novidade). Canal cuja
// lista ainda não chegou, ou deixou de chegar (undefined), recomeça do zero quando ela vier.
export function startedLives(
  seen: Map<string, Set<string>>,
  channels: Record<string, Broadcasts | undefined>,
): LiveStart[] {
  const started: LiveStart[] = [];
  for (const id of [...seen.keys()]) if (!(id in channels)) seen.delete(id);
  for (const [channelId, streams] of Object.entries(channels)) {
    if (!streams) {
      seen.delete(channelId);
      continue;
    }
    const now = new Set(
      Object.entries(streams).flatMap(([uid, kinds]) => Object.keys(kinds).map((kind) => `${uid}:${kind}`)),
    );
    const before = seen.get(channelId);
    seen.set(channelId, now);
    if (!before) continue;
    for (const key of now) {
      if (before.has(key)) continue;
      const i = key.lastIndexOf(':');
      started.push({ channelId, uid: key.slice(0, i), kind: key.slice(i + 1) as StreamKind });
    }
  }
  return started;
}

// A mesma live avisada de novo em seguida (a conexão de quem transmite caiu e voltou): uma vez só.
const recent = new Map<string, number>();
export function firstInAWhile(key: string, now = Date.now(), gap = 30_000) {
  const last = recent.get(key);
  recent.set(key, now);
  return last === undefined || now - last > gap;
}

const KEY = 'nimbo.liveAlerts';
const SYSTEM_KEY = 'nimbo.liveAlerts.system';
const MUTED_KEY = 'nimbo.liveAlerts.muted';
const read = (key: string) => {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
};
const write = (key: string, value: string) => {
  try {
    localStorage.setItem(key, value);
  } catch {
    // Sem armazenamento: vale só até recarregar.
  }
};

// Avisos das lives dos outros canais da categoria. Vem ligado.
export const liveAlertsEnabled = () => read(KEY) !== 'off';
export const setLiveAlertsEnabled = (on: boolean) => write(KEY, on ? 'on' : 'off');

// Notificação do sistema (a do Windows, no app), para quando o Nimbo está minimizado ou atrás de outro
// programa. Vem desligada: precisa da permissão, que só pode ser pedida num clique da pessoa.
export const systemAlertsSupported = () => typeof Notification !== 'undefined';
// Ligada nas configurações e ainda permitida (a permissão pode ser retirada por fora do Nimbo).
export const systemAlertsEnabled = () =>
  systemAlertsSupported() && read(SYSTEM_KEY) === 'on' && Notification.permission === 'granted';
// Devolve se ficou ligada: ao ligar, pede a permissão se ainda não foi dada.
export async function setSystemAlertsEnabled(on: boolean) {
  let ok = false;
  if (on && systemAlertsSupported()) {
    try {
      if (Notification.permission !== 'granted') await Notification.requestPermission();
    } catch {
      // Pedido recusado sem resposta: vale o que a permissão diz.
    }
    ok = Notification.permission === 'granted';
  }
  write(SYSTEM_KEY, ok ? 'on' : 'off');
  return ok;
}

// Mostra o aviso como notificação do sistema, só com o Nimbo fora da frente (na frente, o aviso da
// própria tela basta). Sem som: quem toca o som é o Nimbo, quando os avisos sonoros estão ligados.
export function notifyAway(text: string, tag: string, onClick: () => void) {
  if (!systemAlertsEnabled() || (document.visibilityState === 'visible' && document.hasFocus())) return;
  try {
    const note = new Notification(text, { body: 'Clique para assistir no Nimbo.', tag, icon: '/nimbo-icon-256.png', silent: true });
    note.onclick = () => {
      note.close();
      window.focus();
      onClick();
    };
  } catch {
    // Navegador que só aceita notificação por service worker: fica o aviso da tela.
  }
}

// Texto do sino de uma pessoa, no menu e no cartão dela.
export const BELL_LABEL = 'Avisar das lives';

// Sinos desligados, por conta: { conta: [pessoas] }. Quem não está na lista está com o sino ligado.
type Muted = Record<string, string[]>;
let muted: Muted | null = null;
const listeners = new Set<() => void>();
function load(): Muted {
  if (muted) return muted;
  muted = {};
  try {
    const raw: unknown = JSON.parse(read(MUTED_KEY) || '{}');
    if (raw && typeof raw === 'object')
      for (const [account, list] of Object.entries(raw))
        if (Array.isArray(list)) muted[account] = list.filter((id): id is string => typeof id === 'string');
  } catch {
    // Guardado ilegível: começa do zero.
  }
  return muted;
}

// Para a tela acompanhar a troca do sino (useSyncExternalStore).
export const bellStore = {
  subscribe(listener: () => void) {
    listeners.add(listener);
    return () => void listeners.delete(listener);
  },
  get: load,
};

export const bellOn = (account: string, person: string) => !load()[account]?.includes(person);

export function setBell(account: string, person: string, on: boolean) {
  const all = load();
  const rest = (all[account] || []).filter((id) => id !== person);
  muted = { ...all, [account]: on ? rest : [...rest, person] };
  write(MUTED_KEY, JSON.stringify(muted));
  listeners.forEach((listener) => listener());
}
