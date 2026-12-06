// Testes das regras do Realtime Database. Rode com `npm run test:rules` (usa o emulador local,
// projeto demo-nimbo, sem tocar no Firebase de produção).
import { readFileSync } from 'node:fs';
import { after, before, beforeEach, describe, test } from 'node:test';
import { assertFails, assertSucceeds, initializeTestEnvironment } from '@firebase/rules-unit-testing';
import { get, ref, remove, set, update } from 'firebase/database';

const rules = readFileSync(
  process.env.RULES_FILE || new URL('../database.rules.json', import.meta.url),
  'utf8',
);
let env;

const as = (uid, provider = 'google.com') =>
  env
    .authenticatedContext(uid, {
      email: uid + '@example.com',
      firebase: { sign_in_provider: provider, identities: {} },
    })
    .database();
const owner = () => as('owner');
const admin = () => as('admin');
const member = () => as('member');
const pending = () => as('pending');
// Um segundo servidor, de outra pessoa (`dona`), para provar que um não enxerga nem mexe no outro.
// `member` e `admin` também estão nele, como membros comuns; `owner` (o dono do Nimbo) não está.
const VIZINHO = '-Nvizinho0000000000a';
const dona = () => as('dona');
const NIMBO = ['owner', 'admin', 'member', 'outro', 'anon', 'gerente', 'porteiro'];
// Uma gravação em vários caminhos do servidor `nimbo`, a partir da raiz do banco. Chave começando com
// '/' é de fora do servidor (userServers, memberOf, platform).
const nimbo = (changes) =>
  Object.fromEntries(
    Object.entries(changes).map(([key, value]) => [key[0] === '/' ? key.slice(1) : 'servers/nimbo/' + key, value]),
  );
// Aprovar ou tirar alguém do `nimbo`: a lista de servidores da pessoa muda na mesma gravação.
const VIZINHO_ROOT = 'servers/' + VIZINHO;
const letIn = (uid, extra = {}) => nimbo({ ['approved/' + uid]: true, ['/userServers/' + uid + '/nimbo']: 1, ...extra });
const putOut = (uid, extra = {}) =>
  nimbo({ ['approved/' + uid]: null, ['/userServers/' + uid + '/nimbo']: null, ...extra });

// Põe contas no Nimbo (platform/members), como um administrador do Nimbo faria ao aprovar o pedido delas.
const enroll = (...uids) =>
  env.withSecurityRulesDisabled((ctx) =>
    update(ref(ctx.database(), 'platform/members'), Object.fromEntries(uids.map((uid) => [uid, true]))),
  );

before(async () => {
  const [host, port] = (process.env.FIREBASE_DATABASE_EMULATOR_HOST || '127.0.0.1:9000').split(':');
  env = await initializeTestEnvironment({
    projectId: 'demo-nimbo',
    database: { rules, host, port: Number(port) },
  });
});
after(() => env?.cleanup());

beforeEach(async () => {
  await env.clearDatabase();
  await env.withSecurityRulesDisabled(async (ctx) => {
    await set(ref(ctx.database(), '/'), {
      servers: {
        nimbo: {
          meta: { name: 'Nimbo', createdBy: 'owner', createdAt: 1 },
          approved: { owner: true, admin: true, member: true, outro: true, anon: true, gerente: true, porteiro: true },
          // gerente: aceita pedidos e cuida das pessoas do cargo "trampo". porteiro: só aceita pedidos.
          managers: { gerente: { trampo: { accept: true, members: true } }, porteiro: { trampo: { accept: true } } },
          invites: {
            'convite-trampo-0001': { roleId: 'trampo', createdBy: 'owner', createdAt: 1 },
            'convite-nimbo-00001': { createdBy: 'owner', createdAt: 1 },
          },
          serverInvite: 'convite-nimbo-00001',
          roleInvites: { trampo: 'convite-trampo-0001' },
          roles: { owner: 'owner', admin: 'admin', member: 'member' },
          requests: { pending: { email: 'pending@example.com', createdAt: 1 } },
          categories: {
            vipcat: { name: 'VIP', createdAt: 1, createdBy: 'owner', order: 1 },
            grupoA: { name: 'Faculdade', createdAt: 1, createdBy: 'owner', order: 2 },
            grupoB: { name: 'Trampo', createdAt: 1, createdBy: 'owner', order: 3 },
          },
          // Índices: categoryIds só tem categoria sem cargo; as de um cargo ficam em roleCategories, e os
          // canais em categoryChannels (ou em roleChannels, quando o canal tem cargo próprio).
          categoryIds: { vipcat: 1 },
          roleCategories: { faculdade: { grupoA: true }, trampo: { grupoB: true } },
          categoryChannels: {
            lives: { staff: true, off: true },
            vipcat: { vip: true },
            grupoA: { canalA: true },
            grupoB: { canalB: true },
          },
          roleDefs: {
            faculdade: { name: 'Faculdade', color: '#7c6cff', createdAt: 1 },
            trampo: { name: 'Trampo', color: '#3ecf8e', createdAt: 1 },
          },
          memberRoles: { member: { faculdade: true }, outro: { trampo: true } },
          roleMembers: { faculdade: { member: true }, trampo: { outro: true } },
          categoryRoles: { grupoA: ['faculdade'], grupoB: ['trampo'] },
          channels: {
            staff: {
              name: 'Staff',
              description: '',
              createdBy: 'owner',
              createdAt: 1,
              visibility: 'public',
              enabled: true,
            },
            vip: {
              name: 'VIP',
              description: '',
              categoryId: 'vipcat',
              createdBy: 'owner',
              createdAt: 1,
              visibility: 'public',
              enabled: true,
            },
            canalA: {
              name: 'A',
              description: '',
              categoryId: 'grupoA',
              createdBy: 'owner',
              createdAt: 1,
              visibility: 'public',
              enabled: true,
            },
            canalB: {
              name: 'B',
              description: '',
              categoryId: 'grupoB',
              createdBy: 'owner',
              createdAt: 1,
              visibility: 'public',
              enabled: true,
            },
            off: {
              name: 'Off',
              description: '',
              createdBy: 'owner',
              createdAt: 1,
              visibility: 'public',
              enabled: false,
            },
          },
          channelAccess: { staff: 'admin' },
          categoryAccess: { vipcat: 'owner' },
          rooms: {
            geral: {
              members: { owner: { joinedAt: 1 }, member: { joinedAt: 1 } },
              streams: { owner: { screen: { startedAt: 1, streamId: 's1' } } },
              signals: { owner: { member: { m1: { type: 'ice', candidate: { candidate: 'x' } } } } },
            },
            vip: { members: { owner: { joinedAt: 1 } } },
          },
        },
        [VIZINHO]: {
          meta: { name: 'Vizinho', createdBy: 'dona', createdAt: 1 },
          approved: { dona: true, viz: true, member: true, admin: true },
          roles: { dona: 'owner', viz: 'member', member: 'member', admin: 'member' },
          // Um cargo com o mesmo id de um cargo do `nimbo` (faculdade): quem tem o de lá não tem o daqui.
          roleDefs: { faculdade: { name: 'Outra faculdade', color: '#7c6cff', createdAt: 1 } },
          memberRoles: { viz: { faculdade: true } },
          roleMembers: { faculdade: { viz: true } },
          categories: { fechada: { name: 'Fechada', createdAt: 1, createdBy: 'dona', order: 1 } },
          roleCategories: { faculdade: { fechada: true } },
          categoryRoles: { fechada: ['faculdade'] },
          categoryChannels: { fechada: { sala: true } },
          channels: {
            sala: {
              name: 'Sala',
              description: '',
              categoryId: 'fechada',
              createdBy: 'dona',
              createdAt: 1,
              visibility: 'public',
              enabled: true,
            },
          },
          invites: {
            'convite-vizinho-0001': { roleId: 'faculdade', createdBy: 'dona', createdAt: 1 },
            'convite-viz-serv-001': { createdBy: 'dona', createdAt: 1 },
          },
          serverInvite: 'convite-viz-serv-001',
          roleInvites: { faculdade: 'convite-vizinho-0001' },
          rooms: { geral: { members: { dona: { joinedAt: 1 } } } },
        },
      },
      profiles: {
        member: { displayName: 'Membro', createdAt: 1, updatedAt: 1 },
        outro: { displayName: 'Outro', createdAt: 1, updatedAt: 1 },
      },
      // O dono do Nimbo (a plataforma) é o `owner`, que também é o dono do servidor `nimbo`.
      // `dona` e `criador` podem criar servidores; a `dona` já ocupa uma das 3 posições dela.
      // Membros do Nimbo: quem está em algum servidor, e `criador` e `solto` (em nenhum). `pending` e
      // `novato` não são; `zelador` é administrador do Nimbo.
      platform: {
        owner: { owner: true },
        creators: { dona: true, criador: true },
        admins: { zelador: true },
        members: Object.fromEntries([...NIMBO, 'dona', 'viz', 'criador', 'solto', 'zelador'].map((uid) => [uid, true])),
        requests: { novato: { email: 'novato@example.com', createdAt: 1, name: 'Novato' } },
      },
      ownedServers: { dona: { 0: VIZINHO } },
      serverIndex: {
        nimbo: { name: 'Nimbo', createdBy: 'owner', createdAt: 1 },
        [VIZINHO]: { name: 'Vizinho', createdBy: 'dona', createdAt: 1 },
      },
      // Os servidores de cada conta (andam junto com `approved`) e a prova de "membro do Nimbo".
      userServers: {
        ...Object.fromEntries(NIMBO.map((uid) => [uid, { nimbo: 1 }])),
        member: { nimbo: 1, [VIZINHO]: 1 },
        admin: { nimbo: 1, [VIZINHO]: 1 },
        dona: { [VIZINHO]: 1 },
        viz: { [VIZINHO]: 1 },
      },
      memberOf: { ...Object.fromEntries(NIMBO.map((uid) => [uid, 'nimbo'])), dona: VIZINHO, viz: VIZINHO },
    });
  });
});

describe('autenticação e aprovação', () => {
  test('visitante sem login não lê nada', async () => {
    const db = env.unauthenticatedContext().database();
    await assertFails(get(ref(db, 'servers/nimbo/rooms/geral/members')));
    await assertFails(get(ref(db, 'servers/nimbo/channels')));
  });
  test('conta pendente não lê canais nem salas', async () => {
    await assertFails(get(ref(pending(), 'servers/nimbo/channels')));
    await assertFails(get(ref(pending(), 'servers/nimbo/rooms/geral/members')));
  });
  test('login anônimo é bloqueado mesmo com aprovação', async () => {
    const db = as('anon', 'anonymous');
    await assertFails(get(ref(db, 'servers/nimbo/channels')));
    await assertFails(get(ref(db, 'servers/nimbo/rooms/geral/members')));
  });
  test('usuário lê apenas a própria aprovação', async () => {
    await assertSucceeds(get(ref(pending(), 'servers/nimbo/approved/pending')));
    await assertFails(get(ref(pending(), 'servers/nimbo/approved/member')));
    await assertFails(get(ref(member(), 'servers/nimbo/approved')));
    await assertSucceeds(get(ref(owner(), 'servers/nimbo/approved')));
  });
  test('ninguém além do proprietário aprova', async () => {
    await assertFails(update(ref(pending()), letIn('pending')));
    await assertFails(update(ref(admin()), letIn('pending')));
    await assertSucceeds(update(ref(owner()), letIn('pending')));
  });
  test('aprovar exige o pedido da pessoa: ninguém é posto num servidor sem pedir', async () => {
    await enroll('pending', 'novo', 'nova', 'nova2', 'nova3', 'banido');
    await assertFails(update(ref(owner()), letIn('novo')));
    await assertSucceeds(
      set(ref(as('novo'), 'servers/nimbo/requests/novo'), { email: 'novo@example.com', createdAt: 2, invite: 'convite-nimbo-00001' }),
    );
    await assertSucceeds(update(ref(owner()), letIn('novo', { 'requests/novo': null })));
  });
  test('a lista de servidores da conta anda junto com a aprovação', async () => {
    // Aprovar sem pôr o servidor na lista da pessoa, ou tirar sem apagar de lá: recusado.
    await assertFails(set(ref(owner(), 'servers/nimbo/approved/pending'), true));
    await assertFails(remove(ref(owner(), 'servers/nimbo/approved/member')));
    // Ninguém se põe na lista de um servidor em que não está aprovado, nem some com a entrada de quem está.
    await assertFails(set(ref(pending(), 'userServers/pending/nimbo'), 1));
    await assertFails(set(ref(pending(), 'userServers/pending/' + VIZINHO), 1));
    await assertFails(remove(ref(member(), 'userServers/member/nimbo')));
    await assertFails(remove(ref(owner(), 'userServers/member/nimbo')));
    await assertFails(set(ref(owner(), 'userServers/pending/nimbo'), 1));
    // Cada conta lê só a própria lista, e pode mudar o número (a ordem) do que já está nela.
    await assertSucceeds(get(ref(member(), 'userServers/member')));
    await assertFails(get(ref(owner(), 'userServers/member')));
    await assertFails(get(ref(owner(), 'userServers')));
    await assertSucceeds(set(ref(member(), 'userServers/member/nimbo'), 5));
    await assertFails(set(ref(owner(), 'userServers/member/nimbo'), 5));
    await assertFails(set(ref(member(), 'userServers/member/nimbo'), 'primeiro'));
    // Entrada que sobrou de um servidor que não existe mais: qualquer conta pode limpar, e só limpar.
    await env.withSecurityRulesDisabled((ctx) => set(ref(ctx.database(), 'userServers/member/-Napagado000000000000'), 1));
    await assertSucceeds(remove(ref(member(), 'userServers/member/-Napagado000000000000')));
  });
  test('proprietário não revoga a própria aprovação', async () => {
    await assertFails(set(ref(owner(), 'servers/nimbo/approved/owner'), false));
    await assertFails(remove(ref(owner(), 'servers/nimbo/approved/owner')));
    await assertFails(update(ref(owner()), putOut('owner')));
    await assertSucceeds(update(ref(owner()), putOut('member')));
  });
});

describe('solicitações', () => {
  test('usuário cria a própria solicitação com o próprio e-mail e um convite do servidor', async () => {
    await enroll('pending', 'novo', 'nova', 'nova2', 'nova3', 'banido');
    const mine = { email: 'pending@example.com', createdAt: 2, invite: 'convite-nimbo-00001' };
    await assertSucceeds(set(ref(pending(), 'servers/nimbo/requests/pending'), mine));
    await assertFails(set(ref(pending(), 'servers/nimbo/requests/pending'), { ...mine, email: 'outro@example.com' }));
    await assertFails(set(ref(pending(), 'servers/nimbo/requests/member'), mine));
    await assertFails(set(ref(pending(), 'servers/nimbo/requests/pending'), { ...mine, role: 'owner' }));
  });
  test('sem convite não há pedido; o convite tem de existir neste servidor', async () => {
    await enroll('pending', 'novo', 'nova', 'nova2', 'nova3', 'banido');
    const base = { email: 'pending@example.com', createdAt: 2 };
    const at = 'servers/nimbo/requests/pending';
    await assertFails(set(ref(pending(), at), base));
    await assertFails(set(ref(pending(), at), { ...base, invite: 'nao-existe-00000' }));
    // Convite do servidor vizinho não vale aqui, e o daqui não vale lá.
    await assertFails(set(ref(pending(), at), { ...base, invite: 'convite-viz-serv-001' }));
    await assertFails(set(ref(pending(), VIZINHO_ROOT + '/requests/pending'), { ...base, invite: 'convite-nimbo-00001' }));
    await assertSucceeds(set(ref(pending(), VIZINHO_ROOT + '/requests/pending'), { ...base, invite: 'convite-viz-serv-001' }));
    // Convite de cargo usado como se fosse do servidor (sem o cargo), ou convite do servidor com cargo.
    await assertFails(set(ref(pending(), at), { ...base, invite: 'convite-trampo-0001' }));
    await assertFails(set(ref(pending(), at), { ...base, invite: 'convite-nimbo-00001', roleId: 'trampo' }));
    // Código com barra apontaria para dentro de outro convite.
    await assertFails(set(ref(pending(), at), { ...base, invite: 'convite-trampo-0001/createdBy' }));
  });
  test('convite do servidor: só o proprietário cria, troca e lê o que está em vigor', async () => {
    const fresh = (by) => ({ createdBy: by, createdAt: 2 });
    const renew = (by) => ({
      'invites/convite-nimbo-00002': fresh(by),
      'invites/convite-nimbo-00001': null,
      serverInvite: 'convite-nimbo-00002',
    });
    await assertFails(get(ref(admin(), 'servers/nimbo/serverInvite')));
    await assertFails(get(ref(as('porteiro'), 'servers/nimbo/serverInvite')));
    await assertSucceeds(get(ref(owner(), 'servers/nimbo/serverInvite')));
    // Quem cuida de um cargo cria convite do cargo dele, não do servidor.
    await assertFails(set(ref(as('porteiro'), 'servers/nimbo/invites/convite-nimbo-00003'), fresh('porteiro')));
    await assertFails(update(ref(admin(), 'servers/nimbo'), renew('admin')));
    // O código em vigor tem de ser de um convite sem cargo que existe.
    await assertFails(set(ref(owner(), 'servers/nimbo/serverInvite'), 'convite-trampo-0001'));
    await assertFails(set(ref(owner(), 'servers/nimbo/serverInvite'), 'nao-existe-00000'));
    await assertSucceeds(update(ref(owner(), 'servers/nimbo'), renew('owner')));
    // O convite antigo deixou de valer.
    await assertFails(
      set(ref(pending(), 'servers/nimbo/requests/pending'), { email: 'pending@example.com', createdAt: 2, invite: 'convite-nimbo-00001' }),
    );
    // O dono do Nimbo não cria convite em servidor alheio.
    await assertFails(set(ref(owner(), VIZINHO_ROOT + '/invites/convite-viz-serv-002'), fresh('owner')));
  });
  test('somente o proprietário lê e remove solicitações', async () => {
    await assertFails(get(ref(admin(), 'servers/nimbo/requests')));
    await assertSucceeds(get(ref(owner(), 'servers/nimbo/requests')));
    await assertFails(remove(ref(admin(), 'servers/nimbo/requests/pending')));
    await assertSucceeds(remove(ref(owner(), 'servers/nimbo/requests/pending')));
  });
});

