// A entrada no Nimbo (a plataforma), antes de qualquer servidor: a conta pede, um administrador do Nimbo
// aprova ou recusa. Só membro do Nimbo usa o app. As regras do banco é que garantem cada passo.
import { get, onValue, ref, remove, set, update } from 'firebase/database';
import { db } from './firebase';
import { platformPath } from './lib/paths';

export type NimboRequest = { email: string; createdAt: number; name?: string };

const watchFlag = (path: string, cb: (on: boolean) => void) =>
  onValue(
    ref(db, path),
    (s) => cb(s.val() === true),
    () => cb(false),
  );
const watchMap = <T>(path: string, cb: (value: Record<string, T>) => void) =>
  onValue(
    ref(db, path),
    (s) => cb(s.val() || {}),
    () => cb({}),
  );

/** Esta conta é membro do Nimbo? */
export const watchNimboMember = (uid: string, cb: (on: boolean) => void) => watchFlag(platformPath(`members/${uid}`), cb);
/** O pedido desta conta foi recusado? */
export const watchNimboRefused = (uid: string, cb: (on: boolean) => void) => watchFlag(platformPath(`refused/${uid}`), cb);
/** Esta conta é administradora do Nimbo (nomeada pelo dono)? */
export const watchNimboAdmin = (uid: string, cb: (on: boolean) => void) => watchFlag(platformPath(`admins/${uid}`), cb);

/** Pede para entrar no Nimbo, se ainda não há pedido desta conta. Recusada, o banco nega e nada acontece. */
export async function requestNimboEntry(uid: string, email: string, name: string) {
  const at = ref(db, platformPath(`requests/${uid}`));
  const exists = await get(at).then(
    (s) => s.exists(),
    () => false,
  );
  if (exists) return;
  await set(at, { email, createdAt: Date.now(), ...(name ? { name: name.slice(0, 60) } : {}) }).catch(() => {});
}

/** Os ids dos membros do Nimbo (nome e foto vêm dos perfis). */
export const watchNimboMembers = (cb: (ids: Record<string, true>) => void) => watchMap<true>(platformPath('members'), cb);
/** A fila de pedidos de entrada, os recusados e os administradores: só para quem as regras deixam ler. */
export const watchNimboRequests = (cb: (v: Record<string, NimboRequest>) => void) =>
  watchMap<NimboRequest>(platformPath('requests'), cb);
export const watchNimboRefusals = (cb: (ids: Record<string, true>) => void) => watchMap<true>(platformPath('refused'), cb);
export const watchNimboAdmins = (cb: (ids: Record<string, true>) => void) => watchMap<true>(platformPath('admins'), cb);

/** Aprova: a conta vira membro e o pedido sai da fila, numa gravação só. */
export const approveNimbo = (uid: string) =>
  update(ref(db), {
    [platformPath(`members/${uid}`)]: true,
    [platformPath(`requests/${uid}`)]: null,
    [platformPath(`refused/${uid}`)]: null,
  });
/** Recusa: o pedido fica na fila, marcado, e a conta não consegue pedir de novo até desfazerem. */
export const refuseNimbo = (uid: string) => set(ref(db, platformPath(`refused/${uid}`)), true);
export const unrefuseNimbo = (uid: string) => remove(ref(db, platformPath(`refused/${uid}`)));
/** Nomear ou tirar um administrador do Nimbo: só o dono do Nimbo consegue. */
export const setNimboAdmin = (uid: string, on: boolean) => set(ref(db, platformPath(`admins/${uid}`)), on ? true : null);
