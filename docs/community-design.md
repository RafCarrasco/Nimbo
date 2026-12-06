# GoLive Community — arquitetura do produto

## Visão
Um Discord particular focado em lives, com experiência consistente Windows e Web.
O mesmo React deve renderizar os canais e perfis no Electron e no navegador.

## Servidores
Cada pessoa liberada pela dona do Nimbo cria a própria comunidade (um **servidor**), com categorias, canais,
cargos, convites e membros separados dos outros. A comunidade original é o servidor `nimbo` (id fixo, nunca
apagado). Os caminhos do banco saem todos de `src/lib/paths.ts`; o que é de vários servidores (lista, criar,
apagar) fica em `src/servers.ts`, e o que é de dentro de um, em `src/community.ts`.

```
servers/{s}/                 tudo de um servidor: meta {name, createdBy, createdAt}, icon, approved, requests,
                             roles, cargos, convites (invites, roleInvites, serverInvite), categorias, canais,
                             índices e as salas de live (rooms/{canal}/...)
profiles, avatars, presence, prefs/{uid}    da conta: um perfil só, igual em todos os servidores
platform/owner/{uid}         a dona do Nimbo (nenhuma regra deixa gravar: só console ou CLI)
platform/creators/{uid}      quem pode criar servidores (só a dona do Nimbo grava)
platform/netAdmins, turn, turnUsage         o servidor de retransmissão, um só para todos
userServers/{uid}/{s}        os servidores da conta (a barra da esquerda); muda na mesma gravação que approved
memberOf/{uid}               um servidor em que a conta está aprovada: a prova de "membro do Nimbo"
ownedServers/{uid}/{0|1|2}   os servidores de que a conta é dona (o limite de 3, em posições fixas)
serverIndex/{s}              nome e dono de cada servidor, para a dona do Nimbo; guarda os apagados (deletedAt)
```

- **Isolamento**: toda regra de `servers/{s}` consulta só o próprio `{s}`. Dono, administrador, cargo ou
  convite de um servidor não valem em outro, e a dona do Nimbo não lê dentro do servidor dos outros: ela vê a
  lista (`serverIndex`), apaga um servidor e decide quem pode criar.
- **Um dono por servidor**: quem criou (`meta.createdBy`). Não pode ser rebaixado, removido nem sair; o
  proprietário não promove outro proprietário.
- **Criar** é uma gravação só, que as regras só aceitam inteira: `meta`, a aprovação e o nível de dono de quem
  cria, uma posição livre de `ownedServers`, `serverIndex` e `userServers`. O id tem o formato dos ids gerados
  pelo banco, e id de servidor apagado não volta a ser usado.
- **Entrar** é só por convite, com aprovação: o convite do servidor (sem cargo, pedido vai ao proprietário) ou o
  de um cargo (vai também à fila do cargo). O link leva o servidor: `/?convite=CODIGO&s=SERVIDOR` (sem `s`, é o
  `nimbo`). Sem convite válido as regras recusam o pedido. Quem não está em nenhum servidor vê a tela de colar
  o convite (`JoinScreen`).
- **Sair** é da própria conta (menos o dono): aprovação, nível, cargos e gerência saem na mesma gravação.
  **Apagar** é do dono do servidor ou da dona do Nimbo; fica a marca em `serverIndex`, e a entrada que sobra em
  `userServers` dos membros é limpa pelo site de cada um ao abrir.
- **Membro do Nimbo** (lê perfil, foto e presença de um id conhecido, marca presença, lê o TURN) é quem aponta,
  em `memberOf/{uid}`, para um servidor em que está aprovado agora. A conta grava isso ao abrir um servidor.
- **Na tela**: `App.tsx` tem o nível da conta (`Account`: servidores, status, presença, convite em mãos) acima
  da comunidade aberta (`Community`, remontada a cada troca de servidor). O endereço leva `?s=` e `?room=`.
  Trocar de servidor tira a conta do canal (com live no ar, pergunta antes).
- **Banimento** vale por servidor. **Tamanho das regras**: o arquivo gerado tem cerca de 236 KB e o gerador
  falha acima de 245 KiB (o teto documentado é 256 KiB); por isso há uma árvore de regras só, com `$s`.
