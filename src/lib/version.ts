import { version } from '../../package.json';
import { desktop } from '../desktop';
import { useEmulators } from '../firebase';

export const SITE_VERSION = version;
// O Electron põe o nome e a versão do app no user agent ("Nimbo/0.3.1"); o app em Rust informa pela
// ponte, porque o navegador embutido dele não leva isso. No navegador fica vazio.
export const APP_VERSION =
  /\bnimbo\/(\d+\.\d+\.\d+)/i.exec(navigator.userAgent)?.[1] || desktop?.appVersion || '';

// Como este cliente se apresenta aos outros no canal e no diagnóstico: "0.5.1 (Rust)", "0.4.1" ou "navegador".
export const APP_LABEL = APP_VERSION ? APP_VERSION + (desktop?.engine === 'rust' ? ' (Rust)' : '') : 'navegador';

const bundleOf = (html: string) => /\/assets\/index-[\w-]+\.js/.exec(html)?.[0] || '';

// Compara o bundle carregado com o publicado agora. Só faz sentido no site publicado.
export async function siteUpdateAvailable() {
  if (!import.meta.env.PROD || useEmulators) return false;
  const current = bundleOf(document.querySelector('script[src*="/assets/index-"]')?.outerHTML || '');
  if (!current) return false;
  const response = await fetch('/', { cache: 'no-store' });
  if (!response.ok) return false;
  const published = bundleOf(await response.text());
  return Boolean(published) && published !== current;
}

const RELOADED = 'nimbo.reloadedAt';
/**
 * Recarrega a página se houver versão nova publicada, e devolve se recarregou. Para quando o banco passa a
 * recusar esta página por ela ter ficado velha. No máximo uma vez por minuto: se recarregar não resolver,
 * a página não fica em laço.
 */
export async function reloadIfOutdated() {
  if (!(await siteUpdateAvailable().catch(() => false))) return false;
  try {
    if (Date.now() - (Number(sessionStorage.getItem(RELOADED)) || 0) < 60_000) return false;
    sessionStorage.setItem(RELOADED, String(Date.now()));
  } catch {
    // Sem armazenamento não dá para saber se já recarregou: melhor mostrar o erro.
    return false;
  }
  location.reload();
  return true;
}
