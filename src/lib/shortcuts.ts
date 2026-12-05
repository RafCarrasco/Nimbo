// Atalhos globais do app para Windows: teclas que valem com o Nimbo atrás de outro programa (um jogo em
// tela cheia). Quem registra as teclas no Windows é o app (desktop/rust-app/src/shortcuts.rs); aqui
// ficam as ações, a escolha da pessoa (guardada neste aparelho) e a leitura das teclas. No navegador
// não existem: uma página não enxerga o teclado fora dela.
import { desktop } from '../desktop';
import { newer } from './changelog';

// O app 0.6.1 em diante sabe dizer em que janela a pessoa está: a live pelo atalho começa por ela.
const startsInFront = Boolean(desktop?.media?.front);
// Do 0.6.3 em diante, sem janela para transmitir na frente (o próprio Nimbo), ele responde com o jogo aberto.
const findsOpenGame = Boolean(desktop?.appVersion && !newer('0.6.3', desktop.appVersion));
// Do 0.6.4 em diante qualquer tecla do teclado serve de atalho: as que fazem falta nos outros programas
// (uma letra sozinha, o Num Lock, o Ctrl+C) o app só escuta, sem tirar de ninguém.
const anyKey = Boolean(desktop?.appVersion && !newer('0.6.4', desktop.appVersion));
// [ação, nome, o que faz]. O nome da ação vai para o app: só letras minúsculas.
export const SHORTCUTS = [
  [
    'screen',
    'Transmitir a tela',
    !startsInFront
      ? 'Começa ou encerra a sua transmissão. Para começar, o Nimbo vem para a frente para você escolher o que mostrar.'
      : [
          'Começa ou encerra a sua transmissão. Começa pela janela em que você está, sem sair dela.',
          findsOpenGame
            ? 'Com o próprio Nimbo na frente, começa pelo jogo que estiver aberto; sem jogo aberto, abre a escolha do que mostrar.'
            : 'Com o próprio Nimbo na frente, abre a escolha do que mostrar.',
          'Com a live no ar, apertar em outra janela passa a live para ela; na janela transmitida ou no Nimbo, encerra.',
        ].join(' '),
  ],
  ['camera', 'Webcam', 'Liga ou desliga a sua webcam no canal.'],
  ['leave', 'Sair do canal', 'Desconecta você do canal em que está.'],
  ['show', 'Mostrar o Nimbo', 'Traz a janela do Nimbo para a frente.'],
] as const;
export type ShortcutAction = (typeof SHORTCUTS)[number][0];

/**
 * Por que o atalho de transmitir abriu a escolha em vez de começar direto, para um aviso na tela. Quem
 * aperta o atalho espera a live, não uma lista: sem o motivo, parece defeito. `nimboFocused`: o Nimbo
 * estava em foco no toque. "" quando o app nem sabe começar pela janela da frente (antes do 0.6.1).
 */
export function whyPicker(nimboFocused: boolean) {
  if (!startsInFront) return '';
  if (!nimboFocused) return 'O atalho não achou o que transmitir na janela em foco. Escolha aqui.';
  return findsOpenGame
    ? 'Atalho com o Nimbo em foco e nenhum jogo aberto: escolha o que transmitir.'
    : 'Atalho com o Nimbo em foco: escolha o que transmitir.';
}
// Ação → "Ctrl+Shift+F9": Ctrl, Alt e Shift nesta ordem, e a tecla pelo nome do `KeyboardEvent.code`.
export type Bindings = Partial<Record<ShortcutAction, string>>;

const isAction = (value: string): value is ShortcutAction => SHORTCUTS.some(([id]) => id === value);
export const shortcutName = (action: ShortcutAction) => SHORTCUTS.find(([id]) => id === action)![1];