describe('cargos', () => {
  test('membro não se promove', async () => {
    await assertFails(set(ref(member(), 'servers/nimbo/roles/member'), 'admin'));
  });
  test('administrador não altera cargos', async () => {
    await assertFails(set(ref(admin(), 'servers/nimbo/roles/member'), 'admin'));
    await assertFails(set(ref(admin(), 'servers/nimbo/roles/admin'), 'owner'));
  });
  test('proprietário altera cargos mas não se rebaixa nem faz outro proprietário', async () => {
    await assertSucceeds(set(ref(owner(), 'servers/nimbo/roles/member'), 'admin'));
    await assertFails(set(ref(owner(), 'servers/nimbo/roles/member'), 'owner'));
    await assertFails(set(ref(owner(), 'servers/nimbo/roles/owner'), 'owner'));
    await assertFails(set(ref(owner(), 'servers/nimbo/roles/owner'), 'member'));
    await assertFails(remove(ref(owner(), 'servers/nimbo/roles/owner')));
    await assertFails(set(ref(owner(), 'servers/nimbo/roles/member'), 'superuser'));
  });
});

describe('perfis', () => {
  test('nickname de 3 a 24 caracteres, sem campos extras', async () => {
    const p = (displayName, extra = {}) => ({ displayName, createdAt: 1, updatedAt: 2, ...extra });
    await assertSucceeds(set(ref(member(), 'profiles/member'), p('Rafa')));
    await assertFails(set(ref(member(), 'profiles/member'), p('ab')));
    await assertFails(set(ref(member(), 'profiles/member'), p('x'.repeat(25))));
    await assertFails(set(ref(member(), 'profiles/member'), p('Rafa', { role: 'owner' })));
    await assertFails(set(ref(member(), 'profiles/admin'), p('Rafa')));
    await assertFails(set(ref(pending(), 'profiles/pending'), p('Rafa')));
  });
  test('cor, sobre mim e status personalizado: opcionais, com limites, só no próprio perfil', async () => {
    const p = (extra = {}) => ({ displayName: 'Rafa', createdAt: 1, updatedAt: 2, ...extra });
    const mine = 'profiles/member';
    await assertSucceeds(set(ref(member(), mine), p({ accent: '#3aa0ff', about: 'Jogo de noite.' })));
    await assertFails(set(ref(member(), mine), p({ accent: 'red' })));
    await assertFails(set(ref(member(), mine), p({ accent: '#3AA0FF' })));
    await assertFails(set(ref(member(), mine), p({ accent: 'url(x)' })));
    await assertFails(set(ref(member(), mine), p({ about: '' })));
    await assertFails(set(ref(member(), mine), p({ about: 'x'.repeat(191) })));
    await assertFails(set(ref(member(), mine), p({ about: 5 })));
    // Status: frase, emoji ou os dois; o prazo é um número.
    await assertSucceeds(set(ref(member(), mine + '/custom'), { text: 'no trabalho', emoji: '💼', until: 99 }));
    await assertSucceeds(set(ref(member(), mine + '/custom'), { emoji: '🎮' }));
    await assertSucceeds(set(ref(member(), mine + '/custom'), { text: 'já volto' }));
    await assertFails(set(ref(member(), mine + '/custom'), { until: 99 }));
    await assertFails(set(ref(member(), mine + '/custom'), { text: 'x'.repeat(61) }));
    await assertFails(set(ref(member(), mine + '/custom'), { text: 'oi', emoji: 'x'.repeat(17) }));
    await assertFails(set(ref(member(), mine + '/custom'), { text: 'oi', until: 'amanhã' }));
    await assertFails(set(ref(member(), mine + '/custom'), { text: 'oi', link: 'http://x' }));
    await assertFails(set(ref(member(), mine + '/custom'), 'oi'));
    // Limpar o status não apaga o perfil; os outros leem, ninguém mais grava.
    await assertSucceeds(remove(ref(member(), mine + '/custom')));
    await assertSucceeds(get(ref(admin(), mine)));
    await assertFails(set(ref(admin(), mine + '/custom'), { text: 'invadido' }));
    await assertFails(set(ref(admin(), mine + '/about'), 'invadido'));
    await assertFails(set(ref(owner(), mine + '/accent'), '#000000'));
    await assertFails(set(ref(pending(), 'profiles/pending/custom'), { text: 'oi' }));
    // Só o status, sem perfil: recusado (o perfil exige nome e datas).
    await assertFails(set(ref(admin(), 'profiles/admin/custom'), { text: 'oi' }));
  });
});

describe('servidor de retransmissão', () => {
  const turn = { urls: 'turn:relay.example.com:3478', username: 'u', credential: 'p', updatedAt: 1 };
  test('só o proprietário grava; aprovados leem; pendentes não', async () => {
    await assertSucceeds(set(ref(owner(), 'platform/turn'), turn));
    await assertFails(set(ref(admin(), 'platform/turn'), turn));
    await assertFails(set(ref(member(), 'platform/turn'), turn));
    await assertSucceeds(get(ref(member(), 'platform/turn')));
    await assertFails(get(ref(pending(), 'platform/turn')));
  });
  test('quem o proprietário libera também configura a rede', async () => {
    await assertFails(set(ref(member(), 'platform/netAdmins/member'), true));
    await assertSucceeds(set(ref(owner(), 'platform/netAdmins/member'), true));
    await assertSucceeds(set(ref(member(), 'platform/turn'), { ...turn, monthlyLimitGb: 800 }));
    await assertFails(set(ref(admin(), 'platform/turn'), turn));
    await assertSucceeds(remove(ref(owner(), 'platform/netAdmins/member')));
    await assertFails(set(ref(member(), 'platform/turn'), turn));
  });
  test('contador de uso só cresce, com saltos limitados', async () => {
    await assertSucceeds(set(ref(member(), 'platform/turnUsage/2026-11'), 1000));
    await assertSucceeds(set(ref(member(), 'platform/turnUsage/2026-11'), 2000));
    await assertFails(set(ref(member(), 'platform/turnUsage/2026-11'), 500));
    await assertFails(set(ref(member(), 'platform/turnUsage/2026-11'), 2000 + 6e9));
    await assertFails(set(ref(member(), 'platform/turnUsage/novembro'), 10));
    await assertFails(set(ref(pending(), 'platform/turnUsage/2026-11'), 3000));
    await assertSucceeds(get(ref(member(), 'platform/turnUsage')));
  });
  test('formato validado', async () => {
    await assertFails(set(ref(owner(), 'platform/turn'), { ...turn, monthlyLimitGb: 0 }));
    await assertFails(set(ref(owner(), 'platform/turn'), { ...turn, urls: 'https://evil.example' }));
    await assertFails(set(ref(owner(), 'platform/turn'), { ...turn, username: '' }));
    await assertFails(set(ref(owner(), 'platform/turn'), { ...turn, extra: 1 }));
    await assertSucceeds(set(ref(owner(), 'platform/turn'), { ...turn, urls: 'turns:relay.example.com:5349,turn:relay.example.com:3478?transport=tcp' }));
    await assertSucceeds(remove(ref(owner(), 'platform/turn')));
  });
});

describe('fotos de perfil', () => {
  const webp = 'data:image/webp;base64,' + 'A'.repeat(4000);
  test('cada um troca só a própria foto, pequena e de imagem', async () => {
    await assertSucceeds(set(ref(member(), 'avatars/member'), webp));
    await assertSucceeds(set(ref(member(), 'avatars/member'), 'https://lh3.googleusercontent.com/a/abc=s128-c'));
    await assertFails(set(ref(member(), 'avatars/admin'), webp));
    await assertFails(set(ref(member(), 'avatars/member'), 'data:image/webp;base64,' + 'A'.repeat(30000)));
    await assertFails(set(ref(member(), 'avatars/member'), 'data:text/html;base64,PHNjcmlwdD4='));
    await assertFails(set(ref(member(), 'avatars/member'), 'https://evil.example/foto.png'));
    await assertFails(set(ref(member(), 'avatars/member'), { url: webp }));
    await assertFails(set(ref(pending(), 'avatars/pending'), webp));
    await assertSucceeds(remove(ref(member(), 'avatars/member')));
  });
  test('membros aprovados veem a foto de uma pessoa; pendentes não', async () => {
    await assertSucceeds(get(ref(member(), 'avatars/admin')));
    await assertFails(get(ref(pending(), 'avatars/admin')));
  });
  test('proprietário pode apagar a foto de alguém, mas não trocar', async () => {
    await env.withSecurityRulesDisabled((ctx) => set(ref(ctx.database(), 'avatars/member'), webp));
    await assertFails(set(ref(owner(), 'avatars/member'), webp));
    await assertFails(remove(ref(admin(), 'avatars/member')));
    await assertSucceeds(remove(ref(owner(), 'avatars/member')));
  });
});

describe('canais e categorias', () => {
  const channel = {
    name: 'Novo',
    description: '',
    createdBy: 'admin',
    createdAt: 1,
    visibility: 'public',
    enabled: true,
  };
  test('membro não cria canal; administrador cria', async () => {
    await assertFails(set(ref(member(), 'servers/nimbo/channels/novo'), channel));
    await assertSucceeds(set(ref(admin(), 'servers/nimbo/channels/novo'), channel));
  });
  test('canais padrão não podem ser alterados', async () => {
    await assertFails(set(ref(owner(), 'servers/nimbo/channels/geral'), channel));
  });
  test('categoria padrão é protegida', async () => {
    await assertFails(
      set(ref(owner(), 'servers/nimbo/categories/lives'), { name: 'X', createdAt: 1, createdBy: 'o', order: 0 }),
    );
  });
});

describe('permissões de acesso', () => {
  test('administrador restringe canal a admins', async () => {
    await assertSucceeds(set(ref(admin(), 'servers/nimbo/channelAccess/geral'), 'admin'));
    await assertFails(set(ref(member(), 'servers/nimbo/channelAccess/geral'), 'admin'));
  });
  test('administrador não mexe em restrições de proprietário', async () => {
    await assertFails(set(ref(admin(), 'servers/nimbo/channelAccess/geral'), 'owner'));
    await assertFails(set(ref(admin(), 'servers/nimbo/categoryAccess/vipcat'), 'member'));
    await assertFails(remove(ref(admin(), 'servers/nimbo/categoryAccess/vipcat')));
    await assertSucceeds(set(ref(owner(), 'servers/nimbo/categoryAccess/vipcat'), 'member'));
  });
  test('valor de acesso inválido é rejeitado', async () => {
    await assertFails(set(ref(owner(), 'servers/nimbo/channelAccess/geral'), 'everyone'));
  });
});

describe('salas', () => {
  test('membro aprovado lê presença e lives de canal liberado', async () => {
    await assertSucceeds(get(ref(member(), 'servers/nimbo/rooms/geral/members')));
    await assertSucceeds(get(ref(member(), 'servers/nimbo/rooms/geral/streams')));
  });
  test('ninguém lê a sala inteira (inclui sinalização alheia)', async () => {
    await assertFails(get(ref(member(), 'servers/nimbo/rooms/geral')));
    await assertFails(get(ref(owner(), 'servers/nimbo/rooms')));
  });
  test('canal restrito a admins', async () => {
    await assertFails(get(ref(member(), 'servers/nimbo/rooms/staff/members')));
    await assertSucceeds(get(ref(admin(), 'servers/nimbo/rooms/staff/members')));
    await assertSucceeds(get(ref(owner(), 'servers/nimbo/rooms/staff/members')));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/staff/members/member'), { joinedAt: 1 }));
  });
  test('herança: categoria somente do proprietário bloqueia o canal', async () => {
    await assertFails(get(ref(member(), 'servers/nimbo/rooms/vip/members')));
    await assertFails(get(ref(admin(), 'servers/nimbo/rooms/vip/members')));
    await assertSucceeds(get(ref(owner(), 'servers/nimbo/rooms/vip/members')));
  });
  test('categoria padrão restrita bloqueia canais sem categoria', async () => {
    await env.withSecurityRulesDisabled((ctx) =>
      set(ref(ctx.database(), 'servers/nimbo/categoryAccess/lives'), 'admin'),
    );
    await assertFails(get(ref(member(), 'servers/nimbo/rooms/geral/members')));
    await assertSucceeds(get(ref(admin(), 'servers/nimbo/rooms/geral/members')));
  });
  test('categoria padrão presa a um cargo: Geral e Competitivo só para quem tem o cargo', async () => {
    // É o que "Fechar neste cargo" grava. Quem entra depois, por convite de outro grupo, não vê nem
    // entra nas lives de quem já estava. "outro" tem o cargo trampo; "member" só faculdade; "admin" nenhum.
    await env.withSecurityRulesDisabled((ctx) =>
      set(ref(ctx.database(), 'servers/nimbo/categoryRoles/lives'), ['trampo']),
    );
    await assertSucceeds(get(ref(as('outro'), 'servers/nimbo/rooms/geral/members')));
    await assertSucceeds(get(ref(as('outro'), 'servers/nimbo/rooms/competitivo/streams')));
    await assertFails(get(ref(member(), 'servers/nimbo/rooms/geral/members')));
    await assertFails(get(ref(member(), 'servers/nimbo/rooms/geral/streams')));
    await assertFails(get(ref(member(), 'servers/nimbo/rooms/competitivo/members')));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/members/member'), { joinedAt: 1 }));
    // Administrador sem o cargo também fica de fora; só o proprietário passa por cima de cargos.
    await assertFails(get(ref(admin(), 'servers/nimbo/rooms/geral/members')));
    await assertSucceeds(get(ref(owner(), 'servers/nimbo/rooms/geral/members')));
  });
  test('canal desativado ou inexistente não abre', async () => {
    await assertFails(get(ref(owner(), 'servers/nimbo/rooms/off/members')));
    await assertFails(get(ref(owner(), 'servers/nimbo/rooms/fantasma/members')));
    await assertFails(set(ref(owner(), 'servers/nimbo/rooms/fantasma/members/owner'), { joinedAt: 1 }));
  });
  test('entrar no canal: somente o próprio registro e com formato válido', async () => {
    await assertSucceeds(set(ref(admin(), 'servers/nimbo/rooms/geral/members/admin'), { joinedAt: 5 }));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/members/admin'), { joinedAt: 5 }));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/members/member'), { joinedAt: 'agora' }));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/members/member'), { joinedAt: 1, host: true }));
    // Versão do app na presença: texto curto, e só isso além do joinedAt.
    await assertSucceeds(set(ref(member(), 'servers/nimbo/rooms/geral/members/member'), { joinedAt: 1, app: '0.5.1 (Rust)' }));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/members/member'), { joinedAt: 1, app: 51 }));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/members/member'), { joinedAt: 1, app: 'x'.repeat(33) }));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/members/member'), { app: '0.5.1' }));
    // Identificador da sessão: texto curto.
    await assertSucceeds(set(ref(member(), 'servers/nimbo/rooms/geral/members/member'), { joinedAt: 1, app: 'navegador', sid: 'a1b2c3d4e5f6' }));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/members/member'), { joinedAt: 1, sid: 12 }));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/members/member'), { joinedAt: 1, sid: 'x'.repeat(25) }));
  });
  test('sair é sempre permitido, mesmo após perder o acesso', async () => {
    await env.withSecurityRulesDisabled((ctx) =>
      set(ref(ctx.database(), 'servers/nimbo/channelAccess/geral'), 'owner'),
    );
    await assertSucceeds(remove(ref(member(), 'servers/nimbo/rooms/geral/members/member')));
  });
  test('administrador remove sessão abandonada; membro não remove outros', async () => {
    await assertFails(remove(ref(member(), 'servers/nimbo/rooms/geral/members/owner')));
    await assertSucceeds(remove(ref(admin(), 'servers/nimbo/rooms/geral/members/member')));
  });
  test('transmissão exige estar no canal', async () => {
    const live = { startedAt: 1, streamId: 'abc' };
    await assertSucceeds(set(ref(member(), 'servers/nimbo/rooms/geral/streams/member/screen'), live));
    await assertSucceeds(set(ref(member(), 'servers/nimbo/rooms/geral/streams/member/camera'), live));
    await assertFails(set(ref(admin(), 'servers/nimbo/rooms/geral/streams/admin/screen'), live));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/streams/owner/screen'), live));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/streams/member/virus'), live));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/streams/member'), true));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/streams/member/screen'), { startedAt: 1 }));
  });
  test('nome do jogo na live é texto curto', async () => {
    const live = { startedAt: 1, streamId: 's2', native: true };
    await assertSucceeds(set(ref(member(), 'servers/nimbo/rooms/geral/streams/member/screen'), { ...live, game: 'Counter-Strike 2' }));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/streams/member/screen'), { ...live, game: 'x'.repeat(49) }));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/streams/member/screen'), { ...live, game: 7 }));
  });
  test('plateia: cada pessoa informa só o que ela mesma assiste, e quem está no canal lê', async () => {
    const mine = { owner: { screen: true } };
    await assertSucceeds(set(ref(member(), 'servers/nimbo/rooms/geral/watching/member'), mine));
    await assertSucceeds(get(ref(owner(), 'servers/nimbo/rooms/geral/watching')));
    // Não escreve a plateia de outra pessoa, nem a própria sem estar no canal.
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/watching/owner'), mine));
    await assertFails(set(ref(admin(), 'servers/nimbo/rooms/geral/watching/admin'), mine));
    // Só "screen" e "camera", e só `true`.
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/watching/member'), { owner: { tela: true } }));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/watching/member'), { owner: { screen: 'sim' } }));
    // Quem não pode ver o canal não lê a plateia dele.
    await assertFails(get(ref(member(), 'servers/nimbo/rooms/vip/watching')));
    await assertFails(get(ref(pending(), 'servers/nimbo/rooms/geral/watching')));
    // Sair apaga a própria; administrador limpa a de uma sessão abandonada; os outros, não.
    await assertFails(remove(ref(as('outro'), 'servers/nimbo/rooms/geral/watching/member')));
    await assertSucceeds(remove(ref(admin(), 'servers/nimbo/rooms/geral/watching/member')));
    await assertSucceeds(set(ref(member(), 'servers/nimbo/rooms/geral/watching/member'), mine));
    await assertSucceeds(remove(ref(member(), 'servers/nimbo/rooms/geral/watching/member')));
  });
  test('saúde do motor: uma linha de texto por live, só de quem transmite, lida por quem vê o canal', async () => {
    const line = 'NVIDIA H.264 Encoder MFT 1920x1080 | alvo 8.0 Mbps | produzido 1.2 | espectadores 3';
    await assertSucceeds(set(ref(member(), 'servers/nimbo/rooms/geral/health/member/screen'), line));
    await assertSucceeds(get(ref(owner(), 'servers/nimbo/rooms/geral/health/member')));
    await assertSucceeds(get(ref(as('outro'), 'servers/nimbo/rooms/geral/health')));
    await assertSucceeds(remove(ref(member(), 'servers/nimbo/rooms/geral/health/member')));
    // Só a própria, só texto curto, só de tela ou câmera.
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/health/owner/screen'), line));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/health/member/outra'), line));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/health/member/screen'), 'x'.repeat(201)));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/health/member/screen'), { a: 1 }));
    await assertFails(set(ref(as('fora'), 'servers/nimbo/rooms/geral/health/fora/screen'), line));
  });
  test('prévia da live: foto pequena, só de quem transmite, lida por quem vê o canal', async () => {
    const photo = 'data:image/webp;base64,' + 'A'.repeat(4000);
    await assertSucceeds(set(ref(member(), 'servers/nimbo/rooms/geral/previews/member/screen'), photo));
    await assertSucceeds(set(ref(member(), 'servers/nimbo/rooms/geral/previews/member/camera'), 'data:image/jpeg;base64,AAAA'));
    await assertSucceeds(get(ref(owner(), 'servers/nimbo/rooms/geral/previews/member')));
    await assertSucceeds(get(ref(as('outro'), 'servers/nimbo/rooms/geral/previews')));
    // Só a própria, só estando no canal, só imagem pequena.
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/previews/owner/screen'), photo));
    await assertFails(set(ref(admin(), 'servers/nimbo/rooms/geral/previews/admin/screen'), photo));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/previews/member/outra'), photo));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/previews/member/screen'), 'data:image/webp;base64,' + 'A'.repeat(14000)));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/previews/member/screen'), 'data:text/html;base64,PHNjcmlwdD4='));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/previews/member/screen'), 'https://exemplo.com/foto.png'));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/previews/member/screen'), { url: photo }));
    // Quem não vê o canal não lê; sair apaga; administrador limpa a de uma sessão abandonada.
    await assertFails(get(ref(member(), 'servers/nimbo/rooms/vip/previews')));
    await assertFails(get(ref(pending(), 'servers/nimbo/rooms/geral/previews')));
    await assertFails(remove(ref(as('outro'), 'servers/nimbo/rooms/geral/previews/member')));
    await assertSucceeds(remove(ref(admin(), 'servers/nimbo/rooms/geral/previews/member')));
    await assertSucceeds(set(ref(member(), 'servers/nimbo/rooms/geral/previews/member/screen'), photo));
    await assertSucceeds(remove(ref(member(), 'servers/nimbo/rooms/geral/previews/member/screen')));
  });
  test('encerrar uma live mantém a outra; sair remove todas', async () => {
    const live = { startedAt: 1, streamId: 'abc' };
    await assertSucceeds(set(ref(member(), 'servers/nimbo/rooms/geral/streams/member'), { screen: live, camera: live }));
    await assertSucceeds(remove(ref(member(), 'servers/nimbo/rooms/geral/streams/member/screen')));
    await assertSucceeds(remove(ref(member(), 'servers/nimbo/rooms/geral/streams/member')));
  });
});

