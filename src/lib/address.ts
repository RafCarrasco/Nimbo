// O endereço da página: qual servidor está aberto (?s=) e em qual canal a conta está (?room=). A
// comunidade do Nimbo não leva `s`, para os links antigos continuarem valendo.
import { useEmulators } from '../firebase';
import { MAIN_SERVER } from './paths';

const SERVER_ID = /^(nimbo|-[A-Za-z0-9_-]{19})$/;
const SERVER_KEY = 'nimbo.server';

/** O servidor que o endereço pede (sem `s`, a comunidade do Nimbo). */
export function addressServer() {
  const id = new URLSearchParams(location.search).get('s') || MAIN_SERVER;
  return SERVER_ID.test(id) ? id : MAIN_SERVER;
}
/** O servidor a abrir primeiro: o do link, se o link pede um servidor, um canal ou traz um convite; senão, o último aberto. */
export function startServer() {
  const params = new URLSearchParams(location.search);
  if (params.has('s') || params.has('room') || params.has('convite')) return addressServer();
  try {
    const saved = localStorage.getItem(SERVER_KEY) || '';
    return SERVER_ID.test(saved) ? saved : '';
  } catch {
    return '';
  }
}
export function rememberServer(id: string) {
  try {
    localStorage.setItem(SERVER_KEY, id);
  } catch {
    // Sem armazenamento: vale só até recarregar.
  }
}

/** O endereço (caminho e parâmetros) de um servidor e, se houver, de um canal dele. */
export function addressOf(serverId: string, room = '') {
  const next = new URLSearchParams();
  if (serverId !== MAIN_SERVER) next.set('s', serverId);
  if (room) next.set('room', room);
  // Nos testes locais, a conta de teste e a mídia falsa continuam no endereço.
  if (useEmulators) {
    const params = new URLSearchParams(location.search);
    for (const key of ['devUser', 'fakeMedia']) if (params.has(key)) next.set(key, params.get(key)!);
  }
  const text = next.toString();
  return location.pathname + (text ? '?' + text : '');
}
