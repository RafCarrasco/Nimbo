// Testes do roteiro que passa a comunidade única para o formato de servidores. Rode com `npm run test:migrate`.
import assert from 'node:assert/strict';
import { describe, test } from 'node:test';
import { migrate, mismatches } from '../scripts/migrate-servers.mjs';

const community = () => ({
  approved: { dono: true, ana: true, bia: true, saiu: false },
  roles: { dono: 'owner', ana: 'admin' },
  requests: { novo: { email: 'novo@example.com', createdAt: 5 } },
  banned: { chato: { at: 3, name: 'Chato' } },
  nicks: { ana: 'Aninha' },
  roleDefs: { trampo: { name: 'Trampo', color: '#3ecf8e', createdAt: 1 } },
  memberRoles: { bia: { trampo: true } },
  roleMembers: { trampo: { bia: true } },
  categories: { grupo: { name: 'Grupo', createdAt: 1, createdBy: 'dono', order: 1 } },
  categoryRoles: { grupo: ['trampo'] },
  roleCategories: { trampo: { grupo: true } },
  channels: { canal: { name: 'Canal', description: '', categoryId: 'grupo', createdBy: 'dono', createdAt: 1, enabled: true } },
  categoryChannels: { grupo: { canal: true } },
  accessRev: 7,
  profiles: {
    dono: { displayName: 'Dono', createdAt: 1, updatedAt: 1 },
    ana: { displayName: 'Ana', createdAt: 1, updatedAt: 1 },
  },
  avatars: { ana: 'https://lh3.googleusercontent.com/a/foto' },
  presence: { ana: { seen: 9, status: 'idle', sessions: { s1: true } }, bia: { sessions: { s2: true } } },
  prefs: { ana: { status: 'invisible' } },
  netAdmins: { ana: true },
  turn: { urls: 'turn:exemplo.test:3478', username: 'u', credential: 'segredo', updatedAt: 1 },
  turnUsage: { '2026-11': 1234 },
});

describe('migração para servidores', () => {
  test('a comunidade vira o servidor nimbo, com o proprietário como dono', () => {
    const input = community();
    const { data } = migrate(input, { now: 100 });
    const server = data['servers/nimbo'];
    assert.deepEqual(server.meta, { name: 'Nimbo', createdBy: 'dono', createdAt: 100 });
    for (const branch of ['approved', 'requests', 'banned', 'nicks', 'roleDefs', 'memberRoles', 'roleMembers'])
      assert.deepEqual(server[branch], input[branch], branch);
    for (const branch of ['categories', 'categoryRoles', 'roleCategories', 'channels', 'categoryChannels', 'accessRev'])
      assert.deepEqual(server[branch], input[branch], branch);
    assert.deepEqual(server.roles, { dono: 'owner', ana: 'admin' });
    assert.deepEqual(mismatches(input, data), []);
    // Nada de conta ou de plataforma fica dentro do servidor.
    for (const branch of ['profiles', 'avatars', 'presence', 'prefs', 'netAdmins', 'turn', 'turnUsage', 'rooms'])
      assert.equal(branch in server, false, branch);
  });
  test('perfil, foto e preferências saem do servidor; da presença só fica a última vez online', () => {
    const input = community();
    const { data } = migrate(input, { now: 100 });
    assert.deepEqual(data.profiles, input.profiles);
    assert.deepEqual(data.avatars, input.avatars);
    assert.deepEqual(data.prefs, input.prefs);
    assert.deepEqual(data.presence, { ana: { seen: 9 } });
  });
  test('o que é do Nimbo vai para platform, com o dono marcado', () => {
    const input = community();
    const { data } = migrate(input, { now: 100 });
    assert.deepEqual(data.platform, {
      owner: { dono: true },
      netAdmins: input.netAdmins,
      turn: input.turn,
      turnUsage: input.turnUsage,
    });
    assert.deepEqual(data['serverIndex/nimbo'], { name: 'Nimbo', createdBy: 'dono', createdAt: 100 });
  });
  test('só quem está aprovado ganha o servidor na lista e a prova de membro', () => {
    const { data, counts } = migrate(community(), { now: 100 });
    assert.deepEqual(data.userServers, { dono: { nimbo: 100 }, ana: { nimbo: 100 }, bia: { nimbo: 100 } });
    assert.deepEqual(data.memberOf, { dono: 'nimbo', ana: 'nimbo', bia: 'nimbo' });
    assert.equal(counts.members, 3);
    assert.equal(counts.approved, 4);
  });
  test('a gravação não toca em community nem em rooms', () => {
    const { data } = migrate(community(), { now: 100 });
    for (const path of Object.keys(data)) assert.equal(/^(community|rooms)(\/|$)/.test(path), false, path);
    assert.deepEqual(
      Object.keys(data).sort(),
      ['avatars', 'memberOf', 'platform', 'prefs', 'presence', 'profiles', 'serverIndex/nimbo', 'servers/nimbo', 'userServers'],
    );
  });
  test('ramo desconhecido para o roteiro', () => {
    assert.throws(() => migrate({ ...community(), novidade: { x: 1 } }), /novidade/);
    assert.throws(() => migrate(null), /community/);
  });
  test('sem proprietário, ou com o proprietário sem aprovação, não migra', () => {
    assert.throws(() => migrate({ ...community(), roles: { ana: 'admin' } }), /Nenhum proprietário/);
    assert.throws(() => migrate({ ...community(), approved: { ana: true } }), /não está aprovado/);
  });
  test('mais de um proprietário: para e pede a escolha; os outros viram administradores', () => {
    const input = { ...community(), roles: { dono: 'owner', ana: 'owner' } };
    assert.throws(() => migrate(input), /2 proprietários/);
    assert.throws(() => migrate(input, { owner: 'bia' }), /não é proprietária/);
    const { data } = migrate(input, { now: 100, owner: 'ana' });
    assert.deepEqual(data['servers/nimbo'].roles, { dono: 'admin', ana: 'owner' });
    assert.equal(data['servers/nimbo'].meta.createdBy, 'ana');
    assert.deepEqual(data.platform.owner, { ana: true });
    assert.deepEqual(mismatches(input, data), []);
    // A entrada não é alterada.
    assert.deepEqual(input.roles, { dono: 'owner', ana: 'owner' });
  });
  test('comunidade quase vazia: só o que existe é gravado', () => {
    const { data } = migrate({ approved: { dono: true }, roles: { dono: 'owner' } }, { now: 100 });
    assert.deepEqual(Object.keys(data).sort(), ['memberOf', 'platform', 'serverIndex/nimbo', 'servers/nimbo', 'userServers']);
    assert.deepEqual(data.platform, { owner: { dono: true } });
  });
});