describe('sinalização WebRTC', () => {
  const offer = { type: 'offer', sdp: { type: 'offer', sdp: 'v=0' } };
  test('cada um lê somente a própria caixa', async () => {
    await assertSucceeds(get(ref(owner(), 'servers/nimbo/rooms/geral/signals/owner')));
    await assertFails(get(ref(member(), 'servers/nimbo/rooms/geral/signals/owner')));
    await assertFails(get(ref(member(), 'servers/nimbo/rooms/geral/signals')));
  });
  test('envio somente entre participantes da sala e sem falsificar remetente', async () => {
    await assertSucceeds(set(ref(member(), 'servers/nimbo/rooms/geral/signals/owner/member/m2'), offer));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/signals/admin/member/m2'), offer));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/signals/owner/admin/m2'), offer));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/signals/owner/member/m1'), { type: 'bogus' }));
  });
  test('mensagens não podem ser sobrescritas pelo remetente', async () => {
    await env.withSecurityRulesDisabled((ctx) =>
      set(ref(ctx.database(), 'servers/nimbo/rooms/geral/signals/owner/member/m3'), offer),
    );
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/signals/owner/member/m3'), offer));
  });
  test('live enviada pelo motor do app: campos extras aceitos só no formato certo', async () => {
    const signal = (extra) => ({ ...offer, ...extra });
    const to = (id) => ref(member(), 'servers/nimbo/rooms/geral/signals/owner/member/' + id);
    await assertSucceeds(set(to('n1'), signal({ native: 'screen', nonce: 'a'.repeat(36) })));
    await assertSucceeds(set(to('n2'), signal({ native: 'camera' })));
    await assertFails(set(to('n3'), signal({ native: 'outro' })));
    await assertFails(set(to('n4'), signal({ native: true })));
    await assertFails(set(to('n5'), signal({ native: 'screen', nonce: 'a'.repeat(65) })));
    await assertFails(set(to('n6'), signal({ native: 'screen', nonce: 1 })));
    const live = { startedAt: 1, streamId: 'abc' };
    await assertSucceeds(set(ref(member(), 'servers/nimbo/rooms/geral/streams/member/screen'), { ...live, native: true }));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/streams/member/screen'), { ...live, native: 'sim' }));
    await assertSucceeds(set(ref(member(), 'servers/nimbo/rooms/geral/streams/member/screen'), { ...live, native: true, sound: true }));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/streams/member/screen'), { ...live, native: true, sound: 'alto' }));
    // Ninguém marca a live dos outros como nativa.
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/geral/streams/owner/screen'), { ...live, native: true }));
  });
  test('destinatário limpa a própria caixa em lote', async () => {
    await assertFails(update(ref(member(), 'servers/nimbo/rooms/geral'), { 'signals/owner/member/m1': null }));
    await assertSucceeds(update(ref(owner(), 'servers/nimbo/rooms/geral'), { 'signals/owner/member/m1': null }));
  });
});

describe('cargos personalizados (grupos)', () => {
  test('o índice mostra só ids; nomes de categorias de outro grupo ficam ocultos', async () => {
    await assertSucceeds(get(ref(member(), 'servers/nimbo/categoryIds')));
    await assertSucceeds(get(ref(member(), 'servers/nimbo/categories/grupoA')));
    await assertFails(get(ref(member(), 'servers/nimbo/categories/grupoB')));
    await assertFails(get(ref(member(), 'servers/nimbo/categories')));
  });
  test('canais herdam o cargo da categoria', async () => {
    await assertSucceeds(get(ref(member(), 'servers/nimbo/channels/canalA')));
    await assertFails(get(ref(member(), 'servers/nimbo/channels/canalB')));
    await assertSucceeds(get(ref(member(), 'servers/nimbo/rooms/canalA/members')));
    await assertFails(get(ref(member(), 'servers/nimbo/rooms/canalB/members')));
    await assertFails(set(ref(member(), 'servers/nimbo/rooms/canalB/members/member'), { joinedAt: 1 }));
  });
  test('canais sem cargo continuam visíveis para todos', async () => {
    await assertSucceeds(get(ref(member(), 'servers/nimbo/rooms/geral/members')));
  });
  test('ganhar o cargo libera a categoria na hora', async () => {
    await assertSucceeds(set(ref(owner(), 'servers/nimbo/memberRoles/member/trampo'), true));
    await assertSucceeds(get(ref(member(), 'servers/nimbo/categories/grupoB')));
    await assertSucceeds(get(ref(member(), 'servers/nimbo/rooms/canalB/members')));
  });
  test('canal pode exigir um cargo próprio dentro da categoria', async () => {
    await env.withSecurityRulesDisabled((ctx) =>
      set(ref(ctx.database(), 'servers/nimbo/channelRoles/canalA'), ['trampo']),
    );
    await assertSucceeds(get(ref(member(), 'servers/nimbo/categories/grupoA')));
    await assertFails(get(ref(member(), 'servers/nimbo/channels/canalA')));
    await assertFails(get(ref(member(), 'servers/nimbo/rooms/canalA/members')));
  });
  test('qualquer um dos cargos marcados libera', async () => {
    await env.withSecurityRulesDisabled((ctx) =>
      set(ref(ctx.database(), 'servers/nimbo/categoryRoles/grupoB'), ['outro', 'faculdade']),
    );
    await assertSucceeds(get(ref(member(), 'servers/nimbo/categories/grupoB')));
  });
  test('só o proprietário vê tudo; administrador segue os cargos', async () => {
    await assertFails(get(ref(admin(), 'servers/nimbo/categories/grupoB')));
    await assertFails(get(ref(admin(), 'servers/nimbo/channels/canalB')));
    await assertFails(get(ref(admin(), 'servers/nimbo/rooms/canalB/members')));
    await assertFails(set(ref(admin(), 'servers/nimbo/rooms/canalB/members/admin'), { joinedAt: 1 }));
    await assertSucceeds(get(ref(owner(), 'servers/nimbo/channels/canalA')));
    await assertSucceeds(get(ref(owner(), 'servers/nimbo/rooms/canalB/members')));
    // Com o cargo, o administrador entra como qualquer pessoa do grupo.
    await assertSucceeds(set(ref(owner(), 'servers/nimbo/memberRoles/admin/trampo'), true));
    await assertSucceeds(get(ref(admin(), 'servers/nimbo/categories/grupoB')));
    await assertSucceeds(get(ref(admin(), 'servers/nimbo/rooms/canalB/members')));
  });
  test('administrador não mexe no que não enxerga', async () => {
    const channel = {
      name: 'Xis',
      description: '',
      categoryId: 'grupoB',
      createdBy: 'admin',
      createdAt: 1,
      visibility: 'public',
      enabled: true,
    };
    await assertFails(set(ref(admin(), 'servers/nimbo/channels/canalB'), channel));
    await assertFails(update(ref(admin(), 'servers/nimbo/channels/canalB'), { name: 'Hackeado' }));
    await assertFails(
      update(ref(admin(), 'servers/nimbo'), { 'channels/canalB': null, 'categoryChannels/grupoB/canalB': null }),
    );
    await assertFails(remove(ref(admin(), 'servers/nimbo/categoryChannels/grupoB/canalB')));
    await assertFails(remove(ref(admin(), 'servers/nimbo/categoryChannels/grupoB')));
    await assertFails(remove(ref(admin(), 'servers/nimbo/roleCategories/trampo/grupoB')));
    await assertFails(update(ref(admin(), 'servers/nimbo/categories/grupoB'), { name: 'Hackeado' }));
    await assertFails(set(ref(admin(), 'servers/nimbo/channelAccess/canalB'), 'admin'));
    await assertFails(set(ref(admin(), 'servers/nimbo/categoryAccess/grupoB'), 'admin'));
    await env.withSecurityRulesDisabled((ctx) =>
      set(ref(ctx.database(), 'servers/nimbo/rooms/canalB/members/outro'), { joinedAt: 1 }),
    );
    await assertFails(remove(ref(admin(), 'servers/nimbo/rooms/canalB/members/outro')));
    // O que ele enxerga (ou cria) continua com ele; o proprietário mexe em tudo.
    await assertSucceeds(update(ref(admin(), 'servers/nimbo/channels/staff'), { name: 'Equipe' }));
    await assertSucceeds(
      update(ref(admin(), 'servers/nimbo'), {
        'channels/novo': { ...channel, categoryId: 'lives' },
        'categoryChannels/lives/novo': true,
      }),
    );
    await assertSucceeds(
      update(ref(admin(), 'servers/nimbo'), { 'channels/novo': null, 'categoryChannels/lives/novo': null }),
    );
    await assertSucceeds(update(ref(owner(), 'servers/nimbo/channels/canalB'), { name: 'B2' }));
    await assertSucceeds(remove(ref(owner(), 'servers/nimbo/rooms/canalB/members/outro')));
  });
  test('um grupo não enxerga quem é do outro nem o nome dele', async () => {
    // Cargos das pessoas: cada um lê só os próprios.
    await assertSucceeds(get(ref(member(), 'servers/nimbo/memberRoles/member')));
    await assertFails(get(ref(member(), 'servers/nimbo/memberRoles/outro')));
    await assertFails(get(ref(member(), 'servers/nimbo/memberRoles')));
    await assertFails(get(ref(admin(), 'servers/nimbo/memberRoles')));
    await assertSucceeds(get(ref(owner(), 'servers/nimbo/memberRoles')));
    // Quem tem cada cargo: os colegas do mesmo grupo veem a lista dele (é a barra de pessoas), e só dele.
    await assertSucceeds(get(ref(member(), 'servers/nimbo/roleMembers/faculdade')));
    await assertFails(get(ref(member(), 'servers/nimbo/roleMembers/trampo')));
    await assertSucceeds(get(ref(as('outro'), 'servers/nimbo/roleMembers/trampo')));
    await assertFails(get(ref(as('outro'), 'servers/nimbo/roleMembers/faculdade')));
    await assertFails(get(ref(member(), 'servers/nimbo/roleMembers')));
    await assertFails(get(ref(admin(), 'servers/nimbo/roleMembers/faculdade')));
    await assertSucceeds(get(ref(owner(), 'servers/nimbo/roleMembers')));
    // Nome e cor do cargo: só o proprietário, nem quem tem o cargo (ninguém descobre que há outros grupos).
    await assertFails(get(ref(member(), 'servers/nimbo/roleDefs/faculdade')));
    await assertFails(get(ref(member(), 'servers/nimbo/roleDefs/trampo')));
    await assertFails(get(ref(member(), 'servers/nimbo/roleDefs')));
    await assertFails(get(ref(admin(), 'servers/nimbo/roleDefs')));
    await assertSucceeds(get(ref(owner(), 'servers/nimbo/roleDefs')));
  });
  // O que o dono pediu em 04/12/2026: um cargo que só ele e quem tem enxergam, "mesmo sendo admin".
  // "trampo" é o cargo fechado (categoria grupoB, canal canalB, pessoa "outro"); "admin" não tem o cargo.
  test('cargo fechado: administrador de fora não vê nome, pessoas, canais, sala, fila, convite nem bloqueios', async () => {
    await env.withSecurityRulesDisabled((ctx) =>
      update(ref(ctx.database(), '/'), {
        'servers/nimbo/channelRoles/canalB': ['trampo'],
        'servers/nimbo/roleChannels/trampo/canalB': true,
        'servers/nimbo/categoryChannels/grupoB/canalB': null,
        'servers/nimbo/channelAccess/canalB': 'member',
        'servers/nimbo/roleRequests/trampo/alguem': { email: 'alguem@example.com', createdAt: 1 },
        'servers/nimbo/roleBans/trampo/fulano': 1,
        'servers/nimbo/rooms/canalB/members/outro': { joinedAt: 1 },
        'servers/nimbo/rooms/canalB/streams/outro': { screen: { startedAt: 1, streamId: 's9' } },
      }),
    );
    for (const who of [admin, member]) {
      // O cargo em si: nome e cor, quem tem, e os cargos de quem tem.
      await assertFails(get(ref(who(), 'servers/nimbo/roleDefs/trampo')));
      await assertFails(get(ref(who(), 'servers/nimbo/roleMembers/trampo')));
      await assertFails(get(ref(who(), 'servers/nimbo/memberRoles/outro')));
      // O que é do cargo: categoria, canal e quem está (ou transmite) na sala.
      await assertFails(get(ref(who(), 'servers/nimbo/categories/grupoB')));
      await assertFails(get(ref(who(), 'servers/nimbo/channels/canalB')));
      await assertFails(get(ref(who(), 'servers/nimbo/rooms/canalB/members')));
      await assertFails(get(ref(who(), 'servers/nimbo/rooms/canalB/streams')));
      // Nem os códigos: nenhum índice ou lista que a pessoa lê entrega a categoria, o canal ou o cargo.
      for (const path of [
        'roleCategories',
        'roleCategories/trampo',
        'roleChannels',
        'roleChannels/trampo',
        'categoryChannels',
        'categoryChannels/grupoB',
        'categoryRoles',
        'categoryRoles/grupoB',
        'channelRoles',
        'channelRoles/canalB',
        'categoryAccess',
        'categoryAccess/grupoB',
        'channelAccess',
        'channelAccess/canalB',
        'categories',
        'channels',
        'channelIds',
      ])
        await assertFails(get(ref(who(), 'servers/nimbo/' + path)));
      const open = (await get(ref(who(), 'servers/nimbo/categoryIds'))).val();
      if ('grupoB' in open || 'grupoA' in open) throw Error('categoria de cargo listada em categoryIds');
      // A entrada do cargo: fila de pedidos, convite atual, bloqueados e quem cuida dele.
      await assertFails(get(ref(who(), 'servers/nimbo/roleRequests/trampo')));
      await assertFails(get(ref(who(), 'servers/nimbo/roleInvites/trampo')));
      await assertFails(get(ref(who(), 'servers/nimbo/roleBans/trampo')));
      await assertFails(get(ref(who(), 'servers/nimbo/managers/gerente')));
      // E não se coloca nele, nem abre o que é dele para si.
      const self = who === admin ? 'admin' : 'member';
      await assertFails(set(ref(who(), `servers/nimbo/memberRoles/${self}/trampo`), true));
      await assertFails(set(ref(who(), `servers/nimbo/roleMembers/trampo/${self}`), true));
      await assertFails(remove(ref(who(), 'servers/nimbo/categoryRoles/grupoB')));
      await assertFails(remove(ref(who(), 'servers/nimbo/channelRoles/canalB')));
      await assertFails(set(ref(who(), `servers/nimbo/rooms/canalB/members/${self}`), { joinedAt: 1 }));
    }
    // Quem tem o cargo vê os canais e os colegas, mas nem ele lê o nome do cargo. O proprietário vê tudo.
    await assertSucceeds(get(ref(as('outro'), 'servers/nimbo/channels/canalB')));
    await assertSucceeds(get(ref(as('outro'), 'servers/nimbo/rooms/canalB/members')));
    await assertSucceeds(get(ref(as('outro'), 'servers/nimbo/roleMembers/trampo')));
    await assertFails(get(ref(as('outro'), 'servers/nimbo/roleDefs/trampo')));
    // Quem tem o cargo acha a categoria e o canal pelos índices do próprio cargo, e só por eles.
    await assertSucceeds(get(ref(as('outro'), 'servers/nimbo/roleCategories/trampo')));
    await assertSucceeds(get(ref(as('outro'), 'servers/nimbo/roleChannels/trampo')));
    await assertSucceeds(get(ref(as('outro'), 'servers/nimbo/categoryChannels/grupoB')));
    await assertFails(get(ref(as('outro'), 'servers/nimbo/roleCategories/faculdade')));
    await assertFails(get(ref(as('outro'), 'servers/nimbo/categoryChannels/grupoA')));
    await assertFails(get(ref(as('outro'), 'servers/nimbo/categoryRoles/grupoB')));
    await assertFails(get(ref(as('outro'), 'servers/nimbo/channelRoles/canalB')));
    await assertSucceeds(get(ref(owner(), 'servers/nimbo/roleDefs/trampo')));
    await assertSucceeds(get(ref(owner(), 'servers/nimbo/rooms/canalB/members')));
    for (const path of ['roleCategories', 'roleChannels', 'categoryChannels', 'categoryRoles', 'channelRoles', 'categories', 'channels', 'categoryAccess', 'channelAccess'])
      await assertSucceeds(get(ref(owner(), 'servers/nimbo/' + path)));
  });
  test('só o proprietário lista os níveis; perfis e fotos ninguém lista, lê-se uma pessoa por vez', async () => {
    await assertFails(get(ref(member(), 'servers/nimbo/roles')));
    await assertFails(get(ref(admin(), 'servers/nimbo/roles')));
    await assertSucceeds(get(ref(owner(), 'servers/nimbo/roles')));
    // Perfis e fotos são da conta, do Nimbo inteiro: nem o dono do Nimbo lista.
    for (const path of ['profiles', 'avatars']) {
      await assertFails(get(ref(member(), path)));
      await assertFails(get(ref(owner(), path)));
    }
    await assertFails(get(ref(member(), 'platform/netAdmins')));
    await assertSucceeds(get(ref(owner(), 'platform/netAdmins')));
    await assertSucceeds(get(ref(member(), 'profiles/outro')));
    await assertSucceeds(get(ref(member(), 'avatars/outro')));
    await assertFails(get(ref(pending(), 'profiles/outro')));
    // Nível e permissão de rede: só os próprios.
    await assertSucceeds(get(ref(member(), 'servers/nimbo/roles/member')));
    await assertFails(get(ref(member(), 'servers/nimbo/roles/admin')));
    await assertSucceeds(get(ref(member(), 'platform/netAdmins/member')));
    await assertFails(get(ref(member(), 'platform/netAdmins/admin')));
  });
  test('o índice cargo → pessoas: só o proprietário grava; quem ganha o cargo passa a ler o dele', async () => {
    await assertFails(set(ref(member(), 'servers/nimbo/roleMembers/trampo/member'), true));
    await assertFails(set(ref(admin(), 'servers/nimbo/roleMembers/trampo/admin'), true));
    await assertFails(set(ref(owner(), 'servers/nimbo/roleMembers/trampo/member'), 'sim'));
    await assertSucceeds(
      update(ref(owner(), 'servers/nimbo'), {
        'memberRoles/member/trampo': true,
        'roleMembers/trampo/member': true,
      }),
    );
    // Antes de ganhar o cargo a lista era recusada (ver o teste acima); agora é dele também.
    await assertSucceeds(get(ref(member(), 'servers/nimbo/roleMembers/trampo')));
    await assertSucceeds(get(ref(member(), 'servers/nimbo/memberRoles/member')));
    await assertSucceeds(get(ref(owner(), 'servers/nimbo/roleMembers/trampo')));
    await assertSucceeds(
      update(ref(owner(), 'servers/nimbo'), { 'roleDefs/trampo': null, 'roleMembers/trampo': null }),
    );
  });
  test('aprovar já num grupo e revogar tirando nível e cargos é do proprietário', async () => {
    const approve = letIn('pending', {
      'roles/pending': null,
      'memberRoles/pending': { trampo: true },
      'roleMembers/trampo/pending': true,
    });
    await assertFails(update(ref(admin()), approve));
    await assertSucceeds(update(ref(owner()), approve));
    await assertSucceeds(get(ref(pending(), 'servers/nimbo/channels/canalB')));
    await assertFails(get(ref(pending(), 'servers/nimbo/channels/canalA')));
    const revoke = putOut('admin', {
      'roles/admin': null,
      'memberRoles/admin': null,
      'roleMembers/trampo/admin': null,
    });
    await assertFails(update(ref(member()), revoke));
    await assertSucceeds(update(ref(owner()), revoke));
    await assertFails(get(ref(admin(), 'servers/nimbo/rooms/geral/members')));
    // O proprietário não revoga a si mesmo.
    await assertFails(update(ref(owner()), putOut('owner', { 'roles/owner': null })));
  });
  test('sala de canal apagado pode ser limpa; sala de canal que existe, não', async () => {
    await env.withSecurityRulesDisabled((ctx) =>
      set(ref(ctx.database(), 'servers/nimbo/rooms/sumiu'), {
        members: { member: { joinedAt: 1 } },
        streams: { member: { screen: { startedAt: 1, streamId: 's9' } } },
      }),
    );
    await assertFails(remove(ref(member(), 'servers/nimbo/rooms/sumiu')));
    await assertFails(remove(ref(admin(), 'servers/nimbo/rooms/geral')));
    await assertFails(remove(ref(owner(), 'servers/nimbo/rooms/geral')));
    await assertFails(remove(ref(owner(), 'servers/nimbo/rooms/vip')));
    await assertFails(set(ref(admin(), 'servers/nimbo/rooms/sumiu/members/admin'), { joinedAt: 1 }));
    await assertSucceeds(remove(ref(admin(), 'servers/nimbo/rooms/sumiu')));
  });
  test('somente o proprietário cria e atribui cargos', async () => {
    const role = { name: 'Novo', color: '#ff0000', createdAt: 1 };
    await assertFails(set(ref(member(), 'servers/nimbo/memberRoles/member/trampo'), true));
    await assertFails(set(ref(admin(), 'servers/nimbo/memberRoles/member/trampo'), true));
    await assertFails(set(ref(admin(), 'servers/nimbo/roleDefs/novo'), role));
    await assertFails(set(ref(admin(), 'servers/nimbo/categoryRoles/grupoA'), ['trampo']));
    await assertSucceeds(set(ref(owner(), 'servers/nimbo/roleDefs/novo'), role));
    await assertSucceeds(set(ref(owner(), 'servers/nimbo/categoryRoles/grupoA'), ['trampo', 'novo']));
  });
  test('excluir um cargo: o proprietário apaga tudo o que é dele numa gravação', async () => {
    // É o que o botão "Excluir cargo" grava. A fila de pedidos e a lista de bloqueados saem inteiras.
    await env.withSecurityRulesDisabled((ctx) =>
      update(ref(ctx.database(), 'servers/nimbo'), {
        'roleRequests/trampo/alguem': { email: 'alguem@example.com', createdAt: 1 },
        'roleBans/trampo/fulano': 1,
      }),
    );
    const gone = {
      'roleDefs/trampo': null,
      'roleMembers/trampo': null,
      'roleRequests/trampo': null,
      'roleBans/trampo': null,
      'roleInvites/trampo': null,
      'roleCategories/trampo': null,
      'roleChannels/trampo': null,
      'invites/convite-trampo-0001': null,
      'managers/gerente/trampo': null,
      'managers/porteiro/trampo': null,
      'memberRoles/outro/trampo': null,
    };
    await assertFails(update(ref(admin(), 'servers/nimbo'), gone));
    await assertFails(update(ref(as('gerente'), 'servers/nimbo'), gone));
    await assertFails(remove(ref(as('gerente'), 'servers/nimbo/roleRequests/trampo')));
    await assertFails(remove(ref(as('gerente'), 'servers/nimbo/roleBans/trampo')));
    // Nem o proprietário grava uma fila ou lista inteira: só apaga.
    await assertFails(set(ref(owner(), 'servers/nimbo/roleBans/trampo'), { fulano: 'sempre' }));
    await assertSucceeds(update(ref(owner(), 'servers/nimbo'), gone));
  });
  test('validação de cargos', async () => {
    await assertFails(set(ref(owner(), 'servers/nimbo/roleDefs/x'), { name: 'X', color: 'roxo', createdAt: 1 }));
    await assertFails(
      set(ref(owner(), 'servers/nimbo/roleDefs/x'), { name: 'Ok', color: '#123456', createdAt: 1, admin: true }),
    );
    await assertFails(set(ref(owner(), 'servers/nimbo/categoryRoles/grupoA'), { 7: 'trampo' }));
    await assertFails(set(ref(owner(), 'servers/nimbo/memberRoles/member/trampo'), 'sim'));
  });
});