- **Migração** do formato antigo (`community/...` e `rooms/...`): `scripts/migrate-servers.mjs`, uma vez, no
  corte. Nos caminhos citados abaixo, `{s}` é o id do servidor.

### Entrar no Nimbo, Início e convite que entra direto (05/12/2026)

Decisão do dono: são dois níveis. **Entrar no Nimbo** depende da aprovação de um administrador do Nimbo;
**entrar num servidor** é pelo link de convite do servidor, direto, sem aprovação.

- `platform/members/{uid}`: membro do Nimbo. Sem isso a conta não usa o app (não lê perfis, fotos, presença
  nem o TURN, não entra nem pede entrada em servidor). Substitui `memberOf`, que ficou só para as páginas
  abertas com a versão anterior não quebrarem e não dá mais acesso a nada.
- `platform/requests/{uid}`: quem entra com o Google e não é membro tem o pedido feito sozinho e fica na tela
  de espera. `platform/refused/{uid}`: recusado não pede de novo até desfazerem (o pedido continua na fila,
  marcado).
- `platform/admins/{uid}`: administradores do Nimbo, nomeados só pelo dono. Aprovam e recusam pedidos. Não
  leem `serverIndex` nem nada de dentro dos servidores dos outros. Só o dono tira alguém do Nimbo (pelas
  regras; ainda sem botão), e quem é tirado continua nos servidores em que estava: as regras dos
  servidores não conferem `platform/members` (não cabe no limite de tamanho das regras).
- **Início** (botão no topo da barra de servidores): todas as pessoas do Nimbo, com online e status, a
  caixa para colar um convite e, para os administradores do Nimbo, os pedidos de entrada. É onde cai quem
  foi aprovado e ainda não está em nenhum servidor. Os membros leem a lista de ids de `platform/members`;
  e-mail só aparece para os administradores, no pedido.
- Convite do servidor: o membro do Nimbo grava a própria aprovação junto com `servers/{s}/joinedBy/{uid}`
  (o código usado) e a entrada em `userServers`; as regras conferem que o convite existe agora, não é de
  cargo, e que a conta não está banida. Convite de cargo continua com pedido e aprovação de quem cuida
  do cargo, e também só para membro do Nimbo.
- O canal em que a conta está continua ligado ao navegar por outro servidor ou pelo Início.

## Modelo
- `profiles/{uid}`: nome e metadados de perfil, mais os opcionais cor do cartão, "sobre mim" e status personalizado.
- `servers/{s}/channels/{channelId}`: metadados dos canais gerenciáveis.
- `servers/{s}/roles/{uid}`: owner/admin/member. Apenas owner concede admin.
- `servers/{s}/rooms/{channelId}`: presença de sessão, ofertas, ICE e lives WebRTC.
  - `streams/{uid}/{screen|camera}`: a live anunciada. `startedAt` é na hora do servidor (o tempo no ar sai
    certo mesmo com o relógio de alguém errado); `game` é o nome do jogo, só quando a fonte é um jogo.
  - `watching/{quem assiste}/{quem transmite}/{screen|camera}`: a plateia de cada live. Cada pessoa escreve só
    a própria e ela some quando a conexão cai.
- `servers/{s}/access/{channelId}/{uid}`: futura lista de acesso por canal.
- Canais padrão: geral e competitivo.

## Quem vê o quê (níveis e cargos)
Vale o que está em `scripts/build-rules.mjs` (gera `database.rules.json`); a interface só espelha.

- **Nível** (`servers/{s}/roles/{uid}`): `owner`, `admin` ou `member`. Só o proprietário vê tudo.
  Administrador cria e organiza categorias e canais **que enxerga** e remove sessões abandonadas
  desses canais; não aprova pessoas, não mexe em cargos e não entra em grupo do qual não faz parte.
- **Cargos** (grupos de amigos): `servers/{s}/roleDefs/{id}` (nome e cor), `servers/{s}/memberRoles/{uid}/{id}`
  (o que as regras consultam) e `servers/{s}/roleMembers/{id}/{uid}` (o mesmo dado ao contrário, gravado
  junto por `setMemberRole`). Uma categoria ou canal pode exigir até 5 cargos
  (`categoryRoles`, `channelRoles`): só quem tem um deles lê os metadados e a sala. Sem cargo marcado,
  vale só o nível mínimo (`categoryAccess`, `channelAccess`).
