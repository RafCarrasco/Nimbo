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
      community: {
        approved: { owner: true, admin: true, member: true, outro: true, anon: true, gerente: true, porteiro: true },
        // gerente: aceita pedidos e cuida das pessoas do cargo "trampo". porteiro: só aceita pedidos.
        managers: { gerente: { trampo: { accept: true, members: true } }, porteiro: { trampo: { accept: true } } },
        invites: { 'convite-trampo-0001': { roleId: 'trampo', createdBy: 'owner', createdAt: 1 } },
        roleInvites: { trampo: 'convite-trampo-0001' },
        roles: { owner: 'owner', admin: 'admin', member: 'member' },
        profiles: {
          member: { displayName: 'Membro', createdAt: 1, updatedAt: 1 },
          outro: { displayName: 'Outro', createdAt: 1, updatedAt: 1 },
        },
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
      },
      rooms: {
        geral: {
          members: { owner: { joinedAt: 1 }, member: { joinedAt: 1 } },
          streams: { owner: { screen: { startedAt: 1, streamId: 's1' } } },
          signals: { owner: { member: { m1: { type: 'ice', candidate: { candidate: 'x' } } } } },
        },
        vip: { members: { owner: { joinedAt: 1 } } },
      },
    });
  });
});

describe('autenticação e aprovação', () => {
  test('visitante sem login não lê nada', async () => {
    const db = env.unauthenticatedContext().database();
    await assertFails(get(ref(db, 'rooms/geral/members')));
    await assertFails(get(ref(db, 'community/channels')));
  });
  test('conta pendente não lê canais nem salas', async () => {
    await assertFails(get(ref(pending(), 'community/channels')));
    await assertFails(get(ref(pending(), 'rooms/geral/members')));
  });
  test('login anônimo é bloqueado mesmo com aprovação', async () => {
    const db = as('anon', 'anonymous');
    await assertFails(get(ref(db, 'community/channels')));
    await assertFails(get(ref(db, 'rooms/geral/members')));
  });
  test('usuário lê apenas a própria aprovação', async () => {
    await assertSucceeds(get(ref(pending(), 'community/approved/pending')));
    await assertFails(get(ref(pending(), 'community/approved/member')));
    await assertFails(get(ref(member(), 'community/approved')));
    await assertSucceeds(get(ref(owner(), 'community/approved')));
  });
  test('ninguém além do proprietário aprova', async () => {
    await assertFails(set(ref(pending(), 'community/approved/pending'), true));
    await assertFails(set(ref(admin(), 'community/approved/pending'), true));
    await assertSucceeds(set(ref(owner(), 'community/approved/pending'), true));
  });
  test('proprietário não revoga a própria aprovação', async () => {
    await assertFails(set(ref(owner(), 'community/approved/owner'), false));
    await assertFails(remove(ref(owner(), 'community/approved/owner')));
    await assertSucceeds(remove(ref(owner(), 'community/approved/member')));
  });
});

describe('solicitações', () => {
  test('usuário cria a própria solicitação com o próprio e-mail', async () => {
    await assertSucceeds(
      set(ref(pending(), 'community/requests/pending'), { email: 'pending@example.com', createdAt: 2 }),
    );
    await assertFails(
      set(ref(pending(), 'community/requests/pending'), { email: 'outro@example.com', createdAt: 2 }),
    );
    await assertFails(
      set(ref(pending(), 'community/requests/member'), { email: 'pending@example.com', createdAt: 2 }),
    );
    await assertFails(
      set(ref(pending(), 'community/requests/pending'), {
        email: 'pending@example.com',
        createdAt: 2,
        role: 'owner',
      }),
    );
  });
  test('somente o proprietário lê e remove solicitações', async () => {
    await assertFails(get(ref(admin(), 'community/requests')));
    await assertSucceeds(get(ref(owner(), 'community/requests')));
    await assertFails(remove(ref(admin(), 'community/requests/pending')));
    await assertSucceeds(remove(ref(owner(), 'community/requests/pending')));
  });
});

describe('cargos', () => {
  test('membro não se promove', async () => {
    await assertFails(set(ref(member(), 'community/roles/member'), 'admin'));
  });
  test('administrador não altera cargos', async () => {
    await assertFails(set(ref(admin(), 'community/roles/member'), 'admin'));
    await assertFails(set(ref(admin(), 'community/roles/admin'), 'owner'));
  });
  test('proprietário altera cargos mas não se rebaixa', async () => {
    await assertSucceeds(set(ref(owner(), 'community/roles/member'), 'admin'));
    await assertFails(set(ref(owner(), 'community/roles/owner'), 'member'));
    await assertFails(remove(ref(owner(), 'community/roles/owner')));
    await assertFails(set(ref(owner(), 'community/roles/member'), 'superuser'));
  });
});

describe('perfis', () => {
  test('nickname de 3 a 24 caracteres, sem campos extras', async () => {
    const p = (displayName, extra = {}) => ({ displayName, createdAt: 1, updatedAt: 2, ...extra });
    await assertSucceeds(set(ref(member(), 'community/profiles/member'), p('Rafa')));
    await assertFails(set(ref(member(), 'community/profiles/member'), p('ab')));
    await assertFails(set(ref(member(), 'community/profiles/member'), p('x'.repeat(25))));
    await assertFails(set(ref(member(), 'community/profiles/member'), p('Rafa', { role: 'owner' })));
    await assertFails(set(ref(member(), 'community/profiles/admin'), p('Rafa')));
    await assertFails(set(ref(pending(), 'community/profiles/pending'), p('Rafa')));
  });
  test('cor, sobre mim e status personalizado: opcionais, com limites, só no próprio perfil', async () => {
    const p = (extra = {}) => ({ displayName: 'Rafa', createdAt: 1, updatedAt: 2, ...extra });
    const mine = 'community/profiles/member';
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
    await assertFails(set(ref(pending(), 'community/profiles/pending/custom'), { text: 'oi' }));
    // Só o status, sem perfil: recusado (o perfil exige nome e datas).
    await assertFails(set(ref(admin(), 'community/profiles/admin/custom'), { text: 'oi' }));
  });
});

describe('servidor de retransmissão', () => {
  const turn = { urls: 'turn:relay.example.com:3478', username: 'u', credential: 'p', updatedAt: 1 };
  test('só o proprietário grava; aprovados leem; pendentes não', async () => {
    await assertSucceeds(set(ref(owner(), 'community/turn'), turn));
    await assertFails(set(ref(admin(), 'community/turn'), turn));
    await assertFails(set(ref(member(), 'community/turn'), turn));
    await assertSucceeds(get(ref(member(), 'community/turn')));
    await assertFails(get(ref(pending(), 'community/turn')));
  });
  test('quem o proprietário libera também configura a rede', async () => {
    await assertFails(set(ref(member(), 'community/netAdmins/member'), true));
    await assertSucceeds(set(ref(owner(), 'community/netAdmins/member'), true));
    await assertSucceeds(set(ref(member(), 'community/turn'), { ...turn, monthlyLimitGb: 800 }));
    await assertFails(set(ref(admin(), 'community/turn'), turn));
    await assertSucceeds(remove(ref(owner(), 'community/netAdmins/member')));
    await assertFails(set(ref(member(), 'community/turn'), turn));
  });
  test('contador de uso só cresce, com saltos limitados', async () => {
    await assertSucceeds(set(ref(member(), 'community/turnUsage/2026-11'), 1000));
    await assertSucceeds(set(ref(member(), 'community/turnUsage/2026-11'), 2000));
    await assertFails(set(ref(member(), 'community/turnUsage/2026-11'), 500));
    await assertFails(set(ref(member(), 'community/turnUsage/2026-11'), 2000 + 6e9));
    await assertFails(set(ref(member(), 'community/turnUsage/novembro'), 10));
    await assertFails(set(ref(pending(), 'community/turnUsage/2026-11'), 3000));
    await assertSucceeds(get(ref(member(), 'community/turnUsage')));
  });
  test('formato validado', async () => {
    await assertFails(set(ref(owner(), 'community/turn'), { ...turn, monthlyLimitGb: 0 }));
    await assertFails(set(ref(owner(), 'community/turn'), { ...turn, urls: 'https://evil.example' }));
    await assertFails(set(ref(owner(), 'community/turn'), { ...turn, username: '' }));
    await assertFails(set(ref(owner(), 'community/turn'), { ...turn, extra: 1 }));
    await assertSucceeds(set(ref(owner(), 'community/turn'), { ...turn, urls: 'turns:relay.example.com:5349,turn:relay.example.com:3478?transport=tcp' }));
    await assertSucceeds(remove(ref(owner(), 'community/turn')));
  });
});