describe('índices de categorias e canais', () => {
  const channel = { name: 'Xis', description: '', createdBy: 'owner', createdAt: 1, visibility: 'public', enabled: true };
  test('cada um lê só os índices do que enxerga', async () => {
    // "member" tem o cargo faculdade (categoria grupoA); a categoria vipcat é só do proprietário.
    await assertSucceeds(get(ref(member(), 'servers/nimbo/categoryIds')));
    await assertSucceeds(get(ref(member(), 'servers/nimbo/roleCategories/faculdade')));
    await assertSucceeds(get(ref(member(), 'servers/nimbo/roleChannels/faculdade')));
    await assertSucceeds(get(ref(member(), 'servers/nimbo/categoryChannels/grupoA')));
    await assertSucceeds(get(ref(member(), 'servers/nimbo/categoryChannels/lives')));
    await assertFails(get(ref(member(), 'servers/nimbo/categoryChannels/vipcat')));
    await assertFails(get(ref(member(), 'servers/nimbo/categoryChannels/grupoB')));
    await assertFails(get(ref(admin(), 'servers/nimbo/categoryChannels/vipcat')));
    await assertSucceeds(get(ref(owner(), 'servers/nimbo/categoryChannels/vipcat')));
    // Quem cuida de um cargo, mesmo sem tê-lo, lê os índices dele (e só dele).
    await assertSucceeds(get(ref(as('gerente'), 'servers/nimbo/roleCategories/trampo')));
    await assertFails(get(ref(as('gerente'), 'servers/nimbo/roleCategories/faculdade')));
    // Quem não foi aprovado não lê índice nenhum.
    await assertFails(get(ref(pending(), 'servers/nimbo/categoryIds')));
    await assertFails(get(ref(pending(), 'servers/nimbo/categoryChannels/lives')));
    // O índice antigo, com todos os canais, não existe mais para ninguém.
    await assertFails(get(ref(owner(), 'servers/nimbo/channelIds')));
    await assertFails(set(ref(owner(), 'servers/nimbo/channelIds/canalA'), true));
  });
  test('categoria padrão presa a um cargo: quem está fora não lê nem a lista de canais dela', async () => {
    await env.withSecurityRulesDisabled((ctx) =>
      set(ref(ctx.database(), 'servers/nimbo/categoryRoles/lives'), ['trampo']),
    );
    // O app pergunta direto pela categoria padrão e pelos canais do sistema: recusado para quem não tem.
    await assertFails(get(ref(member(), 'servers/nimbo/categories/lives')));
    await assertFails(get(ref(member(), 'servers/nimbo/channels/geral')));
    await assertFails(get(ref(member(), 'servers/nimbo/categoryChannels/lives')));
    await assertSucceeds(get(ref(as('outro'), 'servers/nimbo/categories/lives')));
    await assertSucceeds(get(ref(as('outro'), 'servers/nimbo/channels/geral')));
    await assertSucceeds(get(ref(as('outro'), 'servers/nimbo/categoryChannels/lives')));
  });
  test('nível de acesso: só a equipe lê, e só do que enxerga', async () => {
    await assertSucceeds(get(ref(admin(), 'servers/nimbo/channelAccess/staff')));
    await assertSucceeds(get(ref(admin(), 'servers/nimbo/categoryAccess/lives')));
    await assertFails(get(ref(admin(), 'servers/nimbo/categoryAccess/vipcat')));
    await assertFails(get(ref(admin(), 'servers/nimbo/channelAccess/vip')));
    await assertFails(get(ref(member(), 'servers/nimbo/channelAccess/staff')));
    await assertFails(get(ref(member(), 'servers/nimbo/channelAccess/canalA')));
    await assertFails(get(ref(admin(), 'servers/nimbo/channelAccess')));
    await assertSucceeds(get(ref(owner(), 'servers/nimbo/categoryAccess')));
  });
  test('os índices só aceitam o que é verdade', async () => {
    // categoryIds: só categoria que existe e sem cargo.
    await assertFails(set(ref(owner(), 'servers/nimbo/categoryIds/grupoA'), 2));
    await assertFails(set(ref(owner(), 'servers/nimbo/categoryIds/fantasma'), 2));
    await assertFails(set(ref(owner(), 'servers/nimbo/categoryIds/vipcat'), 'primeiro'));
    await assertSucceeds(
      update(ref(owner(), 'servers/nimbo'), { 'categoryRoles/grupoA': null, 'categoryIds/grupoA': 2 }),
    );
    // categoryChannels: o canal tem de existir, ser daquela categoria e não ter cargo próprio.
    await assertFails(set(ref(owner(), 'servers/nimbo/categoryChannels/grupoA/canalB'), true));
    await assertFails(set(ref(owner(), 'servers/nimbo/categoryChannels/grupoA/fantasma'), true));
    await assertFails(set(ref(owner(), 'servers/nimbo/categoryChannels/lives/canalA'), true));
    await assertFails(set(ref(owner(), 'servers/nimbo/categoryChannels/lives/staff'), 1));
    await assertSucceeds(set(ref(owner(), 'servers/nimbo/categoryChannels/lives/staff'), true));
    await assertFails(
      update(ref(owner(), 'servers/nimbo'), { 'channelRoles/canalA': ['trampo'], 'categoryChannels/grupoA/canalA': true }),
    );
    // Mover um canal: o campo e a entrada da categoria nova vão juntos; a antiga sai depois.
    await assertFails(set(ref(owner(), 'servers/nimbo/categoryChannels/grupoA/vip'), true));
    await assertSucceeds(
      update(ref(owner(), 'servers/nimbo'), { 'channels/vip/categoryId': 'grupoA', 'categoryChannels/grupoA/vip': true }),
    );
    await assertSucceeds(remove(ref(owner(), 'servers/nimbo/categoryChannels/vipcat/vip')));
    // Canal novo do administrador entra no índice da categoria que ele enxerga, e só dela.
    await assertFails(
      update(ref(admin(), 'servers/nimbo'), {
        'channels/novo': { ...channel, categoryId: 'lives' },
        'categoryChannels/grupoB/novo': true,
      }),
    );
    await assertFails(set(ref(member(), 'servers/nimbo/categoryChannels/lives/staff'), true));
  });
  test('canal com cargo próprio: índice do cargo, gravado pelo proprietário', async () => {
    await assertFails(set(ref(admin(), 'servers/nimbo/roleChannels/trampo/canalB'), true));
    await assertFails(set(ref(as('outro'), 'servers/nimbo/roleChannels/trampo/canalB'), true));
    await assertFails(set(ref(owner(), 'servers/nimbo/roleChannels/trampo/canalB'), 'sim'));
    await assertSucceeds(
      update(ref(owner(), 'servers/nimbo'), {
        'channelRoles/canalB': ['trampo'],
        'roleChannels/trampo/canalB': true,
        'categoryChannels/grupoB/canalB': null,
      }),
    );
    // Administrador que tem o cargo apaga o canal e a entrada dele; a entrada sozinha, não.
    await env.withSecurityRulesDisabled((ctx) => set(ref(ctx.database(), 'servers/nimbo/memberRoles/admin/trampo'), true));
    await assertFails(remove(ref(admin(), 'servers/nimbo/roleChannels/trampo/canalB')));
    await assertSucceeds(
      update(ref(admin(), 'servers/nimbo'), {
        'channels/canalB': null,
        'categoryChannels/grupoB/canalB': null,
        'roleChannels/trampo/canalB': null,
      }),
    );
  });
  test('carimbo de permissões: a equipe grava um número, todo aprovado lê', async () => {
    await assertSucceeds(set(ref(admin(), 'servers/nimbo/accessRev'), 5));
    await assertSucceeds(
      update(ref(admin(), 'servers/nimbo'), { 'channelAccess/geral': 'admin', accessRev: { '.sv': 'timestamp' } }),
    );
    await assertFails(set(ref(admin(), 'servers/nimbo/accessRev'), 'agora'));
    await assertFails(set(ref(member(), 'servers/nimbo/accessRev'), 6));
    await assertSucceeds(get(ref(member(), 'servers/nimbo/accessRev')));
    await assertFails(get(ref(pending(), 'servers/nimbo/accessRev')));
  });
});

