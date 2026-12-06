// Passa os dados da comunidade única (`community/...`) para o formato de servidores: ela vira o servidor
// `nimbo`, e o que é de cada conta ou do Nimbo inteiro sai de dentro dela. Roda uma vez, no corte.
//
//   node scripts/migrate-servers.mjs <community.json> <saida.json> [--owner <uid>]
//
// <community.json> é o nó `community` exportado (firebase database:get /community). <saida.json> é uma
// gravação em vários caminhos a partir da raiz (firebase database:update /): ela não toca em `community`
// nem em `rooms`, que ficam de reserva. Os dois arquivos têm e-mails e a senha do servidor de
// retransmissão: ficam fora do repositório e são apagados no fim. Este roteiro só imprime contagens.
//
// Não são copiados: as salas (`rooms`) e as sessões de presença. São estado de quem está conectado, e cada
// app refaz o seu ao abrir.
import { readFileSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

export const SERVER = 'nimbo';
// O que é de um servidor. Tem de bater com `server` em scripts/build-rules.mjs.
const SERVER_BRANCHES = [
  ...['approved', 'requests', 'roles', 'nicks', 'banned'],
  ...['roleDefs', 'memberRoles', 'roleMembers', 'managers', 'roleRequests', 'roleBans', 'invites', 'roleInvites'],
  ...['categories', 'channels', 'categoryAccess', 'channelAccess', 'categoryRoles', 'channelRoles'],
  ...['categoryIds', 'roleCategories', 'categoryChannels', 'roleChannels', 'accessRev', 'systemIcons'],
];
// O que é de cada conta (vale no Nimbo inteiro) e o que é da plataforma.
const ACCOUNT_BRANCHES = ['profiles', 'avatars', 'presence', 'prefs'];
const PLATFORM_BRANCHES = ['netAdmins', 'turn', 'turnUsage'];

const isObject = (value) => value !== null && typeof value === 'object' && !Array.isArray(value);
const size = (value) => (isObject(value) || Array.isArray(value) ? Object.keys(value).length : value == null ? 0 : 1);

/**
 * Monta o formato novo a partir do nó `community`. Não lê nem grava nada: devolve a gravação (caminho a
 * partir da raiz → valor) e as contagens para conferir. Para com erro se achar algo que não conhece.
 */
export function migrate(community, { now = Date.now(), owner = '' } = {}) {
  if (!isObject(community)) throw new Error('O arquivo não tem o nó `community` (esperava um objeto).');
  const known = new Set([...SERVER_BRANCHES, ...ACCOUNT_BRANCHES, ...PLATFORM_BRANCHES]);
  const unknown = Object.keys(community).filter((branch) => !known.has(branch));
  if (unknown.length) throw new Error(`Ramos que este roteiro não conhece: ${unknown.join(', ')}.`);

  const approved = community.approved || {};
  const roles = { ...(community.roles || {}) };
  // Cada servidor tem um dono só. Havendo mais de um proprietário hoje, alguém tem de escolher qual fica.
  const owners = Object.keys(roles).filter((uid) => roles[uid] === 'owner');
  if (owners.length === 0) throw new Error('Nenhum proprietário em community/roles.');
  if (owners.length > 1 && !owner)
    throw new Error(
      `Há ${owners.length} proprietários e um servidor tem um dono só. Rode de novo com --owner <uid>:\n` +
        owners.map((uid) => `  ${uid}  ${community.profiles?.[uid]?.displayName || '(sem perfil)'}`).join('\n'),
    );
  const keeper = owner || owners[0];
  if (!owners.includes(keeper)) throw new Error('A conta de --owner não é proprietária hoje.');
  if (approved[keeper] !== true) throw new Error('O proprietário não está aprovado em community/approved.');
  // Os outros proprietários continuam na equipe, como administradores.
  for (const uid of owners) if (uid !== keeper) roles[uid] = 'admin';

  const server = { meta: { name: 'Nimbo', createdBy: keeper, createdAt: now } };
  for (const branch of SERVER_BRANCHES) if (community[branch] != null) server[branch] = community[branch];
  if (community.roles) server.roles = roles;

  // Da presença só fica a última vez em que a pessoa esteve online.
  const presence = {};
  for (const [uid, entry] of Object.entries(community.presence || {}))
    if (typeof entry?.seen === 'number') presence[uid] = { seen: entry.seen };

  const members = Object.keys(approved).filter((uid) => approved[uid] === true);
  const platform = { owner: { [keeper]: true } };
  for (const branch of PLATFORM_BRANCHES) if (community[branch] != null) platform[branch] = community[branch];

  const data = {
    [`servers/${SERVER}`]: server,
    platform,
    // A lista de servidores de cada conta e a prova de que ela é membro do Nimbo.
    userServers: Object.fromEntries(members.map((uid) => [uid, { [SERVER]: now }])),
    memberOf: Object.fromEntries(members.map((uid) => [uid, SERVER])),
    // O que o dono do Nimbo lista: nome e dono de cada servidor.
    [`serverIndex/${SERVER}`]: { name: 'Nimbo', createdBy: keeper, createdAt: now },
  };
  for (const branch of ['profiles', 'avatars', 'prefs']) if (community[branch] != null) data[branch] = community[branch];
  if (Object.keys(presence).length) data.presence = presence;
  for (const [path, value] of Object.entries(data)) if (isObject(value) && !Object.keys(value).length) delete data[path];

  const counts = Object.fromEntries(
    [...SERVER_BRANCHES, ...ACCOUNT_BRANCHES, ...PLATFORM_BRANCHES].map((branch) => [branch, size(community[branch])]),
  );
  return { data, counts: { ...counts, members: members.length, owners: owners.length } };
}

/** Confere que nada se perdeu: cada ramo da entrada está, igual, no lugar novo. Devolve os que não batem. */
export function mismatches(community, data) {
  const same = (a, b) => JSON.stringify(a ?? null) === JSON.stringify(b ?? null);
  const wrong = [];
  for (const branch of SERVER_BRANCHES)
    if (branch !== 'roles' && !same(community[branch], data[`servers/${SERVER}`][branch])) wrong.push(branch);
  for (const branch of ['profiles', 'avatars', 'prefs']) if (!same(community[branch], data[branch])) wrong.push(branch);
  for (const branch of PLATFORM_BRANCHES) if (!same(community[branch], data.platform[branch])) wrong.push(branch);
  // Os níveis mudam só se havia mais de um proprietário; a quantidade de pessoas com nível não muda.
  if (size(community.roles) !== size(data[`servers/${SERVER}`].roles)) wrong.push('roles');
  return wrong;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const args = process.argv.slice(2);
  const at = args.indexOf('--owner');
  const owner = at >= 0 ? args.splice(at, 2)[1] || '' : '';
  const [input, output] = args;
  if (!input || !output) {
    console.error('Uso: node scripts/migrate-servers.mjs <community.json> <saida.json> [--owner <uid>]');
    process.exit(2);
  }
  try {
    const community = JSON.parse(readFileSync(input, 'utf8').replace(/^﻿/, ''));
    const { data, counts } = migrate(community, { owner });
    const wrong = mismatches(community, data);
    if (wrong.length) throw new Error(`Não bateu com a entrada: ${wrong.join(', ')}.`);
    writeFileSync(output, JSON.stringify(data));
    console.log('Contagens (entrada):');
    for (const [name, total] of Object.entries(counts)) if (total) console.log(`  ${name.padEnd(18)} ${total}`);
    console.log(`Gravação pronta em ${output}: ${Object.keys(data).join(', ')}.`);
  } catch (e) {
    console.error(e.message);
    process.exit(1);
  }
}