describe('fotos de perfil', () => {
  const webp = 'data:image/webp;base64,' + 'A'.repeat(4000);
  test('cada um troca só a própria foto, pequena e de imagem', async () => {
    await assertSucceeds(set(ref(member(), 'community/avatars/member'), webp));
    await assertSucceeds(set(ref(member(), 'community/avatars/member'), 'https://lh3.googleusercontent.com/a/abc=s128-c'));
    await assertFails(set(ref(member(), 'community/avatars/admin'), webp));
    await assertFails(set(ref(member(), 'community/avatars/member'), 'data:image/webp;base64,' + 'A'.repeat(30000)));
    await assertFails(set(ref(member(), 'community/avatars/member'), 'data:text/html;base64,PHNjcmlwdD4='));
    await assertFails(set(ref(member(), 'community/avatars/member'), 'https://evil.example/foto.png'));
    await assertFails(set(ref(member(), 'community/avatars/member'), { url: webp }));
    await assertFails(set(ref(pending(), 'community/avatars/pending'), webp));
    await assertSucceeds(remove(ref(member(), 'community/avatars/member')));
  });
  test('membros aprovados veem a foto de uma pessoa; pendentes não', async () => {
    await assertSucceeds(get(ref(member(), 'community/avatars/admin')));
    await assertFails(get(ref(pending(), 'community/avatars/admin')));
  });
  test('proprietário pode apagar a foto de alguém, mas não trocar', async () => {
    await env.withSecurityRulesDisabled((ctx) => set(ref(ctx.database(), 'community/avatars/member'), webp));
    await assertFails(set(ref(owner(), 'community/avatars/member'), webp));
    await assertFails(remove(ref(admin(), 'community/avatars/member')));
    await assertSucceeds(remove(ref(owner(), 'community/avatars/member')));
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
    await assertFails(set(ref(member(), 'community/channels/novo'), channel));
    await assertSucceeds(set(ref(admin(), 'community/channels/novo'), channel));
  });
  test('canais padrão não podem ser alterados', async () => {
    await assertFails(set(ref(owner(), 'community/channels/geral'), channel));
  });
  test('categoria padrão é protegida', async () => {
    await assertFails(
      set(ref(owner(), 'community/categories/lives'), { name: 'X', createdAt: 1, createdBy: 'o', order: 0 }),
    );
  });
});

describe('permissões de acesso', () => {
  test('administrador restringe canal a admins', async () => {
    await assertSucceeds(set(ref(admin(), 'community/channelAccess/geral'), 'admin'));
    await assertFails(set(ref(member(), 'community/channelAccess/geral'), 'admin'));
  });
  test('administrador não mexe em restrições de proprietário', async () => {
    await assertFails(set(ref(admin(), 'community/channelAccess/geral'), 'owner'));
    await assertFails(set(ref(admin(), 'community/categoryAccess/vipcat'), 'member'));
    await assertFails(remove(ref(admin(), 'community/categoryAccess/vipcat')));
    await assertSucceeds(set(ref(owner(), 'community/categoryAccess/vipcat'), 'member'));
  });
  test('valor de acesso inválido é rejeitado', async () => {
    await assertFails(set(ref(owner(), 'community/channelAccess/geral'), 'everyone'));
  });
});

describe('salas', () => {
  test('membro aprovado lê presença e lives de canal liberado', async () => {
    await assertSucceeds(get(ref(member(), 'rooms/geral/members')));
    await assertSucceeds(get(ref(member(), 'rooms/geral/streams')));
  });
  test('ninguém lê a sala inteira (inclui sinalização alheia)', async () => {
    await assertFails(get(ref(member(), 'rooms/geral')));
    await assertFails(get(ref(owner(), 'rooms')));
  });
  test('canal restrito a admins', async () => {
    await assertFails(get(ref(member(), 'rooms/staff/members')));
    await assertSucceeds(get(ref(admin(), 'rooms/staff/members')));
    await assertSucceeds(get(ref(owner(), 'rooms/staff/members')));
    await assertFails(set(ref(member(), 'rooms/staff/members/member'), { joinedAt: 1 }));
  });
  test('herança: categoria somente do proprietário bloqueia o canal', async () => {
    await assertFails(get(ref(member(), 'rooms/vip/members')));
    await assertFails(get(ref(admin(), 'rooms/vip/members')));
    await assertSucceeds(get(ref(owner(), 'rooms/vip/members')));
  });
  test('categoria padrão restrita bloqueia canais sem categoria', async () => {
    await env.withSecurityRulesDisabled((ctx) =>
      set(ref(ctx.database(), 'community/categoryAccess/lives'), 'admin'),
    );
    await assertFails(get(ref(member(), 'rooms/geral/members')));
    await assertSucceeds(get(ref(admin(), 'rooms/geral/members')));
  });
  test('categoria padrão presa a um cargo: Geral e Competitivo só para quem tem o cargo', async () => {
    // É o que "Fechar neste cargo" grava. Quem entra depois, por convite de outro grupo, não vê nem
    // entra nas lives de quem já estava. "outro" tem o cargo trampo; "member" só faculdade; "admin" nenhum.
    await env.withSecurityRulesDisabled((ctx) =>
      set(ref(ctx.database(), 'community/categoryRoles/lives'), ['trampo']),
    );
    await assertSucceeds(get(ref(as('outro'), 'rooms/geral/members')));
    await assertSucceeds(get(ref(as('outro'), 'rooms/competitivo/streams')));
    await assertFails(get(ref(member(), 'rooms/geral/members')));
    await assertFails(get(ref(member(), 'rooms/geral/streams')));
    await assertFails(get(ref(member(), 'rooms/competitivo/members')));
    await assertFails(set(ref(member(), 'rooms/geral/members/member'), { joinedAt: 1 }));
    // Administrador sem o cargo também fica de fora; só o proprietário passa por cima de cargos.
    await assertFails(get(ref(admin(), 'rooms/geral/members')));
    await assertSucceeds(get(ref(owner(), 'rooms/geral/members')));
  });
  test('canal desativado ou inexistente não abre', async () => {
    await assertFails(get(ref(owner(), 'rooms/off/members')));
    await assertFails(get(ref(owner(), 'rooms/fantasma/members')));
    await assertFails(set(ref(owner(), 'rooms/fantasma/members/owner'), { joinedAt: 1 }));
  });
  test('entrar no canal: somente o próprio registro e com formato válido', async () => {
    await assertSucceeds(set(ref(admin(), 'rooms/geral/members/admin'), { joinedAt: 5 }));
    await assertFails(set(ref(member(), 'rooms/geral/members/admin'), { joinedAt: 5 }));
    await assertFails(set(ref(member(), 'rooms/geral/members/member'), { joinedAt: 'agora' }));
    await assertFails(set(ref(member(), 'rooms/geral/members/member'), { joinedAt: 1, host: true }));
    // Versão do app na presença: texto curto, e só isso além do joinedAt.
    await assertSucceeds(set(ref(member(), 'rooms/geral/members/member'), { joinedAt: 1, app: '0.5.1 (Rust)' }));
    await assertFails(set(ref(member(), 'rooms/geral/members/member'), { joinedAt: 1, app: 51 }));
    await assertFails(set(ref(member(), 'rooms/geral/members/member'), { joinedAt: 1, app: 'x'.repeat(33) }));
    await assertFails(set(ref(member(), 'rooms/geral/members/member'), { app: '0.5.1' }));
    // Identificador da sessão: texto curto.
    await assertSucceeds(set(ref(member(), 'rooms/geral/members/member'), { joinedAt: 1, app: 'navegador', sid: 'a1b2c3d4e5f6' }));
    await assertFails(set(ref(member(), 'rooms/geral/members/member'), { joinedAt: 1, sid: 12 }));
    await assertFails(set(ref(member(), 'rooms/geral/members/member'), { joinedAt: 1, sid: 'x'.repeat(25) }));
  });
  test('sair é sempre permitido, mesmo após perder o acesso', async () => {
    await env.withSecurityRulesDisabled((ctx) =>
      set(ref(ctx.database(), 'community/channelAccess/geral'), 'owner'),
    );
    await assertSucceeds(remove(ref(member(), 'rooms/geral/members/member')));
  });
  test('administrador remove sessão abandonada; membro não remove outros', async () => {
    await assertFails(remove(ref(member(), 'rooms/geral/members/owner')));
    await assertSucceeds(remove(ref(admin(), 'rooms/geral/members/member')));
  });
  test('transmissão exige estar no canal', async () => {
    const live = { startedAt: 1, streamId: 'abc' };
    await assertSucceeds(set(ref(member(), 'rooms/geral/streams/member/screen'), live));
    await assertSucceeds(set(ref(member(), 'rooms/geral/streams/member/camera'), live));
    await assertFails(set(ref(admin(), 'rooms/geral/streams/admin/screen'), live));
    await assertFails(set(ref(member(), 'rooms/geral/streams/owner/screen'), live));
    await assertFails(set(ref(member(), 'rooms/geral/streams/member/virus'), live));
    await assertFails(set(ref(member(), 'rooms/geral/streams/member'), true));
    await assertFails(set(ref(member(), 'rooms/geral/streams/member/screen'), { startedAt: 1 }));
  });
  test('nome do jogo na live é texto curto', async () => {
    const live = { startedAt: 1, streamId: 's2', native: true };
    await assertSucceeds(set(ref(member(), 'rooms/geral/streams/member/screen'), { ...live, game: 'Counter-Strike 2' }));
    await assertFails(set(ref(member(), 'rooms/geral/streams/member/screen'), { ...live, game: 'x'.repeat(49) }));
    await assertFails(set(ref(member(), 'rooms/geral/streams/member/screen'), { ...live, game: 7 }));
  });
  test('plateia: cada pessoa informa só o que ela mesma assiste, e quem está no canal lê', async () => {
    const mine = { owner: { screen: true } };
    await assertSucceeds(set(ref(member(), 'rooms/geral/watching/member'), mine));
    await assertSucceeds(get(ref(owner(), 'rooms/geral/watching')));
    // Não escreve a plateia de outra pessoa, nem a própria sem estar no canal.
    await assertFails(set(ref(member(), 'rooms/geral/watching/owner'), mine));
    await assertFails(set(ref(admin(), 'rooms/geral/watching/admin'), mine));
    // Só "screen" e "camera", e só `true`.
    await assertFails(set(ref(member(), 'rooms/geral/watching/member'), { owner: { tela: true } }));
    await assertFails(set(ref(member(), 'rooms/geral/watching/member'), { owner: { screen: 'sim' } }));
    // Quem não pode ver o canal não lê a plateia dele.
    await assertFails(get(ref(member(), 'rooms/vip/watching')));
    await assertFails(get(ref(pending(), 'rooms/geral/watching')));
    // Sair apaga a própria; administrador limpa a de uma sessão abandonada; os outros, não.
    await assertFails(remove(ref(as('outro'), 'rooms/geral/watching/member')));
    await assertSucceeds(remove(ref(admin(), 'rooms/geral/watching/member')));
    await assertSucceeds(set(ref(member(), 'rooms/geral/watching/member'), mine));
    await assertSucceeds(remove(ref(member(), 'rooms/geral/watching/member')));
  });
  test('saúde do motor: uma linha de texto por live, só de quem transmite, lida por quem vê o canal', async () => {
    const line = 'NVIDIA H.264 Encoder MFT 1920x1080 | alvo 8.0 Mbps | produzido 1.2 | espectadores 3';
    await assertSucceeds(set(ref(member(), 'rooms/geral/health/member/screen'), line));
    await assertSucceeds(get(ref(owner(), 'rooms/geral/health/member')));
    await assertSucceeds(get(ref(as('outro'), 'rooms/geral/health')));
    await assertSucceeds(remove(ref(member(), 'rooms/geral/health/member')));
    // Só a própria, só texto curto, só de tela ou câmera.
    await assertFails(set(ref(member(), 'rooms/geral/health/owner/screen'), line));
    await assertFails(set(ref(member(), 'rooms/geral/health/member/outra'), line));
    await assertFails(set(ref(member(), 'rooms/geral/health/member/screen'), 'x'.repeat(201)));
    await assertFails(set(ref(member(), 'rooms/geral/health/member/screen'), { a: 1 }));
    await assertFails(set(ref(as('fora'), 'rooms/geral/health/fora/screen'), line));
  });
  test('prévia da live: foto pequena, só de quem transmite, lida por quem vê o canal', async () => {
    const photo = 'data:image/webp;base64,' + 'A'.repeat(4000);
    await assertSucceeds(set(ref(member(), 'rooms/geral/previews/member/screen'), photo));
    await assertSucceeds(set(ref(member(), 'rooms/geral/previews/member/camera'), 'data:image/jpeg;base64,AAAA'));
    await assertSucceeds(get(ref(owner(), 'rooms/geral/previews/member')));
    await assertSucceeds(get(ref(as('outro'), 'rooms/geral/previews')));
    // Só a própria, só estando no canal, só imagem pequena.
    await assertFails(set(ref(member(), 'rooms/geral/previews/owner/screen'), photo));
    await assertFails(set(ref(admin(), 'rooms/geral/previews/admin/screen'), photo));
    await assertFails(set(ref(member(), 'rooms/geral/previews/member/outra'), photo));
    await assertFails(set(ref(member(), 'rooms/geral/previews/member/screen'), 'data:image/webp;base64,' + 'A'.repeat(14000)));
    await assertFails(set(ref(member(), 'rooms/geral/previews/member/screen'), 'data:text/html;base64,PHNjcmlwdD4='));
    await assertFails(set(ref(member(), 'rooms/geral/previews/member/screen'), 'https://exemplo.com/foto.png'));
    await assertFails(set(ref(member(), 'rooms/geral/previews/member/screen'), { url: photo }));
    // Quem não vê o canal não lê; sair apaga; administrador limpa a de uma sessão abandonada.
    await assertFails(get(ref(member(), 'rooms/vip/previews')));
    await assertFails(get(ref(pending(), 'rooms/geral/previews')));
    await assertFails(remove(ref(as('outro'), 'rooms/geral/previews/member')));
    await assertSucceeds(remove(ref(admin(), 'rooms/geral/previews/member')));
    await assertSucceeds(set(ref(member(), 'rooms/geral/previews/member/screen'), photo));
    await assertSucceeds(remove(ref(member(), 'rooms/geral/previews/member/screen')));
  });
  test('encerrar uma live mantém a outra; sair remove todas', async () => {
    const live = { startedAt: 1, streamId: 'abc' };
    await assertSucceeds(set(ref(member(), 'rooms/geral/streams/member'), { screen: live, camera: live }));
    await assertSucceeds(remove(ref(member(), 'rooms/geral/streams/member/screen')));
    await assertSucceeds(remove(ref(member(), 'rooms/geral/streams/member')));
  });
});