- **Um grupo não enumera o outro.** Só o proprietário lê as listas inteiras de `profiles`, `avatars`,
  `roles`, `netAdmins`, `roleDefs`, `memberRoles` e `roleMembers`. Os demais leem: o próprio nível, os
  ids dos próprios cargos e perfil e foto de uma pessoa por vez, pelo id (o id só aparece para quem divide um
  canal com ela). No site isso é `useCommunity` (lista para o proprietário, item a item para os demais) e
  `usePeople`.
- **Só o proprietário vê o sistema de cargos inteiro** (pedido do dono em 17/11/2026). Desde 03/12/2026 há duas
  aberturas, as duas presas a um cargo: quem **tem** o cargo lê a lista de pessoas dele (`roleMembers/{id}`, só
  ids: é a barra de pessoas), e quem **cuida** do cargo lê também nome e cor (`roleDefs/{id}`). Ninguém lê nada
  de um cargo que não é dele. Na tela, quem não cuida de grupo não vê cadeado, nome de cargo nem cor de cargo.
- **Interface** (estilo Discord): botão direito na pessoa (cargos, nível, revogar), no canal e na categoria
  (editar, permissões, excluir); engrenagem abre a janela de configurações (`ChannelSettings.tsx`, com rascunho e
  barra de salvar); Gerenciar comunidade → Cargos é o editor (`RoleEditor.tsx`: Exibição, Acesso, Membros).
- **Mudar permissão não derruba ninguém**: quando cargos ou níveis mudam, os pedidos são refeitos, mas o que
  estava na tela fica até chegar a resposta nova; os índices mudam em duas gravações (primeiro o que entra, depois
  o que sai, `enterThenLeave`); e o app só tira alguém do canal depois de 3 s sem acesso.