describe('gerentes de cargo', () => {
  test('cada um lê só a própria gerência; só o proprietário escolhe gerentes', async () => {
    await assertSucceeds(get(ref(as('gerente'), 'servers/nimbo/managers/gerente')));
    await assertFails(get(ref(as('gerente'), 'servers/nimbo/managers/porteiro')));
    await assertFails(get(ref(as('gerente'), 'servers/nimbo/managers')));
    await assertSucceeds(get(ref(owner(), 'servers/nimbo/managers')));
    await assertFails(set(ref(as('gerente'), 'servers/nimbo/managers/gerente/faculdade'), { accept: true }));
    await assertFails(set(ref(admin(), 'servers/nimbo/managers/admin/trampo'), { accept: true }));
    await assertSucceeds(set(ref(owner(), 'servers/nimbo/managers/member/faculdade'), { accept: true }));
    await assertFails(set(ref(owner(), 'servers/nimbo/managers/member/faculdade'), { accept: true, tudo: true }));
    await assertFails(set(ref(owner(), 'servers/nimbo/managers/member/faculdade'), { accept: 'sim' }));
  });
  test('gerente vê o cargo dele (nome, cor e pessoas) e nada dos outros', async () => {
    await assertSucceeds(get(ref(as('gerente'), 'servers/nimbo/roleDefs/trampo')));
    await assertSucceeds(get(ref(as('gerente'), 'servers/nimbo/roleMembers/trampo')));
    await assertFails(get(ref(as('gerente'), 'servers/nimbo/roleDefs/faculdade')));
    await assertFails(get(ref(as('gerente'), 'servers/nimbo/roleMembers/faculdade')));
    await assertFails(get(ref(as('gerente'), 'servers/nimbo/roleDefs')));
    await assertFails(get(ref(as('gerente'), 'servers/nimbo/roleMembers')));
    await assertFails(get(ref(as('gerente'), 'servers/nimbo/memberRoles/member')));
    await assertFails(get(ref(as('gerente'), 'servers/nimbo/requests')));
    // Não vê o que é do outro grupo.
    await assertFails(get(ref(as('gerente'), 'servers/nimbo/categories/grupoA')));
    await assertFails(get(ref(as('gerente'), 'servers/nimbo/rooms/canalA/members')));
    // E não mexe no cargo em si.
    await assertFails(update(ref(as('gerente'), 'servers/nimbo/roleDefs/trampo'), { name: 'Meu' }));
  });
  test('gerente tira pessoas do cargo dele; quem só aceita pedidos não tira', async () => {
    const leave = { 'memberRoles/outro/trampo': null, 'roleMembers/trampo/outro': null };
    await assertFails(update(ref(as('porteiro'), 'servers/nimbo'), leave));
    await assertFails(update(ref(member(), 'servers/nimbo'), leave));
    await assertSucceeds(update(ref(as('gerente'), 'servers/nimbo'), leave));
    // Nunca de outro cargo, e nunca pondo alguém que não pediu.
    await assertFails(
      update(ref(as('gerente'), 'servers/nimbo'), { 'memberRoles/member/faculdade': null, 'roleMembers/faculdade/member': null }),
    );
    await assertFails(
      update(ref(as('gerente'), 'servers/nimbo'), { 'memberRoles/member/trampo': true, 'roleMembers/trampo/member': true }),
    );
    await assertFails(set(ref(as('gerente'), 'servers/nimbo/memberRoles/gerente/faculdade'), true));
  });
  test('gerente não tira o proprietário nem mexe em nível, aprovação ou apelido', async () => {
    await env.withSecurityRulesDisabled((ctx) =>
      update(ref(ctx.database(), 'servers/nimbo'), { 'memberRoles/owner/trampo': true, 'roleMembers/trampo/owner': true }),
    );
    await assertFails(
      update(ref(as('gerente'), 'servers/nimbo'), { 'memberRoles/owner/trampo': null, 'roleMembers/trampo/owner': null }),
    );
    await assertFails(set(ref(as('gerente'), 'servers/nimbo/roles/outro'), 'admin'));
    await assertFails(set(ref(as('gerente'), 'servers/nimbo/approved/outro'), false));
    await assertFails(update(ref(as('gerente')), putOut('outro')));
    await assertFails(set(ref(as('gerente'), 'servers/nimbo/nicks/outro'), 'Apelido'));
    await assertFails(set(ref(as('gerente'), 'servers/nimbo/banned/outro'), { at: 1 }));
  });
});

describe('convites e pedidos por cargo', () => {
  const request = (uid, extra = {}) => ({ email: uid + '@example.com', createdAt: 1, ...extra });
  const invited = { invite: 'convite-trampo-0001', roleId: 'trampo' };
  const ask = (uid) =>
    update(ref(as(uid), 'servers/nimbo'), {
      ['requests/' + uid]: request(uid, { ...invited, name: 'Pessoa Nova' }),
      ['roleRequests/trampo/' + uid]: request(uid, { name: 'Pessoa Nova' }),
    });
  test('quem tem o código lê para qual cargo é; ninguém lista os convites', async () => {
    await assertSucceeds(get(ref(as('novo'), 'servers/nimbo/invites/convite-trampo-0001')));
    await assertFails(get(ref(as('novo'), 'servers/nimbo/invites')));
    await assertFails(get(ref(as('gerente'), 'servers/nimbo/invites')));
    await assertFails(get(ref(env.unauthenticatedContext().database(), 'servers/nimbo/invites/convite-trampo-0001')));
    // O código em vigor: só quem aceita pedidos do cargo (e o proprietário).
    await assertSucceeds(get(ref(as('porteiro'), 'servers/nimbo/roleInvites/trampo')));
    await assertFails(get(ref(member(), 'servers/nimbo/roleInvites/trampo')));
    await assertFails(get(ref(as('porteiro'), 'servers/nimbo/roleInvites/faculdade')));
  });
  test('pedido com convite entra na fila do cargo; o cargo tem de ser o do convite', async () => {
    await enroll('pending', 'novo', 'nova', 'nova2', 'nova3', 'banido');
    await assertSucceeds(ask('novo'));
    // Cargo diferente do convite, convite inexistente ou fila de outro cargo: recusado.
    await assertFails(set(ref(as('nova2'), 'servers/nimbo/requests/nova2'), request('nova2', { ...invited, roleId: 'faculdade' })));
    await assertFails(set(ref(as('nova2'), 'servers/nimbo/requests/nova2'), request('nova2', { invite: 'nao-existe-00000', roleId: 'trampo' })));
    await assertFails(set(ref(as('nova2'), 'servers/nimbo/requests/nova2'), request('nova2', { roleId: 'trampo' })));
    await assertFails(
      update(ref(as('nova2'), 'servers/nimbo'), {
        'requests/nova2': request('nova2', invited),
        'roleRequests/faculdade/nova2': request('nova2'),
      }),
    );
    // Sem pedido apontando para o cargo, ninguém entra na fila dele.
    await assertFails(set(ref(as('nova2'), 'servers/nimbo/roleRequests/trampo/nova2'), request('nova2')));
    // Nem em nome de outra pessoa.
    await assertFails(set(ref(as('nova2'), 'servers/nimbo/roleRequests/trampo/novo'), request('novo')));
    // Pedido pelo convite do servidor: só o proprietário vê.
    await assertFails(set(ref(as('nova2'), 'servers/nimbo/requests/nova2'), request('nova2')));
    await assertSucceeds(set(ref(as('nova2'), 'servers/nimbo/requests/nova2'), request('nova2', { invite: 'convite-nimbo-00001' })));
  });
  test('a fila de um cargo é lida só por quem aceita pedidos dele', async () => {
    await enroll('pending', 'novo', 'nova', 'nova2', 'nova3', 'banido');
    await ask('novo');
    await assertSucceeds(get(ref(as('porteiro'), 'servers/nimbo/roleRequests/trampo')));
    await assertSucceeds(get(ref(as('gerente'), 'servers/nimbo/roleRequests/trampo')));
    await assertSucceeds(get(ref(owner(), 'servers/nimbo/roleRequests')));
    await assertFails(get(ref(as('porteiro'), 'servers/nimbo/roleRequests/faculdade')));
    await assertFails(get(ref(as('porteiro'), 'servers/nimbo/roleRequests')));
    await assertFails(get(ref(member(), 'servers/nimbo/roleRequests/trampo')));
    await assertFails(get(ref(as('outro'), 'servers/nimbo/roleRequests/trampo')));
    await assertFails(get(ref(as('porteiro'), 'servers/nimbo/requests')));
    // Quem pediu lê o próprio pedido.
    await assertSucceeds(get(ref(as('novo'), 'servers/nimbo/requests/novo')));
    await assertFails(get(ref(as('nova2'), 'servers/nimbo/requests/novo')));
  });
  test('quem aceita pedidos aprova a pessoa só no cargo que ela pediu', async () => {
    await enroll('pending', 'novo', 'nova', 'nova2', 'nova3', 'banido');
    await ask('novo');
    const approve = (extra = {}) =>
      letIn('novo', {
        'memberRoles/novo/trampo': true,
        'roleMembers/trampo/novo': true,
        'roleRequests/trampo/novo': null,
        'requests/novo': null,
        ...extra,
      });
    // Quem não aceita por este cargo não aprova.
    await assertFails(update(ref(member()), approve()));
    await assertFails(update(ref(admin()), approve()));
    // Nem dá outro cargo, nível ou gerência de carona.
    await assertFails(update(ref(as('porteiro')), approve({ 'memberRoles/novo/faculdade': true })));
    await assertFails(update(ref(as('porteiro')), approve({ 'roles/novo': 'admin' })));
    await assertFails(update(ref(as('porteiro')), approve({ 'managers/novo/trampo': { accept: true } })));
    // Nem aprova sem pôr o servidor na lista da pessoa.
    await assertFails(update(ref(as('porteiro')), approve({ '/userServers/novo/nimbo': null })));
    await assertSucceeds(update(ref(as('porteiro')), approve()));
    await assertSucceeds(get(ref(as('novo'), 'userServers/novo/nimbo')));
    // Aprovada, a pessoa vê o grupo dela e só ele.
    await assertSucceeds(get(ref(as('novo'), 'servers/nimbo/categories/grupoB')));
    await assertSucceeds(get(ref(as('novo'), 'servers/nimbo/roleMembers/trampo')));
    await assertFails(get(ref(as('novo'), 'servers/nimbo/categories/grupoA')));
    await assertFails(get(ref(as('novo'), 'servers/nimbo/roleMembers/faculdade')));
  });
  test('quem aceita pedidos não aprova quem não pediu o cargo dele', async () => {
    // "pending" pediu sem convite: só o proprietário decide.
    await assertFails(update(ref(as('porteiro')), letIn('pending')));
    await assertFails(
      update(
        ref(as('porteiro')),
        letIn('pending', { 'memberRoles/pending/trampo': true, 'roleMembers/trampo/pending': true }),
      ),
    );
    await assertFails(remove(ref(as('porteiro'), 'servers/nimbo/requests/pending')));
  });
  test('recusar: quem aceita pedidos do cargo apaga o pedido; a pessoa pode desistir', async () => {
    await enroll('pending', 'novo', 'nova', 'nova2', 'nova3', 'banido');
    await ask('novo');
    const reject = { 'roleRequests/trampo/novo': null, 'requests/novo': null };
    await assertFails(update(ref(member(), 'servers/nimbo'), reject));
    await assertSucceeds(update(ref(as('porteiro'), 'servers/nimbo'), reject));
    await ask('novo');
    await assertSucceeds(update(ref(as('novo'), 'servers/nimbo'), reject));
  });
  test('convite: o proprietário e quem aceita pedidos do cargo criam e trocam; o código é do cargo', async () => {
    const invite = (by, roleId = 'trampo') => ({ roleId, createdBy: by, createdAt: 2 });
    const swap = (by, roleId = 'trampo') => ({
      'invites/convite-trampo-0002': invite(by, roleId),
      'invites/convite-trampo-0001': null,
      ['roleInvites/' + roleId]: 'convite-trampo-0002',
    });
    await assertFails(update(ref(member(), 'servers/nimbo'), swap('member')));
    await assertFails(update(ref(as('porteiro'), 'servers/nimbo'), swap('porteiro', 'faculdade')));
    await assertFails(set(ref(as('porteiro'), 'servers/nimbo/invites/curto'), invite('porteiro')));
    await assertFails(set(ref(as('porteiro'), 'servers/nimbo/invites/convite-trampo-0003'), invite('owner')));
    await assertFails(set(ref(owner(), 'servers/nimbo/invites/convite-fantasma-01'), invite('owner', 'nao-existe')));
    // O código em vigor não pode apontar para convite de outro cargo.
    await assertFails(set(ref(as('porteiro'), 'servers/nimbo/roleInvites/trampo'), 'nao-existe-00000'));
    await assertSucceeds(update(ref(as('porteiro'), 'servers/nimbo'), swap('porteiro')));
    await assertSucceeds(set(ref(owner(), 'servers/nimbo/invites/convite-facul-00001'), invite('owner', 'faculdade')));
    await assertSucceeds(remove(ref(owner(), 'servers/nimbo/invites/convite-facul-00001')));
  });
});

describe('banimento', () => {
  test('só o proprietário bane; banido não pede acesso nem é aprovado', async () => {
    await enroll('pending', 'novo', 'nova', 'nova2', 'nova3', 'banido');
    await assertFails(set(ref(as('gerente'), 'servers/nimbo/banned/outro'), { at: 1 }));
    await assertFails(set(ref(admin(), 'servers/nimbo/banned/outro'), { at: 1 }));
    await assertFails(set(ref(owner(), 'servers/nimbo/banned/owner'), { at: 1 }));
    await assertSucceeds(
      update(ref(owner(), 'servers/nimbo'), {
        'banned/pending': { at: 1, name: 'Pendente' },
        'requests/pending': null,
      }),
    );
    await assertFails(set(ref(pending(), 'servers/nimbo/requests/pending'), { email: 'pending@example.com', createdAt: 2, invite: 'convite-nimbo-00001' }));
    await assertFails(update(ref(owner()), letIn('pending')));
    // O banido sabe que está banido; os outros não leem a lista.
    await assertSucceeds(get(ref(pending(), 'servers/nimbo/banned/pending')));
    await assertFails(get(ref(member(), 'servers/nimbo/banned/pending')));
    await assertFails(get(ref(as('gerente'), 'servers/nimbo/banned')));
    await assertSucceeds(get(ref(owner(), 'servers/nimbo/banned')));
    // Tirar o banimento devolve o direito de pedir.
    await assertSucceeds(remove(ref(owner(), 'servers/nimbo/banned/pending')));
    await assertSucceeds(set(ref(pending(), 'servers/nimbo/requests/pending'), { email: 'pending@example.com', createdAt: 2, invite: 'convite-nimbo-00001' }));
  });
  test('bloqueio num cargo: quem cuida das pessoas dele bloqueia; o bloqueado não pede aquele cargo de novo', async () => {
    await assertFails(set(ref(as('porteiro'), 'servers/nimbo/roleBans/trampo/outro'), 1));
    await assertFails(set(ref(as('gerente'), 'servers/nimbo/roleBans/faculdade/member'), 1));
    await assertFails(set(ref(as('gerente'), 'servers/nimbo/roleBans/trampo/owner'), 1));
    await assertSucceeds(
      update(ref(as('gerente'), 'servers/nimbo'), {
        'memberRoles/outro/trampo': null,
        'roleMembers/trampo/outro': null,
        'roleBans/trampo/outro': 1,
      }),
    );
    await assertSucceeds(get(ref(as('gerente'), 'servers/nimbo/roleBans/trampo')));
    await assertFails(get(ref(as('porteiro'), 'servers/nimbo/roleBans/trampo')));
    await assertFails(
      set(ref(as('outro'), 'servers/nimbo/requests/outro'), {
        email: 'outro@example.com',
        createdAt: 3,
        invite: 'convite-trampo-0001',
        roleId: 'trampo',
      }),
    );
    await assertSucceeds(remove(ref(as('gerente'), 'servers/nimbo/roleBans/trampo/outro')));
  });
});

describe('presença e apelidos', () => {
  test('cada um marca a própria presença; aprovados leem uma pessoa por vez', async () => {
    await assertSucceeds(set(ref(member(), 'presence/member/sessions/s1'), true));
    await assertSucceeds(set(ref(member(), 'presence/member/seen'), 123));
    await assertFails(set(ref(member(), 'presence/outro/sessions/s1'), true));
    await assertFails(set(ref(member(), 'presence/member/sessions/s1'), 'sim'));
    await assertFails(set(ref(member(), 'presence/member/outra'), 1));
    await assertSucceeds(get(ref(as('outro'), 'presence/member')));
    await assertFails(get(ref(as('outro'), 'presence')));
    await assertFails(get(ref(pending(), 'presence/member')));
    await assertFails(get(ref(owner(), 'presence')));
    await assertSucceeds(remove(ref(member(), 'presence/member/sessions/s1')));
  });
  test('conta sem aprovação não grava presença, mas apaga a própria sessão', async () => {
    await assertFails(set(ref(pending(), 'presence/pending/sessions/s1'), true));
    await assertFails(set(ref(pending(), 'presence/pending/seen'), 123));
    await assertFails(set(ref(pending(), 'presence/pending'), { seen: 1 }));
    // Ficou uma sessão de quando a conta ainda tinha acesso: ela mesma consegue tirar.
    await env.withSecurityRulesDisabled((ctx) =>
      set(ref(ctx.database(), 'presence/pending/sessions/velha'), true),
    );
    await assertSucceeds(remove(ref(pending(), 'presence/pending/sessions/velha')));
  });
  test('status: a marca pública é só ausente ou não perturbe; a escolha fica onde só a própria conta lê', async () => {
    // Marca ao lado do nome (os outros leem junto com a presença).
    await assertSucceeds(set(ref(member(), 'presence/member/status'), 'idle'));
    await assertSucceeds(set(ref(member(), 'presence/member/status'), 'dnd'));
    await assertFails(set(ref(member(), 'presence/member/status'), 'invisible'));
    await assertFails(set(ref(member(), 'presence/member/status'), 'online'));
    await assertFails(set(ref(member(), 'presence/outro/status'), 'idle'));
    await assertFails(set(ref(pending(), 'presence/pending/status'), 'idle'));
    await assertSucceeds(remove(ref(member(), 'presence/member/status')));
    // A escolha, com o "invisível": ninguém mais lê, nem o proprietário.
    await assertSucceeds(set(ref(member(), 'prefs/member/status'), 'invisible'));
    await assertSucceeds(get(ref(member(), 'prefs/member/status')));
    await assertFails(get(ref(as('outro'), 'prefs/member')));
    await assertFails(get(ref(as('outro'), 'prefs/member/status')));
    await assertFails(get(ref(owner(), 'prefs/member')));
    await assertFails(get(ref(owner(), 'prefs')));
    await assertFails(set(ref(as('outro'), 'prefs/member/status'), 'idle'));
    await assertFails(set(ref(member(), 'prefs/member/status'), 'sumido'));
    await assertFails(set(ref(member(), 'prefs/member/outra'), 1));
    await assertFails(set(ref(pending(), 'prefs/pending/status'), 'invisible'));
    await assertSucceeds(remove(ref(member(), 'prefs/member/status')));
  });
  test('apelido: só o proprietário dá; aprovados leem um por vez', async () => {
    await assertFails(set(ref(member(), 'servers/nimbo/nicks/member'), 'Eu Mesmo'));
    await assertFails(set(ref(admin(), 'servers/nimbo/nicks/member'), 'Apelido'));
    await assertFails(set(ref(owner(), 'servers/nimbo/nicks/member'), 'ab'));
    await assertSucceeds(set(ref(owner(), 'servers/nimbo/nicks/member'), 'Apelido'));
    await assertSucceeds(get(ref(as('outro'), 'servers/nimbo/nicks/member')));
    await assertFails(get(ref(as('outro'), 'servers/nimbo/nicks')));
    await assertFails(get(ref(pending(), 'servers/nimbo/nicks/member')));
    await assertSucceeds(remove(ref(owner(), 'servers/nimbo/nicks/member')));
  });
});

