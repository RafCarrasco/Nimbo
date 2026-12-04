import { useEffect, useRef } from 'react';
import { setAutoIdle, watchIdleMark } from '../community';
import { desktop } from '../desktop';
import { useEmulators } from '../firebase';

const KEY = 'nimbo.autoIdle';
/** "Ausente automático" ligado? Vem ligado; a escolha fica neste aparelho. */
export function autoIdleEnabled() {
  try {
    return localStorage.getItem(KEY) !== '0';
  } catch {
    return true;
  }
}
export function setAutoIdleEnabled(on: boolean) {
  try {
    localStorage.setItem(KEY, on ? '1' : '0');
  } catch {
    // Sem armazenamento: vale só até recarregar.
  }
  window.dispatchEvent(new Event('nimbo:autoidle'));
}

// Minutos sem mexer até a conta aparecer como ausente.
export const IDLE_MINUTES = 10;
// No app conta o computador inteiro (teclado e mouse em qualquer programa); no navegador, só a página.
export const IDLE_WHERE = desktop?.idleSeconds ? 'no computador' : 'no Nimbo';
// Nos testes locais dá para encurtar: ?idleAfter=5 (segundos).
const testSeconds = useEmulators ? Number(new URLSearchParams(location.search).get('idleAfter')) : 0;
const IDLE_AFTER = testSeconds > 0 ? testSeconds * 1000 : IDLE_MINUTES * 60 * 1000;
const CHECK_EVERY = Math.min(30000, IDLE_AFTER / 2);
const ACTIVITY = ['pointerdown', 'pointermove', 'keydown', 'wheel', 'touchstart', 'focus'] as const;

/**
 * Ausente automático: quem está "online" e fica um tempo sem mexer passa a aparecer como ausente para os
 * outros, e volta a online ao mexer. Só a marca pública muda: a escolha da pessoa continua "online". Quem
 * escolheu ausente, não perturbe ou invisível não é tocado. Transmitindo, ninguém fica ausente.
 *
 * No navegador só dá para saber do que acontece na página. O app informa o tempo sem teclado nem mouse
 * no computador inteiro: quem está jogando com o Nimbo atrás do jogo não vira ausente (controle não
 * conta como toque para o Windows).
 *
 * A mesma conta pode estar aberta em mais de um lugar (app e navegador, dois aparelhos): quem está
 * mexendo desfaz a marca posta por outro lugar que ficou parado.
 */
export function useAutoIdle(uid: string, online: boolean, busy: boolean) {
  const working = useRef(busy);
  working.current = busy;
  useEffect(() => {
    if (!online) return;
    let stopped = false;
    let enabled = autoIdleEnabled();
    let last = Date.now();
    // `away`: aqui a pessoa está parada. `marked`: o que está gravado no banco.
    let away = false;
    let marked = false;
    let undo: ReturnType<typeof setTimeout> | undefined;
    const write = (idle: boolean) => void setAutoIdle(uid, idle).catch(() => {});
    const mark = (next: boolean) => {
      if (away === next) return;
      away = next;
      if (marked !== next) write(next);
    };
    const off = watchIdleMark(uid, (idle) => {
      marked = idle;
      clearTimeout(undo);
      // Marca de ausente com a pessoa mexendo aqui: ficou de uma sessão que fechou parada, ou veio de
      // outra aba ou aparelho da conta. Desfaz depois de um instante: se foi a própria pessoa que acabou
      // de escolher "ausente", este efeito já parou até lá e a marca dela fica.
      if (idle && !away)
        undo = setTimeout(() => {
          if (!stopped && marked && !away) write(false);
        }, 1500);
    });
    const active = () => {
      last = Date.now();
      mark(false);
    };
    const visible = () => document.visibilityState === 'visible' && active();
    const check = async () => {
      if (working.current) last = Date.now();
      else if (enabled && desktop?.idleSeconds) {
        // Sem resposta do app, vale o que se viu na página.
        const idle = await desktop.idleSeconds().catch(() => null);
        if (stopped) return;
        if (idle?.ok) last = Math.max(last, Date.now() - idle.value * 1000);
      }
      mark(enabled && Date.now() - last >= IDLE_AFTER);
    };
    const setting = () => {
      enabled = autoIdleEnabled();
      void check();
    };
    for (const name of ACTIVITY) window.addEventListener(name, active, { passive: true, capture: true });
    document.addEventListener('visibilitychange', visible);
    window.addEventListener('nimbo:autoidle', setting);
    const timer = setInterval(() => void check(), CHECK_EVERY);
    return () => {
      stopped = true;
      clearTimeout(undo);
      off();
      for (const name of ACTIVITY) window.removeEventListener(name, active, { capture: true });
      document.removeEventListener('visibilitychange', visible);
      window.removeEventListener('nimbo:autoidle', setting);
      clearInterval(timer);
      // Se a pessoa escolheu outro status, quem grava a marca é essa escolha (setStatus): aqui não se
      // mexe mais nela.
    };
  }, [uid, online]);
}