- **Nem os códigos aparecem para quem está de fora** (pedido do dono em 04/12/2026: "o resto, mesmo sendo admin,
  não enxerga ele nem nada do tipo"). Não existe mais índice com todos os canais (`channelIds` acabou). Cada índice
  só é lido por quem enxerga o que ele lista:
  - `categoryIds/{categoria}: ordem`: só categorias **sem cargo**; todo aprovado lê.
  - `roleCategories/{cargo}/{categoria}`: categorias de um cargo; só quem tem ou cuida do cargo.
  - `categoryChannels/{categoria}/{canal}`: canais sem cargo próprio; só quem enxerga a categoria.
  - `roleChannels/{cargo}/{canal}`: canais com cargo próprio; só quem tem ou cuida do cargo.

  A categoria padrão (`lives`) e os canais do sistema não ficam em `categoryIds` nem em `categoryChannels`: o app
  pergunta por eles direto e o servidor recusa para quem não tem acesso. As listas `categoryRoles` e
  `channelRoles` e as listas inteiras de `categories`, `channels`, `categoryAccess` e `channelAccess` são só do
  proprietário; o nível de um lugar (`categoryAccess/{id}`, `channelAccess/{id}`) só a equipe lê, e só do que
  enxerga. Quem não é o proprietário monta a barra lateral só com o que o servidor entrega (`useServed` em
  `useCommunity.ts`). As regras recusam entrada falsa nos índices (categoria com cargo em `categoryIds`, canal de
  outra categoria ou com cargo próprio em `categoryChannels`).
- **Quem mantém os índices**: toda função que cria, move, apaga ou muda os cargos de um lugar grava o índice junto
  (`src/community.ts`). O app do proprietário confere e acerta o que sair do lugar (`repairIndexes`, como já fazia
  o `repairRoleMembers`): só mexe nos quatro índices, nunca em `categoryRoles`, `channelRoles` ou nos níveis.
- **Carimbo de permissões** (`servers/{s}/accessRev`, um número): mudança de nível, ou de cargo da categoria padrão
  e dos canais do sistema, não mexe em índice nenhum; quem grava carimba, e os apps abertos conferem de novo o que
  podem ver. Todo aprovado lê o número; ele não diz o que mudou.

## Grupos: pessoas, quem cuida e convites (03/12/2026)
Um cargo funciona como um **ambiente**: pessoas, canais e quem cuida dele. Serve para abrir o Nimbo a gente que o
dono não conhece sem que ela veja os canais e as pessoas dele. Tudo abaixo é regra do banco; a tela só espelha.

- **Barra de pessoas** (`MemberList.tsx`, à direita): online e offline. Cada um vê quem divide um cargo com ele; o
  proprietário vê todos os aprovados. Presença em `presence/{uid}` (`sessions/{sid}` enquanto a conexão
  durar, `seen` na saída): só a própria conta grava, um aprovado lê uma pessoa por vez, o proprietário lista.
- **Quem cuida de um grupo** (`servers/{s}/managers/{uid}/{roleId}`, só o proprietário grava): `accept` aprova os
  pedidos do grupo; `members` tira gente do grupo e bloqueia a volta. Não vê outros cargos, outras pessoas nem
  outros canais, não muda nível e não bane da comunidade. Quem recebe um grupo para cuidar entra nele junto.
- **Convite** (`servers/{s}/invites/{code}` → cargo; `roleInvites/{roleId}` guarda o código atual): o link é
  `/?convite=CODE`. Quem entra por ele deixa o pedido em `requests/{uid}` (o dono vê) e em
  `roleRequests/{roleId}/{uid}` (quem cuida vê). Aprovar pelo grupo libera a conta **e** dá só aquele cargo, na
  mesma gravação. Gerar um convite novo invalida o anterior.
- **Banir** (`servers/{s}/banned/{uid}`, só o proprietário): tira aprovação, nível e cargos e recusa pedidos novos.
  **Bloquear num grupo** (`roleBans/{roleId}/{uid}`): tira do cargo e recusa pedido para aquele cargo.
- **Apelido** (`servers/{s}/nicks/{uid}`, só o proprietário): aparece no lugar do nome que a pessoa escolheu.
- **Fechar o que já existe**: categoria sem cargo marcado continua aberta a todo aprovado. Em Cargos → Acesso, a
  caixa "Fechar o que está aberto neste cargo" põe os membros de hoje no cargo e prende a ele as categorias abertas
  (`lockIntoRole`). A aba Canais mostra "só X" ou "aberta a todos" em cada categoria.
- **Administrador que não é o dono** só cria categoria já presa a um cargo de que cuida, e canal só dentro de
  categoria que enxerga.
- **Baixar o app**: `DownloadApp.tsx` aponta para o instalador do Release mais recente; só aparece no navegador.
- **Status** (04/12/2026; cartão de perfil em `ProfileCard.tsx`, abre ao clicar na própria foto no rodapé): online,
  ausente, não perturbe ou invisível. A escolha fica em `prefs/{uid}/status`, que só a própria conta lê.
  Ausente e não perturbe viram também a marca pública `presence/{uid}/status` (as duas gravadas juntas,
  `setStatus`). **Invisível não tem marca pública**: quem escolhe não grava sessão em `presence`, a marca de
  ausente / não perturbe fica como estava (como quando se fecha o Nimbo) e o que estava combinado para a queda da
  conexão é desfeito, para o "visto há…" não entregar quando a pessoa fechou o Nimbo de verdade. Para os outros é
  igual a estar offline. Não perturbe também silencia os sons do Nimbo (`useRoomSounds`).
  Quem entra num canal aparece nele para quem vê o canal, mesmo invisível (a lista do canal é outro dado), mas
  **continua offline na barra de pessoas e no cartão** (04/12/2026, pedido do dono: "pessoal me vê somente nas
  calls"): online ali é só a marca de presença (`personOf` em `App.tsx`), e o canal só é mostrado para quem está
  online. Antes, estar num canal contava como online e entregava quem estava invisível.
- **Ausente automático** (`hooks/useAutoIdle.ts`): quem está "online" e passa 10 min sem mexer no Nimbo ganha a
  marca pública de ausente (`presence/{uid}/status`), e a perde ao mexer. A escolha em `prefs` continua "online";
  quem escolheu ausente, não perturbe ou invisível não é tocado, e transmitindo ninguém fica ausente. Liga e desliga
  no cartão do rodapé (fica guardado no aparelho). Com a conta aberta em dois lugares, quem está mexendo desfaz a
  marca posta pelo que ficou parado. No navegador, "mexer" é dentro da página. No app (0.6.0 em diante) vale o
  computador inteiro: a página pergunta `idleSeconds` ao app (tempo sem teclado nem mouse, em qualquer programa),
  então quem joga com o Nimbo atrás do jogo não vira ausente. Limite: controle não conta como toque para o Windows.
- **Cartão das pessoas** (04/12/2026; `PersonCard` em `ProfileCard.tsx`): clicar em alguém na barra de pessoas, ou
  "Ver perfil" no menu do botão direito, abre o cartão dela: foto, status, status personalizado, "sobre mim" e
  "membro desde". Cargos só aparecem para o proprietário (todos os da pessoa) e para quem cuida de um cargo (só os
  que cuida); o selo de nível (proprietário, administrador) só para quem recebe o nível: o proprietário vê o de
  todos, cada um vê o seu. Nada disso é escondido só na tela: são dados que as regras já não entregam aos demais.
- **Cor, "sobre mim" e status personalizado**: campos opcionais de `profiles/{uid}` (`accent`, `about`,
  `custom: { text, emoji, until }`), que só a própria conta grava (`saveProfile`, `setCustomStatus`) e que lê quem
  já lia o perfil. O prazo do status é um instante (`until`): quem mostra confere (`activeCustom`) e o app da
  própria pessoa apaga quando vence; nada roda no servidor. A frase só é mostrada enquanto a pessoa está online.
  Limite conhecido: ela fica gravada no perfil, então quem lê o banco direto vê a troca mesmo com a pessoa
  invisível (como já acontecia ao trocar o nome).
- **Mover e desconectar pessoas** (`orderMember`, `disconnectMember`): a equipe que enxerga o canal grava uma
  ordem em `rooms/{canal}/orders/{uid}` (`{ by, at, to? }`); só a pessoa lê e apaga a própria ordem, e é o app dela
  que obedece (`LiveRoom.onOrder` → `obey` em `App.tsx`): sai do canal ou entra em `to`, e só entra se ela mesma
  tiver acesso ao destino (as regras não conferem isso: quem decide é o acesso de quem é movido). O proprietário
  não recebe ordem. Ao desconectar, se o app da pessoa não sair em 3 s, a sessão dela é removida.
- **Emoji de canais e categorias**: campo opcional `icon` em `channels/{id}` e `categories/{id}`, gravado por quem
  já edita o lugar (Configurações → Visão geral). Os lugares que vêm com o Nimbo (Lives, Geral, Competitivo) não
  têm nó próprio: o emoji deles fica em `servers/{s}/systemIcons/{id}`, que todo aprovado lê e só o proprietário
  grava.
- **Ordem (arrastar)**: a equipe arrasta canais (dentro da categoria ou para outra) e categorias na barra lateral.
  Canal: `order` opcional (sem ele vale `createdAt`); categoria: `order`, repetido em `categoryIds` quando ela é
  aberta. Só quem foi arrastado muda, para um valor entre os dois vizinhos (`placeChannel`, `placeCategory`):
  assim o que a conta não enxerga fica onde estava. Os canais do Nimbo e a categoria padrão ficam sempre em cima
  (`sortChannels`, `sortCategories`). O arrasto usa eventos de ponteiro (só mouse), não o arrastar e soltar do
  navegador, que a janela do app no Windows pode tomar para si.
- **Configurações da pessoa** (`UserSettings.tsx`): um lugar só, aberto pela engrenagem do rodapé, por "Editar
  perfil" e pelo botão de configurações da transmissão. Abas: Meu perfil (vai para o banco, com rascunho e barra
  de salvar), Aparência, Avisos e status (sons, aviso de live, notificação do sistema e ausente automático),
  Transmissão e Atalhos. Fora o perfil, tudo fica guardado no aparelho (`localStorage`) e vale na hora.
- **Aviso de live e sino por pessoa** (`lib/liveAlerts.ts`, efeitos em `App.tsx`): quem está conectado num canal
  é avisado quando alguém começa uma live em outro canal da **mesma categoria** (pedido do dono: "só para quando
  estou na categoria", confirmado como "só conectado nela"). Sem estar conectado, ou em outra categoria, nada é
  avisado. O aviso é o da tela ("Fulano começou uma live em Canal", com Assistir, que leva a conta para o canal
  da live) mais o som de live nova; no próprio canal continua o aviso que já existia. Vem dos `streams` que a
  barra lateral já escuta (`useRoomsPresence`, campo `known` = a lista do canal já chegou): o que estava no ar
  ao entrar, ou quando a lista de um canal chega, não é novidade (`startedLives`), e a mesma live avisada de
  novo em menos de 30 s conta uma vez (`firstInAWhile`). Nada é gravado no banco e nenhuma regra muda.
  - **Sino**: no cartão da pessoa e no menu do botão direito ("Avisar das lives"). Vem ligado; desligado, as
    lives daquela pessoa não geram aviso nenhum para esta conta, nem no próprio canal. Fica no aparelho, por
    conta (`nimbo.liveAlerts.muted`).
  - **Notificação do sistema** (desligada até a pessoa ligar em Avisos e status, porque precisa da permissão):
    com o Nimbo minimizado ou atrás de outro programa, o aviso de live aparece também como notificação (API
    `Notification` da página, sem som próprio). Clicar traz o Nimbo e faz o mesmo que Assistir. Em não
    perturbe não há som nem notificação, só o aviso da tela. No app para Windows quem dá a permissão à página
    é o próprio app, do 0.6.2 em diante (`desktop/rust-app/src/permission.rs`): o navegador embutido não tem
    barra de permissão e negava sozinho, então em app mais antigo a opção fica desabilitada pedindo a
    atualização. A notificação lá é a do WebView2 (um cartão no canto da tela, com o endereço do site no
    topo), não a da central do Windows; com o app minimizado a página continua "visível", e quem decide é o
    foco (`document.hasFocus()`).
- **Atalhos globais** (app 0.6.0 em diante; `lib/shortcuts.ts`, aba Atalhos de `UserSettings.tsx`,
  `desktop/rust-app/src/shortcuts.rs`): teclas que valem com o Nimbo atrás de outro programa. Ações: transmitir
  a tela, webcam, sair do canal e mostrar o Nimbo; nenhuma vem com atalho. A pessoa clica no botão da ação e
  aperta a combinação (Esc desiste); a escolha fica no aparelho. A página manda todos de uma vez para o app, que
  registra no Windows e devolve, por ação, se deu ou por que não (outro programa já usa). Cada toque volta para a
  página, que decide o que fazer: o app não sabe o que é "sair do canal". Regras até o app 0.6.3, conferidas na
  página e de novo no app: Ctrl ou Alt junto (tecla comum sozinha viraria atalho no meio de uma frase), ou uma
  tecla de função sozinha; nunca a tecla Windows; só teclas com o mesmo nome em qualquer teclado; e a página
  recusava as combinações que quase todo programa usa (Ctrl+C, Alt+F4...), porque o Windows aceitaria e elas
  parariam de funcionar no computador inteiro. Do 0.6.4 em diante qualquer tecla serve (ver "Qualquer tecla"
  abaixo). Gravando, os atalhos ficam em pausa (senão o atalho antigo dispararia em vez
  de ser lido), e a pausa só acaba quando a tecla recém-gravada é solta (`holdShortcutsUntilReleased`; teto de
  4 s): registrado com a tecla ainda no fundo, o atalho novo era disparado pela repetição do teclado, e quem
  segurava a combinação meio segundo via a escolha do que transmitir abrir no meio da configuração (medido em
  05/12/2026). Ao sair da conta o app solta as teclas. No navegador a aba só explica: uma página não enxerga o
  teclado fora dela.
  - **Tecla que já tem dono** (app 0.6.1, pedido do dono: "tem que deixar"): quando o Windows não deixa
    registrar (o F12, reservado ao depurador, ou uma combinação que outro programa já pegou), o app passa a só
    escutar a tecla (`listen.rs`, gancho `WH_KEYBOARD_LL` numa thread própria) e ela vale nos dois programas; a
    aba mostra "vale nos dois" embaixo da ação (`shared` na resposta do `shortcuts.set`). F1, F5 e F11 sozinhas
    são sempre só escutadas. O gancho só existe enquanto há um atalho assim, compara a tecla com a lista e não
    guarda nem repassa o que foi digitado. Limite: com um programa aberto como administrador na frente, o
    gancho não recebe as teclas (os atalhos registrados recebem). Com a janela do próprio Nimbo em foco o
    gancho só é chamado do app 0.6.2 em diante: o tao pedia ao Windows o teclado "cru" para a janela e, com
    esse pedido de pé, o Windows não chama o gancho do processo que está em foco (medido em 05/12/2026; o
    `device_event_filter(Always)` em `main.rs` desfaz o pedido).
  - **Qualquer tecla** (app 0.6.4, pedido do dono em 05/12/2026: "o numLock não deixa, tem que deixar ele usar
    qualquer coisa do pc dele"): toda tecla do teclado serve, sozinha ou com Ctrl, Alt e Shift. Ficam de fora
    só a tecla Windows, o Ctrl+Alt+Delete (é do Windows) e Ctrl, Alt e Shift sozinhos (só acompanham outra
    tecla; o Esc desiste da gravação). O que muda é quem fica com a tecla (`shared` em `shortcuts.rs`): a
    combinação com Ctrl ou Alt e a tecla de função continuam registradas só para o Nimbo; a tecla sozinha ou só
    com Shift, e as combinações que quase todo programa usa (Ctrl+C, Alt+F4, Alt+Tab), o app só escuta, porque
    uma letra tomada pelo Nimbo não seria mais digitada em lugar nenhum. A aba avisa embaixo da ação ("o Nimbo
    só escuta essa tecla"), e que tecla de escrever dispara também no meio de um texto. A escuta reconhece a
    tecla pela posição física (código de varredura, `Key` em `listen.rs`), que é o que o `KeyboardEvent.code`
    grava: vale igual no ABNT2 e no americano, e o teclado numérico vale com o Num Lock ligado ou desligado.
    Num Lock, Pause, Print Screen, Caps Lock e Scroll Lock são reconhecidos pelo código virtual (o Windows os
    entrega de mais de um jeito). O nome das teclas de pontuação na aba vem do teclado da pessoa
    (`navigator.keyboard.getLayoutMap`); o Print Screen só avisa a página ao ser solto, e é aí que é gravado.
    Com app anterior ao 0.6.4 a página mantém as regras antigas e pede a atualização. Botões do mouse não
    entram: não foram pedidos, e um gancho de mouse roda a cada movimento.
  - **Transmitir a tela pelo atalho** (app 0.6.1): começa pela janela em que a pessoa está, sem trazer o Nimbo
    para a frente. O app anota a janela da frente no toque (`front_window`) e a página pede `media.front()`, que
    devolve o item do seletor para ela (jogo em tela cheia continua indo pelo monitor, com o som só dele). Sem
    janela para transmitir (o próprio Nimbo ou a área de trabalho na frente), abre a escolha como antes: tela
    inteira nunca vai ao ar sem a pessoa escolher. Se a live não começa, o Nimbo vem para a frente com o motivo.
    - **Troca pelo atalho** (retorno de outra pessoa, repassado pelo dono em 05/12/2026: "se ele muda de app e
      clica na bind, deveria ir para o outro app"): com a live no ar e outra janela em foco, o atalho passa a
      live para ela (`switchesTo` em `live/native.ts`, pela mesma troca de fonte do botão Trocar). Encerra
      como antes quando a janela em foco é a transmitida, quando o foco está no Nimbo e quando o que está no ar
      é uma tela inteira (o que está na frente já aparece). É decisão da página: vale com app 0.6.1 em diante.
    - **Começo da captura** (app 0.6.4, `media_start`): a janela minimizada volta para a tela e o app espera
      ela voltar de verdade (até 4 s; antes eram 350 ms fixos, pouco para um jogo em tela cheia); se a janela
      cobre o monitor, a captura é do monitor (o jogo que estava minimizado na lista volta em tela cheia, e
      janela de jogo em tela cheia dá imagem preta) e a resposta diz isso à página (`monitor`), que pausa a
      live quando o jogo sai da frente. Quando o Windows recusa criar a captura, o app tenta de novo três vezes
      (2 s no total); se uma troca falha de vez, a live volta para a fonte de antes. Origem: um erro "Parâmetro
      incorreto (0x80070057)" na live pelo atalho, mandado pelo dono em 05/12/2026 sem dizer a janela. **Não
      foi reproduzido** (janela minimizada, minúscula, voltando de minimizada, troca rápida de fonte e todas as
      janelas abertas no PC de teste capturam normalmente), então estas medidas são defesa, não a correção de
      uma causa conhecida; o aviso de erro agora leva o que o app viu da janela, para achar a causa se voltar.
    - **O jogo aberto** (app 0.6.3, reclamação do dono em 05/12/2026: "ele abre o menu e pede tela, aí fica
      difícil"): sem janela para transmitir na frente, o `media.front()` devolve o jogo aberto, se houver um só
      (`open_game` em `sources.rs`). É o caso de quem voltou do jogo para entrar no canal e aperta o atalho com
      o Nimbo em foco, ou tem o Nimbo em foco no segundo monitor. Jogo aqui é executável da tabela de jogos
      (`games.rs`), com janela ou só pelo processo, ou janela da Unreal; janela que só "parece jogo" por cobrir
      o monitor não entra (um navegador maximizado no segundo monitor cobre a tela e não vai ao ar sozinho).
      Jogo minimizado volta para a tela ao começar, como na escolha. O jogo que só entra na lista pelo processo
      (anticheat) também passa a valer como "a janela da frente" quando a janela em foco é do processo dele.
- **Tamanho da interface e modo compacto** (`lib/appearance.ts`): o tamanho é o `zoom` do CSS na raiz (80% a
  150%). Ele multiplica também `vh`/`vw` e as posições em px: a folha de estilos divide essas medidas por
  `--zoom`, e quem posiciona algo pela posição do mouse (menu do botão direito, cartão de pessoa, prévia da live,
  linha e rótulo do arrasto, recorte da foto) passa por `px()`. Regra para código novo: medida de janela no CSS
  leva `/ var(--zoom, 1)`; `left`/`top` calculados de `clientX` ou `getBoundingClientRect` levam `px()`. As
  consultas de mídia não enxergam o zoom (a janela continua "larga" com tudo maior). O modo compacto é a classe
  `compact` na raiz: linhas mais baixas nas listas de canais e de pessoas.
- **Boas-vindas** (`Welcome.tsx`): aparece uma vez, logo depois de a pessoa aprovada escolher o nome (é o
  primeiro perfil dela), com o mínimo para se achar e um atalho para o perfil. Não guarda nada: quem já tem
  perfil nunca vê.

Limites conhecidos: categoria ou canal restrito só por **nível** (ex.: só administradores) e sem cargo continua
com o código visível em `categoryIds` / `categoryChannels` para quem enxerga o lugar em volta (só o código, sem
nome nem conteúdo); o carimbo `accessRev` mostra a todos **quando** alguma permissão mudou, não o quê; categoria
apagada por um administrador deixa a lista `categoryRoles/{id}` dela para trás (só o proprietário a apaga, e ela
não dá acesso a nada); quem cuida de grupo não renomeia pessoas nem revoga aprovação; o app nativo
(`feat/full-rust`) ainda lê o índice antigo (`channelIds`) e precisa passar para os índices novos.

## Segurança e rollout
Esta branch prepara UI e serviços. **Não publique regras permissivas nem ofereça administração em produção sem testes de regras**. A autenticação anônima atual não é um sistema de identidade seguro para administrar usuários, pois IDs podem mudar quando o usuário limpa dados locais. Antes de liberar controles administrativos, implementar login durável (Google/email), provisionamento seguro de owner e regras testadas no emulator. O acesso de pessoas e canais restritos deve ser validado no banco, nunca só pela interface.

## Próximos marcos
1. Perfis e navegação entre canais, sidebar com lives e presença.
2. Cadastro durável de conta e provisionamento de owner.
3. RBAC de canais/membros, convites e painel administrativo.
4. Motor de voz separado do vídeo. Ao encerrar live, não derrubar peers de voz nem lives alheias.
5. Revisão multi-peer: pares negociados por participante e mídia (evitar sobrescrever streams ao receber nova track).
6. Captura Windows por jogo; opt-in para loopback de sistema; echo cancellation para microfone; isolamento de áudio.
7. Testes de regras Firebase, testes E2E multiusuário, perfis falsos e carga de 5–20 pessoas.

## Reversecord
Referência conceitual apenas; nenhum código/biblioteca binária do projeto de engenharia reversa será incorporado.