describe('administrador de um grupo', () => {
  const category = { name: 'Nova', createdAt: 1, createdBy: 'admin', order: 9 };
  test('administrador que não é o proprietário só cria categoria presa a um cargo de que ele cuida', async () => {
    const create = (roles) => ({
      'categories/novacat': category,
      ...(roles
        ? { 'categoryRoles/novacat': roles, [`roleCategories/${roles[0]}/novacat`]: true }
        : { 'categoryIds/novacat': 9 }),
    });
    // Aberta a todos, ou presa a um cargo que não é dele: recusada.
    await assertFails(update(ref(admin(), 'servers/nimbo'), create()));
    await assertFails(update(ref(admin(), 'servers/nimbo'), create(['trampo'])));
    await env.withSecurityRulesDisabled((ctx) =>
      update(ref(ctx.database(), 'servers/nimbo'), { 'managers/admin/trampo': { accept: true }, 'memberRoles/admin/trampo': true }),
    );
    await assertFails(update(ref(admin(), 'servers/nimbo'), create(['faculdade'])));
    await assertFails(update(ref(admin(), 'servers/nimbo'), create(['trampo', 'faculdade'])));
    await assertSucceeds(update(ref(admin(), 'servers/nimbo'), create(['trampo'])));
    // Depois de criada, os cargos dela são do proprietário.
    await assertFails(set(ref(admin(), 'servers/nimbo/categoryRoles/novacat'), null));
    await assertFails(set(ref(admin(), 'servers/nimbo/categoryRoles/grupoB'), ['trampo', 'faculdade']));
    // Categoria de um cargo não entra na lista aberta, nem pelo proprietário (o código apareceria a todos).
    await assertFails(set(ref(admin(), 'servers/nimbo/categoryIds/novacat'), 9));
    await assertFails(set(ref(owner(), 'servers/nimbo/categoryIds/novacat'), 9));
    // Só entra no índice do cargo a categoria que está nascendo nesta gravação, e presa àquele cargo.
    await assertFails(set(ref(admin(), 'servers/nimbo/roleCategories/trampo/grupoA'), true));
    await assertFails(set(ref(admin(), 'servers/nimbo/roleCategories/trampo/outracat'), true));
    await assertFails(
      update(ref(admin(), 'servers/nimbo'), {
        'categories/outracat': category,
        'categoryRoles/outracat': ['trampo'],
        'roleCategories/faculdade/outracat': true,
      }),
    );
    // A categoria padrão e uma lista que já existe não são dele: não prende "Lives" ao próprio cargo.
    await assertFails(set(ref(admin(), 'servers/nimbo/categoryRoles/lives'), ['trampo']));
    await assertFails(set(ref(admin(), 'servers/nimbo/categoryRoles/fantasma'), ['trampo']));
    // Apaga a categoria que criou, com as entradas dela nos índices; a entrada sozinha, não.
    await assertFails(remove(ref(admin(), 'servers/nimbo/roleCategories/trampo/novacat')));
    await assertSucceeds(
      update(ref(admin(), 'servers/nimbo'), {
        'categories/novacat': null,
        'categoryIds/novacat': null,
        'categoryChannels/novacat': null,
        'roleCategories/trampo/novacat': null,
      }),
    );
    // O proprietário cria categoria aberta, que entra na lista de todos.
    await assertSucceeds(
      update(ref(owner(), 'servers/nimbo'), { 'categories/aberta': category, 'categoryIds/aberta': 9 }),
    );
  });
  test('canal novo só dentro de categoria que a pessoa enxerga', async () => {
    const channel = { name: 'Xis', description: '', createdBy: 'admin', createdAt: 1, visibility: 'public', enabled: true };
    await assertFails(set(ref(admin(), 'servers/nimbo/channels/escondido'), { ...channel, categoryId: 'grupoB' }));
    await assertFails(set(ref(admin(), 'servers/nimbo/channels/escondido'), { ...channel, categoryId: 'vipcat' }));
    await assertSucceeds(set(ref(admin(), 'servers/nimbo/channels/aberto'), { ...channel, categoryId: 'lives' }));
    await assertSucceeds(set(ref(owner(), 'servers/nimbo/channels/dodono'), { ...channel, categoryId: 'grupoB' }));
  });
});

describe('mover e desconectar pessoas de um canal', () => {
  const enter = (who, uid, room = 'geral') => set(ref(who, `servers/nimbo/rooms/${room}/members/${uid}`), { joinedAt: 1 });
  test('a equipe ordena a quem está no canal; só o destinatário lê e apaga', async () => {
    await assertSucceeds(enter(member(), 'member'));
    const order = 'servers/nimbo/rooms/geral/orders/member';
    // Desconectar (sem destino) e mover (com destino).
    await assertSucceeds(set(ref(admin(), order), { by: 'admin', at: 1 }));
    await assertSucceeds(set(ref(admin(), order), { by: 'admin', at: 1, to: 'competitivo' }));
    await assertSucceeds(set(ref(owner(), order), { by: 'owner', at: 1, to: 'staff' }));
    await assertSucceeds(get(ref(member(), order)));
    await assertFails(get(ref(as('outro'), order)));
    await assertFails(get(ref(admin(), order)));
    await assertSucceeds(remove(ref(member(), order)));
    // Quem não é da equipe não ordena, nem a si mesmo.
    await assertFails(set(ref(as('outro'), order), { by: 'outro', at: 1 }));
    await assertFails(set(ref(member(), order), { by: 'member', at: 1 }));
    // Assinatura de outra pessoa, destino que não existe, desligado ou o próprio canal, campo a mais.
    await assertFails(set(ref(admin(), order), { by: 'owner', at: 1 }));
    await assertFails(set(ref(admin(), order), { by: 'admin', at: 1, to: 'naoexiste' }));
    await assertFails(set(ref(admin(), order), { by: 'admin', at: 1, to: 'off' }));
    await assertFails(set(ref(admin(), order), { by: 'admin', at: 1, to: 'geral' }));
    await assertFails(set(ref(admin(), order), { by: 'admin', at: 1, why: 'x' }));
    await assertFails(set(ref(admin(), order), { by: 'admin' }));
    // Quem não está no canal não recebe ordem; o proprietário nunca; ninguém ordena a si mesmo.
    await assertFails(set(ref(admin(), 'servers/nimbo/rooms/geral/orders/outro'), { by: 'admin', at: 1 }));
    await assertSucceeds(enter(owner(), 'owner'));
    await assertFails(set(ref(admin(), 'servers/nimbo/rooms/geral/orders/owner'), { by: 'admin', at: 1 }));
    await assertSucceeds(enter(admin(), 'admin'));
    await assertFails(set(ref(admin(), 'servers/nimbo/rooms/geral/orders/admin'), { by: 'admin', at: 1 }));
    await assertSucceeds(set(ref(owner(), 'servers/nimbo/rooms/geral/orders/admin'), { by: 'owner', at: 1 }));
  });
  test('administrador não ordena em canal que não enxerga', async () => {
    await env.withSecurityRulesDisabled(async (ctx) => {
      await set(ref(ctx.database(), 'servers/nimbo/rooms/vip/members/member'), { joinedAt: 1 });
    });
    await assertFails(set(ref(admin(), 'servers/nimbo/rooms/vip/orders/member'), { by: 'admin', at: 1 }));
    await assertSucceeds(set(ref(owner(), 'servers/nimbo/rooms/vip/orders/member'), { by: 'owner', at: 1 }));
    // Ordem que sobrou: só quem enxerga o canal limpa.
    await assertFails(remove(ref(admin(), 'servers/nimbo/rooms/vip/orders/member')));
    await assertSucceeds(remove(ref(owner(), 'servers/nimbo/rooms/vip/orders/member')));
  });
});

describe('ícones e ordem de canais e categorias', () => {
  test('emoji e posição: grava a equipe que enxerga o lugar, com limites', async () => {
    await assertSucceeds(set(ref(admin(), 'servers/nimbo/channels/staff/icon'), '🎮'));
    await assertSucceeds(set(ref(admin(), 'servers/nimbo/channels/staff/order'), 2000));
    await assertFails(set(ref(admin(), 'servers/nimbo/channels/staff/icon'), 'x'.repeat(17)));
    await assertFails(set(ref(admin(), 'servers/nimbo/channels/staff/icon'), 5));
    await assertFails(set(ref(admin(), 'servers/nimbo/channels/staff/order'), 'primeiro'));
    await assertFails(set(ref(member(), 'servers/nimbo/channels/staff/icon'), '🎮'));
    await assertFails(set(ref(admin(), 'servers/nimbo/channels/vip/icon'), '🎮'));
    await assertSucceeds(set(ref(owner(), 'servers/nimbo/categories/vipcat/icon'), '👑'));
    await assertFails(set(ref(owner(), 'servers/nimbo/categories/vipcat/icon'), 'x'.repeat(17)));
    await assertSucceeds(remove(ref(owner(), 'servers/nimbo/categories/vipcat/icon')));
    // Reordenar categoria aberta: a ordem anda junto no índice que todos leem.
    await assertSucceeds(
      update(ref(owner(), 'servers/nimbo'), { 'categories/vipcat/order': 1000, 'categoryIds/vipcat': 1000 }),
    );
  });
  test('canais e categoria padrão: só o proprietário escolhe o emoji', async () => {
    for (const id of ['lives', 'geral', 'competitivo'])
      await assertSucceeds(set(ref(owner(), 'servers/nimbo/systemIcons/' + id), '🎧'));
    await assertFails(set(ref(owner(), 'servers/nimbo/systemIcons/staff'), '🎧'));
    await assertFails(set(ref(owner(), 'servers/nimbo/systemIcons/geral'), 'x'.repeat(17)));
    await assertFails(set(ref(admin(), 'servers/nimbo/systemIcons/geral'), '🎮'));
    await assertSucceeds(remove(ref(owner(), 'servers/nimbo/systemIcons/geral')));
    await assertSucceeds(get(ref(member(), 'servers/nimbo/systemIcons')));
    await assertFails(get(ref(pending(), 'servers/nimbo/systemIcons')));
  });
});

// Cada servidor é uma comunidade à parte: o que vale num não vale no outro. `VIZINHO` é o servidor da
// `dona`; `viz` é membro só dele; `member` e `admin` estão nos dois; `owner` e `outro`, só no `nimbo`.
describe('servidores', () => {
  const V = 'servers/' + VIZINHO;
  const channel = (by) => ({ name: 'Novo', description: '', createdBy: by, createdAt: 1, visibility: 'public', enabled: true });
  const request = (uid, extra = {}) => ({ email: uid + '@example.com', createdAt: 2, ...extra });
  const vizinho = (changes) =>
    Object.fromEntries(Object.entries(changes).map(([key, value]) => [key[0] === '/' ? key.slice(1) : V + '/' + key, value]));

  test('quem não está no servidor não lê nada dele, nem o dono do Nimbo', async () => {
    for (const who of [owner(), as('outro'), pending()]) {
      for (const path of ['approved', 'roles', 'requests', 'channels', 'categories', 'roleDefs', 'banned', 'nicks/viz'])
        await assertFails(get(ref(who, V + '/' + path)));
      for (const path of ['channels/sala', 'categoryChannels/fechada', 'systemIcons', 'accessRev', 'rooms/geral/members'])
        await assertFails(get(ref(who, V + '/' + path)));
    }
    // E a dona do vizinho não lê nada do `nimbo`.
    for (const path of ['approved', 'roles', 'channels', 'channels/staff', 'roleDefs', 'rooms/geral/members', 'accessRev'])
      await assertFails(get(ref(dona(), 'servers/nimbo/' + path)));
    // Ninguém lista os servidores, nem lê um servidor inteiro.
    for (const who of [owner(), dona(), member()]) {
      await assertFails(get(ref(who, 'servers')));
      await assertFails(get(ref(who, 'servers/nimbo')));
      await assertFails(get(ref(who, V)));
    }
    // Quem está nele lê o que é do nível dele.
    await assertSucceeds(get(ref(dona(), V + '/approved')));
    await assertSucceeds(get(ref(dona(), V + '/roles')));
    await assertSucceeds(get(ref(as('viz'), V + '/rooms/geral/members')));
    await assertSucceeds(get(ref(member(), V + '/rooms/geral/members')));
  });
  test('nome e dono do servidor: qualquer conta lê pelo id', async () => {
    await assertSucceeds(get(ref(pending(), V + '/meta')));
    await assertFails(get(ref(env.unauthenticatedContext().database(), V + '/meta')));
  });
  test('nível de um servidor não vale no outro', async () => {
    // `admin` é administrador no `nimbo` e membro comum no vizinho.
    await assertSucceeds(set(ref(admin(), 'servers/nimbo/channels/novo'), channel('admin')));
    await assertFails(set(ref(admin(), V + '/channels/novo'), channel('admin')));
    await assertFails(set(ref(admin(), V + '/channelAccess/geral'), 'admin'));
    await assertFails(set(ref(admin(), V + '/accessRev'), 1));
    // O dono de um não manda no outro: canais, níveis, apelidos, cargos, banimento.
    await assertFails(set(ref(owner(), V + '/channels/novo'), channel('owner')));
    await assertFails(set(ref(owner(), V + '/roles/viz'), 'admin'));
    await assertFails(set(ref(owner(), V + '/nicks/viz'), 'Apelido'));
    await assertFails(set(ref(owner(), V + '/banned/viz'), { at: 1 }));
    await assertFails(set(ref(owner(), V + '/roleDefs/novo'), { name: 'Novo', color: '#7c6cff', createdAt: 1 }));
    await assertFails(set(ref(dona(), 'servers/nimbo/channels/novo'), channel('dona')));
    await assertFails(set(ref(dona(), 'servers/nimbo/roles/member'), 'admin'));
    await assertFails(set(ref(dona(), 'servers/nimbo/banned/member'), { at: 1 }));
    await assertFails(update(ref(dona()), putOut('member')));
    // No servidor dela, a dona faz tudo isso.
    await assertSucceeds(set(ref(dona(), V + '/channels/novo'), channel('dona')));
    await assertSucceeds(set(ref(dona(), V + '/roles/viz'), 'admin'));
    await assertSucceeds(set(ref(dona(), V + '/nicks/viz'), 'Apelido'));
  });
  test('ninguém vira dono de um servidor que já existe', async () => {
    await assertFails(set(ref(dona(), 'servers/nimbo/roles/dona'), 'owner'));
    await assertFails(set(ref(member(), V + '/roles/member'), 'owner'));
    await assertFails(set(ref(admin(), V + '/roles/admin'), 'admin'));
    await assertFails(set(ref(dona(), V + '/roles/viz'), 'owner'));
    await assertFails(set(ref(owner(), V + '/approved/owner'), true));
    await assertFails(update(ref(owner()), vizinho({ 'approved/owner': true, ['/userServers/owner/' + VIZINHO]: 1 })));
    await assertFails(update(ref(owner()), vizinho({ 'roles/owner': 'owner', 'approved/owner': true })));
  });
  test('cargo com o mesmo id em dois servidores: o de um não abre o que é do outro', async () => {
    // `member` tem o cargo `faculdade` no `nimbo`; no vizinho o cargo `faculdade` é outro, e ele não tem.
    await assertSucceeds(get(ref(member(), 'servers/nimbo/categories/grupoA')));
    await assertFails(get(ref(member(), V + '/categories/fechada')));
    await assertFails(get(ref(member(), V + '/channels/sala')));
    await assertFails(get(ref(member(), V + '/rooms/sala/members')));
    await assertFails(set(ref(member(), V + '/rooms/sala/members/member'), { joinedAt: 1 }));
    await assertFails(get(ref(member(), V + '/roleMembers/faculdade')));
    await assertSucceeds(get(ref(as('viz'), V + '/categories/fechada')));
    await assertSucceeds(get(ref(as('viz'), V + '/channels/sala')));
    await assertSucceeds(set(ref(as('viz'), V + '/rooms/sala/members/viz'), { joinedAt: 1 }));
    // E o de lá não abre o daqui.
    await assertFails(get(ref(as('viz'), 'servers/nimbo/categories/grupoA')));
  });
  test('salas: entra quem é do servidor; sinal não atravessa de um servidor para o outro', async () => {
    await assertSucceeds(set(ref(member(), V + '/rooms/geral/members/member'), { joinedAt: 1 }));
    await assertFails(set(ref(as('outro'), V + '/rooms/geral/members/outro'), { joinedAt: 1 }));
    await assertFails(set(ref(owner(), V + '/rooms/geral/members/owner'), { joinedAt: 1 }));
    await assertFails(set(ref(dona(), 'servers/nimbo/rooms/geral/members/dona'), { joinedAt: 1 }));
    // `dona` está na sala `geral` do servidor dela; isso não a põe na `geral` do `nimbo`.
    const ice = { type: 'ice', candidate: { candidate: 'x' } };
    await assertFails(set(ref(dona(), 'servers/nimbo/rooms/geral/signals/owner/dona/m9'), ice));
    await assertFails(get(ref(dona(), 'servers/nimbo/rooms/geral/streams')));
  });
  test('pedido de entrada: só em servidor que existe, e só com convite daquele servidor', async () => {
    await enroll('pending', 'novo', 'nova', 'nova2', 'nova3', 'banido');
    const fantasma = 'servers/-Nfantasma0000000000';
    await assertFails(set(ref(as('novo'), fantasma + '/requests/novo'), request('novo')));
    await assertFails(set(ref(as('novo'), fantasma + '/approved/novo'), true));
    await assertFails(set(ref(as('novo'), fantasma + '/roles/novo'), 'owner'));
    await assertFails(set(ref(as('novo'), fantasma + '/meta'), { name: 'Meu', createdBy: 'novo', createdAt: 1 }));
    // Sem convite: em servidor nenhum.
    await assertFails(set(ref(as('novo'), 'servers/nimbo/requests/novo'), request('novo')));
    await assertSucceeds(set(ref(as('novo'), 'servers/nimbo/requests/novo'), request('novo', { invite: 'convite-nimbo-00001' })));
    await assertFails(set(ref(as('novo'), V + '/requests/novo'), request('novo')));
    // Convite de um servidor não serve no outro.
    const daqui = { invite: 'convite-vizinho-0001', roleId: 'faculdade' };
    const dela = { invite: 'convite-trampo-0001', roleId: 'trampo' };
    await assertFails(set(ref(as('novo'), V + '/requests/novo'), request('novo', dela)));
    await assertFails(set(ref(as('nova2'), 'servers/nimbo/requests/nova2'), request('nova2', daqui)));
    await assertSucceeds(
      update(ref(as('novo')), vizinho({ 'requests/novo': request('novo', daqui), 'roleRequests/faculdade/novo': request('novo') })),
    );
    // Quem aprova é a dona do vizinho, não o dono do Nimbo; e o servidor entra na lista da pessoa.
    const approve = vizinho({
      'approved/novo': true,
      ['/userServers/novo/' + VIZINHO]: 1,
      'memberRoles/novo/faculdade': true,
      'roleMembers/faculdade/novo': true,
      'requests/novo': null,
      'roleRequests/faculdade/novo': null,
    });
    await assertFails(update(ref(owner()), approve));
    await assertSucceeds(update(ref(dona()), approve));
    await assertSucceeds(get(ref(as('novo'), V + '/channels/sala')));
    // O pedido que ficou no `nimbo` continua lá, e a aprovação de um não vale no outro.
    await assertFails(get(ref(as('novo'), 'servers/nimbo/rooms/geral/members')));
  });
  test('banimento vale por servidor', async () => {
    const ban = vizinho({
      'banned/member': { at: 1, name: 'Membro' },
      'approved/member': null,
      ['/userServers/member/' + VIZINHO]: null,
      'roles/member': null,
    });
    await assertFails(update(ref(owner()), ban));
    await assertSucceeds(update(ref(dona()), ban));
    await assertFails(get(ref(member(), V + '/rooms/geral/members')));
    await assertSucceeds(get(ref(member(), 'servers/nimbo/rooms/geral/members')));
    await assertSucceeds(get(ref(member(), 'profiles/outro')));
    // Tirar alguém não pode depender de mexer no que é do Nimbo: a dona não grava em platform.
    await assertFails(
      update(ref(dona()), vizinho({ 'approved/viz': null, ['/userServers/viz/' + VIZINHO]: null, '/platform/netAdmins/viz': null })),
    );
    await assertSucceeds(update(ref(dona()), vizinho({ 'approved/viz': null, ['/userServers/viz/' + VIZINHO]: null })));
  });
  test('banido não é aprovado nem com pedido antigo no banco', async () => {
    await env.withSecurityRulesDisabled((ctx) => set(ref(ctx.database(), 'servers/nimbo/banned/pending'), { at: 1 }));
    await assertFails(update(ref(owner()), letIn('pending')));
    await assertSucceeds(remove(ref(owner(), 'servers/nimbo/banned/pending')));
    await assertSucceeds(update(ref(owner()), letIn('pending')));
  });
});