describe('sinalização WebRTC', () => {
  const offer = { type: 'offer', sdp: { type: 'offer', sdp: 'v=0' } };
  test('cada um lê somente a própria caixa', async () => {
    await assertSucceeds(get(ref(owner(), 'rooms/geral/signals/owner')));
    await assertFails(get(ref(member(), 'rooms/geral/signals/owner')));
    await assertFails(get(ref(member(), 'rooms/geral/signals')));
  });
  test('envio somente entre participantes da sala e sem falsificar remetente', async () => {
    await assertSucceeds(set(ref(member(), 'rooms/geral/signals/owner/member/m2'), offer));
    await assertFails(set(ref(member(), 'rooms/geral/signals/admin/member/m2'), offer));
    await assertFails(set(ref(member(), 'rooms/geral/signals/owner/admin/m2'), offer));
    await assertFails(set(ref(member(), 'rooms/geral/signals/owner/member/m1'), { type: 'bogus' }));
  });
  test('mensagens não podem ser sobrescritas pelo remetente', async () => {
    await env.withSecurityRulesDisabled((ctx) =>
      set(ref(ctx.database(), 'rooms/geral/signals/owner/member/m3'), offer),
    );
    await assertFails(set(ref(member(), 'rooms/geral/signals/owner/member/m3'), offer));
  });
  test('live enviada pelo motor do app: campos extras aceitos só no formato certo', async () => {
    const signal = (extra) => ({ ...offer, ...extra });
    const to = (id) => ref(member(), 'rooms/geral/signals/owner/member/' + id);
    await assertSucceeds(set(to('n1'), signal({ native: 'screen', nonce: 'a'.repeat(36) })));
    await assertSucceeds(set(to('n2'), signal({ native: 'camera' })));
    await assertFails(set(to('n3'), signal({ native: 'outro' })));
    await assertFails(set(to('n4'), signal({ native: true })));
    await assertFails(set(to('n5'), signal({ native: 'screen', nonce: 'a'.repeat(65) })));
    await assertFails(set(to('n6'), signal({ native: 'screen', nonce: 1 })));
    const live = { startedAt: 1, streamId: 'abc' };
    await assertSucceeds(set(ref(member(), 'rooms/geral/streams/member/screen'), { ...live, native: true }));
    await assertFails(set(ref(member(), 'rooms/geral/streams/member/screen'), { ...live, native: 'sim' }));
    await assertSucceeds(set(ref(member(), 'rooms/geral/streams/member/screen'), { ...live, native: true, sound: true }));
    await assertFails(set(ref(member(), 'rooms/geral/streams/member/screen'), { ...live, native: true, sound: 'alto' }));
    // Ninguém marca a live dos outros como nativa.
    await assertFails(set(ref(member(), 'rooms/geral/streams/owner/screen'), { ...live, native: true }));
  });
  test('destinatário limpa a própria caixa em lote', async () => {
    await assertFails(update(ref(member(), 'rooms/geral'), { 'signals/owner/member/m1': null }));
    await assertSucceeds(update(ref(owner(), 'rooms/geral'), { 'signals/owner/member/m1': null }));
  });
});

