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
const role = "root.child('community/roles').child(auth.uid).val()";
const isOwner = `${role} === 'owner'`;
const isAdmin = or(isOwner, `${role} === 'admin'`);
const approved = and(google, "root.child('community/approved').child(auth.uid).val() === true");
const approvedAdmin = and(approved, isAdmin);
const approvedOwner = and(approved, isOwner);

// Nível mínimo exigido por um nó de acesso (member | admin | owner). O proprietário sempre passa.
const levelOk = (node) =>
  or(`!${node}.exists()`, `${node}.val() === 'member'`, and(`${node}.val() === 'admin'`, isAdmin), isOwner);

// Cargos personalizados (grupos de amigos). Uma categoria ou canal pode exigir até ROLE_SLOTS cargos,
// guardados em posições fixas ("0".."4") porque as regras não conseguem percorrer listas.
// Sem nenhum cargo marcado, vale só o nível (member/admin/owner). Só o proprietário ignora cargos:
// administrador organiza o que enxerga, mas não entra em grupo do qual não faz parte.
const ROLE_SLOTS = 5;
const slots = Array.from({ length: ROLE_SLOTS }, (_, i) => String(i));
const hasRole = (roleId) => `root.child('community/memberRoles').child(auth.uid).child(${roleId}).exists()`;
const rolesOk = (node) =>
  or(
    `!${node}.exists()`,
    isOwner,
    ...slots.map((i) => and(`${node}.child('${i}').exists()`, hasRole(`${node}.child('${i}').val()`))),
  );
const categoryVisible = (id) =>
  and(
    levelOk(`root.child('community/categoryAccess').child(${id})`),
    rolesOk(`root.child('community/categoryRoles').child(${id})`),
  );

// Visibilidade de um canal (metadados e sala). O guard em categoryId evita child(null), que invalida
// a regra; canal sem categoria pertence à categoria padrão.
const channelVisible = (idVar) => {
  const node = `root.child('community/channels').child(${idVar})`;
  const categoryId = `${node}.child('categoryId')`;
  return and(
    levelOk(`root.child('community/channelAccess').child(${idVar})`),
    rolesOk(`root.child('community/channelRoles').child(${idVar})`),
    or(
      and(`${categoryId}.exists()`, categoryVisible(`${categoryId}.val()`)),
      and(`!${categoryId}.exists()`, categoryVisible(`'${DEFAULT_CATEGORY}'`)),
    ),
  );
};
const channelExists = or(
  ...SYSTEM_CHANNELS.map((id) => `$room === '${id}'`),
  "root.child('community/channels').child($room).child('enabled').val() === true",
);
const canRoom = and(approved, channelExists, channelVisible('$room'));

const member = (uidExpr) => `root.child('rooms').child($room).child('members').child(${uidExpr}).exists()`;
const accessLevel = "newData.val() === 'member' || newData.val() === 'admin' || newData.val() === 'owner'";
// Administrador só mexe no que enxerga: sem isso, daria para apagar ou renomear às cegas o canal de
// um grupo alheio. Criar algo novo (ainda sem dados) é livre.
const adminOver = (visible) => and(approvedAdmin, or(isOwner, visible));
// Somente o proprietário pode criar, remover ou alterar uma restrição "somente proprietário".
const accessWrite = (visible) =>
  and(adminOver(visible), or(isOwner, and("data.val() !== 'owner'", "newData.val() !== 'owner'")));
const own = (uidVar) => and(approved, `auth.uid === ${uidVar}`);
const noOtherFields = { $other: { '.validate': false } };
const str = (field, min, max) =>
  and(
    `newData.child('${field}').isString()`,
    `newData.child('${field}').val().length >= ${min}`,
    `newData.child('${field}').val().length <= ${max}`,
  );