// Teclas com o mesmo nome em qualquer teclado. As primeiras são as que o app aceita desde o 0.6.0.
const BASIC: Record<string, string> = {
  Space: 'Espaço',
  Insert: 'Insert',
  Delete: 'Delete',
  Home: 'Home',
  End: 'End',
  PageUp: 'Page Up',
  PageDown: 'Page Down',
  Pause: 'Pause',
  ArrowUp: '↑',
  ArrowDown: '↓',
  ArrowLeft: '←',
  ArrowRight: '→',
  NumpadAdd: 'Num +',
  NumpadSubtract: 'Num -',
  NumpadMultiply: 'Num *',
  NumpadDivide: 'Num /',
};
const NAMED: Record<string, string> = {
  ...BASIC,
  Tab: 'Tab',
  Enter: 'Enter',
  Backspace: 'Backspace',
  CapsLock: 'Caps Lock',
  NumLock: 'Num Lock',
  ScrollLock: 'Scroll Lock',
  PrintScreen: 'Print Screen',
  ContextMenu: 'Menu',
  NumpadEnter: 'Num Enter',
  NumpadDecimal: 'Num Del',
  // O ponto do teclado numérico do ABNT2 (o americano não tem essa tecla).
  NumpadComma: 'Num .',
  NumpadEqual: 'Num =',
  AudioVolumeMute: 'Mudo',
  AudioVolumeDown: 'Volume -',
  AudioVolumeUp: 'Volume +',
  MediaPlayPause: 'Tocar/Pausar',
  MediaStop: 'Parar a música',
  MediaTrackNext: 'Próxima faixa',
  MediaTrackPrevious: 'Faixa anterior',
};
// Acento, cedilha e pontuação mudam de lugar entre o ABNT2 e o americano: o nome mostrado é o que a tecla
// escreve no teclado da pessoa (`layout`). Sem essa informação, vale o do teclado americano.
const SYMBOLS: Record<string, string> = {
  Backquote: '`',
  Minus: '-',
  Equal: '=',
  BracketLeft: '[',
  BracketRight: ']',
  Backslash: '\\',
  Semicolon: ';',
  Quote: "'",
  Comma: ',',
  Period: '.',
  Slash: '/',
  IntlBackslash: '\\',
  IntlRo: '/',
  IntlYen: '¥',
};
type KeyboardLayout = { get(code: string): string | undefined };
let layout: KeyboardLayout | null = null;

// "constructor" in {} é verdadeiro, e o nome da tecla vem também do que ficou guardado no aparelho.
const has = (table: Record<string, string>, key: string) => Object.prototype.hasOwnProperty.call(table, key);
const isFunctionKey = (code: string) => /^F([1-9]|1\d|2[0-4])$/.test(code);
const isLetterOrDigit = (code: string) => /^(Key[A-Z]|Digit\d|Numpad\d)$/.test(code);
function keyName(code: string) {
  if (/^Key[A-Z]$/.test(code)) return code.slice(3);
  if (/^Digit\d$/.test(code)) return code.slice(5);
  if (/^Numpad\d$/.test(code)) return 'Num ' + code.slice(6);
  if (isFunctionKey(code)) return code;
  if (has(SYMBOLS, code)) return (layout?.get(code) || SYMBOLS[code]).toUpperCase();
  return has(NAMED, code) ? NAMED[code] : '';
}

/**
 * A tecla de um evento do teclado, pelo nome do `code` (a posição dela no teclado). As teclas de mídia de
 * alguns teclados chegam sem `code`: nelas vale o `key`, que tem o mesmo nome.
 */
export function keyCode(event: KeyboardEvent) {
  return event.code || (has(NAMED, event.key) ? event.key : '');
}

// O que o app anterior ao 0.6.4 exige: lá toda combinação fica só com o Nimbo, e uma letra sozinha
// deixaria de ser digitada no computador inteiro.
const NEEDS_MODIFIER =
  'Nesta versão do app o atalho precisa de Ctrl ou Alt junto com a tecla, ou ser uma tecla de função (F1, F2…). Feche o Nimbo e abra de novo para atualizar: aí qualquer tecla serve.';
const NEEDS_UPDATE = 'Esta versão do app ainda não aceita essa tecla. Feche o Nimbo e abra de novo para atualizar.';
// Combinações que quase todo programa já usa. No app anterior ao 0.6.4 o Windows aceitaria registrar, e aí
// copiar, colar ou fechar janela deixariam de funcionar no computador inteiro com o Nimbo aberto.
const COMMON = new Set([
  ...'ACFNOPRSTVWXYZ'.split('').map((letter) => 'Ctrl+Key' + letter),
  ...['Ctrl+Shift+KeyZ', 'Ctrl+Shift+KeyT', 'Ctrl+Shift+KeyN', 'Alt+F4', 'Alt+Space', 'Ctrl+Alt+Delete'],
  ...['Alt+ArrowLeft', 'Alt+ArrowRight', 'Ctrl+Home', 'Ctrl+End', 'Ctrl+Delete', 'Ctrl+Insert', 'Shift+Insert'],
  ...['Ctrl+ArrowLeft', 'Ctrl+ArrowRight', 'Ctrl+ArrowUp', 'Ctrl+ArrowDown'],
]);
// Ajuda, atualizar e tela cheia: do app 0.6.1 em diante podem ser atalho, porque ele só escuta essas
// teclas e elas continuam valendo no programa da frente. No app 0.6.0 o Nimbo ficaria com elas só para si.
const SHARED_KEYS = new Set(['F1', 'F5', 'F11']);
const sharesKeys = Boolean(desktop?.appVersion && !newer('0.6.1', desktop.appVersion));

