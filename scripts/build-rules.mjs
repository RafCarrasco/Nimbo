// Gera database.rules.json a partir de expressões reutilizáveis.
// O RTDB não tem funções nas regras, então montamos as strings aqui para evitar copiar
// a mesma verificação de acesso em cada nó. Rode `npm run rules:build` após editar.
import { writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const SYSTEM_CHANNELS = ['geral', 'competitivo'];
const DEFAULT_CATEGORY = 'lives';

const or = (...parts) => '(' + parts.join(' || ') + ')';
const and = (...parts) => '(' + parts.join(' && ') + ')';

const google = "auth != null && auth.token.firebase.sign_in_provider === 'google.com'";
const role = "root.child('servers/'+$s+'/roles').child(auth.uid).val()";
const isOwner = `${role} === 'owner'`;
const isAdmin = or(isOwner, `${role} === 'admin'`);
const approved = and(google, "root.child('servers/'+$s+'/approved').child(auth.uid).val() === true");
const approvedAdmin = and(approved, isAdmin);
const approvedOwner = and(approved, isOwner);
// O servidor existe (tem dono). Sem isto daria para deixar pedido de entrada em servidor inventado.
const serverExists = "root.child('servers/'+$s+'/meta').exists()";
// O banco como fica depois da gravação, visto da raiz: `n` é a profundidade do nó em que a regra está.
const after = (n) => 'newData' + '.parent()'.repeat(n);

// Dono do Nimbo (a plataforma). Nenhuma regra deixa gravar em platform/owner: só pelo console do Firebase.
const nimboOwner = and(google, "root.child('platform/owner').child(auth.uid).val() === true");
// Id de servidor: `nimbo` (a comunidade que já existia) ou um id gerado pelo banco.
const SERVER_ID = '/^(nimbo|-[A-Za-z0-9_-]{19})$/';
// Membro do Nimbo: quem um administrador do Nimbo aprovou (platform/members). Sem isso a conta não usa o
// app: não lê perfis, fotos, presença nem o servidor de retransmissão, não pede entrada nem entra em
// servidor. Estar num servidor não torna ninguém membro do Nimbo.
const nimboMember = and(google, "root.child('platform/members').child(auth.uid).val() === true");
// Administrador do Nimbo: o dono, ou quem ele nomeou (platform/admins). Aprova e recusa quem pede para
// entrar no Nimbo. Não enxerga os servidores dos outros.
const nimboAdmin = and(
  google,
  or(
    "root.child('platform/owner').child(auth.uid).val() === true",
    "root.child('platform/admins').child(auth.uid).val() === true",
  ),
);
// Código de convite: entra num caminho das regras, então sem barra (apontaria para outro lugar do banco).
const INVITE_CODE = '/^[A-Za-z0-9-]{12,40}$/';

// Id de um servidor novo: sempre gerado pelo banco. `nimbo` não pode ser criado nem apagado.
const NEW_SERVER_ID = '/^-[A-Za-z0-9_-]{19}$/';
// Cada conta é dona de até 3 servidores: ownedServers/{uid}/{0|1|2}. As regras não contam itens, então o
// limite são as posições: criar ocupa uma, e ela só é reaproveitada quando o servidor dela deixa de existir.
const OWNED_SLOTS = ['0', '1', '2'];
// Criação de um servidor: ele não existia e quem grava passa a ser o dono em `meta`. A regra de `meta`
// confere o resto (direito de criar, id, limite, índices), e uma gravação em vários caminhos só passa
// inteira. `n` é a profundidade do nó, a partir da raiz do servidor.
const creating = (n) =>
  and(google, `!${serverExists}`, `${after(n)}.child('meta/createdBy').val() === auth.uid`);
// Sair do servidor: a própria conta, nunca o dono, com a aprovação saindo na mesma gravação.
const leaving = (n) =>
  and(
    approved,
    '$uid === auth.uid',
    '!newData.exists()',
    `${role} !== 'owner'`,
    `!${after(n)}.child('approved').child($uid).exists()`,
  );

// Nível mínimo exigido por um nó de acesso (member | admin | owner). O proprietário sempre passa.
const levelOk = (node) =>
  or(`!${node}.exists()`, `${node}.val() === 'member'`, and(`${node}.val() === 'admin'`, isAdmin), isOwner);

// Cargos personalizados (grupos de amigos). Uma categoria ou canal pode exigir até ROLE_SLOTS cargos,
// guardados em posições fixas ("0".."4") porque as regras não conseguem percorrer listas.
// Sem nenhum cargo marcado, vale só o nível (member/admin/owner). Só o proprietário ignora cargos:
// administrador organiza o que enxerga, mas não entra em grupo do qual não faz parte.
const ROLE_SLOTS = 5;
const slots = Array.from({ length: ROLE_SLOTS }, (_, i) => String(i));
const hasRole = (roleId) => `root.child('servers/'+$s+'/memberRoles').child(auth.uid).child(${roleId}).exists()`;
const rolesOk = (node) =>
  or(
    `!${node}.exists()`,
    isOwner,
    ...slots.map((i) => and(`${node}.child('${i}').exists()`, hasRole(`${node}.child('${i}').val()`))),
  );
const categoryVisible = (id) =>
  and(
    levelOk(`root.child('servers/'+$s+'/categoryAccess').child(${id})`),
    rolesOk(`root.child('servers/'+$s+'/categoryRoles').child(${id})`),
  );

// Visibilidade de um canal (metadados e sala). O guard em categoryId evita child(null), que invalida
// a regra; canal sem categoria pertence à categoria padrão.
const channelVisible = (idVar) => {
  const node = `root.child('servers/'+$s+'/channels').child(${idVar})`;
  const categoryId = `${node}.child('categoryId')`;
  return and(
    levelOk(`root.child('servers/'+$s+'/channelAccess').child(${idVar})`),
    rolesOk(`root.child('servers/'+$s+'/channelRoles').child(${idVar})`),
    or(
      and(`${categoryId}.exists()`, categoryVisible(`${categoryId}.val()`)),
      and(`!${categoryId}.exists()`, categoryVisible(`'${DEFAULT_CATEGORY}'`)),
    ),
  );
};
const channelExists = or(
  ...SYSTEM_CHANNELS.map((id) => `$room === '${id}'`),
  "root.child('servers/'+$s+'/channels').child($room).child('enabled').val() === true",
);
const canRoom = and(approved, channelExists, channelVisible('$room'));

const member = (uidExpr) => `root.child('servers/'+$s+'/rooms').child($room).child('members').child(${uidExpr}).exists()`;
const accessLevel = "newData.val() === 'member' || newData.val() === 'admin' || newData.val() === 'owner'";
// Administrador só mexe no que enxerga: sem isso, daria para apagar ou renomear às cegas o canal de
// um grupo alheio. Criar algo novo (ainda sem dados) é livre.
const adminOver = (visible) => and(approvedAdmin, or(isOwner, visible));
// Somente o proprietário pode criar, remover ou alterar uma restrição "somente proprietário".
const accessWrite = (visible) =>
  and(adminOver(visible), or(isOwner, and("data.val() !== 'owner'", "newData.val() !== 'owner'")));
const own = (uidVar) => and(approved, `auth.uid === ${uidVar}`);

// Gerentes de um cargo: pessoas que o proprietário escolhe para cuidar de UM grupo, sem ver os outros.
//   accept:  aprova e recusa os pedidos de entrada feitos para aquele cargo (por convite);
//   members: tira pessoas daquele cargo e bloqueia a volta delas a ele.
// Ficam em servers/{servidor}/managers/{uid}/{cargo}/{accept|members}: cada um lê só a própria entrada.
const manages = (roleId, perm) =>
  `root.child('servers/'+$s+'/managers').child(auth.uid).child(${roleId}).child('${perm}').val() === true`;
const managesAny = (roleId) => `root.child('servers/'+$s+'/managers').child(auth.uid).child(${roleId}).exists()`;
// Quem faz parte do círculo de um cargo: tem o cargo ou cuida dele.
const inCircle = (roleId) => or(hasRole(roleId), managesAny(roleId));
const notOwner = (uidVar) => `root.child('servers/'+$s+'/roles').child(${uidVar}).val() !== 'owner'`;
const isBanned = (uidExpr) => `root.child('servers/'+$s+'/banned').child(${uidExpr}).exists()`;
// O pedido de entrada de alguém aponta para um cargo (veio por convite) e quem está agindo aceita por ele.
const requestRole = (uidVar) => `root.child('servers/'+$s+'/requests').child(${uidVar}).child('roleId')`;
const acceptsRequestOf = (uidVar) =>
  and(`${requestRole(uidVar)}.exists()`, manages(`${requestRole(uidVar)}.val()`, 'accept'));
// Entrada num cargo dada por um gerente: só para quem pediu aquele cargo. Saída: só com a permissão de
// pessoas, e nunca o proprietário.
const managerGrant = (roleVar, uidVar) =>
  and(
    approved,
    or(
      and(
        manages(roleVar, 'accept'),
        'newData.val() === true',
        `root.child('servers/'+$s+'/roleRequests').child(${roleVar}).child(${uidVar}).exists()`,
      ),
      and(manages(roleVar, 'members'), '!newData.exists()', notOwner(uidVar)),
    ),
  );
const noOtherFields = { $other: { '.validate': false } };
// Emoji escolhido para um canal ou uma categoria (um emoji pode ocupar vários caracteres).
const emoji = and('newData.isString()', 'newData.val().length >= 1', 'newData.val().length <= 16');
const str = (field, min, max) =>
  and(
    `newData.child('${field}').isString()`,
    `newData.child('${field}').val().length >= ${min}`,
    `newData.child('${field}').val().length <= ${max}`,
  );


// Salas de live de um servidor: servers/{servidor}/rooms/{canal}.
const rooms = {
  $room: {
    // Canal apagado deixa a sala sem dono: administradores podem apagar o que sobrou dela, inteira.
    '.write': and(
      approvedAdmin,
      '!newData.exists()',
      ...SYSTEM_CHANNELS.map((id) => `$room !== '${id}'`),
      "!root.child('servers/'+$s+'/channels').child($room).exists()",
    ),
    members: {
      '.read': canRoom,
      $uid: {
        // Entrar exige acesso ao canal; sair (ou o onDisconnect) é sempre permitido ao próprio usuário.
        // Administradores podem remover sessões abandonadas dos canais que enxergam.
        '.write': or(
          and(canRoom, 'auth.uid === $uid'),
          and(google, 'auth.uid === $uid', '!newData.exists()'),
          and(adminOver(channelVisible('$room')), '!newData.exists()'),
        ),
        '.validate': "newData.hasChildren(['joinedAt']) && newData.child('joinedAt').isNumber()",
        joinedAt: { '.validate': 'newData.isNumber()' },
        // Versão do app de quem entrou ("0.5.1 (Rust)", "navegador"), para o diagnóstico das lives.
        app: { '.validate': 'newData.isString() && newData.val().length <= 32' },
        // Qual sessão desta conta está no canal: a mais nova fica, a antiga percebe e sai.
        sid: { '.validate': 'newData.isString() && newData.val().length <= 24' },
        ...noOtherFields,
      },
    },
    // Ordens da equipe a quem está no canal: sair dele (sem `to`) ou ir para outro canal (`to`). Quem
    // cumpre é o app da própria pessoa, que lê só a ordem dela e a apaga. A equipe só ordena em canal
    // que enxerga, a quem está nele, e nunca ao proprietário. O destino só precisa existir: quem
    // decide se entra é o acesso da própria pessoa (o app dela ignora canal que ela não enxerga).
    orders: {
      $uid: {
        '.read': and(approved, 'auth.uid === $uid'),
        '.write': or(
          and(
            adminOver(channelVisible('$room')),
            or('!newData.exists()', and('auth.uid !== $uid', notOwner('$uid'), member('$uid'))),
          ),
          and(google, 'auth.uid === $uid', '!newData.exists()'),
        ),
        '.validate': "newData.hasChildren(['by','at'])",
        by: { '.validate': 'newData.val() === auth.uid' },
        at: { '.validate': 'newData.isNumber()' },
        to: {
          '.validate': and(
            'newData.isString()',
            'newData.val() !== $room',
            or(
              ...SYSTEM_CHANNELS.map((id) => `newData.val() === '${id}'`),
              "root.child('servers/'+$s+'/channels').child(newData.val()).child('enabled').val() === true",
            ),
          ),
        },
        ...noOtherFields,
      },
    },
    streams: {
      '.read': canRoom,
      $uid: {
        '.write': or(
          and(canRoom, 'auth.uid === $uid', member('$uid')),
          and(google, 'auth.uid === $uid', '!newData.exists()'),
          and(adminOver(channelVisible('$room')), '!newData.exists()'),
        ),
        // Cada pessoa pode ter uma live de tela e uma de câmera ao mesmo tempo.
        '.validate': 'newData.hasChildren()',
        $kind: {
          '.validate': and(
            "($kind === 'screen' || $kind === 'camera')",
            "newData.hasChildren(['startedAt','streamId'])",
            "newData.child('startedAt').isNumber()",
            "newData.child('streamId').isString()",
            "newData.child('streamId').val().length <= 100",
            // Live enviada pelo motor do app (src/live/native.ts).
            "(!newData.child('native').exists() || newData.child('native').isBoolean())",
            "(!newData.child('sound').exists() || newData.child('sound').isBoolean())",
            // Nome do jogo transmitido, para mostrar em cima da live.
            "(!newData.child('game').exists() || (newData.child('game').isString() && newData.child('game').val().length <= 48))",
          ),
        },
      },
    },
    // Quem está assistindo o quê: watching/{quem assiste}/{quem transmite}/{screen|camera}.
    // Cada pessoa escreve só a própria plateia; some sozinho quando a conexão cai.
    watching: {
      '.read': canRoom,
      $uid: {
        '.write': or(
          and(canRoom, 'auth.uid === $uid', member('$uid')),
          and(google, 'auth.uid === $uid', '!newData.exists()'),
          and(adminOver(channelVisible('$room')), '!newData.exists()'),
        ),
        $broadcaster: {
          $kind: { '.validate': "($kind === 'screen' || $kind === 'camera') && newData.val() === true" },
        },
      },
    },
    // Prévia de cada live: uma foto pequena tirada por quem transmite (src/live/preview.ts).
    // Como o motor do app de quem transmite está mandando a live (resolução, taxa, o que limita):
    // uma linha de texto por live, renovada de tempos em tempos, para o diagnóstico de qualidade.
    health: {
      '.read': canRoom,
      $uid: {
        '.write': or(
          and(canRoom, 'auth.uid === $uid', member('$uid')),
          and(google, 'auth.uid === $uid', '!newData.exists()'),
          and(adminOver(channelVisible('$room')), '!newData.exists()'),
        ),
        $kind: {
          '.validate': and("($kind === 'screen' || $kind === 'camera')", 'newData.isString()', 'newData.val().length <= 200'),
        },
      },
    },
    previews: {
      '.read': canRoom,
      $uid: {
        '.write': or(
          and(canRoom, 'auth.uid === $uid', member('$uid')),
          and(google, 'auth.uid === $uid', '!newData.exists()'),
          and(adminOver(channelVisible('$room')), '!newData.exists()'),
        ),
        $kind: {
          '.validate': and(
            "($kind === 'screen' || $kind === 'camera')",
            'newData.isString()',
            'newData.val().length <= 14000',
            or(
              "newData.val().beginsWith('data:image/webp;base64,')",
              "newData.val().beginsWith('data:image/jpeg;base64,')",
            ),
          ),
        },
      },
    },
    signals: {
      $recipient: {
        // Cada pessoa lê apenas a própria caixa de sinalização WebRTC.
        '.read': and(canRoom, 'auth.uid === $recipient'),
        $sender: {
          $message: {
            '.write': or(
              and(
                canRoom,
                'auth.uid === $sender',
                member('$sender'),
                member('$recipient'),
                '!data.exists()',
              ),
              and(google, 'auth.uid === $recipient', '!newData.exists()'),
            ),
            '.validate': or(
              and(
                // Sinalização das lives nativas: mesma oferta/resposta, com o tipo da live e um código
                // que liga a resposta à oferta.
                "(!newData.child('native').exists() || newData.child('native').val() === 'screen' || newData.child('native').val() === 'camera')",
                "(!newData.child('nonce').exists() || (newData.child('nonce').isString() && newData.child('nonce').val().length <= 64))",
                "(newData.child('type').val() === 'offer' || newData.child('type').val() === 'answer')",
                "newData.child('sdp/type').isString()",
                "newData.child('sdp/sdp').isString()",
                "newData.child('sdp/sdp').val().length < 200000",
              ),
              and("newData.child('type').val() === 'ice'", "newData.hasChild('candidate')"),
            ),
          },
        },
      },
    },
  },
};

// Dados de cada conta: valem no Nimbo inteiro, não em um servidor.
const account = {
  // Quem está com o Nimbo aberto: cada sessão marca a própria entrada e ela some quando a conexão
  // cai. `seen` é a última vez em que a pessoa esteve online. Lido uma pessoa por vez, pelo id.
  presence: {
    $uid: {
      '.read': nimboMember,
      // Só conta aprovada marca presença: quem só fez login (ou foi banido) não grava nada aqui.
      // Apagar a própria sessão vale sempre, para a marca não ficar presa em quem perdeu o acesso.
      sessions: {
        $sid: {
          '.write': and(google, 'auth.uid === $uid', or('!newData.exists()', nimboMember)),
          '.validate': 'newData.val() === true && $sid.length <= 24',
        },
      },
      seen: { '.write': and(nimboMember, 'auth.uid === $uid'), '.validate': 'newData.isNumber()' },
      // Marca ao lado do nome enquanto a pessoa está online: ausente ou não perturbe. Online simples
      // é a ausência da marca. "Invisível" nunca chega aqui: quem está invisível não grava sessão.
      status: {
        '.write': and(nimboMember, 'auth.uid === $uid'),
        '.validate': "newData.val() === 'idle' || newData.val() === 'dnd'",
      },
      ...noOtherFields,
    },
  },
  // O status que a pessoa escolheu (online, ausente, não perturbe, invisível), para valer em todos
  // os aparelhos dela. Só a própria conta lê: se os outros lessem, "invisível" não esconderia nada.
  prefs: {
    $uid: {
      '.read': and(google, 'auth.uid === $uid'),
      '.write': and(nimboMember, 'auth.uid === $uid'),
      status: {
        '.validate':
          "newData.val() === 'idle' || newData.val() === 'dnd' || newData.val() === 'invisible'",
      },
      ...noOtherFields,
    },
  },
  profiles: {
    $uid: {
      '.read': nimboMember,
      '.write': and(nimboMember, 'auth.uid === $uid', 'newData.exists()'),
      '.validate': and(
        "newData.hasChildren(['displayName','createdAt','updatedAt'])",
        str('displayName', 3, 24),
        "newData.child('createdAt').isNumber()",
        "newData.child('updatedAt').isNumber()",
      ),
      displayName: { '.validate': 'newData.isString()' },
      createdAt: { '.validate': 'newData.isNumber()' },
      updatedAt: { '.validate': 'newData.isNumber()' },
      // Opcionais, escolhidos pela própria pessoa: cor do topo do cartão e "sobre mim".
      accent: { '.validate': and('newData.isString()', 'newData.val().matches(/^#[0-9a-f]{6}$/)') },
      about: { '.validate': and('newData.isString()', 'newData.val().length >= 1', 'newData.val().length <= 190') },
      // Status personalizado: frase curta e/ou emoji, e até quando vale. Passado o prazo os apps
      // deixam de mostrar (e o da própria pessoa apaga): nada no servidor precisa rodar.
      custom: {
        '.validate': or("newData.child('text').exists()", "newData.child('emoji').exists()"),
        text: { '.validate': and('newData.isString()', 'newData.val().length >= 1', 'newData.val().length <= 60') },
        emoji: { '.validate': and('newData.isString()', 'newData.val().length >= 1', 'newData.val().length <= 16') },
        until: { '.validate': 'newData.isNumber()' },
        ...noOtherFields,
      },
      ...noOtherFields,
    },
  },
  // Foto de perfil, sem Firebase Storage: uma imagem pequena em texto (data URL, já reduzida
  // pelo app para 128x128) ou a foto da própria conta Google. Cada um troca só a própria; o dono
  // do Nimbo pode apagar a de qualquer pessoa (moderação). Apagar não passa pelo .validate.
  avatars: {
    $uid: {
      '.read': nimboMember,
      '.write': or(and(nimboMember, 'auth.uid === $uid'), and(nimboOwner, '!newData.exists()')),
      '.validate': and(
        'newData.isString()',
        or(
          and(
            or(
              "newData.val().beginsWith('data:image/webp;base64,')",
              "newData.val().beginsWith('data:image/jpeg;base64,')",
              "newData.val().beginsWith('data:image/png;base64,')",
            ),
            'newData.val().length <= 24000',
          ),
          and("newData.val().beginsWith('https://lh3.googleusercontent.com/')", 'newData.val().length <= 400'),
        ),
      ),
    },
  },
};

// O que é do Nimbo, não de um servidor.
const platform = {
  // Dono do Nimbo. Cada conta lê só a própria marca; nenhuma regra deixa gravar (só console ou CLI).
  owner: { $uid: { '.read': and(google, 'auth.uid === $uid') } },
  // Administradores do Nimbo: só o dono nomeia. Cada conta lê a própria marca.
  admins: {
    '.read': nimboOwner,
    $uid: { '.read': and(google, 'auth.uid === $uid'), '.write': nimboOwner, '.validate': 'newData.val() === true' },
  },
  // Membros do Nimbo. Os membros leem a lista (só os ids: nome e foto vêm dos perfis; e-mail, de lugar
  // nenhum). Um administrador do Nimbo põe quem pediu; só o dono tira alguém, e nunca a si mesmo.
  members: {
    '.read': nimboMember,
    $uid: {
      '.read': and(google, 'auth.uid === $uid'),
      '.write': or(
        and(nimboAdmin, 'newData.val() === true', "root.child('platform/requests').child($uid).exists()"),
        and(nimboOwner, '!newData.exists()', '$uid !== auth.uid'),
      ),
      '.validate': 'newData.val() === true',
    },
  },
  // Pedido de entrada no Nimbo: a própria conta faz (com o e-mail dela), se ainda não é membro e não foi
  // recusada. Os administradores do Nimbo leem a fila e apagam o pedido ao aprovar ou recusar.
  requests: {
    '.read': nimboAdmin,
    $uid: {
      '.read': and(google, 'auth.uid === $uid'),
      '.write': or(
        and(
          google,
          'auth.uid === $uid',
          'newData.exists()',
          "auth.token.email === newData.child('email').val()",
          "root.child('platform/members').child($uid).val() !== true",
          "!root.child('platform/refused').child($uid).exists()",
        ),
        and(google, 'auth.uid === $uid', '!newData.exists()'),
        and(nimboAdmin, '!newData.exists()'),
      ),
      '.validate': "newData.hasChildren(['email','createdAt'])",
      email: { '.validate': 'newData.isString() && newData.val().length <= 200' },
      createdAt: { '.validate': 'newData.isNumber() && newData.val() <= now' },
      // Nome da conta Google, para quem aprova reconhecer a pessoa.
      name: { '.validate': 'newData.isString() && newData.val().length <= 60' },
      $other: { '.validate': false },
    },
  },
  // Quem teve o pedido recusado: não consegue pedir de novo até um administrador do Nimbo desfazer.
  refused: {
    '.read': nimboAdmin,
    $uid: { '.read': and(google, 'auth.uid === $uid'), '.write': nimboAdmin, '.validate': 'newData.val() === true' },
  },
  // Quem pode criar servidores: só o dono do Nimbo escolhe. Cada conta lê a própria marca.
  creators: {
    '.read': nimboOwner,
    $uid: { '.read': and(google, 'auth.uid === $uid'), '.write': nimboOwner, '.validate': 'newData.val() === true' },
  },
  // Quem pode configurar a rede além do dono do Nimbo (ele escolhe).
  netAdmins: {
    '.read': nimboOwner,
    $uid: { '.read': and(nimboMember, 'auth.uid === $uid'), '.write': nimboOwner, '.validate': 'newData.val() === true' },
  },
  // Uso do servidor de retransmissão por mês ("2026-11"), em bytes, somado pelos apps. Só cresce,
  // e cada envio soma no máximo 5 GB: é a base da trava de gasto mensal.
  turnUsage: {
    '.read': nimboMember,
    $month: {
      '.write': nimboMember,
      '.validate': and(
        'newData.isNumber()',
        "$month.matches(/^[0-9]{4}-[0-9]{2}$/)",
        or(
          and('!data.exists()', 'newData.val() >= 0', 'newData.val() <= 5000000000'),
          and('data.exists()', 'newData.val() >= data.val()', 'newData.val() - data.val() <= 5000000000'),
        ),
      ),
    },
  },
  // Servidor de retransmissão (TURN) para quem não consegue conexão direta. Os dados ficam aqui,
  // fora do código: só o dono do Nimbo (ou quem ele escolheu em netAdmins) grava e só membros do
  // Nimbo leem (o app precisa deles para montar a conexão).
  turn: {
    '.read': nimboMember,
    '.write': or(nimboOwner, and(nimboMember, "root.child('platform/netAdmins').child(auth.uid).val() === true")),
    '.validate': "newData.hasChildren(['urls','username','credential','updatedAt'])",
    urls: {
      '.validate': and(
        'newData.isString()',
        or("newData.val().beginsWith('turn:')", "newData.val().beginsWith('turns:')"),
        'newData.val().length <= 600',
      ),
    },
    username: { '.validate': and('newData.isString()', 'newData.val().length >= 1', 'newData.val().length <= 256') },
    credential: { '.validate': and('newData.isString()', 'newData.val().length >= 1', 'newData.val().length <= 256') },
    updatedAt: { '.validate': 'newData.isNumber()' },
    expiresAt: { '.validate': 'newData.isNumber()' },
    // Limite mensal em GB: ao chegar nele, os apps param de usar o servidor até virar o mês.
    monthlyLimitGb: { '.validate': and('newData.isNumber()', 'newData.val() >= 1', 'newData.val() <= 100000') },
    ...noOtherFields,
  },
};

// Um servidor (comunidade): servers/{servidor}/...
const joinCode = "newData.parent().parent().child('joinedBy').child($uid)";
const server = {
  // Nome e dono do servidor. Qualquer conta lê pelo id (é o que o convite mostra).
  meta: {
    '.read': google,
    '.write': or(
      // Criar: só quem o dono do Nimbo liberou (ou ele mesmo), com um id gerado pelo banco que nunca foi
      // usado, ocupando uma das posições de quem cria. A aprovação e o nível de dono de quem cria, a
      // marca em serverIndex e a entrada em userServers têm de ir na mesma gravação.
      and(
        google,
        '!data.exists()',
        'newData.exists()',
        or(nimboOwner, "root.child('platform/creators').child(auth.uid).val() === true"),
        `$s.matches(${NEW_SERVER_ID})`,
        "!root.child('servers/'+$s).exists()",
        "!root.child('serverIndex/'+$s).exists()",
        or(...OWNED_SLOTS.map((i) => `${after(3)}.child('ownedServers/'+auth.uid+'/${i}').val() === $s`)),
        "newData.parent().child('approved/'+auth.uid).val() === true",
        "newData.parent().child('roles/'+auth.uid).val() === 'owner'",
        `${after(3)}.child('serverIndex/'+$s).exists()`,
      ),
      // Renomear: o dono, com o nome andando junto no índice.
      and(
        approvedOwner,
        'data.exists()',
        'newData.exists()',
        `${after(3)}.child('serverIndex/'+$s+'/name').val() === newData.child('name').val()`,
      ),
    ),
    // O dono é quem criou, e nunca muda.
    '.validate': and(
      "newData.hasChildren(['name','createdBy','createdAt'])",
      str('name', 2, 32),
      "newData.child('createdAt').isNumber()",
      or(
        and('!data.exists()', "newData.child('createdBy').val() === auth.uid"),
        and(
          'data.exists()',
          "newData.child('createdBy').val() === data.child('createdBy').val()",
          "newData.child('createdAt').val() === data.child('createdAt').val()",
        ),
      ),
    ),
    name: { '.validate': 'newData.isString()' },
    createdBy: { '.validate': 'newData.isString()' },
    createdAt: { '.validate': 'newData.isNumber()' },
    ...noOtherFields,
  },
  // Ícone do servidor, sem Firebase Storage: uma imagem pequena em texto, como a foto de perfil.
  icon: {
    '.read': google,
    '.write': and(approvedOwner, serverExists),
    '.validate': and(
      'newData.isString()',
      or(
        "newData.val().beginsWith('data:image/webp;base64,')",
        "newData.val().beginsWith('data:image/jpeg;base64,')",
        "newData.val().beginsWith('data:image/png;base64,')",
      ),
      'newData.val().length <= 24000',
    ),
  },
  approved: {
    '.read': and(google, isOwner),
    $uid: {
      '.read': and(google, 'auth.uid === $uid'),
      // O proprietário não pode revogar a própria aprovação por acidente. Gerente só aprova quem
      // pediu o cargo dele. Ninguém aprova quem está banido sem antes tirar o banimento.
      // Aprovar exige o pedido da própria pessoa: ninguém é posto num servidor sem pedir. E o índice de
      // servidores dela (userServers) entra e sai na mesma gravação.
      '.write': and(
        or(
          and(
            approvedOwner,
            or('$uid !== auth.uid', 'newData.val() === true'),
            or(
              'newData.val() !== true',
              and("root.child('servers/'+$s+'/requests').child($uid).exists()", `!${isBanned('$uid')}`),
            ),
          ),
          and(approved, 'newData.val() === true', acceptsRequestOf('$uid'), `!${isBanned('$uid')}`),
          // Quem cria o servidor já entra aprovado nele.
          and(creating(2), '$uid === auth.uid', 'newData.val() === true'),
          // Convite do servidor: um membro do Nimbo entra direto, sem aprovação, gravando junto o código
          // que usou (joinedBy). O convite tem de existir agora e não ser de um cargo; quem está banido
          // não entra, e ninguém entra já com nível.
          and(
            nimboMember,
            '$uid === auth.uid',
            'newData.val() === true',
            serverExists,
            `!${isBanned('$uid')}`,
            "!newData.parent().parent().child('roles').child($uid).exists()",
            `${joinCode}.isString()`,
            `${joinCode}.val().matches(${INVITE_CODE})`,
            `root.child('servers/'+$s+'/invites').child(${joinCode}.val()).exists()`,
            `!root.child('servers/'+$s+'/invites').child(${joinCode}.val()).child('roleId').exists()`,
          ),
          // Sair por conta própria: nível, cargos e gerência saem junto.
          and(
            leaving(2),
            "!newData.parent().parent().child('roles').child($uid).exists()",
            "!newData.parent().parent().child('memberRoles').child($uid).exists()",
            "!newData.parent().parent().child('managers').child($uid).exists()",
          ),
        ),
        `(newData.val() === true) === ${after(4)}.child('userServers/'+$uid+'/'+$s).exists()`,
      ),
      '.validate': 'newData.isBoolean()',
    },
  },
  // O código de convite com que cada conta entrou direto (ver approved). Só o proprietário lê.
  joinedBy: {
    '.read': approvedOwner,
    $uid: {
      '.write': and(google, 'auth.uid === $uid'),
      '.validate': `newData.isString() && newData.val().matches(${INVITE_CODE})`,
    },
  },
  // Pedido de entrada: só de membro do Nimbo, com um convite deste servidor. O convite de um cargo
  // (invite + roleId) leva o pedido ao proprietário e à fila do cargo (roleRequests), para quem aceita
  // por ele. (O convite do servidor, sem cargo, entra direto: ver approved.)
  requests: {
    '.read': and(google, isOwner),
    $uid: {
      '.read': and(google, 'auth.uid === $uid'),
      '.write': or(
        and(
          nimboMember,
          'auth.uid === $uid',
          serverExists,
          "auth.token.email === newData.child('email').val()",
          `!${isBanned('auth.uid')}`,
        ),
        and(google, 'auth.uid === $uid', '!newData.exists()'),
        and(approvedOwner, '!newData.exists()'),
        and(
          approved,
          '!newData.exists()',
          "data.child('roleId').exists()",
          manages("data.child('roleId').val()", 'accept'),
        ),
      ),
      '.validate': and(
        "newData.hasChildren(['email','createdAt'])",
        "newData.child('email').isString()",
        "newData.child('createdAt').isNumber()",
        // O convite tem de existir neste servidor. O cargo pedido é o do convite (nenhum, se o convite é
        // do servidor), e a pessoa não pode estar bloqueada nele.
        "newData.child('invite').isString()",
        "root.child('servers/'+$s+'/invites').child(newData.child('invite').val()).exists()",
        "root.child('servers/'+$s+'/invites').child(newData.child('invite').val()).child('roleId').val() === newData.child('roleId').val()",
        or(
          "!newData.child('roleId').exists()",
          "!root.child('servers/'+$s+'/roleBans').child(newData.child('roleId').val()).child($uid).exists()",
        ),
      ),
      email: { '.validate': 'newData.isString() && newData.val().length <= 200' },
      createdAt: { '.validate': 'newData.isNumber()' },
      // Nome da conta Google, para quem aprova reconhecer a pessoa.
      name: { '.validate': 'newData.isString() && newData.val().length <= 60' },
      // O código entra num caminho das regras: sem barra, que apontaria para outro lugar.
      invite: { '.validate': 'newData.isString() && newData.val().matches(/^[A-Za-z0-9-]{12,40}$/)' },
      roleId: { '.validate': 'newData.isString() && newData.val().length <= 40' },
      ...noOtherFields,
    },
  },
  // A fila de cada cargo: o mesmo pedido, gravado junto por quem pede, onde o gerente daquele
  // cargo consegue ler (ele não lê `requests`, que mostraria os pedidos dos outros grupos).
  roleRequests: {
    '.read': approvedOwner,
    $roleId: {
      '.read': and(approved, or(isOwner, manages('$roleId', 'accept'))),
      // A fila inteira só é apagada, pelo proprietário: é o que acontece ao excluir o cargo.
      '.write': and(approvedOwner, '!newData.exists()'),
      $uid: {
        '.write': or(
          and(
            google,
            'auth.uid === $uid',
            'newData.exists()',
            "newData.parent().parent().parent().child('requests').child($uid).child('roleId').val() === $roleId",
          ),
          and(google, 'auth.uid === $uid', '!newData.exists()'),
          and(approvedOwner, '!newData.exists()'),
          and(approved, '!newData.exists()', manages('$roleId', 'accept')),
        ),
        '.validate': and(
          "newData.hasChildren(['email','createdAt'])",
          "newData.child('email').val() === auth.token.email",
          "newData.child('createdAt').isNumber()",
        ),
        email: { '.validate': 'newData.isString() && newData.val().length <= 200' },
        createdAt: { '.validate': 'newData.isNumber()' },
        name: { '.validate': 'newData.isString() && newData.val().length <= 60' },
        ...noOtherFields,
      },
    },
  },
  // Convite: um código que deixa pedir a entrada. O de um cargo (roleId) leva o pedido para a fila
  // daquele cargo; o do servidor (sem roleId), só ao proprietário. Quem tem o código lê só para qual
  // cargo ele é (um id, sem nome). Cria e apaga: o proprietário ou, o de um cargo, quem aceita pedidos dele.
  invites: {
    '.read': approvedOwner,
    $code: {
      '.read': google,
      '.write': and(
        approved,
        or(
          isOwner,
          and('newData.exists()', manages("newData.child('roleId').val()", 'accept')),
          and('!newData.exists()', manages("data.child('roleId').val()", 'accept')),
        ),
      ),
      '.validate': and(
        "newData.hasChildren(['createdBy','createdAt'])",
        or(
          "!newData.child('roleId').exists()",
          and(
            "newData.child('roleId').isString()",
            "root.child('servers/'+$s+'/roleDefs').child(newData.child('roleId').val()).exists()",
          ),
        ),
        "newData.child('createdBy').val() === auth.uid",
        "newData.child('createdAt').isNumber()",
        '$code.length >= 12 && $code.length <= 40',
      ),
      roleId: { '.validate': 'newData.isString()' },
      createdBy: { '.validate': 'newData.isString()' },
      createdAt: { '.validate': 'newData.isNumber()' },
      ...noOtherFields,
    },
  },
  // O convite do servidor em vigor (o código), para o proprietário copiar o link.
  serverInvite: {
    '.read': approvedOwner,
    '.write': approvedOwner,
    '.validate': and(
      'newData.isString()',
      // O código é de um convite sem cargo (que pode estar sendo criado nesta mesma gravação).
      "newData.parent().child('invites').child(newData.val()).exists()",
      "!newData.parent().child('invites').child(newData.val()).child('roleId').exists()",
    ),
  },
  // O convite em vigor de cada cargo (o código), para quem cuida do cargo copiar o link.
  roleInvites: {
    '.read': approvedOwner,
    $roleId: {
      '.read': and(approved, or(isOwner, manages('$roleId', 'accept'))),
      '.write': and(approved, or(isOwner, manages('$roleId', 'accept'))),
      '.validate': and(
        'newData.isString()',
        // O código tem de ser de um convite deste cargo (que pode estar sendo criado nesta mesma gravação).
        "newData.parent().parent().child('invites').child(newData.val()).child('roleId').val() === $roleId",
      ),
    },
  },
  // Quem cuida de cada cargo e com qual permissão. Só o proprietário escolhe; cada um lê a própria.
  managers: {
    '.read': approvedOwner,
    $uid: {
      '.read': own('$uid'),
      '.write': or(approvedOwner, leaving(2)),
      $roleId: {
        '.validate': 'newData.hasChildren()',
        accept: { '.validate': 'newData.val() === true' },
        members: { '.validate': 'newData.val() === true' },
        ...noOtherFields,
      },
    },
  },
  // Banidos da comunidade: só o proprietário. Quem está aqui não pede acesso nem é aprovado.
  banned: {
    '.read': approvedOwner,
    $uid: {
      '.read': and(google, 'auth.uid === $uid'),
      '.write': and(approvedOwner, '$uid !== auth.uid'),
      '.validate': "newData.hasChildren(['at']) && newData.child('at').isNumber()",
      at: { '.validate': 'newData.isNumber()' },
      // Nome guardado na hora, para a lista de banidos fazer sentido depois.
      name: { '.validate': 'newData.isString() && newData.val().length <= 60' },
      ...noOtherFields,
    },
  },
  // Bloqueados de um cargo: não conseguem pedir a entrada nele de novo. Proprietário ou quem
  // gerencia as pessoas daquele cargo.
  roleBans: {
    '.read': approvedOwner,
    $roleId: {
      '.read': and(approved, or(isOwner, manages('$roleId', 'members'))),
      // A lista inteira só é apagada, pelo proprietário: é o que acontece ao excluir o cargo.
      '.write': and(approvedOwner, '!newData.exists()'),
      $uid: {
        '.write': and(approved, or(isOwner, manages('$roleId', 'members')), notOwner('$uid')),
        '.validate': 'newData.isNumber()',
      },
    },
  },
  // Apelido dado pelo proprietário: aparece no lugar do nome que a pessoa escolheu.
  nicks: {
    '.read': approvedOwner,
    $uid: {
      '.read': approved,
      '.write': approvedOwner,
      '.validate': 'newData.isString() && newData.val().length >= 3 && newData.val().length <= 24',
    },
  },
  // Só o proprietário lista os níveis do servidor. Os demais leem o próprio nível. Perfis e fotos são
  // da conta (fora do servidor) e lidos uma pessoa por vez pelo id: o id só aparece para quem divide um
  // canal ou um grupo com ela, então um grupo não enumera o outro.
  roles: {
    '.read': approvedOwner,
    $uid: {
      '.read': own('$uid'),
      // Um dono só por servidor: quem cria. Depois ninguém vira proprietário, e o nível do dono não muda.
      // Quem sai do servidor por conta própria apaga o próprio nível.
      '.write': or(and(approvedOwner, '$uid !== auth.uid'), and(creating(2), '$uid === auth.uid'), leaving(2)),
      '.validate': or(
        "newData.val() === 'admin'",
        "newData.val() === 'member'",
        and("newData.val() === 'owner'", creating(2), '$uid === auth.uid'),
      ),
    },
  },
  // Índices só com ids, para o app descobrir o que existe. Cada índice é lido só por quem enxerga o
  // que ele lista: assim quem não tem um cargo não descobre nem que existem categorias e canais dele.
  //   categoryIds/{categoria}: ordem        categorias abertas (sem cargo): todo aprovado lê;
  //   roleCategories/{cargo}/{categoria}    categorias de um cargo: só quem tem ou cuida do cargo;
  //   categoryChannels/{categoria}/{canal}  canais sem cargo próprio: só quem enxerga a categoria;
  //   roleChannels/{cargo}/{canal}          canais com cargo próprio: só quem tem ou cuida do cargo.
  // A categoria padrão e os canais do sistema não ficam em categoryIds nem em categoryChannels: o app
  // pede cada um direto, e o servidor recusa quando a pessoa não tem acesso.
  categoryIds: {
    '.read': approved,
    $id: {
      '.write': adminOver(or('!data.exists()', categoryVisible('$id'))),
      // Só categoria que existe e não tem cargo: a de um cargo apareceria aqui para todo mundo.
      '.validate': and(
        'newData.isNumber()',
        "newData.parent().parent().child('categories').child($id).exists()",
        "!newData.parent().parent().child('categoryRoles').child($id).exists()",
      ),
    },
  },
  roleCategories: {
    '.read': approvedOwner,
    $roleId: {
      '.read': and(approved, inCircle('$roleId')),
      '.write': approvedOwner,
      $id: {
        '.write': and(
          approvedAdmin,
          or(
            // Criando uma categoria já presa a um cargo de que cuida (ver categories e categoryRoles).
            and(
              'newData.exists()',
              managesAny('$roleId'),
              "!root.child('servers/'+$s+'/categories').child($id).exists()",
              or(
                ...slots.map(
                  (i) =>
                    `newData.parent().parent().parent().child('categoryRoles').child($id).child('${i}').val() === $roleId`,
                ),
              ),
            ),
            // Apagando uma categoria que enxerga: a entrada do índice sai junto com ela.
            and(
              '!newData.exists()',
              inCircle('$roleId'),
              categoryVisible('$id'),
              "!newData.parent().parent().parent().child('categories').child($id).exists()",
            ),
          ),
        ),
        '.validate': 'newData.val() === true',
      },
    },
  },
  categoryChannels: {
    '.read': approvedOwner,
    $category: {
      '.read': and(approved, categoryVisible('$category')),
      // A lista inteira só é apagada: é o que acontece ao excluir a categoria.
      '.write': and(adminOver(categoryVisible('$category')), '!newData.exists()'),
      $channel: {
        '.write': adminOver(categoryVisible('$category')),
        // O canal tem de existir, ser desta categoria e não ter cargo próprio (esse fica em
        // roleChannels: aqui o código dele apareceria para quem não tem o cargo).
        '.validate': and(
          'newData.val() === true',
          "!newData.parent().parent().parent().child('channelRoles').child($channel).exists()",
          or(
            "newData.parent().parent().parent().child('channels').child($channel).child('categoryId').val() === $category",
            and(
              `$category === '${DEFAULT_CATEGORY}'`,
              "newData.parent().parent().parent().child('channels').child($channel).exists()",
              "!newData.parent().parent().parent().child('channels').child($channel).child('categoryId').exists()",
            ),
          ),
        ),
      },
    },
  },
  roleChannels: {
    '.read': approvedOwner,
    $roleId: {
      '.read': and(approved, inCircle('$roleId')),
      '.write': approvedOwner,
      $channel: {
        // Administrador só tira daqui o canal que está apagando (e que enxerga).
        '.write': and(
          approvedAdmin,
          '!newData.exists()',
          inCircle('$roleId'),
          channelVisible('$channel'),
          "!newData.parent().parent().parent().child('channels').child($channel).exists()",
        ),
        '.validate': 'newData.val() === true',
      },
    },
  },
  // Carimbo de "alguma permissão mudou": os apps abertos conferem de novo o que podem ver. É só um
  // número: não diz o que mudou nem onde.
  accessRev: { '.read': approved, '.write': approvedAdmin, '.validate': 'newData.isNumber()' },
  categories: {
    // A lista inteira é só do proprietário; os demais leem uma categoria por vez, se a enxergam.
    '.read': approvedOwner,
    $id: {
      '.read': and(approved, categoryVisible('$id')),
      // Administrador que não é o proprietário só cria categoria já presa a um cargo de que ele cuida
      // (gravado junto em categoryRoles): sem isso ela nasceria aberta a todos os grupos.
      '.write': and(
        adminOver(or('!data.exists()', categoryVisible('$id'))),
        `$id !== '${DEFAULT_CATEGORY}'`,
        or(
          isOwner,
          'data.exists()',
          '!newData.exists()',
          "newData.parent().parent().child('categoryRoles').child($id).child('0').exists()",
        ),
      ),
      '.validate': and(
        "newData.hasChildren(['name','createdAt','createdBy','order'])",
        str('name', 2, 32),
        "newData.child('createdAt').isNumber()",
        "newData.child('order').isNumber()",
        "newData.child('createdBy').isString()",
      ),
      icon: { '.validate': emoji },
    },
  },
  // Emoji dos canais e da categoria que já vêm com o Nimbo (não têm nó em channels / categories).
  // Só o proprietário escolhe: são os lugares de todo mundo.
  systemIcons: {
    '.read': approved,
    $id: {
      '.write': approvedOwner,
      '.validate': and(emoji, or(...[DEFAULT_CATEGORY, ...SYSTEM_CHANNELS].map((id) => `$id === '${id}'`))),
    },
  },
  channels: {
    '.read': approvedOwner,
    $channel: {
      '.read': and(approved, channelVisible('$channel')),
      // Canal novo de quem não é o proprietário: só dentro de uma categoria que a pessoa enxerga.
      '.write': and(
        adminOver(or('!data.exists()', channelVisible('$channel'))),
        ...SYSTEM_CHANNELS.map((id) => `$channel !== '${id}'`),
        or(
          isOwner,
          'data.exists()',
          '!newData.exists()',
          and("newData.child('categoryId').exists()", categoryVisible("newData.child('categoryId').val()")),
          and("!newData.child('categoryId').exists()", categoryVisible(`'${DEFAULT_CATEGORY}'`)),
        ),
      ),
      '.validate': and(
        "newData.hasChildren(['name','description','createdBy','createdAt','visibility','enabled'])",
        str('name', 2, 32),
        "newData.child('description').isString()",
        "newData.child('enabled').isBoolean()",
        "newData.child('visibility').val() === 'public'",
        "newData.child('createdAt').isNumber()",
        "(!newData.hasChild('categoryId') || newData.child('categoryId').isString())",
      ),
      icon: { '.validate': emoji },
      // Posição dentro da categoria (arrastar para reordenar); sem ela vale a data de criação.
      order: { '.validate': 'newData.isNumber()' },
    },
  },
  // Nível exigido (member | admin | owner). Só a equipe lê, e só do que enxerga: o nível de um lugar
  // escondido diria que ele existe.
  categoryAccess: {
    '.read': approvedOwner,
    $id: {
      '.read': adminOver(categoryVisible('$id')),
      '.write': accessWrite(categoryVisible('$id')),
      '.validate': accessLevel,
    },
  },
  channelAccess: {
    '.read': approvedOwner,
    $id: {
      '.read': adminOver(channelVisible('$id')),
      '.write': accessWrite(channelVisible('$id')),
      '.validate': accessLevel,
    },
  },
  // Nome e cor de um cargo: só quem tem o cargo (e o proprietário) lê. Quem é de um grupo não
  // descobre o nome dos outros grupos.
  // Nomes e cores dos cargos: só o proprietário. Quem tem um cargo não sabe nem o nome dele, e assim
  // ninguém descobre que existem outros grupos (pedido do dono em 17/11/2026).
  roleDefs: {
    '.read': approvedOwner,
    $roleId: {
      // Quem cuida de um cargo lê o nome e a cor dele (e só dele).
      '.read': and(approved, managesAny('$roleId')),
      '.write': approvedOwner,
      '.validate': and(
        "newData.hasChildren(['name','color','createdAt'])",
        str('name', 2, 24),
        "newData.child('color').isString()",
        "newData.child('color').val().matches(/^#[0-9a-fA-F]{6}$/)",
        "newData.child('createdAt').isNumber()",
      ),
      name: { '.validate': 'newData.isString()' },
      color: { '.validate': 'newData.isString()' },
      createdAt: { '.validate': 'newData.isNumber()' },
      ...noOtherFields,
    },
  },
  // Cargos de cada pessoa: é o que as regras consultam. Cada um lê só os próprios.
  memberRoles: {
    '.read': approvedOwner,
    $uid: {
      '.read': own('$uid'),
      // Quem sai do servidor por conta própria leva os cargos junto.
      '.write': or(approvedOwner, leaving(2)),
      // Gerente: põe no cargo dele quem pediu a entrada, e tira quem está nele.
      $roleId: { '.write': managerGrant('$roleId', '$uid'), '.validate': 'newData.val() === true' },
    },
  },
  // O mesmo dado ao contrário (cargo → pessoas). Quem tem o cargo vê os colegas daquele grupo (é a
  // lista de pessoas da barra da direita), e quem cuida do cargo também. Ninguém lê a lista de um
  // cargo que não é dele: um grupo não enumera o outro. Nome e cor do cargo continuam em roleDefs.
  roleMembers: {
    '.read': approvedOwner,
    $roleId: {
      '.read': and(approved, or(hasRole('$roleId'), managesAny('$roleId'))),
      '.write': approvedOwner,
      $uid: { '.write': or(managerGrant('$roleId', '$uid'), leaving(3)), '.validate': 'newData.val() === true' },
    },
  },
  ...Object.fromEntries(
    ['categoryRoles', 'channelRoles'].map((key) => [
      key,
      {
        // Quais cargos veem cada lugar: só o proprietário lê. Quem tem um cargo descobre os lugares
        // dele pelos índices roleCategories e roleChannels, nunca por aqui.
        '.read': approvedOwner,
        $id: {
          // Além do proprietário: o administrador que está criando a categoria nesta mesma gravação,
          // e só com cargos de que ele cuida (ver categories). Nunca a categoria padrão, nem uma lista
          // que já existe.
          '.write':
            key === 'categoryRoles'
              ? or(
                  approvedOwner,
                  and(
                    approvedAdmin,
                    `$id !== '${DEFAULT_CATEGORY}'`,
                    '!data.exists()',
                    "!root.child('servers/'+$s+'/categories').child($id).exists()",
                    "newData.parent().parent().child('categories').child($id).exists()",
                    "newData.child('0').exists()",
                    ...slots.map((i) =>
                      or(`!newData.child('${i}').exists()`, managesAny(`newData.child('${i}').val()`)),
                    ),
                  ),
                )
              : approvedOwner,
          $slot: {
            '.validate': and(or(...slots.map((i) => `$slot === '${i}'`)), 'newData.isString()'),
          },
        },
      },
    ]),
  ),
  rooms,
};

// Os servidores de cada conta (a barra de servidores): userServers/{uid}/{servidor}. Existe se, e só se,
// a conta está aprovada naquele servidor, e isso é conferido depois de cada gravação. Quem aprova ou tira
// alguém grava os dois lados juntos; a própria conta pode limpar uma entrada que sobrou.
const userServers = {
  $uid: {
    '.read': and(google, 'auth.uid === $uid'),
    $s: {
      '.write': and(
        google,
        `newData.exists() === (${after(3)}.child('servers/'+$s+'/approved/'+$uid).val() === true)`,
        or('auth.uid === $uid', 'data.exists() !== newData.exists()'),
      ),
      '.validate': 'newData.isNumber()',
    },
  },
};
// Antiga prova de "membro do Nimbo" (hoje é platform/members). Não dá acesso a nada; continua gravável
// para as páginas abertas com a versão anterior do site não quebrarem.
const memberOf = {
  $uid: {
    '.read': and(google, 'auth.uid === $uid'),
    '.write': and(google, 'auth.uid === $uid'),
    '.validate': and(
      'newData.isString()',
      `newData.val().matches(${SERVER_ID})`,
      "root.child('servers/'+newData.val()+'/approved/'+$uid).val() === true",
    ),
  },
};
// Os servidores de que cada conta é dona, em até 3 posições (ver OWNED_SLOTS). Só a própria conta grava.
const ownedServers = {
  $uid: {
    '.read': and(google, 'auth.uid === $uid'),
    $slot: {
      '.write': and(
        google,
        'auth.uid === $uid',
        or(
          // Ocupar: a posição está vazia, ou aponta para um servidor que não existe mais; e o servidor
          // novo está sendo criado agora, por esta conta (a regra de servers/$s/meta confere o resto).
          and(
            'newData.isString()',
            `newData.val().matches(${NEW_SERVER_ID})`,
            or('!data.exists()', "!root.child('servers/'+data.val()+'/meta').exists()"),
            "!root.child('servers/'+newData.val()+'/meta').exists()",
            `${after(3)}.child('servers/'+newData.val()+'/meta/createdBy').val() === auth.uid`,
          ),
          // Liberar: só quando o servidor deixou de existir.
          and('!newData.exists()', `!${after(3)}.child('servers/'+data.val()+'/meta').exists()`),
        ),
      ),
      '.validate': and(or(...OWNED_SLOTS.map((i) => `$slot === '${i}'`)), 'newData.isString()'),
    },
  },
};
// O que o dono do Nimbo lista: nome e dono de cada servidor, sem ver nada de dentro dele. A entrada nasce
// com o servidor e nunca é apagada: quando o servidor some ela fica com a data, e o id não é reaproveitado.
const serverIndex = {
  '.read': nimboOwner,
  $s: {
    '.write': or(
      // Junto com a criação do servidor.
      and(
        google,
        '!data.exists()',
        "!root.child('servers/'+$s).exists()",
        `${after(2)}.child('servers/'+$s+'/meta/createdBy').val() === auth.uid`,
      ),
      // Depois: o dono do servidor (ao renomear ou apagar) ou o dono do Nimbo (ao apagar).
      and('data.exists()', 'newData.exists()', or(approvedOwner, nimboOwner)),
    ),
    '.validate': and(
      "newData.hasChildren(['name','createdBy','createdAt'])",
      or(
        // Enquanto o servidor existe, é a cópia do que está em meta.
        and(
          `newData.child('name').val() === ${after(2)}.child('servers/'+$s+'/meta/name').val()`,
          `newData.child('createdBy').val() === ${after(2)}.child('servers/'+$s+'/meta/createdBy').val()`,
          `newData.child('createdAt').val() === ${after(2)}.child('servers/'+$s+'/meta/createdAt').val()`,
          "!newData.child('deletedAt').exists()",
        ),
        // Apagado, fica o que estava, mais a data.
        and(
          `!${after(2)}.child('servers/'+$s+'/meta').exists()`,
          'data.exists()',
          "newData.child('name').val() === data.child('name').val()",
          "newData.child('createdBy').val() === data.child('createdBy').val()",
          "newData.child('createdAt').val() === data.child('createdAt').val()",
          "newData.child('deletedAt').isNumber()",
        ),
      ),
    ),
    name: { '.validate': 'newData.isString()' },
    createdBy: { '.validate': 'newData.isString()' },
    createdAt: { '.validate': 'newData.isNumber()' },
    deletedAt: { '.validate': 'newData.isNumber()' },
    ...noOtherFields,
  },
};
// Apagar um servidor inteiro: o dono dele ou o dono do Nimbo, nunca o `nimbo`, e deixando a data em
// serverIndex. É a única gravação aceita na raiz de um servidor; tudo o mais passa pelas regras de dentro.
const deleteServer = and(
  "$s !== 'nimbo'",
  'data.exists()',
  '!newData.exists()',
  or(approvedOwner, nimboOwner),
  `${after(2)}.child('serverIndex/'+$s+'/deletedAt').exists()`,
);

const rules = {
  rules: {
    servers: { $s: { '.write': deleteServer, ...server } },
    ...account,
    platform,
    userServers,
    memberOf,
    ownedServers,
    serverIndex,
  },
};

const target = fileURLToPath(new URL('../database.rules.json', import.meta.url));
const text = JSON.stringify(rules, null, 2) + '\n';
// O Firebase recusa regras acima de 256 KiB. A trava fica antes, para sobrar espaço para um conserto.
const LIMIT = 245 * 1024;
if (Buffer.byteLength(text) > LIMIT) {
  console.error(`database.rules.json ficaria com ${Buffer.byteLength(text)} bytes (limite: ${LIMIT}).`);
  process.exit(1);
}
writeFileSync(target, text);
console.log('database.rules.json atualizado');