const rules = {
  rules: {
    rooms: {
      $room: {
        // Canal apagado deixa a sala sem dono: administradores podem apagar o que sobrou dela, inteira.
        '.write': and(
          approvedAdmin,
          '!newData.exists()',
          ...SYSTEM_CHANNELS.map((id) => `$room !== '${id}'`),
          "!root.child('community/channels').child($room).exists()",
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
    },
    community: {
      approved: {
        '.read': and(google, isOwner),
        $uid: {
          '.read': and(google, 'auth.uid === $uid'),
          // O proprietário não pode revogar a própria aprovação por acidente.
          '.write': and(approvedOwner, or('$uid !== auth.uid', 'newData.val() === true')),
          '.validate': 'newData.isBoolean()',
        },
      },
      requests: {
        '.read': and(google, isOwner),
        $uid: {
          '.write': or(
            and(google, 'auth.uid === $uid', "auth.token.email === newData.child('email').val()"),
            and(approvedOwner, '!newData.exists()'),
          ),
          '.validate': and(
            "newData.hasChildren(['email','createdAt'])",
            "newData.child('email').isString()",
            "newData.child('createdAt').isNumber()",
          ),
          email: { '.validate': 'newData.isString()' },
          createdAt: { '.validate': 'newData.isNumber()' },
          ...noOtherFields,
        },
      },
      // Só o proprietário lista a comunidade inteira (níveis, perfis, fotos, grupos). Os demais leem o
      // próprio nível e, de perfis e fotos, uma pessoa por vez pelo id: o id só aparece para quem
      // divide um canal ou um grupo com ela, então um grupo não enumera o outro.
      roles: {
        '.read': approvedOwner,
        $uid: {
          '.read': own('$uid'),
          // O proprietário não pode rebaixar a si mesmo.
          '.write': and(approvedOwner, or('$uid !== auth.uid', "newData.val() === 'owner'")),
          '.validate': "newData.val() === 'admin' || newData.val() === 'member' || newData.val() === 'owner'",
        },
      },
      profiles: {
        '.read': approvedOwner,
        $uid: {
          '.read': approved,
          '.write': and(approved, 'auth.uid === $uid', 'newData.exists()'),
          '.validate': and(
            "newData.hasChildren(['displayName','createdAt','updatedAt'])",
            str('displayName', 3, 24),
            "newData.child('createdAt').isNumber()",
            "newData.child('updatedAt').isNumber()",
          ),
          displayName: { '.validate': 'newData.isString()' },
          createdAt: { '.validate': 'newData.isNumber()' },
          updatedAt: { '.validate': 'newData.isNumber()' },
          ...noOtherFields,
        },
      },
      // Servidor de retransmissão (TURN) para quem não consegue conexão direta. Os dados ficam aqui,
      // fora do código: só o proprietário grava e só membros aprovados leem (o app precisa deles
      // para montar a conexão).
      // Quem pode configurar a rede além do proprietário (o proprietário escolhe).
      netAdmins: {
        '.read': approvedOwner,
        $uid: { '.read': own('$uid'), '.write': approvedOwner, '.validate': 'newData.val() === true' },
      },
      // Uso do servidor de retransmissão por mês ("2026-11"), em bytes, somado pelos apps. Só cresce,
      // e cada envio soma no máximo 5 GB: é a base da trava de gasto mensal.
      turnUsage: {
        '.read': approved,
        $month: {
          '.write': approved,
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
      turn: {
        '.read': approved,
        '.write': or(approvedOwner, and(approved, "root.child('community/netAdmins').child(auth.uid).val() === true")),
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
      // Foto de perfil, sem Firebase Storage: uma imagem pequena em texto (data URL, já reduzida
      // pelo app para 128x128) ou a foto da própria conta Google. Cada um troca só a própria; o
      // proprietário pode apagar a de qualquer pessoa (moderação). Apagar não passa pelo .validate.
      avatars: {
        '.read': approvedOwner,
        $uid: {
          '.read': approved,
          '.write': or(and(approved, 'auth.uid === $uid'), and(approvedOwner, '!newData.exists()')),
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
      // Índices só com ids (sem nomes): o app descobre o que existe e lê cada item individualmente.
      // Categorias e canais sem acesso são recusados pelo servidor e nem aparecem.
      categoryIds: {
        '.read': approved,
        $id: { '.write': adminOver(or('!data.exists()', categoryVisible('$id'))), '.validate': 'newData.isNumber()' },
      },
      channelIds: {
        '.read': approved,
        $id: { '.write': adminOver(or('!data.exists()', channelVisible('$id'))), '.validate': 'newData.val() === true' },
      },
      categories: {
        $id: {
          '.read': and(approved, categoryVisible('$id')),
          '.write': and(adminOver(or('!data.exists()', categoryVisible('$id'))), `$id !== '${DEFAULT_CATEGORY}'`),
          '.validate': and(
            "newData.hasChildren(['name','createdAt','createdBy','order'])",
            str('name', 2, 32),
            "newData.child('createdAt').isNumber()",
            "newData.child('order').isNumber()",
            "newData.child('createdBy').isString()",
          ),
        },
      },
      channels: {
        $channel: {
          '.read': and(approved, channelVisible('$channel')),
          '.write': and(
            adminOver(or('!data.exists()', channelVisible('$channel'))),
            ...SYSTEM_CHANNELS.map((id) => `$channel !== '${id}'`),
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
        },
      },
      categoryAccess: {
        '.read': approved,
        $id: { '.write': accessWrite(categoryVisible('$id')), '.validate': accessLevel },
      },
      channelAccess: {
        '.read': approved,
        $id: { '.write': accessWrite(channelVisible('$id')), '.validate': accessLevel },
      },
      // Nome e cor de um cargo: só quem tem o cargo (e o proprietário) lê. Quem é de um grupo não
      // descobre o nome dos outros grupos.
      // Nomes e cores dos cargos: só o proprietário. Quem tem um cargo não sabe nem o nome dele, e assim
      // ninguém descobre que existem outros grupos (pedido do dono em 17/11/2026).
      roleDefs: {
        '.read': approvedOwner,
        $roleId: {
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
          '.write': approvedOwner,
          $roleId: { '.validate': 'newData.val() === true' },
        },
      },
      // O mesmo dado ao contrário (cargo → pessoas), gravado junto pelo proprietário: quem tem o cargo
      // vê os colegas daquele grupo (a cor do nome), e só daquele.
      // Quem tem cada cargo: só o proprietário (ver roleDefs).
      roleMembers: {
        '.read': approvedOwner,
        $roleId: {
          '.write': approvedOwner,
          $uid: { '.validate': 'newData.val() === true' },
        },
      },
      ...Object.fromEntries(
        ['categoryRoles', 'channelRoles'].map((key) => [
          key,
          {
            '.read': approved,
            $id: {
              '.write': approvedOwner,
              $slot: {
                '.validate': and(or(...slots.map((i) => `$slot === '${i}'`)), 'newData.isString()'),
              },
            },
          },
        ]),
      ),
    },
  },
};

const target = fileURLToPath(new URL('../database.rules.json', import.meta.url));
writeFileSync(target, JSON.stringify(rules, null, 2) + '\n');
console.log('database.rules.json atualizado');