/** "" quando a combinação serve de atalho; senão, o motivo. O app confere de novo ao registrar. */
function problemWith(accelerator: string) {
  const parts = accelerator.split('+');
  const code = parts.pop() ?? '';
  const order = parts.map((mod) => ['Ctrl', 'Alt', 'Shift'].indexOf(mod));
  if (!keyName(code) || order.some((at, i) => at < 0 || (i > 0 && at <= order[i - 1]))) return 'Atalho inválido.';
  if (accelerator === 'Ctrl+Alt+Delete') return 'O Windows fica com Ctrl + Alt + Delete só para ele. Escolha outro.';
  if (anyKey) return '';
  if (!isLetterOrDigit(code) && !isFunctionKey(code) && !has(BASIC, code)) return NEEDS_UPDATE;
  if (!isFunctionKey(code) && !parts.includes('Ctrl') && !parts.includes('Alt')) return NEEDS_MODIFIER;
  if (COMMON.has(accelerator))
    return 'Essa combinação já tem uso em quase todo programa (copiar, colar, fechar…). Feche o Nimbo e abra de novo para atualizar, ou escolha outra.';
  if (SHARED_KEYS.has(accelerator) && !sharesKeys)
    return 'Essa tecla já tem uso em quase todo programa. Feche o Nimbo e abra de novo para atualizar, ou escolha outra.';
  return '';
}

/** "Ctrl+Shift+KeyL" → "Ctrl + Shift + L". */
export function shortcutLabel(accelerator: string) {
  const parts = accelerator.split('+');
  const code = parts.pop() ?? '';
  return [...parts, keyName(code) || code].join(' + ');
}

/**
 * O atalho é uma tecla de escrever sem Ctrl nem Alt (uma letra, um número, a barra de espaço)? O app só
 * escuta essas teclas, então o atalho dispara também no meio de um texto: a tela de atalhos avisa.
 */
export function firesWhileTyping(accelerator: string) {
  const parts = accelerator.split('+');
  const code = parts.pop() ?? '';
  if (parts.includes('Ctrl') || parts.includes('Alt')) return false;
  return isLetterOrDigit(code) || has(SYMBOLS, code) || ['Space', 'Enter', 'Backspace', 'Tab'].includes(code);
}

export type Keys =
  // Só Ctrl, Alt ou Shift por enquanto: falta a tecla.
  | { held: string }
  | { accelerator: string }
  | { error: string };
/** Lê uma tecla apertada enquanto a pessoa grava um atalho. */
export function readKeys(event: KeyboardEvent): Keys {
  const mods = [event.ctrlKey && 'Ctrl', event.altKey && 'Alt', event.shiftKey && 'Shift'].filter(Boolean) as string[];
  if (['Control', 'Alt', 'Shift', 'AltGraph'].includes(event.key)) return { held: mods.join(' + ') };
  if (event.metaKey || event.key === 'Meta') return { error: 'A tecla Windows não pode fazer parte do atalho.' };
  const code = keyCode(event);
  if (!keyName(code)) return { error: 'O Nimbo não reconhece essa tecla. Escolha outra.' };
  const accelerator = [...mods, code].join('+');
  const error = problemWith(accelerator);
  return error ? { error } : { accelerator };
}

const KEY = 'nimbo.shortcuts';
function stored(): Bindings {
  try {
    const raw: unknown = JSON.parse(localStorage.getItem(KEY) || '{}');
    if (!raw || typeof raw !== 'object') return {};
    const bindings: Bindings = {};
    for (const [action, accelerator] of Object.entries(raw))
      if (isAction(action) && typeof accelerator === 'string' && !problemWith(accelerator)) bindings[action] = accelerator;
    return bindings;
  } catch {
    return {};
  }
}

export type ShortcutsState = {
  bindings: Bindings;
  // Atalhos que o app não conseguiu pôr para valer, com o motivo.
  problems: Partial<Record<ShortcutAction, string>>;
  // Atalhos que o app só escuta, porque o Windows não deixa registrar (o F12, ou uma combinação que
  // outro programa já pegou): a tecla vale no Nimbo e continua valendo no outro programa.
  shared: Partial<Record<ShortcutAction, true>>;
};
let state: ShortcutsState = { bindings: stored(), problems: {}, shared: {} };
const listeners = new Set<() => void>();
function change(next: Partial<ShortcutsState>) {
  state = { ...state, ...next };
  listeners.forEach((tell) => tell());
}
/** Para `useSyncExternalStore`: a tela de configurações acompanha a escolha e o que o app respondeu. */
export const shortcutsStore = {
  subscribe: (tell: () => void) => {
    listeners.add(tell);
    return () => void listeners.delete(tell);
  },
  get: () => state,
};