// "Membro do Nimbo" é quem aponta, em memberOf/{uid}, para um servidor em que está aprovado agora. É o que
// abre perfis, fotos, presença e o servidor de retransmissão, que são do Nimbo inteiro.
describe('membro do Nimbo (memberOf) e o que é da plataforma', () => {
  const profile = { displayName: 'Pessoa', createdAt: 1, updatedAt: 2 };
  test('memberOf só aponta para servidor em que a própria conta está aprovada', async () => {
    await assertFails(set(ref(pending(), 'memberOf/pending'), 'nimbo'));
    await assertFails(set(ref(as('outro'), 'memberOf/outro'), VIZINHO));
    await assertFails(set(ref(member(), 'memberOf/outro'), 'nimbo'));
    await assertFails(set(ref(owner(), 'memberOf/pending'), 'nimbo'));
    await assertSucceeds(set(ref(member(), 'memberOf/member'), VIZINHO));
    await assertSucceeds(set(ref(member(), 'memberOf/member'), 'nimbo'));
    await assertSucceeds(get(ref(member(), 'memberOf/member')));
    await assertFails(get(ref(owner(), 'memberOf/member')));
    await assertFails(get(ref(owner(), 'memberOf')));
    await assertSucceeds(remove(ref(member(), 'memberOf/member')));
  });
  test('valor com barra, ou fora do formato de id, não leva o caminho para outro lugar', async () => {
    // Um nó verdadeiro em outro lugar, que um caminho montado com o valor alcançaria.
    await env.withSecurityRulesDisabled((ctx) =>
      set(ref(ctx.database(), 'servers/nimbo/rooms/geral/approved/pending'), true),
    );
    for (const value of ['nimbo/rooms/geral', 'nimbo/', '/nimbo', '../servers/nimbo', 'Nimbo', '-curto', VIZINHO + 'x', 7, true])
      await assertFails(set(ref(pending(), 'memberOf/pending'), value));
    await assertFails(set(ref(pending(), 'memberOf/pending'), { nimbo: true }));
    await assertFails(set(ref(member(), 'memberOf/member'), 'nimbo/'));
    // Mesmo que um valor assim já estivesse no banco, não daria acesso: o formato é conferido de novo na
    // hora de usar. Sem isso o caminho montado cairia no nó plantado acima.
    await env.withSecurityRulesDisabled((ctx) => set(ref(ctx.database(), 'memberOf/pending'), 'nimbo/rooms/geral'));
    await assertFails(get(ref(pending(), 'profiles/member')));
    await assertFails(get(ref(pending(), 'platform/turn')));
    await assertFails(set(ref(pending(), 'presence/pending/sessions/s1'), true));
  });
  test('estar aprovada num servidor, ou apontar para ele, não torna a conta membro do Nimbo', async () => {
    await env.withSecurityRulesDisabled((ctx) => update(ref(ctx.database()), letIn('pending')));
    await assertSucceeds(set(ref(pending(), 'memberOf/pending'), 'nimbo'));
    await assertFails(get(ref(pending(), 'profiles/member')));
    await assertFails(set(ref(pending(), 'profiles/pending'), profile));
    await assertFails(set(ref(pending(), 'presence/pending/sessions/s1'), true));
    await assertFails(get(ref(pending(), 'platform/turn')));
    await assertFails(get(ref(pending(), 'platform/members')));
    await enroll('pending');
    await assertSucceeds(get(ref(pending(), 'profiles/member')));
    await assertSucceeds(set(ref(pending(), 'profiles/pending'), profile));
    await assertSucceeds(set(ref(pending(), 'presence/pending/sessions/s1'), true));
    await assertSucceeds(get(ref(pending(), 'platform/turn')));
  });
  test('sair de um servidor não tira do Nimbo; tirado do Nimbo pelo dono, perde o que é da plataforma', async () => {
    await assertSucceeds(update(ref(owner()), putOut('outro')));
    await assertSucceeds(get(ref(as('outro'), 'profiles/member')));
    await assertSucceeds(get(ref(as('outro'), 'platform/members')));
    await assertFails(remove(ref(as('zelador'), 'platform/members/outro')));
    await assertFails(remove(ref(as('outro'), 'platform/members/outro')));
    await assertFails(remove(ref(owner(), 'platform/members/owner')));
    await assertSucceeds(remove(ref(owner(), 'platform/members/outro')));
    await assertFails(get(ref(as('outro'), 'profiles/member')));
    await assertFails(get(ref(as('outro'), 'avatars/member')));
    await assertFails(get(ref(as('outro'), 'presence/member')));
    await assertFails(get(ref(as('outro'), 'platform/turn')));
    await assertFails(set(ref(as('outro'), 'profiles/outro'), profile));
    await assertFails(set(ref(as('outro'), 'presence/outro/sessions/s1'), true));
  });
  test('membro de qualquer servidor lê perfil, foto e presença de um id conhecido', async () => {
    await assertSucceeds(get(ref(as('viz'), 'profiles/member')));
    await assertSucceeds(get(ref(as('viz'), 'avatars/member')));
    await assertSucceeds(get(ref(as('viz'), 'presence/member')));
    await assertSucceeds(set(ref(as('viz'), 'profiles/viz'), profile));
    await assertFails(set(ref(as('viz'), 'profiles/member'), profile));
    await assertFails(get(ref(as('viz'), 'prefs/member')));
  });
  test('dono de servidor não é dono do Nimbo', async () => {
    const turn = { urls: 'turn:exemplo.test:3478', username: 'u', credential: 'c', updatedAt: 1 };
    await assertFails(set(ref(dona(), 'platform/turn'), turn));
    await assertSucceeds(set(ref(owner(), 'platform/turn'), turn));
    await assertFails(set(ref(dona(), 'platform/netAdmins/dona'), true));
    await assertFails(get(ref(dona(), 'platform/netAdmins')));
    await assertSucceeds(set(ref(owner(), 'platform/netAdmins/dona'), true));
    // Escolhida pelo dono do Nimbo, aí sim ela configura a rede.
    await assertSucceeds(set(ref(dona(), 'platform/turn'), turn));
    // Moderação de foto é do dono do Nimbo.
    await env.withSecurityRulesDisabled((ctx) =>
      set(ref(ctx.database(), 'avatars/viz'), 'https://lh3.googleusercontent.com/a/foto'),
    );
    await assertFails(remove(ref(dona(), 'avatars/viz')));
    await assertSucceeds(remove(ref(owner(), 'avatars/viz')));
  });
  test('ninguém grava quem é o dono do Nimbo; cada conta lê só a própria marca', async () => {
    for (const who of [owner(), dona(), member()]) {
      await assertFails(set(ref(who, 'platform/owner/dona'), true));
      await assertFails(remove(ref(who, 'platform/owner/owner')));
      await assertFails(get(ref(who, 'platform/owner')));
      await assertFails(get(ref(who, 'platform')));
    }
    await assertFails(set(ref(member(), 'platform/owner/member'), true));
    await assertSucceeds(get(ref(owner(), 'platform/owner/owner')));
    await assertSucceeds(get(ref(member(), 'platform/owner/member')));
    await assertFails(get(ref(member(), 'platform/owner/owner')));
  });
  test('o que não tem regra fica fechado', async () => {
    for (const who of [owner(), dona(), member()]) {
      await assertFails(get(ref(who, '/')));
      await assertFails(set(ref(who, 'community/approved/' + 'x'), true));
      await assertFails(set(ref(who, 'rooms/geral/members/x'), { joinedAt: 1 }));
    }
  });
});

