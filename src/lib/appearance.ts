// Aparência escolhida neste aparelho: tamanho da interface e modo compacto.
const KEY = 'nimbo.appearance';
export type Appearance = { zoom: number; compact: boolean };
export const ZOOMS = [80, 90, 100, 110, 125, 150];
const DEFAULT: Appearance = { zoom: 100, compact: false };
let current = DEFAULT;

export function loadAppearance(): Appearance {
  try {
    const saved = JSON.parse(localStorage.getItem(KEY) || '{}') as Partial<Appearance>;
    return { zoom: ZOOMS.includes(saved.zoom ?? 0) ? saved.zoom! : DEFAULT.zoom, compact: saved.compact === true };
  } catch {
    return DEFAULT;
  }
}

/**
 * Põe a aparência na página. O tamanho é o `zoom` do CSS na raiz: tudo cresce junto, texto e desenhos.
 * Ele multiplica também o que é medido pela janela (vh, vw) e as posições dadas em px; por isso a folha
 * de estilos divide essas medidas por `--zoom`, e quem posiciona algo pela posição do mouse usa `px()`.
 */
export function applyAppearance(next: Appearance) {
  current = next;
  const root = document.documentElement;
  const factor = next.zoom / 100;
  if (factor === 1) {
    root.style.removeProperty('zoom');
    root.style.removeProperty('--zoom');
  } else {
    root.style.setProperty('zoom', String(factor));
    root.style.setProperty('--zoom', String(factor));
  }
  root.classList.toggle('compact', next.compact);
}

export function saveAppearance(next: Appearance) {
  try {
    localStorage.setItem(KEY, JSON.stringify(next));
  } catch {
    // Sem armazenamento: vale só até recarregar.
  }
  applyAppearance(next);
}

/** Quanto a interface está ampliada (1 = tamanho normal). */
export const uiZoom = () => current.zoom / 100;
/**
 * Posição ou medida na tela (como o mouse e `getBoundingClientRect` informam) → valor para `left`, `top`
 * ou `width` de um elemento, que o tamanho da interface multiplica de volta.
 */
export const px = (screen: number) => screen / uiZoom();
