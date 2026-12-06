// Os servidores (comunidades) de uma conta: a lista, criar, renomear, apagar. O que é de dentro de um
// servidor (canais, cargos, membros) fica em community.ts. As regras do banco estão em
// scripts/build-rules.mjs: é lá que o limite de 3 servidores e quem pode criar são de fato conferidos.
import { get, onValue, push, ref, remove, set, update } from 'firebase/database';
import { db } from './firebase';
import { platformPath, userServerPath, type Server } from './lib/paths';

export type ServerMeta = { name: string; createdBy: string; createdAt: number };
/** Um servidor da conta, como a barra de servidores mostra. */
export type ServerInfo = { id: string; name: string; icon: string; owner: string };
/** O que o dono do Nimbo lista: nome e dono, sem nada de dentro. `deletedAt` marca um servidor apagado. */
export type ServerEntry = ServerMeta & { deletedAt?: number };

// Cada conta é dona de até 3 servidores, em posições fixas (as regras do banco não sabem contar).
const OWNED_SLOTS = ['0', '1', '2'];
export const MAX_OWNED = OWNED_SLOTS.length;
export const serverNameError = (v: string) =>
  v.trim().length < 2 || v.trim().length > 32 ? 'Use de 2 a 32 caracteres.' : '';

const watchFlag = (path: string, cb: (on: boolean) => void) =>
  onValue(
    ref(db, path),
    (s) => cb(s.val() === true),
    () => cb(false),
  );
/** Os servidores da conta: id → quando entrou (é a ordem na barra). */
export const watchMyServers = (uid: string, cb: (ids: Record<string, number>) => void, onError: (e: Error) => void) =>
  onValue(ref(db, `userServers/${uid}`), (s) => cb(s.val() || {}), onError);
/** Nome e dono de um servidor. `null`: o servidor não existe (foi apagado). */
export const watchServerMeta = (id: string, cb: (meta: ServerMeta | null) => void) =>
  onValue(
    ref(db, `servers/${id}/meta`),
    (s) => cb(s.val()),
    () => cb(null),
  );
export const watchServerIcon = (id: string, cb: (icon: string) => void) =>
  onValue(
    ref(db, `servers/${id}/icon`),
    (s) => cb(typeof s.val() === 'string' ? s.val() : ''),
    () => cb(''),
  );
/** Esta conta é a dona do Nimbo (a plataforma)? Ninguém grava essa marca pelo app. */
export const watchNimboOwner = (uid: string, cb: (on: boolean) => void) => watchFlag(platformPath(`owner/${uid}`), cb);
/** Esta conta pode criar servidores? Quem decide é o dono do Nimbo. */
export const watchCreator = (uid: string, cb: (on: boolean) => void) => watchFlag(platformPath(`creators/${uid}`), cb);
/** Quem pode criar servidores (só o dono do Nimbo lê a lista). */
export const watchCreators = (cb: (ids: Record<string, true>) => void) =>
  onValue(
    ref(db, platformPath('creators')),
    (s) => cb(s.val() || {}),
    () => cb({}),
  );
export const setCreator = (uid: string, on: boolean) =>
  on ? set(ref(db, platformPath(`creators/${uid}`)), true) : remove(ref(db, platformPath(`creators/${uid}`)));

// As posições vêm do banco como lista ([id, id]) ou como objeto ({1: id}), conforme estejam preenchidas.
const slotsOf = (value: unknown) =>
  Object.fromEntries(Object.entries(value || {}).filter(([, id]) => typeof id === 'string')) as Record<string, string>;
const ownedSlots = (uid: string) => get(ref(db, `ownedServers/${uid}`)).then((s) => slotsOf(s.val()));
const exists = (id: string) => get(ref(db, `servers/${id}/meta`)).then((s) => s.exists());
/** Quantos servidores a conta ainda pode criar (as posições livres ou de servidores que não existem mais). */
export const watchOwnedLeft = (uid: string, cb: (left: number) => void) =>
  onValue(
    ref(db, `ownedServers/${uid}`),
    (s) => {
      const taken = Object.values(slotsOf(s.val()));
      void Promise.all(taken.map(exists)).then(
        (alive) => cb(MAX_OWNED - alive.filter(Boolean).length),
        () => cb(0),
      );
    },
    () => cb(0),
  );

/**
 * Cria um servidor e devolve o id. É uma gravação só, que o banco só aceita inteira: quem cria já entra
 * aprovado e como dono, ocupando uma das 3 posições da conta.
 */
export async function createServer(uid: string, name: string) {
  const slots = await ownedSlots(uid);
  let slot = '';
  for (const i of OWNED_SLOTS) {
    // Posição de um servidor que foi apagado volta a valer.
    if (slots[i] && (await exists(slots[i]))) continue;
    slot = i;
    break;
  }
  if (!slot) throw new Error(`Você já tem ${MAX_OWNED} servidores. Apague um para criar outro.`);
  const id = push(ref(db, 'servers')).key;
  if (!id) throw new Error('Não foi possível gerar o servidor. Tente de novo.');
  const meta: ServerMeta = { name: name.trim(), createdBy: uid, createdAt: Date.now() };
  await update(ref(db), {
    [`servers/${id}/meta`]: meta,
    [`servers/${id}/approved/${uid}`]: true,
    [`servers/${id}/roles/${uid}`]: 'owner',
    [`ownedServers/${uid}/${slot}`]: id,
    [`serverIndex/${id}`]: meta,
    [userServerPath(uid, id)]: meta.createdAt,
  });
  return id;
}
/** O nome fica em dois lugares: no servidor e na lista que o dono do Nimbo vê. */
export const renameServer = (server: Server, name: string) =>
  update(ref(db), { [`${server.root}/meta/name`]: name.trim(), [`serverIndex/${server.id}/name`]: name.trim() });
export const setServerIcon = (server: Server, icon: string | null) =>
  icon ? set(ref(db, `${server.root}/icon`), icon) : remove(ref(db, `${server.root}/icon`));
/**
 * Apaga o servidor inteiro (canais, cargos, membros, salas). Na lista do dono do Nimbo fica a marca com
 * a data, e o id não volta a ser usado. `uid` é quem apaga: se for o dono, a posição dele é liberada.
 */
export async function deleteServer(server: Server, uid: string) {
  const slots = await ownedSlots(uid).catch(() => ({}) as Record<string, string>);
  const slot = Object.keys(slots).find((i) => slots[i] === server.id);
  const mine = await get(ref(db, userServerPath(uid, server.id))).then(
    (s) => s.exists(),
    () => false,
  );
  await update(ref(db), {
    [server.root]: null,
    [`serverIndex/${server.id}/deletedAt`]: Date.now(),
    ...(slot ? { [`ownedServers/${uid}/${slot}`]: null } : {}),
    ...(mine ? { [userServerPath(uid, server.id)]: null } : {}),
  });
}
/**
 * Tira da lista da conta um servidor em que ela não está mais (foi apagado). O banco só aceita se a conta
 * de fato não estiver aprovada nele.
 */
export async function forgetServer(uid: string, id: string) {
  const approved = await get(ref(db, `servers/${id}/approved/${uid}`)).then(
    (s) => s.val() === true,
    () => false,
  );
  if (!approved) await remove(ref(db, userServerPath(uid, id)));
}
/** A lista de servidores para o dono do Nimbo: nome e dono de cada um, inclusive os apagados. */
export const watchServerIndex = (cb: (servers: Record<string, ServerEntry>) => void) =>
  onValue(
    ref(db, 'serverIndex'),
    (s) => cb(s.val() || {}),
    () => cb({}),
  );