describe('cargos personalizados (grupos)', () => {
  test('o índice mostra só ids; nomes de categorias de outro grupo ficam ocultos', async () => {
    await assertSucceeds(get(ref(member(), 'community/categoryIds')));
    await assertSucceeds(get(ref(member(), 'community/categories/grupoA')));
    await assertFails(get(ref(member(), 'community/categories/grupoB')));
    await assertFails(get(ref(member(), 'community/categories')));
  });
  test('canais herdam o cargo da categoria', async () => {
    await assertSucceeds(get(ref(member(), 'community/channels/canalA')));
    await assertFails(get(ref(member(), 'community/channels/canalB')));
    await assertSucceeds(get(ref(member(), 'rooms/canalA/members')));
    await assertFails(get(ref(member(), 'rooms/canalB/members')));
    await assertFails(set(ref(member(), 'rooms/canalB/members/member'), { joinedAt: 1 }));
  });
  test('canais sem cargo continuam visíveis para todos', async () => {
    await assertSucceeds(get(ref(member(), 'rooms/geral/members')));
  });
  test('ganhar o cargo libera a categoria na hora', async () => {
    await assertSucceeds(set(ref(owner(), 'community/memberRoles/member/trampo'), true));
    await assertSucceeds(get(ref(member(), 'community/categories/grupoB')));
    await assertSucceeds(get(ref(member(), 'rooms/canalB/members')));
  });
  test('canal pode exigir um cargo próprio dentro da categoria', async () => {
    await env.withSecurityRulesDisabled((ctx) =>
      set(ref(ctx.database(), 'community/channelRoles/canalA'), ['trampo']),
    );
    await assertSucceeds(get(ref(member(), 'community/categories/grupoA')));
    await assertFails(get(ref(member(), 'community/channels/canalA')));
    await assertFails(get(ref(member(), 'rooms/canalA/members')));
  });
  test('qualquer um dos cargos marcados libera', async () => {
    await env.withSecurityRulesDisabled((ctx) =>
      set(ref(ctx.database(), 'community/categoryRoles/grupoB'), ['outro', 'faculdade']),
    );
    await assertSucceeds(get(ref(member(), 'community/categories/grupoB')));
  });
  test('só o proprietário vê tudo; administrador segue os cargos', async () => {
    await assertFails(get(ref(admin(), 'community/categories/grupoB')));
    await assertFails(get(ref(admin(), 'community/channels/canalB')));
    await assertFails(get(ref(admin(), 'rooms/canalB/members')));
    await assertFails(set(ref(admin(), 'rooms/canalB/members/admin'), { joinedAt: 1 }));
    await assertSucceeds(get(ref(owner(), 'community/channels/canalA')));
    await assertSucceeds(get(ref(owner(), 'rooms/canalB/members')));
    // Com o cargo, o administrador entra como qualquer pessoa do grupo.
    await assertSucceeds(set(ref(owner(), 'community/memberRoles/admin/trampo'), true));
    await assertSucceeds(get(ref(admin(), 'community/categories/grupoB')));
    await assertSucceeds(get(ref(admin(), 'rooms/canalB/members')));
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
    await assertFails(set(ref(admin(), 'community/channels/canalB'), channel));
    await assertFails(update(ref(admin(), 'community/channels/canalB'), { name: 'Hackeado' }));
    await assertFails(
      update(ref(admin(), 'community'), { 'channels/canalB': null, 'categoryChannels/grupoB/canalB': null }),
    );
    await assertFails(remove(ref(admin(), 'community/categoryChannels/grupoB/canalB')));
    await assertFails(remove(ref(admin(), 'community/categoryChannels/grupoB')));
    await assertFails(remove(ref(admin(), 'community/roleCategories/trampo/grupoB')));
    await assertFails(update(ref(admin(), 'community/categories/grupoB'), { name: 'Hackeado' }));
    await assertFails(set(ref(admin(), 'community/channelAccess/canalB'), 'admin'));
    await assertFails(set(ref(admin(), 'community/categoryAccess/grupoB'), 'admin'));
    await env.withSecurityRulesDisabled((ctx) =>
      set(ref(ctx.database(), 'rooms/canalB/members/outro'), { joinedAt: 1 }),
    );
    await assertFails(remove(ref(admin(), 'rooms/canalB/members/outro')));
    // O que ele enxerga (ou cria) continua com ele; o proprietário mexe em tudo.
    await assertSucceeds(update(ref(admin(), 'community/channels/staff'), { name: 'Equipe' }));
    await assertSucceeds(
      update(ref(admin(), 'community'), {
        'channels/novo': { ...channel, categoryId: 'lives' },
        'categoryChannels/lives/novo': true,
      }),
    );
    await assertSucceeds(
      update(ref(admin(), 'community'), { 'channels/novo': null, 'categoryChannels/lives/novo': null }),
    );
    await assertSucceeds(update(ref(owner(), 'community/channels/canalB'), { name: 'B2' }));
    await assertSucceeds(remove(ref(owner(), 'rooms/canalB/members/outro')));
  });
  test('um grupo não enxerga quem é do outro nem o nome dele', async () => {
    // Cargos das pessoas: cada um lê só os próprios.
    await assertSucceeds(get(ref(member(), 'community/memberRoles/member')));
    await assertFails(get(ref(member(), 'community/memberRoles/outro')));
    await assertFails(get(ref(member(), 'community/memberRoles')));
    await assertFails(get(ref(admin(), 'community/memberRoles')));
    await assertSucceeds(get(ref(owner(), 'community/memberRoles')));
    // Quem tem cada cargo: os colegas do mesmo grupo veem a lista dele (é a barra de pessoas), e só dele.
    await assertSucceeds(get(ref(member(), 'community/roleMembers/faculdade')));
    await assertFails(get(ref(member(), 'community/roleMembers/trampo')));
    await assertSucceeds(get(ref(as('outro'), 'community/roleMembers/trampo')));
    await assertFails(get(ref(as('outro'), 'community/roleMembers/faculdade')));
    await assertFails(get(ref(member(), 'community/roleMembers')));
    await assertFails(get(ref(admin(), 'community/roleMembers/faculdade')));
    await assertSucceeds(get(ref(owner(), 'community/roleMembers')));
    // Nome e cor do cargo: só o proprietário, nem quem tem o cargo (ninguém descobre que há outros grupos).
    await assertFails(get(ref(member(), 'community/roleDefs/faculdade')));
    await assertFails(get(ref(member(), 'community/roleDefs/trampo')));
    await assertFails(get(ref(member(), 'community/roleDefs')));
    await assertFails(get(ref(admin(), 'community/roleDefs')));
    await assertSucceeds(get(ref(owner(), 'community/roleDefs')));
  });
  // O que o dono pediu em 04/12/2026: um cargo que só ele e quem tem enxergam, "mesmo sendo admin".
  // "trampo" é o cargo fechado (categoria grupoB, canal canalB, pessoa "outro"); "admin" não tem o cargo.
  test('cargo fechado: administrador de fora não vê nome, pessoas, canais, sala, fila, convite nem bloqueios', async () => {
    await env.withSecurityRulesDisabled((ctx) =>
      update(ref(ctx.database(), '/'), {
        'community/channelRoles/canalB': ['trampo'],
        'community/roleChannels/trampo/canalB': true,
        'community/categoryChannels/grupoB/canalB': null,
        'community/channelAccess/canalB': 'member',
        'community/roleRequests/trampo/alguem': { email: 'alguem@example.com', createdAt: 1 },
        'community/roleBans/trampo/fulano': 1,
        'rooms/canalB/members/outro': { joinedAt: 1 },
        'rooms/canalB/streams/outro': { screen: { startedAt: 1, streamId: 's9' } },
      }),
    );
    for (const who of [admin, member]) {
      // O cargo em si: nome e cor, quem tem, e os cargos de quem tem.
      await assertFails(get(ref(who(), 'community/roleDefs/trampo')));
      await assertFails(get(ref(who(), 'community/roleMembers/trampo')));
      await assertFails(get(ref(who(), 'community/memberRoles/outro')));
      // O que é do cargo: categoria, canal e quem está (ou transmite) na sala.
      await assertFails(get(ref(who(), 'community/categories/grupoB')));
      await assertFails(get(ref(who(), 'community/channels/canalB')));
      await assertFails(get(ref(who(), 'rooms/canalB/members')));
      await assertFails(get(ref(who(), 'rooms/canalB/streams')));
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
        await assertFails(get(ref(who(), 'community/' + path)));
      const open = (await get(ref(who(), 'community/categoryIds'))).val();
      if ('grupoB' in open || 'grupoA' in open) throw Error('categoria de cargo listada em categoryIds');
      // A entrada do cargo: fila de pedidos, convite atual, bloqueados e quem cuida dele.
      await assertFails(get(ref(who(), 'community/roleRequests/trampo')));
      await assertFails(get(ref(who(), 'community/roleInvites/trampo')));
      await assertFails(get(ref(who(), 'community/roleBans/trampo')));
      await assertFails(get(ref(who(), 'community/managers/gerente')));
      // E não se coloca nele, nem abre o que é dele para si.
      const self = who === admin ? 'admin' : 'member';
      await assertFails(set(ref(who(), `community/memberRoles/${self}/trampo`), true));
      await assertFails(set(ref(who(), `community/roleMembers/trampo/${self}`), true));
      await assertFails(remove(ref(who(), 'community/categoryRoles/grupoB')));
      await assertFails(remove(ref(who(), 'community/channelRoles/canalB')));
      await assertFails(set(ref(who(), `rooms/canalB/members/${self}`), { joinedAt: 1 }));
    }
    // Quem tem o cargo vê os canais e os colegas, mas nem ele lê o nome do cargo. O proprietário vê tudo.
    await assertSucceeds(get(ref(as('outro'), 'community/channels/canalB')));
    await assertSucceeds(get(ref(as('outro'), 'rooms/canalB/members')));
    await assertSucceeds(get(ref(as('outro'), 'community/roleMembers/trampo')));
    await assertFails(get(ref(as('outro'), 'community/roleDefs/trampo')));
    // Quem tem o cargo acha a categoria e o canal pelos índices do próprio cargo, e só por eles.
    await assertSucceeds(get(ref(as('outro'), 'community/roleCategories/trampo')));
    await assertSucceeds(get(ref(as('outro'), 'community/roleChannels/trampo')));
    await assertSucceeds(get(ref(as('outro'), 'community/categoryChannels/grupoB')));
    await assertFails(get(ref(as('outro'), 'community/roleCategories/faculdade')));
    await assertFails(get(ref(as('outro'), 'community/categoryChannels/grupoA')));
    await assertFails(get(ref(as('outro'), 'community/categoryRoles/grupoB')));
    await assertFails(get(ref(as('outro'), 'community/channelRoles/canalB')));
    await assertSucceeds(get(ref(owner(), 'community/roleDefs/trampo')));
    await assertSucceeds(get(ref(owner(), 'rooms/canalB/members')));
    for (const path of ['roleCategories', 'roleChannels', 'categoryChannels', 'categoryRoles', 'channelRoles', 'categories', 'channels', 'categoryAccess', 'channelAccess'])
      await assertSucceeds(get(ref(owner(), 'community/' + path)));
  });
  test('só o proprietário lista a comunidade; os demais leem uma pessoa por vez', async () => {
    for (const path of ['profiles', 'avatars', 'roles', 'netAdmins']) {
      await assertFails(get(ref(member(), 'community/' + path)));
      await assertFails(get(ref(admin(), 'community/' + path)));
      await assertSucceeds(get(ref(owner(), 'community/' + path)));
    }
    await assertSucceeds(get(ref(member(), 'community/profiles/outro')));
    await assertSucceeds(get(ref(member(), 'community/avatars/outro')));
    await assertFails(get(ref(pending(), 'community/profiles/outro')));
    // Nível e permissão de rede: só os próprios.
    await assertSucceeds(get(ref(member(), 'community/roles/member')));
    await assertFails(get(ref(member(), 'community/roles/admin')));
    await assertSucceeds(get(ref(member(), 'community/netAdmins/member')));
    await assertFails(get(ref(member(), 'community/netAdmins/admin')));
  });
  test('o índice cargo → pessoas: só o proprietário grava; quem ganha o cargo passa a ler o dele', async () => {
    await assertFails(set(ref(member(), 'community/roleMembers/trampo/member'), true));
    await assertFails(set(ref(admin(), 'community/roleMembers/trampo/admin'), true));
    await assertFails(set(ref(owner(), 'community/roleMembers/trampo/member'), 'sim'));
    await assertSucceeds(
      update(ref(owner(), 'community'), {
        'memberRoles/member/trampo': true,
        'roleMembers/trampo/member': true,
      }),
    );
    // Antes de ganhar o cargo a lista era recusada (ver o teste acima); agora é dele também.
    await assertSucceeds(get(ref(member(), 'community/roleMembers/trampo')));
    await assertSucceeds(get(ref(member(), 'community/memberRoles/member')));
    await assertSucceeds(get(ref(owner(), 'community/roleMembers/trampo')));
    await assertSucceeds(
      update(ref(owner(), 'community'), { 'roleDefs/trampo': null, 'roleMembers/trampo': null }),
    );
  });
  test('aprovar já num grupo e revogar tirando nível e cargos é do proprietário', async () => {
    const approve = {
      'approved/pending': true,
      'roles/pending': null,
      'memberRoles/pending': { trampo: true },
      'roleMembers/trampo/pending': true,
    };
    await assertFails(update(ref(admin(), 'community'), approve));
    await assertSucceeds(update(ref(owner(), 'community'), approve));
    await assertSucceeds(get(ref(pending(), 'community/channels/canalB')));
    await assertFails(get(ref(pending(), 'community/channels/canalA')));
    const revoke = {
      'approved/admin': null,
      'roles/admin': null,
      'netAdmins/admin': null,
      'memberRoles/admin': null,
      'roleMembers/trampo/admin': null,
    };
    await assertFails(update(ref(member(), 'community'), revoke));
    await assertSucceeds(update(ref(owner(), 'community'), revoke));
    await assertFails(get(ref(admin(), 'rooms/geral/members')));
    // O proprietário não revoga a si mesmo.
    await assertFails(update(ref(owner(), 'community'), { 'approved/owner': null, 'roles/owner': null }));
  });
  test('sala de canal apagado pode ser limpa; sala de canal que existe, não', async () => {
    await env.withSecurityRulesDisabled((ctx) =>
      set(ref(ctx.database(), 'rooms/sumiu'), {
        members: { member: { joinedAt: 1 } },
        streams: { member: { screen: { startedAt: 1, streamId: 's9' } } },
      }),
    );
    await assertFails(remove(ref(member(), 'rooms/sumiu')));
    await assertFails(remove(ref(admin(), 'rooms/geral')));
    await assertFails(remove(ref(owner(), 'rooms/geral')));
    await assertFails(remove(ref(owner(), 'rooms/vip')));
    await assertFails(set(ref(admin(), 'rooms/sumiu/members/admin'), { joinedAt: 1 }));
    await assertSucceeds(remove(ref(admin(), 'rooms/sumiu')));
  });
  test('somente o proprietário cria e atribui cargos', async () => {
    const role = { name: 'Novo', color: '#ff0000', createdAt: 1 };
    await assertFails(set(ref(member(), 'community/memberRoles/member/trampo'), true));
    await assertFails(set(ref(admin(), 'community/memberRoles/member/trampo'), true));
    await assertFails(set(ref(admin(), 'community/roleDefs/novo'), role));
    await assertFails(set(ref(admin(), 'community/categoryRoles/grupoA'), ['trampo']));
    await assertSucceeds(set(ref(owner(), 'community/roleDefs/novo'), role));
    await assertSucceeds(set(ref(owner(), 'community/categoryRoles/grupoA'), ['trampo', 'novo']));
  });
  test('excluir um cargo: o proprietário apaga tudo o que é dele numa gravação', async () => {
    // É o que o botão "Excluir cargo" grava. A fila de pedidos e a lista de bloqueados saem inteiras.
    await env.withSecurityRulesDisabled((ctx) =>
      update(ref(ctx.database(), 'community'), {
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
    await assertFails(update(ref(admin(), 'community'), gone));
    await assertFails(update(ref(as('gerente'), 'community'), gone));
    await assertFails(remove(ref(as('gerente'), 'community/roleRequests/trampo')));
    await assertFails(remove(ref(as('gerente'), 'community/roleBans/trampo')));
    // Nem o proprietário grava uma fila ou lista inteira: só apaga.
    await assertFails(set(ref(owner(), 'community/roleBans/trampo'), { fulano: 'sempre' }));
    await assertSucceeds(update(ref(owner(), 'community'), gone));
  });
  test('validação de cargos', async () => {
    await assertFails(set(ref(owner(), 'community/roleDefs/x'), { name: 'X', color: 'roxo', createdAt: 1 }));
    await assertFails(
      set(ref(owner(), 'community/roleDefs/x'), { name: 'Ok', color: '#123456', createdAt: 1, admin: true }),
    );
    await assertFails(set(ref(owner(), 'community/categoryRoles/grupoA'), { 7: 'trampo' }));
    await assertFails(set(ref(owner(), 'community/memberRoles/member/trampo'), 'sim'));
  });
});

describe('índices de categorias e canais', () => {
  const channel = { name: 'Xis', description: '', createdBy: 'owner', createdAt: 1, visibility: 'public', enabled: true };
  test('cada um lê só os índices do que enxerga', async () => {
    // "member" tem o cargo faculdade (categoria grupoA); a categoria vipcat é só do proprietário.
    await assertSucceeds(get(ref(member(), 'community/categoryIds')));
    await assertSucceeds(get(ref(member(), 'community/roleCategories/faculdade')));
    await assertSucceeds(get(ref(member(), 'community/roleChannels/faculdade')));
    await assertSucceeds(get(ref(member(), 'community/categoryChannels/grupoA')));
    await assertSucceeds(get(ref(member(), 'community/categoryChannels/lives')));
    await assertFails(get(ref(member(), 'community/categoryChannels/vipcat')));
    await assertFails(get(ref(member(), 'community/categoryChannels/grupoB')));
    await assertFails(get(ref(admin(), 'community/categoryChannels/vipcat')));
    await assertSucceeds(get(ref(owner(), 'community/categoryChannels/vipcat')));
    // Quem cuida de um cargo, mesmo sem tê-lo, lê os índices dele (e só dele).
    await assertSucceeds(get(ref(as('gerente'), 'community/roleCategories/trampo')));
    await assertFails(get(ref(as('gerente'), 'community/roleCategories/faculdade')));
    // Quem não foi aprovado não lê índice nenhum.
    await assertFails(get(ref(pending(), 'community/categoryIds')));
    await assertFails(get(ref(pending(), 'community/categoryChannels/lives')));
    // O índice antigo, com todos os canais, não existe mais para ninguém.
    await assertFails(get(ref(owner(), 'community/channelIds')));
    await assertFails(set(ref(owner(), 'community/channelIds/canalA'), true));
  });
  test('categoria padrão presa a um cargo: quem está fora não lê nem a lista de canais dela', async () => {
    await env.withSecurityRulesDisabled((ctx) =>
      set(ref(ctx.database(), 'community/categoryRoles/lives'), ['trampo']),
    );
    // O app pergunta direto pela categoria padrão e pelos canais do sistema: recusado para quem não tem.
    await assertFails(get(ref(member(), 'community/categories/lives')));
    await assertFails(get(ref(member(), 'community/channels/geral')));
    await assertFails(get(ref(member(), 'community/categoryChannels/lives')));
    await assertSucceeds(get(ref(as('outro'), 'community/categories/lives')));
    await assertSucceeds(get(ref(as('outro'), 'community/channels/geral')));
    await assertSucceeds(get(ref(as('outro'), 'community/categoryChannels/lives')));
  });
  test('nível de acesso: só a equipe lê, e só do que enxerga', async () => {
    await assertSucceeds(get(ref(admin(), 'community/channelAccess/staff')));
    await assertSucceeds(get(ref(admin(), 'community/categoryAccess/lives')));
    await assertFails(get(ref(admin(), 'community/categoryAccess/vipcat')));
    await assertFails(get(ref(admin(), 'community/channelAccess/vip')));
    await assertFails(get(ref(member(), 'community/channelAccess/staff')));
    await assertFails(get(ref(member(), 'community/channelAccess/canalA')));
    await assertFails(get(ref(admin(), 'community/channelAccess')));
    await assertSucceeds(get(ref(owner(), 'community/categoryAccess')));
  });
  test('os índices só aceitam o que é verdade', async () => {
    // categoryIds: só categoria que existe e sem cargo.
    await assertFails(set(ref(owner(), 'community/categoryIds/grupoA'), 2));
    await assertFails(set(ref(owner(), 'community/categoryIds/fantasma'), 2));
    await assertFails(set(ref(owner(), 'community/categoryIds/vipcat'), 'primeiro'));
    await assertSucceeds(
      update(ref(owner(), 'community'), { 'categoryRoles/grupoA': null, 'categoryIds/grupoA': 2 }),
    );
    // categoryChannels: o canal tem de existir, ser daquela categoria e não ter cargo próprio.
    await assertFails(set(ref(owner(), 'community/categoryChannels/grupoA/canalB'), true));
    await assertFails(set(ref(owner(), 'community/categoryChannels/grupoA/fantasma'), true));
    await assertFails(set(ref(owner(), 'community/categoryChannels/lives/canalA'), true));
    await assertFails(set(ref(owner(), 'community/categoryChannels/lives/staff'), 1));
    await assertSucceeds(set(ref(owner(), 'community/categoryChannels/lives/staff'), true));
    await assertFails(
      update(ref(owner(), 'community'), { 'channelRoles/canalA': ['trampo'], 'categoryChannels/grupoA/canalA': true }),
    );
    // Mover um canal: o campo e a entrada da categoria nova vão juntos; a antiga sai depois.
    await assertFails(set(ref(owner(), 'community/categoryChannels/grupoA/vip'), true));
    await assertSucceeds(
      update(ref(owner(), 'community'), { 'channels/vip/categoryId': 'grupoA', 'categoryChannels/grupoA/vip': true }),
    );
    await assertSucceeds(remove(ref(owner(), 'community/categoryChannels/vipcat/vip')));
    // Canal novo do administrador entra no índice da categoria que ele enxerga, e só dela.
    await assertFails(
      update(ref(admin(), 'community'), {
        'channels/novo': { ...channel, categoryId: 'lives' },
        'categoryChannels/grupoB/novo': true,
      }),
    );
    await assertFails(set(ref(member(), 'community/categoryChannels/lives/staff'), true));
  });
  test('canal com cargo próprio: índice do cargo, gravado pelo proprietário', async () => {
    await assertFails(set(ref(admin(), 'community/roleChannels/trampo/canalB'), true));
    await assertFails(set(ref(as('outro'), 'community/roleChannels/trampo/canalB'), true));
    await assertFails(set(ref(owner(), 'community/roleChannels/trampo/canalB'), 'sim'));
    await assertSucceeds(
      update(ref(owner(), 'community'), {
        'channelRoles/canalB': ['trampo'],
        'roleChannels/trampo/canalB': true,
        'categoryChannels/grupoB/canalB': null,
      }),
    );
    // Administrador que tem o cargo apaga o canal e a entrada dele; a entrada sozinha, não.
    await env.withSecurityRulesDisabled((ctx) => set(ref(ctx.database(), 'community/memberRoles/admin/trampo'), true));
    await assertFails(remove(ref(admin(), 'community/roleChannels/trampo/canalB')));
    await assertSucceeds(
      update(ref(admin(), 'community'), {
        'channels/canalB': null,
        'categoryChannels/grupoB/canalB': null,
        'roleChannels/trampo/canalB': null,
      }),
    );
  });
  test('carimbo de permissões: a equipe grava um número, todo aprovado lê', async () => {
    await assertSucceeds(set(ref(admin(), 'community/accessRev'), 5));
    await assertSucceeds(
      update(ref(admin(), 'community'), { 'channelAccess/geral': 'admin', accessRev: { '.sv': 'timestamp' } }),
    );
    await assertFails(set(ref(admin(), 'community/accessRev'), 'agora'));
    await assertFails(set(ref(member(), 'community/accessRev'), 6));
    await assertSucceeds(get(ref(member(), 'community/accessRev')));
    await assertFails(get(ref(pending(), 'community/accessRev')));
  });
});

describe('gerentes de cargo', () => {
  test('cada um lê só a própria gerência; só o proprietário escolhe gerentes', async () => {
    await assertSucceeds(get(ref(as('gerente'), 'community/managers/gerente')));
    await assertFails(get(ref(as('gerente'), 'community/managers/porteiro')));
    await assertFails(get(ref(as('gerente'), 'community/managers')));
    await assertSucceeds(get(ref(owner(), 'community/managers')));
    await assertFails(set(ref(as('gerente'), 'community/managers/gerente/faculdade'), { accept: true }));
    await assertFails(set(ref(admin(), 'community/managers/admin/trampo'), { accept: true }));
    await assertSucceeds(set(ref(owner(), 'community/managers/member/faculdade'), { accept: true }));
    await assertFails(set(ref(owner(), 'community/managers/member/faculdade'), { accept: true, tudo: true }));
    await assertFails(set(ref(owner(), 'community/managers/member/faculdade'), { accept: 'sim' }));
  });
  test('gerente vê o cargo dele (nome, cor e pessoas) e nada dos outros', async () => {
    await assertSucceeds(get(ref(as('gerente'), 'community/roleDefs/trampo')));
    await assertSucceeds(get(ref(as('gerente'), 'community/roleMembers/trampo')));
    await assertFails(get(ref(as('gerente'), 'community/roleDefs/faculdade')));
    await assertFails(get(ref(as('gerente'), 'community/roleMembers/faculdade')));
    await assertFails(get(ref(as('gerente'), 'community/roleDefs')));
    await assertFails(get(ref(as('gerente'), 'community/roleMembers')));
    await assertFails(get(ref(as('gerente'), 'community/memberRoles/member')));
    await assertFails(get(ref(as('gerente'), 'community/requests')));
    // Não vê o que é do outro grupo.
    await assertFails(get(ref(as('gerente'), 'community/categories/grupoA')));
    await assertFails(get(ref(as('gerente'), 'rooms/canalA/members')));
    // E não mexe no cargo em si.
    await assertFails(update(ref(as('gerente'), 'community/roleDefs/trampo'), { name: 'Meu' }));
  });
  test('gerente tira pessoas do cargo dele; quem só aceita pedidos não tira', async () => {
    const leave = { 'memberRoles/outro/trampo': null, 'roleMembers/trampo/outro': null };
    await assertFails(update(ref(as('porteiro'), 'community'), leave));
    await assertFails(update(ref(member(), 'community'), leave));
    await assertSucceeds(update(ref(as('gerente'), 'community'), leave));
    // Nunca de outro cargo, e nunca pondo alguém que não pediu.
    await assertFails(
      update(ref(as('gerente'), 'community'), { 'memberRoles/member/faculdade': null, 'roleMembers/faculdade/member': null }),
    );
    await assertFails(
      update(ref(as('gerente'), 'community'), { 'memberRoles/member/trampo': true, 'roleMembers/trampo/member': true }),
    );
    await assertFails(set(ref(as('gerente'), 'community/memberRoles/gerente/faculdade'), true));
  });
  test('gerente não tira o proprietário nem mexe em nível, aprovação ou apelido', async () => {
    await env.withSecurityRulesDisabled((ctx) =>
      update(ref(ctx.database(), 'community'), { 'memberRoles/owner/trampo': true, 'roleMembers/trampo/owner': true }),
    );
    await assertFails(
      update(ref(as('gerente'), 'community'), { 'memberRoles/owner/trampo': null, 'roleMembers/trampo/owner': null }),
    );
    await assertFails(set(ref(as('gerente'), 'community/roles/outro'), 'admin'));
    await assertFails(set(ref(as('gerente'), 'community/approved/outro'), false));
    await assertFails(remove(ref(as('gerente'), 'community/approved/outro')));
    await assertFails(set(ref(as('gerente'), 'community/nicks/outro'), 'Apelido'));
    await assertFails(set(ref(as('gerente'), 'community/banned/outro'), { at: 1 }));
  });
});

describe('convites e pedidos por cargo', () => {
  const request = (uid, extra = {}) => ({ email: uid + '@example.com', createdAt: 1, ...extra });
  const invited = { invite: 'convite-trampo-0001', roleId: 'trampo' };
  const ask = (uid) =>
    update(ref(as(uid), 'community'), {
      ['requests/' + uid]: request(uid, { ...invited, name: 'Pessoa Nova' }),
      ['roleRequests/trampo/' + uid]: request(uid, { name: 'Pessoa Nova' }),
    });
  test('quem tem o código lê para qual cargo é; ninguém lista os convites', async () => {
    await assertSucceeds(get(ref(as('novo'), 'community/invites/convite-trampo-0001')));
    await assertFails(get(ref(as('novo'), 'community/invites')));
    await assertFails(get(ref(as('gerente'), 'community/invites')));
    await assertFails(get(ref(env.unauthenticatedContext().database(), 'community/invites/convite-trampo-0001')));
    // O código em vigor: só quem aceita pedidos do cargo (e o proprietário).
    await assertSucceeds(get(ref(as('porteiro'), 'community/roleInvites/trampo')));
    await assertFails(get(ref(member(), 'community/roleInvites/trampo')));
    await assertFails(get(ref(as('porteiro'), 'community/roleInvites/faculdade')));
  });
  test('pedido com convite entra na fila do cargo; o cargo tem de ser o do convite', async () => {
    await assertSucceeds(ask('novo'));
    // Cargo diferente do convite, convite inexistente ou fila de outro cargo: recusado.
    await assertFails(set(ref(as('nova2'), 'community/requests/nova2'), request('nova2', { ...invited, roleId: 'faculdade' })));
    await assertFails(set(ref(as('nova2'), 'community/requests/nova2'), request('nova2', { invite: 'nao-existe-00000', roleId: 'trampo' })));
    await assertFails(set(ref(as('nova2'), 'community/requests/nova2'), request('nova2', { roleId: 'trampo' })));
    await assertFails(
      update(ref(as('nova2'), 'community'), {
        'requests/nova2': request('nova2', invited),
        'roleRequests/faculdade/nova2': request('nova2'),
      }),
    );
    // Sem pedido apontando para o cargo, ninguém entra na fila dele.
    await assertFails(set(ref(as('nova2'), 'community/roleRequests/trampo/nova2'), request('nova2')));
    // Nem em nome de outra pessoa.
    await assertFails(set(ref(as('nova2'), 'community/roleRequests/trampo/novo'), request('novo')));
    // Pedido sem convite continua valendo (só o proprietário vê).
    await assertSucceeds(set(ref(as('nova2'), 'community/requests/nova2'), request('nova2')));
  });
  test('a fila de um cargo é lida só por quem aceita pedidos dele', async () => {
    await ask('novo');
    await assertSucceeds(get(ref(as('porteiro'), 'community/roleRequests/trampo')));
    await assertSucceeds(get(ref(as('gerente'), 'community/roleRequests/trampo')));
    await assertSucceeds(get(ref(owner(), 'community/roleRequests')));
    await assertFails(get(ref(as('porteiro'), 'community/roleRequests/faculdade')));
    await assertFails(get(ref(as('porteiro'), 'community/roleRequests')));
    await assertFails(get(ref(member(), 'community/roleRequests/trampo')));
    await assertFails(get(ref(as('outro'), 'community/roleRequests/trampo')));
    await assertFails(get(ref(as('porteiro'), 'community/requests')));
    // Quem pediu lê o próprio pedido.
    await assertSucceeds(get(ref(as('novo'), 'community/requests/novo')));
    await assertFails(get(ref(as('nova2'), 'community/requests/novo')));
  });
  test('quem aceita pedidos aprova a pessoa só no cargo que ela pediu', async () => {
    await ask('novo');
    const approve = (extra = {}) => ({
      'approved/novo': true,
      'memberRoles/novo/trampo': true,
      'roleMembers/trampo/novo': true,
      'roleRequests/trampo/novo': null,
      'requests/novo': null,
      ...extra,
    });
    // Quem não aceita por este cargo não aprova.
    await assertFails(update(ref(member(), 'community'), approve()));
    await assertFails(update(ref(admin(), 'community'), approve()));
    // Nem dá outro cargo, nível ou gerência de carona.
    await assertFails(update(ref(as('porteiro'), 'community'), approve({ 'memberRoles/novo/faculdade': true })));
    await assertFails(update(ref(as('porteiro'), 'community'), approve({ 'roles/novo': 'admin' })));
    await assertFails(update(ref(as('porteiro'), 'community'), approve({ 'managers/novo/trampo': { accept: true } })));
    await assertSucceeds(update(ref(as('porteiro'), 'community'), approve()));
    // Aprovada, a pessoa vê o grupo dela e só ele.
    await assertSucceeds(get(ref(as('novo'), 'community/categories/grupoB')));
    await assertSucceeds(get(ref(as('novo'), 'community/roleMembers/trampo')));
    await assertFails(get(ref(as('novo'), 'community/categories/grupoA')));
    await assertFails(get(ref(as('novo'), 'community/roleMembers/faculdade')));
  });
  test('quem aceita pedidos não aprova quem não pediu o cargo dele', async () => {
    // "pending" pediu sem convite: só o proprietário decide.
    await assertFails(set(ref(as('porteiro'), 'community/approved/pending'), true));
    await assertFails(
      update(ref(as('porteiro'), 'community'), {
        'approved/pending': true,
        'memberRoles/pending/trampo': true,
        'roleMembers/trampo/pending': true,
      }),
    );
    await assertFails(remove(ref(as('porteiro'), 'community/requests/pending')));
  });
  test('recusar: quem aceita pedidos do cargo apaga o pedido; a pessoa pode desistir', async () => {
    await ask('novo');
    const reject = { 'roleRequests/trampo/novo': null, 'requests/novo': null };
    await assertFails(update(ref(member(), 'community'), reject));
    await assertSucceeds(update(ref(as('porteiro'), 'community'), reject));
    await ask('novo');
    await assertSucceeds(update(ref(as('novo'), 'community'), reject));
  });
  test('convite: o proprietário e quem aceita pedidos do cargo criam e trocam; o código é do cargo', async () => {
    const invite = (by, roleId = 'trampo') => ({ roleId, createdBy: by, createdAt: 2 });
    const swap = (by, roleId = 'trampo') => ({
      'invites/convite-trampo-0002': invite(by, roleId),
      'invites/convite-trampo-0001': null,
      ['roleInvites/' + roleId]: 'convite-trampo-0002',
    });
    await assertFails(update(ref(member(), 'community'), swap('member')));
    await assertFails(update(ref(as('porteiro'), 'community'), swap('porteiro', 'faculdade')));
    await assertFails(set(ref(as('porteiro'), 'community/invites/curto'), invite('porteiro')));
    await assertFails(set(ref(as('porteiro'), 'community/invites/convite-trampo-0003'), invite('owner')));
    await assertFails(set(ref(owner(), 'community/invites/convite-fantasma-01'), invite('owner', 'nao-existe')));
    // O código em vigor não pode apontar para convite de outro cargo.
    await assertFails(set(ref(as('porteiro'), 'community/roleInvites/trampo'), 'nao-existe-00000'));
    await assertSucceeds(update(ref(as('porteiro'), 'community'), swap('porteiro')));
    await assertSucceeds(set(ref(owner(), 'community/invites/convite-facul-00001'), invite('owner', 'faculdade')));
    await assertSucceeds(remove(ref(owner(), 'community/invites/convite-facul-00001')));
  });
});

describe('banimento', () => {
  test('só o proprietário bane; banido não pede acesso nem é aprovado', async () => {
    await assertFails(set(ref(as('gerente'), 'community/banned/outro'), { at: 1 }));
    await assertFails(set(ref(admin(), 'community/banned/outro'), { at: 1 }));
    await assertFails(set(ref(owner(), 'community/banned/owner'), { at: 1 }));
    await assertSucceeds(
      update(ref(owner(), 'community'), {
        'banned/pending': { at: 1, name: 'Pendente' },
        'requests/pending': null,
      }),
    );
    await assertFails(set(ref(pending(), 'community/requests/pending'), { email: 'pending@example.com', createdAt: 2 }));
    await assertFails(set(ref(owner(), 'community/approved/pending'), true));
    // O banido sabe que está banido; os outros não leem a lista.
    await assertSucceeds(get(ref(pending(), 'community/banned/pending')));
    await assertFails(get(ref(member(), 'community/banned/pending')));
    await assertFails(get(ref(as('gerente'), 'community/banned')));
    await assertSucceeds(get(ref(owner(), 'community/banned')));
    // Tirar o banimento devolve o direito de pedir.
    await assertSucceeds(remove(ref(owner(), 'community/banned/pending')));
    await assertSucceeds(set(ref(pending(), 'community/requests/pending'), { email: 'pending@example.com', createdAt: 2 }));
  });
  test('bloqueio num cargo: quem cuida das pessoas dele bloqueia; o bloqueado não pede aquele cargo de novo', async () => {
    await assertFails(set(ref(as('porteiro'), 'community/roleBans/trampo/outro'), 1));
    await assertFails(set(ref(as('gerente'), 'community/roleBans/faculdade/member'), 1));
    await assertFails(set(ref(as('gerente'), 'community/roleBans/trampo/owner'), 1));
    await assertSucceeds(
      update(ref(as('gerente'), 'community'), {
        'memberRoles/outro/trampo': null,
        'roleMembers/trampo/outro': null,
        'roleBans/trampo/outro': 1,
      }),
    );
    await assertSucceeds(get(ref(as('gerente'), 'community/roleBans/trampo')));
    await assertFails(get(ref(as('porteiro'), 'community/roleBans/trampo')));
    await assertFails(
      set(ref(as('outro'), 'community/requests/outro'), {
        email: 'outro@example.com',
        createdAt: 3,
        invite: 'convite-trampo-0001',
        roleId: 'trampo',
      }),
    );
    await assertSucceeds(remove(ref(as('gerente'), 'community/roleBans/trampo/outro')));
  });
});

describe('presença e apelidos', () => {
  test('cada um marca a própria presença; aprovados leem uma pessoa por vez', async () => {
    await assertSucceeds(set(ref(member(), 'community/presence/member/sessions/s1'), true));
    await assertSucceeds(set(ref(member(), 'community/presence/member/seen'), 123));
    await assertFails(set(ref(member(), 'community/presence/outro/sessions/s1'), true));
    await assertFails(set(ref(member(), 'community/presence/member/sessions/s1'), 'sim'));
    await assertFails(set(ref(member(), 'community/presence/member/outra'), 1));
    await assertSucceeds(get(ref(as('outro'), 'community/presence/member')));
    await assertFails(get(ref(as('outro'), 'community/presence')));
    await assertFails(get(ref(pending(), 'community/presence/member')));
    await assertSucceeds(get(ref(owner(), 'community/presence')));
    await assertSucceeds(remove(ref(member(), 'community/presence/member/sessions/s1')));
  });
  test('conta sem aprovação não grava presença, mas apaga a própria sessão', async () => {
    await assertFails(set(ref(pending(), 'community/presence/pending/sessions/s1'), true));
    await assertFails(set(ref(pending(), 'community/presence/pending/seen'), 123));
    await assertFails(set(ref(pending(), 'community/presence/pending'), { seen: 1 }));
    // Ficou uma sessão de quando a conta ainda tinha acesso: ela mesma consegue tirar.
    await env.withSecurityRulesDisabled((ctx) =>
      set(ref(ctx.database(), 'community/presence/pending/sessions/velha'), true),
    );
    await assertSucceeds(remove(ref(pending(), 'community/presence/pending/sessions/velha')));
  });
  test('status: a marca pública é só ausente ou não perturbe; a escolha fica onde só a própria conta lê', async () => {
    // Marca ao lado do nome (os outros leem junto com a presença).
    await assertSucceeds(set(ref(member(), 'community/presence/member/status'), 'idle'));
    await assertSucceeds(set(ref(member(), 'community/presence/member/status'), 'dnd'));
    await assertFails(set(ref(member(), 'community/presence/member/status'), 'invisible'));
    await assertFails(set(ref(member(), 'community/presence/member/status'), 'online'));
    await assertFails(set(ref(member(), 'community/presence/outro/status'), 'idle'));
    await assertFails(set(ref(pending(), 'community/presence/pending/status'), 'idle'));
    await assertSucceeds(remove(ref(member(), 'community/presence/member/status')));
    // A escolha, com o "invisível": ninguém mais lê, nem o proprietário.
    await assertSucceeds(set(ref(member(), 'community/prefs/member/status'), 'invisible'));
    await assertSucceeds(get(ref(member(), 'community/prefs/member/status')));
    await assertFails(get(ref(as('outro'), 'community/prefs/member')));
    await assertFails(get(ref(as('outro'), 'community/prefs/member/status')));
    await assertFails(get(ref(owner(), 'community/prefs/member')));
    await assertFails(get(ref(owner(), 'community/prefs')));
    await assertFails(set(ref(as('outro'), 'community/prefs/member/status'), 'idle'));
    await assertFails(set(ref(member(), 'community/prefs/member/status'), 'sumido'));
    await assertFails(set(ref(member(), 'community/prefs/member/outra'), 1));
    await assertFails(set(ref(pending(), 'community/prefs/pending/status'), 'invisible'));
    await assertSucceeds(remove(ref(member(), 'community/prefs/member/status')));
  });
  test('apelido: só o proprietário dá; aprovados leem um por vez', async () => {
    await assertFails(set(ref(member(), 'community/nicks/member'), 'Eu Mesmo'));
    await assertFails(set(ref(admin(), 'community/nicks/member'), 'Apelido'));
    await assertFails(set(ref(owner(), 'community/nicks/member'), 'ab'));
    await assertSucceeds(set(ref(owner(), 'community/nicks/member'), 'Apelido'));
    await assertSucceeds(get(ref(as('outro'), 'community/nicks/member')));
    await assertFails(get(ref(as('outro'), 'community/nicks')));
    await assertFails(get(ref(pending(), 'community/nicks/member')));
    await assertSucceeds(remove(ref(owner(), 'community/nicks/member')));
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
    await assertFails(update(ref(admin(), 'community'), create()));
    await assertFails(update(ref(admin(), 'community'), create(['trampo'])));
    await env.withSecurityRulesDisabled((ctx) =>
      update(ref(ctx.database(), 'community'), { 'managers/admin/trampo': { accept: true }, 'memberRoles/admin/trampo': true }),
    );
    await assertFails(update(ref(admin(), 'community'), create(['faculdade'])));
    await assertFails(update(ref(admin(), 'community'), create(['trampo', 'faculdade'])));
    await assertSucceeds(update(ref(admin(), 'community'), create(['trampo'])));
    // Depois de criada, os cargos dela são do proprietário.
    await assertFails(set(ref(admin(), 'community/categoryRoles/novacat'), null));
    await assertFails(set(ref(admin(), 'community/categoryRoles/grupoB'), ['trampo', 'faculdade']));
    // Categoria de um cargo não entra na lista aberta, nem pelo proprietário (o código apareceria a todos).
    await assertFails(set(ref(admin(), 'community/categoryIds/novacat'), 9));
    await assertFails(set(ref(owner(), 'community/categoryIds/novacat'), 9));
    // Só entra no índice do cargo a categoria que está nascendo nesta gravação, e presa àquele cargo.
    await assertFails(set(ref(admin(), 'community/roleCategories/trampo/grupoA'), true));
    await assertFails(set(ref(admin(), 'community/roleCategories/trampo/outracat'), true));
    await assertFails(
      update(ref(admin(), 'community'), {
        'categories/outracat': category,
        'categoryRoles/outracat': ['trampo'],
        'roleCategories/faculdade/outracat': true,
      }),
    );
    // A categoria padrão e uma lista que já existe não são dele: não prende "Lives" ao próprio cargo.
    await assertFails(set(ref(admin(), 'community/categoryRoles/lives'), ['trampo']));
    await assertFails(set(ref(admin(), 'community/categoryRoles/fantasma'), ['trampo']));
    // Apaga a categoria que criou, com as entradas dela nos índices; a entrada sozinha, não.
    await assertFails(remove(ref(admin(), 'community/roleCategories/trampo/novacat')));
    await assertSucceeds(
      update(ref(admin(), 'community'), {
        'categories/novacat': null,
        'categoryIds/novacat': null,
        'categoryChannels/novacat': null,
        'roleCategories/trampo/novacat': null,
      }),
    );
    // O proprietário cria categoria aberta, que entra na lista de todos.
    await assertSucceeds(
      update(ref(owner(), 'community'), { 'categories/aberta': category, 'categoryIds/aberta': 9 }),
    );
  });
  test('canal novo só dentro de categoria que a pessoa enxerga', async () => {
    const channel = { name: 'Xis', description: '', createdBy: 'admin', createdAt: 1, visibility: 'public', enabled: true };
    await assertFails(set(ref(admin(), 'community/channels/escondido'), { ...channel, categoryId: 'grupoB' }));
    await assertFails(set(ref(admin(), 'community/channels/escondido'), { ...channel, categoryId: 'vipcat' }));
    await assertSucceeds(set(ref(admin(), 'community/channels/aberto'), { ...channel, categoryId: 'lives' }));
    await assertSucceeds(set(ref(owner(), 'community/channels/dodono'), { ...channel, categoryId: 'grupoB' }));
  });
});

describe('mover e desconectar pessoas de um canal', () => {
  const enter = (who, uid, room = 'geral') => set(ref(who, `rooms/${room}/members/${uid}`), { joinedAt: 1 });
  test('a equipe ordena a quem está no canal; só o destinatário lê e apaga', async () => {
    await assertSucceeds(enter(member(), 'member'));
    const order = 'rooms/geral/orders/member';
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
    await assertFails(set(ref(admin(), 'rooms/geral/orders/outro'), { by: 'admin', at: 1 }));
    await assertSucceeds(enter(owner(), 'owner'));
    await assertFails(set(ref(admin(), 'rooms/geral/orders/owner'), { by: 'admin', at: 1 }));
    await assertSucceeds(enter(admin(), 'admin'));
    await assertFails(set(ref(admin(), 'rooms/geral/orders/admin'), { by: 'admin', at: 1 }));
    await assertSucceeds(set(ref(owner(), 'rooms/geral/orders/admin'), { by: 'owner', at: 1 }));
  });
  test('administrador não ordena em canal que não enxerga', async () => {
    await env.withSecurityRulesDisabled(async (ctx) => {
      await set(ref(ctx.database(), 'rooms/vip/members/member'), { joinedAt: 1 });
    });
    await assertFails(set(ref(admin(), 'rooms/vip/orders/member'), { by: 'admin', at: 1 }));
    await assertSucceeds(set(ref(owner(), 'rooms/vip/orders/member'), { by: 'owner', at: 1 }));
    // Ordem que sobrou: só quem enxerga o canal limpa.
    await assertFails(remove(ref(admin(), 'rooms/vip/orders/member')));
    await assertSucceeds(remove(ref(owner(), 'rooms/vip/orders/member')));
  });
});

describe('ícones e ordem de canais e categorias', () => {
  test('emoji e posição: grava a equipe que enxerga o lugar, com limites', async () => {
    await assertSucceeds(set(ref(admin(), 'community/channels/staff/icon'), '🎮'));
    await assertSucceeds(set(ref(admin(), 'community/channels/staff/order'), 2000));
    await assertFails(set(ref(admin(), 'community/channels/staff/icon'), 'x'.repeat(17)));
    await assertFails(set(ref(admin(), 'community/channels/staff/icon'), 5));
    await assertFails(set(ref(admin(), 'community/channels/staff/order'), 'primeiro'));
    await assertFails(set(ref(member(), 'community/channels/staff/icon'), '🎮'));
    await assertFails(set(ref(admin(), 'community/channels/vip/icon'), '🎮'));
    await assertSucceeds(set(ref(owner(), 'community/categories/vipcat/icon'), '👑'));
    await assertFails(set(ref(owner(), 'community/categories/vipcat/icon'), 'x'.repeat(17)));
    await assertSucceeds(remove(ref(owner(), 'community/categories/vipcat/icon')));
    // Reordenar categoria aberta: a ordem anda junto no índice que todos leem.
    await assertSucceeds(
      update(ref(owner(), 'community'), { 'categories/vipcat/order': 1000, 'categoryIds/vipcat': 1000 }),
    );
  });
  test('canais e categoria padrão: só o proprietário escolhe o emoji', async () => {
    for (const id of ['lives', 'geral', 'competitivo'])
      await assertSucceeds(set(ref(owner(), 'community/systemIcons/' + id), '🎧'));
    await assertFails(set(ref(owner(), 'community/systemIcons/staff'), '🎧'));
    await assertFails(set(ref(owner(), 'community/systemIcons/geral'), 'x'.repeat(17)));
    await assertFails(set(ref(admin(), 'community/systemIcons/geral'), '🎮'));
    await assertSucceeds(remove(ref(owner(), 'community/systemIcons/geral')));
    await assertSucceeds(get(ref(member(), 'community/systemIcons')));
    await assertFails(get(ref(pending(), 'community/systemIcons')));
  });
});