// Criar um servidor é uma gravação só, em vários caminhos, que as regras só aceitam inteira. `criador` foi
// liberado pelo dono do Nimbo e não está em servidor nenhum; `dona` também foi, e já é dona do vizinho.
describe('criar, renomear, apagar e sair de um servidor', () => {
  const V = 'servers/' + VIZINHO;
  const ids = ['-Nnovo0000000000000a', '-Nnovo0000000000000b', '-Nnovo0000000000000c', '-Nnovo0000000000000d'];
  const NOVO = ids[0];
  const creation = (uid, sid = NOVO, slot = 0, name = 'Meu servidor') => ({
    [`servers/${sid}/meta`]: { name, createdBy: uid, createdAt: 5 },
    [`servers/${sid}/approved/${uid}`]: true,
    [`servers/${sid}/roles/${uid}`]: 'owner',
    [`ownedServers/${uid}/${slot}`]: sid,
    [`serverIndex/${sid}`]: { name, createdBy: uid, createdAt: 5 },
    [`userServers/${uid}/${sid}`]: 5,
  });
  const create = (uid, sid, slot) => update(ref(as(uid)), creation(uid, sid, slot));
  // Apagar: o servidor some inteiro e a marca em serverIndex ganha a data.
  const deletion = (sid, extra = {}) => ({ [`servers/${sid}`]: null, [`serverIndex/${sid}/deletedAt`]: 9, ...extra });

  test('só quem o dono do Nimbo liberou cria servidor (e ele mesmo)', async () => {
    await assertFails(create('member'));
    await assertFails(create('admin'));
    await assertFails(update(ref(as('criador', 'anonymous')), creation('criador')));
    await assertSucceeds(create('criador'));
    await assertSucceeds(create('owner', ids[1]));
    // Quem perde o direito não cria mais.
    await assertSucceeds(remove(ref(owner(), 'platform/creators/dona')));
    await assertFails(create('dona', ids[2], 1));
  });
  test('quem pode criar: só o dono do Nimbo escolhe; cada conta lê a própria marca', async () => {
    await assertFails(set(ref(member(), 'platform/creators/member'), true));
    await assertFails(set(ref(dona(), 'platform/creators/viz'), true));
    await assertFails(remove(ref(dona(), 'platform/creators/criador')));
    await assertSucceeds(set(ref(owner(), 'platform/creators/member'), true));
    await assertFails(set(ref(owner(), 'platform/creators/member'), 'sim'));
    await assertSucceeds(get(ref(member(), 'platform/creators/member')));
    await assertFails(get(ref(member(), 'platform/creators/criador')));
    await assertFails(get(ref(dona(), 'platform/creators')));
    await assertSucceeds(get(ref(owner(), 'platform/creators')));
    await assertSucceeds(create('member'));
  });
  test('a criação só passa inteira e com os valores certos', async () => {
    const whole = creation('criador');
    for (const path of Object.keys(whole)) {
      const part = { ...whole };
      delete part[path];
      await assertFails(update(ref(as('criador')), part));
    }
    const wrong = (path, value) => update(ref(as('criador')), { ...whole, [path]: value });
    await assertFails(wrong(`servers/${NOVO}/meta`, { name: 'Meu servidor', createdBy: 'member', createdAt: 5 }));
    await assertFails(wrong(`servers/${NOVO}/meta`, { name: 'M', createdBy: 'criador', createdAt: 5 }));
    await assertFails(wrong(`servers/${NOVO}/meta`, { name: 'x'.repeat(33), createdBy: 'criador', createdAt: 5 }));
    await assertFails(wrong(`servers/${NOVO}/meta`, { name: 'Meu servidor', createdBy: 'criador', createdAt: 5, extra: 1 }));
    await assertFails(wrong(`servers/${NOVO}/roles/criador`, 'admin'));
    await assertFails(wrong(`servers/${NOVO}/approved/criador`, false));
    await assertFails(wrong(`serverIndex/${NOVO}`, { name: 'Outro nome', createdBy: 'criador', createdAt: 5 }));
    await assertFails(wrong(`serverIndex/${NOVO}`, { name: 'Meu servidor', createdBy: 'member', createdAt: 5 }));
    await assertFails(wrong(`serverIndex/${NOVO}`, { name: 'Meu servidor', createdBy: 'criador', createdAt: 5, deletedAt: 9 }));
    // De carona na criação não entra mais ninguém, nem outro dono.
    await assertFails(wrong(`servers/${NOVO}/approved/member`, true));
    await assertFails(wrong(`servers/${NOVO}/roles/member`, 'owner'));
    await assertFails(wrong(`ownedServers/member/0`, NOVO));
    // O id é sempre um gerado pelo banco.
    for (const sid of ['meu-servidor', 'nimbo', '-curto', NOVO + 'x']) await assertFails(create('criador', sid));
    await assertSucceeds(update(ref(as('criador')), whole));
  });
  test('ninguém toma um servidor que existe pelo caminho de criação', async () => {
    await assertFails(create('criador', VIZINHO));
    await assertFails(
      update(ref(as('criador')), { [V + '/approved/criador']: true, [V + '/roles/criador']: 'owner', ['userServers/criador/' + VIZINHO]: 5 }),
    );
    await assertFails(set(ref(as('criador'), V + '/roles/criador'), 'owner'));
    await assertFails(set(ref(as('criador'), V + '/meta'), { name: 'Tomado', createdBy: 'criador', createdAt: 5 }));
    // Nem a dona recria o que já é dela (trocaria a data de criação, ou ocuparia outra posição).
    await assertFails(create('dona', VIZINHO, 1));
    // Um servidor com dados e sem `meta` (não deveria existir) também não é criado por cima.
    await env.withSecurityRulesDisabled((ctx) => set(ref(ctx.database(), `servers/${NOVO}/approved/member`), true));
    await assertFails(create('criador'));
  });
  test('limite de 3 servidores por conta: as posições não são furadas nem travadas', async () => {
    for (const i of [0, 1, 2]) await assertSucceeds(create('criador', ids[i], i));
    // O quarto não tem onde ficar: posição ocupada por servidor vivo não troca, e não existe uma quarta.
    for (const i of [0, 1, 2]) await assertFails(create('criador', ids[3], i));
    await assertFails(create('criador', ids[3], 3));
    // Uma posição só é liberada quando o servidor dela deixa de existir.
    await assertFails(remove(ref(as('criador'), 'ownedServers/criador/0')));
    await assertFails(set(ref(as('criador'), 'ownedServers/criador/0'), ids[1]));
    // Ninguém mexe nas posições de outra conta, nem aponta uma posição para servidor alheio ou inventado.
    await assertFails(set(ref(owner(), 'ownedServers/criador/0'), ids[3]));
    await assertFails(remove(ref(owner(), 'ownedServers/criador/0')));
    await assertFails(set(ref(as('outro'), 'ownedServers/outro/0'), VIZINHO));
    await assertFails(set(ref(as('outro'), 'ownedServers/outro/0'), ids[3]));
    await assertFails(get(ref(owner(), 'ownedServers/criador')));
    await assertSucceeds(get(ref(as('criador'), 'ownedServers/criador')));
    // Apagou um: a posição volta, na mesma gravação ou depois.
    await assertSucceeds(update(ref(as('criador')), deletion(ids[0], { 'ownedServers/criador/0': null })));
    await assertSucceeds(create('criador', ids[3], 0));
    // Apagado pelo dono do Nimbo, a posição fica apontando para um servidor que não existe: reaproveitável.
    await assertSucceeds(update(ref(owner()), deletion(ids[1])));
    await assertSucceeds(create('criador', '-Nnovo0000000000000e', 1));
  });
  test('id de servidor apagado não é reaproveitado, e a marca dele não some', async () => {
    await assertSucceeds(create('criador'));
    await assertSucceeds(update(ref(as('criador')), deletion(NOVO, { 'ownedServers/criador/0': null })));
    await assertFails(create('criador'));
    await assertFails(create('dona', NOVO, 1));
    await assertFails(remove(ref(owner(), 'serverIndex/' + NOVO)));
    await assertFails(remove(ref(as('criador'), 'serverIndex/' + NOVO)));
    // Só o dono do Nimbo lê a lista, e nela o servidor apagado aparece com a data.
    await assertFails(get(ref(as('criador'), 'serverIndex')));
    await assertFails(get(ref(as('criador'), 'serverIndex/' + NOVO)));
    await assertSucceeds(get(ref(owner(), 'serverIndex')));
  });
  test('renomear e ícone: só o dono do servidor; o nome anda junto no índice; o dono nunca muda', async () => {
    const rename = (name) => ({ [V + '/meta/name']: name, ['serverIndex/' + VIZINHO + '/name']: name });
    await assertFails(set(ref(dona(), V + '/meta/name'), 'Outro nome'));
    await assertFails(set(ref(dona(), 'serverIndex/' + VIZINHO + '/name'), 'Outro nome'));
    await assertFails(update(ref(as('viz')), rename('Outro nome')));
    await assertFails(update(ref(owner()), rename('Outro nome')));
    await assertFails(update(ref(dona()), rename('x')));
    await assertFails(update(ref(dona()), rename('x'.repeat(33))));
    await assertSucceeds(update(ref(dona()), rename('Outro nome')));
    await assertSucceeds(update(ref(owner()), { 'servers/nimbo/meta/name': 'Nimbo 2', 'serverIndex/nimbo/name': 'Nimbo 2' }));
    await assertFails(set(ref(dona(), V + '/meta/createdBy'), 'viz'));
    await assertFails(set(ref(dona(), V + '/meta/createdAt'), 99));
    await assertFails(set(ref(owner(), 'servers/nimbo/meta/createdBy'), 'member'));
    await assertFails(remove(ref(dona(), V + '/meta')));
    // Ícone: uma imagem pequena em texto. Qualquer conta lê pelo id, como o nome.
    const icon = 'data:image/webp;base64,' + 'A'.repeat(200);
    await assertFails(set(ref(as('viz'), V + '/icon'), icon));
    await assertFails(set(ref(owner(), V + '/icon'), icon));
    await assertFails(set(ref(dona(), V + '/icon'), 'https://exemplo.test/icone.png'));
    await assertFails(set(ref(dona(), V + '/icon'), 'data:image/webp;base64,' + 'A'.repeat(24000)));
    await assertSucceeds(set(ref(dona(), V + '/icon'), icon));
    await assertSucceeds(get(ref(pending(), V + '/icon')));
    await assertSucceeds(remove(ref(dona(), V + '/icon')));
  });
  test('apagar: o dono do servidor ou o dono do Nimbo, nunca o nimbo, deixando a data no índice', async () => {
    await assertFails(update(ref(as('viz')), deletion(VIZINHO)));
    await assertFails(update(ref(admin()), deletion(VIZINHO)));
    // Sem a data no índice, ou a data sem apagar: recusado.
    await assertFails(remove(ref(dona(), V)));
    await assertFails(set(ref(dona(), 'serverIndex/' + VIZINHO + '/deletedAt'), 9));
    await assertFails(set(ref(owner(), 'serverIndex/' + VIZINHO + '/deletedAt'), 9));
    // O `nimbo` não é apagado por ninguém.
    await assertFails(update(ref(owner()), deletion('nimbo')));
    await assertFails(remove(ref(owner(), 'servers/nimbo')));
    await assertSucceeds(update(ref(dona()), deletion(VIZINHO, { 'ownedServers/dona/0': null })));
    // Quem só estava nele continua membro do Nimbo: isso não depende de servidor.
    await assertSucceeds(get(ref(as('viz'), 'profiles/member')));
    await assertSucceeds(get(ref(member(), 'profiles/outro')));
    // A entrada que sobrou na lista de cada conta, a própria conta limpa.
    await assertSucceeds(remove(ref(member(), 'userServers/member/' + VIZINHO)));
    await assertSucceeds(remove(ref(as('viz'), 'userServers/viz/' + VIZINHO)));
    // O dono do Nimbo apaga o servidor de outra pessoa sem ver nada de dentro dele.
    await assertSucceeds(create('criador'));
    await assertFails(get(ref(owner(), `servers/${NOVO}/approved`)));
    await assertFails(remove(ref(owner(), 'servers/' + NOVO)));
    await assertFails(remove(ref(owner(), `servers/${NOVO}/meta`)));
    await assertSucceeds(update(ref(owner()), deletion(NOVO)));
  });
  test('sair do servidor: a própria conta, nunca o dono, levando nível e cargos', async () => {
    const leave = (extra = {}) => putOut('member', { 'roles/member': null, 'memberRoles/member': null, 'roleMembers/faculdade/member': null, ...extra });
    // Ninguém sai no lugar de outra conta, e sair não deixa nível nem cargos para trás.
    await assertFails(update(ref(as('outro')), leave()));
    await assertFails(update(ref(member()), putOut('member')));
    await assertFails(update(ref(member()), putOut('member', { 'roles/member': null })));
    await assertFails(update(ref(member()), putOut('member', { 'memberRoles/member': null })));
    // Sem sair, ninguém apaga os próprios cargos ou o próprio nível (seria um jeito de esconder o rastro).
    await assertFails(remove(ref(member(), 'servers/nimbo/memberRoles/member')));
    await assertFails(remove(ref(member(), 'servers/nimbo/roleMembers/faculdade/member')));
    await assertFails(remove(ref(admin(), 'servers/nimbo/roles/admin')));
    await assertSucceeds(update(ref(member()), leave()));
    await assertFails(get(ref(member(), 'servers/nimbo/rooms/geral/members')));
    await assertSucceeds(get(ref(member(), 'servers/' + VIZINHO + '/rooms/geral/members')));
    // Quem cuida de um cargo leva a gerência junto.
    await assertFails(update(ref(as('gerente')), putOut('gerente')));
    await assertSucceeds(update(ref(as('gerente')), putOut('gerente', { 'managers/gerente': null })));
    // O dono não sai: apaga o servidor.
    await assertFails(update(ref(owner()), putOut('owner', { 'roles/owner': null })));
    await assertFails(
      update(ref(dona()), { [V + '/approved/dona']: null, [V + '/roles/dona']: null, ['userServers/dona/' + VIZINHO]: null }),
    );
  });
  test('servidor novo funciona como os outros, e só para quem está nele', async () => {
    await assertSucceeds(create('criador'));
    const N = 'servers/' + NOVO;
    await assertSucceeds(get(ref(as('criador'), 'profiles/member')));
    await assertSucceeds(set(ref(as('criador'), 'profiles/criador'), { displayName: 'Criador', createdAt: 1, updatedAt: 1 }));
    // O dono faz o que um dono faz; os canais que já vêm com o Nimbo existem.
    await assertSucceeds(get(ref(as('criador'), N + '/approved')));
    await assertSucceeds(set(ref(as('criador'), N + '/roleDefs/turma'), { name: 'Turma', color: '#7c6cff', createdAt: 1 }));
    await assertSucceeds(set(ref(as('criador'), N + '/rooms/geral/members/criador'), { joinedAt: 1 }));
    await assertFails(set(ref(as('criador'), N + '/roles/criador'), 'member'));
    for (const who of [owner(), dona(), member()]) {
      await assertFails(get(ref(who, N + '/approved')));
      await assertFails(get(ref(who, N + '/rooms/geral/members')));
      await assertFails(set(ref(who, N + '/rooms/geral/members/x'), { joinedAt: 1 }));
    }
    // Quem pede a entrada precisa de convite (fora do nimbo), e quem aprova é o dono do servidor.
    await assertFails(set(ref(member(), N + '/requests/member'), { email: 'member@example.com', createdAt: 2 }));
  });
});

// Entrar no Nimbo: a conta pede, um administrador do Nimbo aprova ou recusa. Só membro do Nimbo usa o app.
describe('entrar no Nimbo: pedido, aprovação e administradores do Nimbo', () => {
  const zelador = () => as('zelador');
  const novato = () => as('novato');
  const pedido = (uid, extra = {}) => ({ email: uid + '@example.com', createdAt: 5, ...extra });
  const aprovar = (uid) => ({ ['platform/members/' + uid]: true, ['platform/requests/' + uid]: null });
  const recusar = (uid) => ({ ['platform/refused/' + uid]: true, ['platform/requests/' + uid]: null });
  test('a conta faz o próprio pedido, com o próprio e-mail; só administrador do Nimbo lê a fila', async () => {
    await assertSucceeds(set(ref(as('chegou'), 'platform/requests/chegou'), pedido('chegou', { name: 'Chegou' })));
    await assertSucceeds(get(ref(as('chegou'), 'platform/requests/chegou')));
    await assertFails(set(ref(as('chegou'), 'platform/requests/chegou'), pedido('outra')));
    await assertFails(set(ref(as('chegou'), 'platform/requests/outra'), pedido('outra')));
    await assertFails(set(ref(as('chegou'), 'platform/requests/chegou'), pedido('chegou', { admin: true })));
    await assertFails(set(ref(as('chegou'), 'platform/requests/chegou'), pedido('chegou', { createdAt: Date.now() + 9e6 })));
    await assertFails(set(ref(as('chegou'), 'platform/requests/chegou'), { email: 'chegou@example.com' }));
    await assertFails(set(ref(as('chegou', 'password'), 'platform/requests/chegou'), pedido('chegou')));
    // Quem já é membro não pede de novo.
    await assertFails(set(ref(member(), 'platform/requests/member'), pedido('member')));
    await assertFails(get(ref(as('chegou'), 'platform/requests')));
    await assertFails(get(ref(as('chegou'), 'platform/requests/novato')));
    await assertFails(get(ref(member(), 'platform/requests')));
    await assertFails(get(ref(dona(), 'platform/requests')));
    await assertSucceeds(get(ref(zelador(), 'platform/requests')));
    await assertSucceeds(get(ref(owner(), 'platform/requests')));
    // Desistir: a própria conta apaga o pedido.
    await assertSucceeds(remove(ref(as('chegou'), 'platform/requests/chegou')));
  });
  test('ninguém se põe no Nimbo; administrador do Nimbo aprova só quem pediu', async () => {
    await assertFails(set(ref(novato(), 'platform/members/novato'), true));
    await assertFails(update(ref(novato()), aprovar('novato')));
    await assertFails(update(ref(member()), aprovar('novato')));
    await assertFails(update(ref(admin()), aprovar('novato')));
    await assertFails(update(ref(dona()), aprovar('novato')));
    await assertFails(set(ref(zelador(), 'platform/members/semPedido'), true));
    await assertFails(set(ref(owner(), 'platform/members/semPedido'), true));
    await assertFails(set(ref(zelador(), 'platform/members/novato'), 'sim'));
    await assertFails(get(ref(novato(), 'profiles/member')));
    await assertSucceeds(update(ref(zelador()), aprovar('novato')));
    await assertSucceeds(get(ref(novato(), 'platform/members/novato')));
    await assertSucceeds(get(ref(novato(), 'profiles/member')));
    await assertSucceeds(get(ref(novato(), 'platform/members')));
    // O dono do Nimbo também aprova.
    await assertSucceeds(set(ref(as('chegou'), 'platform/requests/chegou'), pedido('chegou')));
    await assertSucceeds(update(ref(owner()), aprovar('chegou')));
  });
  test('recusado não pede de novo até um administrador do Nimbo desfazer', async () => {
    await assertFails(update(ref(member()), recusar('novato')));
    await assertFails(set(ref(novato(), 'platform/refused/novato'), true));
    await assertSucceeds(update(ref(zelador()), recusar('novato')));
    await assertSucceeds(get(ref(novato(), 'platform/refused/novato')));
    await assertFails(get(ref(novato(), 'platform/refused')));
    await assertFails(set(ref(novato(), 'platform/requests/novato'), pedido('novato')));
    await assertFails(remove(ref(novato(), 'platform/refused/novato')));
    await assertSucceeds(get(ref(zelador(), 'platform/refused')));
    await assertSucceeds(remove(ref(zelador(), 'platform/refused/novato')));
    await assertSucceeds(set(ref(novato(), 'platform/requests/novato'), pedido('novato')));
  });
  test('só o dono do Nimbo nomeia administradores; eles não enxergam os servidores dos outros', async () => {
    await assertFails(set(ref(zelador(), 'platform/admins/member'), true));
    await assertFails(set(ref(member(), 'platform/admins/member'), true));
    await assertFails(get(ref(zelador(), 'platform/admins')));
    await assertSucceeds(get(ref(zelador(), 'platform/admins/zelador')));
    await assertFails(get(ref(member(), 'platform/admins/zelador')));
    await assertSucceeds(get(ref(owner(), 'platform/admins')));
    await assertSucceeds(set(ref(owner(), 'platform/admins/member'), true));
    await assertSucceeds(get(ref(member(), 'platform/requests')));
    await assertSucceeds(remove(ref(owner(), 'platform/admins/member')));
    await assertFails(get(ref(member(), 'platform/requests')));
    await assertFails(get(ref(zelador(), 'serverIndex')));
    await assertFails(get(ref(zelador(), VIZINHO_ROOT + '/approved')));
    await assertFails(get(ref(zelador(), VIZINHO_ROOT + '/channels')));
    await assertFails(get(ref(zelador(), 'servers/nimbo/roles')));
    await assertFails(set(ref(zelador(), 'platform/owner/zelador'), true));
    await assertFails(set(ref(zelador(), 'platform/creators/zelador'), true));
  });
});

// Convite do servidor: membro do Nimbo entra direto, sem aprovação. Convite de cargo continua com pedido.
describe('convite do servidor entra direto', () => {
  const CODE = 'convite-nimbo-00001';
  const entrar = (uid, code = CODE, extra = {}) =>
    nimbo({ ['approved/' + uid]: true, ['joinedBy/' + uid]: code, ['/userServers/' + uid + '/nimbo']: 1, ...extra });
  test('membro do Nimbo entra com o convite do servidor; sem convite válido, não', async () => {
    const solto = as('solto');
    await assertFails(update(ref(solto), letIn('solto')));
    await assertFails(update(ref(solto), entrar('solto', 'nao-existe-00000')));
    await assertFails(update(ref(solto), entrar('solto', 'convite-trampo-0001')));
    await assertFails(update(ref(solto), entrar('solto', 'convite-viz-serv-001')));
    await assertFails(update(ref(solto), entrar('solto', 'nimbo/../x')));
    await assertFails(update(ref(solto), entrar('solto', CODE, { 'roles/solto': 'admin' })));
    await assertFails(update(ref(solto), entrar('solto', CODE, { 'roles/solto': 'owner' })));
    await assertFails(update(ref(solto), nimbo({ 'approved/solto': true, 'joinedBy/solto': CODE })));
    await assertFails(update(ref(solto), entrar('criador')));
    await assertFails(update(ref(member()), entrar('solto')));
    await assertFails(get(ref(solto, 'servers/nimbo/rooms/geral/members')));
    await assertSucceeds(update(ref(solto), entrar('solto')));
    await assertSucceeds(get(ref(solto, 'servers/nimbo/rooms/geral/members')));
    await assertFails(get(ref(solto, 'servers/nimbo/joinedBy')));
    await assertFails(get(ref(admin(), 'servers/nimbo/joinedBy')));
    await assertSucceeds(get(ref(owner(), 'servers/nimbo/joinedBy')));
  });
  test('quem não é membro do Nimbo não entra nem pede entrada em servidor, mesmo com o link', async () => {
    await assertFails(update(ref(as('novato')), entrar('novato')));
    await assertFails(update(ref(pending()), entrar('pending')));
    await assertFails(
      set(ref(as('novato'), 'servers/nimbo/requests/novato'), { email: 'novato@example.com', createdAt: 2, invite: CODE }),
    );
    await assertFails(get(ref(as('novato'), 'servers/nimbo/rooms/geral/members')));
  });
  test('banido do servidor não entra pelo convite; convite apagado deixa de valer', async () => {
    await env.withSecurityRulesDisabled((ctx) => set(ref(ctx.database(), 'servers/nimbo/banned/solto'), { at: 1 }));
    await assertFails(update(ref(as('solto')), entrar('solto')));
    await assertSucceeds(update(ref(as('criador')), entrar('criador')));
    await env.withSecurityRulesDisabled((ctx) =>
      update(ref(ctx.database(), 'servers/nimbo'), { 'banned/solto': null, ['invites/' + CODE]: null, serverInvite: null }),
    );
    await assertFails(update(ref(as('solto')), entrar('solto')));
  });
});