// O que cada tecla escreve no teclado desta pessoa, para o nome das teclas de pontuação. Chega depois
// de a página abrir: quem já mostra os atalhos é avisado para mostrar de novo.
const keyboard = (navigator as { keyboard?: { getLayoutMap?(): Promise<KeyboardLayout> } }).keyboard;
void keyboard
  ?.getLayoutMap?.()
  .then((map) => {
    layout = map;
    change({});
  })
  .catch(() => {});

/** O app desta pessoa sabe registrar atalhos globais? (app em Rust 0.6.0 em diante) */
export const shortcutsAvailable = Boolean(desktop?.shortcuts);

// Quem recebe os toques (o App, enquanto há conta dentro) e se os atalhos estão em pausa. São duas as
// razões para a pausa: a pessoa está gravando um atalho nas configurações (sem a pausa, o atalho antigo
// dispararia a ação em vez de ser lido) e a tecla do atalho recém-gravado ainda está apertada (`release`).
let handler: ((action: ShortcutAction) => void) | null = null;
let recording = false;
let release: (() => void) | null = null;
let paused = false;
let queue: Promise<void> = Promise.resolve();
function apply() {
  const bridge = desktop?.shortcuts;
  if (!bridge) return;
  const active = Boolean(handler) && !paused;
  const wanted = active ? { ...state.bindings } : {};
  // Em fila: duas trocas seguidas chegam ao app na ordem em que foram pedidas.
  queue = queue.then(async () => {
    const result = await bridge.set(wanted, (action) => isAction(action) && handler?.(action)).catch(() => null);
    if (!active) return;
    const problems: ShortcutsState['problems'] = {};
    for (const action of Object.keys(wanted) as ShortcutAction[]) {
      const problem = result?.ok ? result.value[action] : (result?.error ?? 'O app não respondeu.');
      if (problem) problems[action] = problem;
    }
    const shared: ShortcutsState['shared'] = {};
    for (const action of (result?.ok && result.shared) || []) if (isAction(action)) shared[action] = true;
    change({ problems, shared });
  });
}

/** Liga os atalhos e entrega cada toque a `run`. Devolve o "desligar" (ao sair da conta). */
export function startShortcuts(run: (action: ShortcutAction) => void) {
  handler = run;
  apply();
  return () => {
    if (handler !== run) return;
    handler = null;
    apply();
  };
}

function syncPause() {
  const now = recording || Boolean(release);
  if (paused === now) return;
  paused = now;
  apply();
}

/** Pausa os atalhos enquanto a pessoa grava um novo. */
export function pauseShortcuts(on: boolean) {
  recording = on;
  syncPause();
}

/**
 * Acabou de gravar um atalho com a tecla `code` (do `KeyboardEvent.code`), que ainda está apertada: os
 * atalhos só voltam a valer quando ela for solta. Sem isto, o atalho novo era registrado com a tecla no
 * fundo e a repetição do teclado já o disparava: quem segurava a combinação um instante via a escolha do
 * que transmitir abrir no meio da configuração. Até soltar, a tecla também não faz mais nada na página
 * (o F5 não recarrega). Teto de 4 s e perda do foco: a tecla pode ser solta em outro programa.
 */
export function holdShortcutsUntilReleased(code: string) {
  release?.();
  const swallow = (e: KeyboardEvent) => {
    if (keyCode(e) !== code) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    if (e.type === 'keyup') done();
  };
  const done = () => {
    if (release !== done) return;
    release = null;
    clearTimeout(timer);
    window.removeEventListener('keydown', swallow, true);
    window.removeEventListener('keyup', swallow, true);
    window.removeEventListener('blur', done);
    syncPause();
  };
  const timer = setTimeout(done, 4000);
  window.addEventListener('keydown', swallow, true);
  window.addEventListener('keyup', swallow, true);
  window.addEventListener('blur', done);
  release = done;
  syncPause();
}

/**
 * Dá (ou tira, com "") o atalho de uma ação. Uma combinação vale para uma ação só: se já era de outra,
 * a outra fica sem atalho, e o nome dela volta para quem chamou avisar.
 */
export function setShortcut(action: ShortcutAction, accelerator: string) {
  const bindings: Bindings = { ...state.bindings };
  let taken: ShortcutAction | undefined;
  for (const other of Object.keys(bindings) as ShortcutAction[])
    if (other !== action && accelerator && bindings[other] === accelerator) {
      delete bindings[other];
      taken = other;
    }
  if (accelerator) bindings[action] = accelerator;
  else delete bindings[action];
  try {
    localStorage.setItem(KEY, JSON.stringify(bindings));
  } catch {
    // Sem armazenamento: vale só até recarregar.
  }
  change({ bindings });
  apply();
  return taken;
}
