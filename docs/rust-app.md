# Nimbo em Rust: plano

Objetivo: o app de Windows deixa de ser Electron e passa a ser Rust, sem perder nada do que o
app atual faz. Este documento diz o que muda, o que ganha e em que ordem.

## O que foi medido (11/11/2026, i5-14600KF + RTX 5070)

| Cenário (1080p, muito movimento, teto de 8 Mbps) | Codificador | Resolução entregue | CPU do app |
|---|---|---|---|
| App atual, padrão (VP8) | software | 480x270 | ~3% |
| App atual com H.264 da placa de vídeo | NVIDIA | 1280x720 | ~3% |

Primeira versão do motor em Rust (`desktop/rust-media`, etapas 1 e 2), mesma cena, tela 1920x1080:

| Medida | Rust | App atual (Electron, H.264 da placa) |
|---|---|---|
| Só captura | 48 quadros/s, ~0% de CPU | não medido separado |
| Captura + H.264 pela placa, 8 Mbps | 48 quadros/s em 1920x1080, 4% a 25% de um núcleo (3 rodadas) | 48 quadros/s em 1280x720, ~3% de um núcleo |
| Tamanho do executável | 0,4 MB | ~100 MB (instalador) |

Os 48 quadros/s são o limite da cena de teste, não do capturador. O Rust manteve 1080p cheio, mas
**ainda não gasta menos CPU que o Electron**: o codificador usado nesta etapa (MediaTranscoder do
Windows) converte cor na CPU. Trocar por Media Foundation direto na textura da GPU é parte da etapa 2.

Envio por WebRTC (`nimbo-media serve`, etapas 3 e 4), navegadores assistindo a tela enviada pelo Rust:

| Espectadores | Quadros recebidos por cada um | Pacotes perdidos | CPU do Rust (um núcleo) |
|---|---|---|---|
| 1 | 24/s em 960x540 | 0 | ~25% |
| 4 | 24/s em 960x540 | 0 | ~27% a 32% |

Um codificador só serviu os quatro: o custo quase não cresceu com a plateia. A resolução e os
quadros estão baixos porque esta versão ainda codifica por software (OpenH264) e copia cada quadro
da GPU para a memória; a codificação pela placa substitui isso.

Com a codificação pela placa direto na GPU (`hw.rs`, sem copiar o quadro para a memória) e controle de
banda, mesma cena, 1920x1080 a 8 Mbps:

| Espectadores | Rust: recebido por cada um | Rust: CPU (um núcleo) | Electron: recebido | Electron: CPU (um núcleo) |
|---|---|---|---|---|
| 1 | 1920x1080, 48 quadros/s, 0 perdidos | ~1% a 3% | 1280x720, 47 quadros/s | 2,6% |
| 5 | 1920x1080, 48 quadros/s, 0 perdidos | ~0,3% a 3% (7% nos primeiros 5 s) | 1280x720, 47 quadros/s | 6,4% |
| 8 | 1920x1080, 48 quadros/s, 0 perdidos | não medido isolado | - | - |

- Codificar um quadro custa 0,25 ms de CPU; nenhum quadro foi descartado.
- O Electron usa um codificador da placa por espectador e entregou 720p; o Rust usa um só e entregou 1080p.
- A taxa de bits muda com a live no ar (pedido de 8 para 2 Mbps: a média caiu de 6,4 para 3,9 Mbps em 4 s).
- Os 48 quadros/s são o limite da cena de teste. O número do Electron inclui desenhar a cena de teste.
- Não medido: uso da GPU, máquinas Intel/AMD, rede real com perda.
- Em 14/11, com som e as correções da revisão: 5 espectadores em 1920x1080 a ~40 quadros/s, som sem perda,
  6% a 14% de um núcleo. A banda alvo ficou em 8 Mbps depois de 12 s de tela parada (antes caía para 1,3 Mbps).

Conclusões:

1. Em máquina forte o CPU não é o gargalo; a qualidade por megabit é. O H.264 pela placa de vídeo
   já entrou no app atual (PR #5).
2. O custo que cresce de verdade é **um codificador por espectador**. O WebRTC do navegador
   codifica o mesmo vídeo de novo para cada amigo que assiste. Com 5 amigos são 5 codificações.
   É isso que pesa em máquina fraca e é isso que só um motor próprio resolve.

## Onde o Rust ganha

| Parte | Hoje (Electron) | Em Rust | Ganho |
|---|---|---|---|
| Codificação | 1 por espectador | **1 para todos** | CPU/GPU não cresce com a plateia |
| Captura | Chromium copia quadros entre processos | Windows Graphics Capture direto na GPU | Menos cópia, menos atraso |
| Áudio do jogo | Programa auxiliar em C# | WASAPI no mesmo processo | Um programa a menos |
| Instalador | ~100 MB | ~10 a 15 MB | Download e atualização rápidos |
| Memória parado | ~250 MB | ~80 MB | |

O que **não** muda: a interface continua sendo HTML/CSS (a mesma do site), desenhada pelo
WebView2 que já vem no Windows. Reescrever botões em Rust não deixaria nada mais rápido e
duplicaria todo o trabalho entre site e app.

## Arquitetura

```
┌──────────────────────── Nimbo.exe (Rust, Tauri 2) ────────────────────────┐
│  WebView2: interface do site (login, canais, assistir lives)              │
│      │  comandos (IPC)                    ▲ eventos                        │
│      ▼                                    │                                │
│  nimbo-media (Rust)                                                        │
│    captura  → Windows Graphics Capture (janela, tela, jogo)                │
│    vídeo    → codificador H.264 da placa (Media Foundation), 1 só          │
│    áudio    → WASAPI process loopback → Opus                               │
│    envio    → WebRTC em Rust (str0m): 1 conexão por espectador,            │
│               todas recebendo os mesmos pacotes já codificados             │
│  janela, seletor de tela, vigia do jogo, atualização, login                │
└────────────────────────────────────────────────────────────────────────────┘
```

- **Quem assiste não muda.** Site, celular e app continuam recebendo WebRTC normal.
- **Sinalização não muda.** A interface continua falando com o Firebase; ela só repassa a
  oferta/resposta e os candidatos ICE para o motor em Rust em vez de para o navegador.
- **Assistir** continua no WebView2 (decodificação pela placa de vídeo já acontece lá).
- **TURN, trava de gasto e regras do banco** continuam os mesmos.

## Por que não deu certo antes

A primeira tentativa (`refactor/nimbo-rust-migration`) reescreveu a interface em Rust/WASM e
deixou a captura por conta do WebView2. O WebView2 não deixa o app escolher a janela nem separar
o áudio do jogo, então CS e Valorant voltariam a falhar. Aqui é o contrário: a interface fica, e
o Rust assume justamente a captura e o envio.

## Etapas

Em 14/11/2026 o app em Rust virou o Nimbo oficial (versão 0.5.0): é o que o link de download entrega, e o
instalador dele remove o app antigo em Electron. Estado:

| # | Entrega | Estado |
|---|---|---|
| 1 | Captura nativa de tela/janela | **Feito** (`desktop/rust-media`) |
| 2 | Codificação H.264 pela placa, uma só | **Feito**: direto na GPU; o quadro sai ~3 ms depois de entregue |
| 3 | Envio WebRTC em Rust | **Feito**: 1080p, com controle de banda |
| 4 | Vários espectadores com 1 codificador | **Feito**: 8 abas em 1080p, nenhum pacote perdido |
| 5a | Sinalização: o site conecta quem assiste ao motor de quem transmite | **Feito** (`src/live/native.ts`), revisado e corrigido |
| 5b | Janela do app (Tauri) com a interface do site e a ponte | **Feito** (`desktop/rust-app`): live de verdade testada no emulador |
| 6a | Som do jogo, capturado e enviado junto com o vídeo | **Feito** (`desktop/rust-audio` + Opus no motor): quem assiste recebe a faixa de áudio |
| 6b | Lista de janelas, tela cheia e vigia do jogo | **Feito** (`desktop/rust-native`) |
| 6c | Seletor "o que transmitir", com miniaturas e ícones | **Feito** (`src/components/SourcePicker.tsx`) |
| 6d | Pausa (tela escura para quem assiste) e fim da live quando o jogo ou a janela fecha | **Feito no motor e no app**; a pausa foi vista por quem assiste. Não testado com jogo de verdade |
| 6e | Login pelo navegador | **Feito** com credenciais de teste; falta um login real do Google |
| 7a | Instalador e atualização automática assinada | **Feito**: instalado numa máquina com o app antigo aberto (fechou, removeu, trocou os atalhos); ciclo de atualização testado localmente |
| 7b | Troca: o app em Rust vira o Nimbo | **Feito em 14/11/2026** (0.5.0). Quem está no app antigo vê no site o convite para baixar o novo |

### O que ainda não foi testado com gente de verdade

1. Jogo de verdade: som, tela cheia, Alt+Tab, anticheat (CS2, Valorant).
2. Alguém em outra rede e o servidor de retransmissão (TURN).
3. ~~Login real do Google no app novo~~: funcionou em 14/11/2026.
4. A primeira atualização pelo GitHub (o ciclo foi testado com um servidor local): a 0.5.1 é a primeira.
5. Placas Intel e AMD, e máquina sem codificador na placa.

Se algo disso falhar feio, o caminho de volta é publicar de novo o instalador do Electron (Release 0.4.1) como
"latest" e tirar o convite do site (`LEGACY_APP` em `src/components/UpdateBanner.tsx`). O código do app antigo
continua em `desktop/main.cjs` por isso.

### Caminhos de rede (corrigido na 0.5.1)

No primeiro dia da 0.5.0, duas pessoas que se viam no app antigo deixaram de se ver (`connection failed`, nenhum
candidato remoto aproveitado). Medido na mesma máquina: o WebView2 oferecia 2 endereços (um nome `.local` e o
endereço público) contra 9 do Electron (todas as placas, IPv6, rede virtual de jogo). Do outro lado, o motor só
oferecia a rota padrão em IPv4. Duas correções:

- **Casca** (`desktop/rust-app/src/network.rs`): o Chromium só libera todos os endereços para a página que tem
  permissão de câmera, então o app concede a câmera à origem do Nimbo no perfil do WebView2, e desliga a troca do
  endereço local por nome `.local`. Depois disso: 9 endereços, igual ao Electron.
- **Motor** (`accept` em `desktop/rust-media/src/engine.rs`): um soquete por endereço local (até 6 IPv4 e 4
  IPv6), cada um com seu candidato. Conferido mantendo um candidato por vez na resposta: segunda placa, rede
  virtual e IPv6 conectam e passam vídeo.

Quem está atrás de CGNAT dos dois lados, sem IPv6 e sem rede virtual em comum, continua precisando de TURN.

Medido em 14/11/2026 com um espectador remoto de verdade (Chrome num servidor do GitHub Actions, sinalização
cifrada pela branch `test/remote-viewer`):

- **Motor pela internet funciona**: espectador com NAT amigável conectou em 0,4 s pelo endereço público dos dois
  lados e recebeu vídeo (155 quadros em 5 s).
- **Rede difícil não conecta nem no app antigo**: com o servidor simulando NAT simétrico (porta pública que muda a
  cada destino), a conexão falhou tanto no WebView2 quanto no Electron que tem regra de entrada no Firewall do
  Windows. A regra de firewall do app antigo não era o que fazia a diferença; para esses casos só o TURN resolve.
- O app antigo ganhava uma regra de entrada no firewall (o Windows perguntava na primeira vez); o novo não tem.
  Não mudou o resultado nos testes acima.

### Quem manda o primeiro pacote (corrigido na 0.5.2)

A 0.5.1 não resolveu o caso que a motivou. A causa de verdade, medida em 15/11/2026 na rede do dono (dois
roteadores em série em casa: o dele e o modem da operadora) contra o servidor de teste:

| Quem manda primeiro | Resultado |
| --- | --- |
| O lado de fora (como o motor fazia ao aceitar a oferta) | 0 pacotes passam, nos dois sentidos, mesmo depois de o lado de dentro mandar: a conversa fica morta |
| O lado de dentro | 90 de 90 |
| O lado de dentro, só com pacotes de vida curta (TTL 3 ou 4) que morrem no provedor | 90 de 90, e o lado de fora não é alcançado antes da hora |
| Idem com TTL 2 | 0: não atravessa os dois roteadores de casa |

No app antigo quem assistia testava os caminhos primeiro; no motor, quem transmite respondia à oferta e já saía
testando, então o pacote dele chegava ao roteador de quem assiste antes do primeiro pacote de quem assiste. A
versão do app, a regra de firewall e o Radmin (desligado na máquina dele desde 11/10) não tinham relação.

Correção (`Quiet` em `desktop/rust-media/src/engine.rs`): até o espectador mandar o primeiro pacote, ou 1,5 s,
o que sai do motor leva 4 saltos de vida e vai no máximo um pacote a cada 300 ms por destino. Isso abre a
passagem nos roteadores de quem transmite sem alcançar o roteador de quem assiste. Conferido com o motor de
verdade e silêncio de 8 s (`NIMBO_QUIET_MS=8000`): o espectador remoto mandou primeiro e a conexão fechou em
0,4 s, com vídeo. Na rede local o pacote chega direto e o silêncio acaba na hora.

**0.5.4, depois de a 0.5.2 e a 0.5.3 não resolverem o caso do dono.** O que se soube em 15/11/2026:

- O aparelho que mata a conversa é o modem da Vivo (192.168.15.1), também sozinho, sem o roteador do dono
  atrás (medido pelo Wi-Fi direto do modem: de fora primeiro, 0 de 90; de dentro primeiro, 90 de 90). O técnico
  tinha tirado o modem do modo bridge na véspera: por isso "antes funcionava".
- Pelo Wi-Fi do modem a live do amigo conecta porque os dois lados têm IPv6; pelo cabo, atrás do roteador do
  dono, não há IPv6 e sobra o IPv4 que o modem barra.
- A rede de todos no canal tem porta pública estável e igual à local (lido das ofertas que cada app mandou para
  uma live de teste): ninguém ali precisa de TURN por causa de NAT simétrico.
- Defeitos do silêncio da 0.5.2/0.5.3: 4 saltos para todo mundo é um a mais que o necessário para quem tem um
  roteador só (o pacote anda um salto mais longe e pode alcançar o modem de quem assiste), e a abertura dependia
  da fila de testes do WebRTC (um a cada 50 ms, o endereço público por último). Agora o motor mede os roteadores
  de casa (`tracert` até 1.1.1.1, endereços privados ou de CGNAT no começo da rota) e usa esse número mais um; e
  manda um pacote de abertura para cada endereço de quem assiste já ao aceitar a oferta, antes de a resposta sair.
  Conferido com espectador remoto: mediu 2 roteadores pelo cabo e 1 pelo Wi-Fi, e conectou em 0,5 s.
- Não foi conferido entre o dono (pelo cabo) e o amigo: precisa de quem transmite na 0.5.4.
- Nesta máquina, UDP entre dois soquetes em 127.0.0.1 não é entregue (filtro de rede local): testes de rede usam
  o endereço da placa.

### Lives pelo navegador: quem manda o primeiro pacote (site, 15/11/2026)

O silêncio do motor só vale para as lives de tela do app. Webcam e quem transmite pelo site usam a conexão do
navegador, onde quem responde à oferta acaba testando os caminhos primeiro. Com quem transmite atrás de um
modem como o da Vivo, o primeiro pacote chegava de fora e a conversa morria.

O navegador não deixa escolher a hora do pacote, mas um lado só consegue mandar para os endereços que já
recebeu. Medido em 15/11/2026 com o PC do dono ligado direto no modem da Vivo (modo roteador) e um Chrome num
servidor do GitHub Actions, no app (WebView2) e no Electron:

| Como a oferta sai daqui | Resultado nos dois programas |
| --- | --- |
| Com os endereços (o lado de fora testa primeiro) | falhou |
| Sem os endereços; eles seguem 1,5 s depois de a resposta ser aplicada (este lado testa primeiro) | conectou, IPv4 público dos dois lados |

Também medido: pedir "rota nova" no Chromium abre portas novas (61338/61339 viraram 61340/61341), então uma
conversa morta numa tentativa não contamina a seguinte.

O que o site faz agora (`src/live/iceOrder.ts`, usado em `src/live/room.ts`):

- **Primeira tentativa**: como sempre foi, a não ser que este aparelho já tenha aprendido que a rede dele
  precisa mandar primeiro.
- **Depois de uma falha**, as duas ordens são tentadas em sequência. Quem manda primeiro segura os próprios
  endereços até já ter mandado testes para os do outro lado (confere pelos números do próprio navegador, com
  mínimo de 0,7 s e teto de 2,5 s); o outro lado espera 2 s antes de aplicar os endereços recebidos. Cada lado
  age sozinho e as duas ações dão no mesmo, então funciona com o outro lado em versão antiga do site.
- **Aprendizado**: se só conectou com este lado mandando primeiro, depois de falhar do outro jeito, o aparelho
  guarda isso por 30 dias (`nimbo.ice.lead` no armazenamento local) e passa a mandar primeiro já na primeira
  tentativa. O contrário apaga a anotação.
- O "Copiar diagnóstico" mostra a ordem da rodada atual (`firstPacket`).

No emulador, com duas contas e uma webcam de teste, as quatro combinações conectaram: um lado segurando, um
lado esperando, os dois esperando (2 s) e os dois segurando (libera sozinho em 5 s).

Não resolve: os **dois** lados atrás de roteadores assim (nenhuma ordem serve; só o servidor de retransmissão)
e NAT simétrico. Não medido: a correção rodando no site entre duas casas de verdade (a bancada mediu o
mecanismo com uma página de teste, não o `room.ts`), Firefox e Safari, e celular.

### Assistir live do app: IPv4 primeiro, IPv6 depois (site, 23/11/2026)

Relato do dono em 23/11/2026: com o roteador dele em modo AP, o modem da operadora voltou a ser o único
roteador da casa e ele não conseguia assistir a live de nenhum amigo. No diagnóstico da live, todos os
caminhos com pedidos enviados e nenhuma resposta, em IPv4 e IPv6.

O que foi medido, do PC dele, contra a live de um amigo (motor 0.5.7), com um participante de teste no canal:

| Espectador de teste | Resultado |
| --- | --- |
| Só pacotes UDP, IPv4, mandando assim que a resposta chega (7 rodadas) | 162 pedidos, 162 respostas |
| Chromium, resposta aplicada inteira (como o site fazia), 3 rodadas | 18 pedidos, 0 respostas em todos os caminhos |
| Chromium, resposta sem os endereços IPv6 do transmissor | conectou em ~0,2 s, com vídeo |
| Chromium, resposta sem o endereço privado do transmissor (IPv6 mantido) | não conectou |
| Chromium, função nova do site (IPv6 oferecido 1 s depois), 4 rodadas | conectou em ~0,2 s, mais de 100 quadros |

- **Causa:** o navegador testa os pares IPv6 antes do endereço público IPv4 (que sai ~0,5 s depois, medido).
  Na rede dele o IPv6 tem endereço e sai, mas a volta não chega. O pacote IPv6 chega ao motor de quem
  transmite, que encerra o silêncio inicial (`Quiet`) para **todos** os caminhos e passa a mandar pelo
  IPv4 com vida normal. Esse pacote IPv4 bate no modem de quem assiste antes do primeiro pacote IPv4 de
  dentro, e o modem mata a conversa.
- **Correção no site** (`src/live/iceFamily.ts` + `NativeReceiver.onAnswer`): a resposta é aplicada sem os
  endereços IPv6 do transmissor; eles são oferecidos ao navegador 1 s depois, se ainda não conectou. Vale
  para quem assiste, com qualquer versão do app de quem transmite. Quem só conecta por IPv6 espera 1 s a mais.
- **Falta no motor:** o silêncio deveria acabar por caminho (um pacote IPv6 não libera o IPv4). Enquanto
  isso, quem assiste por um site antigo, ou pelo app nativo, continua com a falha.

Descartado por medição no mesmo dia: NAT do amigo (porta estável nos três servidores STUN), distância curta
entre as casas (mais de 5 saltos), duas portas anunciadas com uma só em uso, e travamento do motor ao
aceitar a oferta (17 ms com o motor local). O modem dele não aceita UPnP nem NAT-PMP.

### Qualidade com rede apertada (0.5.5)

Bancada de 15/11/2026: janela de teste com movimento fora da tela (1080p, ~48 quadros por segundo), o servidor
de teste do motor capturando essa janela (`NIMBO_SERVE_WINDOW=<hwnd>`), e um Chrome num servidor do GitHub
Actions (EUA, 170 ms de ida e volta) assistindo 45 s e medindo a cada 5 s. O lado remoto piora a própria rede
com regras de filtro: `loss` descarta 3% do que chega; `bw` deixa passar 300 pacotes grandes por segundo (perto
de 3 Mbps em 1080p).

| Cenário | Antes | Depois |
| --- | --- | --- |
| Rede limpa | 1080p, 48 q/s, 6,5 Mbps, sem perda, buffer de 8 a 10 ms | igual |
| 3% de perda | 1080p, 48 q/s, reenvios (~180 a cada 5 s), travadas de 0,2 s | igual |
| Banda limitada | **0 q/s**, 40% de perda, imagem parada | 720p, ~24 q/s, 2,2 a 2,6 Mbps, perda de 0 a 6% |

O que estava errado com banda limitada: o controle de banda pedia 0,8 Mbps, mas o codificador da placa não
comprime 1080p com movimento abaixo de ~4 Mbps e continuava produzindo isso (`produzido_mbps` no servidor de
teste mostra o alvo e o produzido lado a lado). Duas mudanças em `adapt` (`desktop/rust-media/src/engine.rs`):

- **Escada de qualidade** (`LADDER`): 1080p, 720p, 720p a 30 q/s, 540p a 30, 360p a 30. Desce direto para o
  degrau que a taxa pedida comporta depois de 2 s apertado (ou um degrau, se é o codificador que não acompanha);
  sobe um degrau por vez depois de 6 s com folga, e essa espera dobra quando a subida não se sustenta.
- **Freio pela perda medida**: a cada segundo a conexão informa a perda e os bytes enviados a cada espectador.
  Com 10% ou mais de perda, o que chegou é o enviado menos o perdido; a taxa fica presa 15% abaixo disso por
  30 s (dobra a cada recaída, até 4 min) e também não desce além de 60% desse teto. Sem isso a estimativa de
  banda ia de 0,8 a 3,7 Mbps a cada ~10 s e a imagem travava de 1 a 5 s em cada volta.

O codificador é um só para todos: um espectador com rede apertada baixa a resolução de todos. Dois níveis de
qualidade continuam sendo a saída para isso. Não medido nesta rodada: fila de quadros por espectador (em rede
limpa o buffer de quem assiste fica em 8 a 10 ms, sem sinal de acúmulo) e intervalo entre quadros completos
(com 3% de perda nenhum pedido de quadro completo apareceu; os reenvios bastaram).

A queda periódica a cada ~18 s vista no mesmo dia não era rede nem motor: eram duas sessões da mesma conta no
canal (app e uma aba de navegador), corrigido no site com `members/{uid}/sid`.

Limites: as lives pelo navegador embutido (webcam) e quem assiste pelo site não passam pelo motor (para elas,
ver "Lives pelo navegador: quem manda o primeiro pacote"); e é quem transmite que precisa estar na 0.5.2. O relógio da máquina do dono
estava 111 s adiantado: testes com horário combinado entre máquinas precisam medir essa diferença antes.

O "Copiar diagnóstico" de uma live nativa agora traz, por tentativa: os caminhos que cada lado ofereceu (só o tipo
de endereço), se a resposta do app de quem transmite chegou e em quanto tempo, o tipo de NAT de quem assiste, os
testes de caminho e a versão do app de quem transmite (gravada na presença do canal).

### Teto de quadros por segundo (0.5.6)

O teto de 60 quadros por segundo era aplicado pela captura do Windows (`MinimumUpdateInterval` de 1/60 s), que
descarta o quadro que chega antes do intervalo. Numa fonte mais rápida que o teto isso dá um divisor da taxa da
fonte: 75 Hz sai a 37,5 (um sim, um não) e 144 Hz a 48, que é o "48 quadros por segundo" de todas as medições
anteriores deste documento (não era o limite da cena de teste). O teto de 30 dos degraus baixos da escada tinha
o mesmo defeito.

Agora a captura entrega até o dobro do teto e o ritmo é feito no motor (`Pacer` em
`desktop/rust-media/src/engine.rs`): passa o primeiro quadro depois de cada batida de um relógio próprio, então
a média fica no teto, com intervalos um pouco desiguais (em 75 Hz, quatro quadros em cada cinco).

Medido em 15/11/2026, janela de teste a 75 quadros por segundo em 1920x1032, um navegador assistindo ao
`nimbo-media serve`, as duas versões do motor na mesma bancada:

| Medida | Antes | Depois |
| --- | --- | --- |
| Quadros por segundo codificados | 37,5 | 60,0 |
| Quadros por segundo recebidos pelo navegador | 37 a 38 | 60 |
| Pacotes perdidos | 0 | 0 |
| Taxa produzida | 5,0 Mbps | 8,1 Mbps (o teto de 8) |
| CPU do motor com um espectador (um núcleo) | 2,7% (0 a 7) | 5,1% (3,1 a 7,8) |
| CPU do motor sem espectador | 1,9% | 1,5% (0,8 a 3,1) |

Mais quadros custam mais banda e um pouco mais de CPU; por quadro, a taxa ficou igual (133 e 135 kb). Não medido:
tela de 144 Hz de verdade (o teste de unidade cobre 72 a 240 Hz, e a conta dá 60), jogo de verdade, e o teto de
30 dos degraus baixos numa live real.

### Tela parada não baixa mais a resolução (0.5.8)

Relato do dono em 29/11/2026: a live de um amigo "sempre fica muito ruim". Medido de fora, com um espectador de
teste, 6 minutos depois de a live começar: **640x360** (depois 960x540 a ~0,8 Mbps), com 0% de perda e 8 ms de
ida e volta. A rede estava ótima e o motor estava nos degraus mais baixos. Ele mostrava a área de trabalho.

**Causa.** A biblioteca de WebRTC estima a banda medindo o que ela mesma manda. Quando o vídeo gasta bem menos
que a banda estimada, ela sonda o caminho de 5 em 5 s, e essa sondagem mede o pouco que conseguiu mandar, não o
que o caminho aguenta. O resultado vira a estimativa. Com `NIMBO_TRACE=1`, em rede local:

| Momento | Banda estimada pela biblioteca |
| --- | --- |
| Ao conectar (sondagens do começo) | 4 → 13 → 22 Mbps |
| 5 s de tela parada (0,1 Mbps de vídeo) | 2,8 Mbps; depois 2,2 a 3,1 |
| Mais tempo parada | 0,3 a 1,1 Mbps |
| Rolando uma página (3,3 Mbps de vídeo) | 5,5 a 8,4 Mbps |

O motor acreditava nesse número no primeiro segundo de movimento e descia a resolução; para subir de volta
exigia banda estimada alta, que a tela parada nunca gera. A cada ciclo parado → movimento descia mais um degrau.

**Correção** (`Trust` em `desktop/rust-media/src/engine.rs`), por espectador:

- Uma queda da estimativa só vale quando a biblioteca diz que o caminho não aguenta o que **já está saindo**
  (estimativa abaixo de 1,1 vez o vídeo entregue na última janela de 0,5 s) e está saindo pelo menos 1 Mbps.
  Rede apertada de verdade tem essa cara: a biblioteca estima abaixo do que é entregue.
- Medição menor que a anterior, mas acima do que está saindo, só diz que o caminho aguenta pelo menos aquilo.
- Nos 4 primeiros segundos da conexão toda medição vale: as sondagens do começo medem o caminho de verdade.
- A biblioteca segura o envio na estimativa dela. Quando o vídeo volta a sair e ela ficou num valor de tela
  parada, a estimativa recomeça do valor confiável (no máximo uma vez a cada 3 s; nos 4 s seguintes só subida
  vale, porque ela às vezes passa por valores baixos enquanto remonta as medições).

Bancada de 29/11/2026: janela de teste fora da tela (tabela de texto parada, rolagem, e blocos em movimento como
um jogo), o servidor de teste do motor capturando essa janela, e um espectador Chromium passando por um
limitador de banda em UDP (balde de fichas, fila de 150 ms).

| Cenário | Motor 0.5.7 | Motor 0.5.8 |
| --- | --- | --- |
| Rede sem limite; parado, rolagem, jogo curto, por 2 min | cai para 720p na 1ª rolagem (alvo 2,9 Mbps) | 1080p o tempo todo, alvo 8 Mbps; 38 medições de tela parada ignoradas |
| Limite de 3 Mbps, jogo por 45 s | 720p → 540p → 360p → 540p; 6,7% descartado | 540p → 720p a 30 q/s, ~2,4 Mbps; 8,3% descartado |
| Limite de 3 Mbps; parado, jogo, parado, jogo | não medido | 720p a 30 q/s, ~2,5 Mbps, sem perda depois de assentar; recomeçou de 2,9 Mbps nas duas voltas |

Vale para quem **transmite** estar na 0.5.8. Não medido: a live de verdade do amigo depois de atualizar, vários
espectadores ao mesmo tempo, e o codificador por software. Limite conhecido: se a rede de um espectador piora
enquanto a tela está parada, o motor só percebe quando o vídeo volta (1 a 2 s de imagem ruim até descer).

### A 0.5.8 não bastou: três coisas ainda prendiam a live em 360p (0.5.9)

O amigo atualizou para a 0.5.8 e a live seguiu ruim. Medido de fora no mesmo dia: 640x360 a 30 quadros,
0,2 a 0,5 Mbps de vídeo, perfil High (a placa de vídeo estava codificando; lido do SPS dos quadros recebidos),
0% de perda e 7 ms. Reproduzido na bancada com o motor 0.5.8, cada causa com a sua medição:

| Causa | Medição | Correção |
| --- | --- | --- |
| As sondagens do **começo** da conexão também medem só o que a live oferece | Rede local sem limite: 13 e 22 Mbps com a live em 1080p; 4,4 a 5,8 Mbps com ela em 360p e imagem leve. Na 0.5.8 esse número valia como teto | `Trust` começa otimista (uma vez e meia o teto da taxa) e nenhuma medição da biblioteca serve de teto; só desce com aperto real. A biblioteca também começa no teto |
| O freio por perda valia com imagem leve e continuava depois de o espectador sair | Espectador limitado a 0,7 Mbps saiu; a live ficou em 360p com alvo de 0,8 Mbps por mais ~30 s (o prazo dobra a cada recaída, até 4 min) | `loss_counts`: a perda só freia com pelo menos 1 Mbps saindo e metade da taxa em vigor. O teto guarda de qual espectador veio e sai junto com ele |
| A escada descia pelo piso da taxa mesmo com o codificador sobrando, e com a tela parada nem era avaliada | Taxa de 2,6 Mbps e página parada gastando 0,3: descia para 720p a 30 q/s | `pressure`: o piso só manda descer com o codificador usando 85% da taxa ou mais; imagem que gasta um terço da taxa ou menos sobe um degrau, até dois acima do que a taxa comporta |

No caminho, um erro da própria correção: o recomeço da estimativa disparava com o vídeo saindo o tempo todo.
Com 3 Mbps de limite foram 8 recomeços em 45 s e 19,6% de perda. Agora ele só vale na passagem de parado para
movimento, e durante os 4 s de assentamento uma queda com 5% ou mais de perda medida continua valendo.

Bancada do motor 0.5.9 (mesma montagem da 0.5.8, mais o modo "página parada com um detalhe animado"):

| Cenário | Resultado |
| --- | --- |
| Espectador de 0,7 Mbps derruba para 360p e sai; imagem leve; espectador bom entra | alvo volta a 8 Mbps na hora; 540p, 720p e 1080p em ~20 s (na 0.5.8: ~30 s parado em 360p antes de começar a subir) |
| Sem limite, área de trabalho, 1 e 4 espectadores | 1080p, alvo 8 Mbps; só desce durante um pico em que o codificador passa do alvo |
| Limite de 3 Mbps, jogo por 45 s | 720p a 30 q/s, ~2,4 Mbps; 12,0% descartado (quase tudo nos 3 primeiros segundos; 0.5.8: 8,3%) |
| Limite de 3 Mbps; parado, jogo, parado, jogo | sobe para 1080p na pausa, desce na hora quando o jogo volta; 7,3% descartado (0.5.8: 3,3%) |
| 3 sem limite + 1 com 3 Mbps, jogo | todos em 720p a 30 q/s; 2,5% descartado no limitado |

O preço do começo otimista: quem tem rede fraca perde mais nos primeiros segundos de uma imagem pesada, até o
motor descer.

**Saúde do motor.** Para não depender de adivinhar: quem transmite pelo app publica a cada 10 s, em
`rooms/{canal}/health/{uid}/{tela|câmera}`, uma linha como
`NVIDIA H.264 Encoder MFT 1920x1080 | alvo 8.0 Mbps | produzido 1.2 | espectadores 3 | menor banda 12.0`
(e `freio por perda X` quando houver). Ela entra no "Copiar diagnóstico" de quem assiste, em `motores`. O app
0.5.7 e 0.5.8 já informam codificador, alvo e produzido; "menor banda" e "freio por perda" vêm da 0.5.9.

Não medido: a live de verdade do amigo na 0.5.9; o codificador por software; redes com perda aleatória alta.

### Defeitos conhecidos e otimizações pendentes

- **CPU do envio subiu depois das correções**: com 5 espectadores e som, 6% a 14% de um núcleo (antes, sem som e
  com o defeito do quadro atrasado, 0,3% a 3%). O motor consulta a saída do codificador a cada 0,5 ms; esperar pelo
  aviso do próprio codificador resolve.
- **Um espectador com rede ruim segura a qualidade de todos** (codificador único). Saída planejada: dois níveis.
- **Sem retransmissão própria**: o motor não usa TURN; quem assiste usa o dele. Não testado fora da rede local.
- **Cor da tela de pausa** chega um pouco diferente da cor do site (conversão de cor na placa).
- **Só NVIDIA foi testado.** Intel, AMD e a reserva por software compilam, mas não rodaram.

## Como as peças se ligam

- **Quem transmite pelo app em Rust**: a página pede a captura ao motor (`media.start`) e anuncia a live
  com `native: true`. Para cada pessoa que quer assistir chega uma oferta WebRTC pelo Firebase; a página
  entrega ao motor (`media.accept`) e devolve a resposta. A prévia local é só mais um espectador.
- **Quem assiste** (site, celular, app antigo ou novo): ao ver `native: true`, abre uma conexão só de
  recepção direto com o motor. As regras do banco não mudam: oferta e resposta usam o caminho de
  sinalização que já existe, com um campo `native`.
- **Som, o padrão**: no app, só o som do jogo ou programa escolhido ("Jogo ou janela"); ao transmitir a tela
  inteira, o som do computador. Era "Computador" até 15/11/2026, quando a voz de quem estava na chamada com quem
  transmitia entrou na live e a pessoa passou a se ouvir. Quem estava no padrão antigo é trocado uma vez ao abrir
  (`src/live/audioDefault.ts`).
- **Som**: o motor captura o som do computador (menos o do próprio Nimbo) ou só o do programa escolhido, codifica
  em Opus uma vez e manda na mesma conexão do vídeo. O anúncio da live leva `sound: true`, e só então quem assiste
  pede áudio.
- **Pausa e fim**: a página consulta o estado do app (`media.state`) uma ou duas vezes por segundo. Jogo em tela
  cheia que sai da frente pausa a live (o motor manda uma tela escura); jogo que fecha encerra a live.
- **Webcam** continua pelo navegador embutido, como hoje.

## Riscos

- **Controle de banda.** O navegador ajusta a qualidade sozinho; no motor próprio isso é nosso.
  Com um codificador para todos, a qualidade segue o espectador com a pior rede. Saída: dois
  níveis (alto e econômico), cada um com seu codificador.
- **Jogos em tela cheia exclusiva e anticheat.** O Windows Graphics Capture tem os mesmos limites
  do Chromium; não piora, mas também não resolve sozinho.
- **Máquina sem codificador na placa.** Precisa de um codificador por software (OpenH264) de reserva.
- **Troca de app.** O instalador novo fecha e remove o app antigo (`desktop/rust-app/installer-hooks.nsh`); o login
  e as preferências do antigo não são apagados, mas o app novo pede o login do Google uma vez. O app antigo não se
  atualiza sozinho para o novo: cada pessoa baixa o instalador pelo convite do site.
- **Um espectador com rede ruim segura a qualidade de todos**, porque o codificador é um só. Quem cai sem
  avisar deixa de contar depois de 2 s; rede ruim de verdade ainda afeta a todos. Saída planejada: dois níveis.
- **AdGuard e filtros de rede locais** cortam conexões HTTP locais ao acaso (visto nesta máquina). O app
  não depende de HTTP local para a mídia; o login pelo navegador usa e já trata esse caso.

## App full Rust (em construção desde 15/11/2026, branch `feat/full-rust`)

Em 15/11/2026 o dono liberou fazer o app inteiro em Rust, sem navegador embutido, "em outra branch" e
"validando bem antes". Enquanto isso o app oficial continua sendo o `desktop/rust-app` (o site dentro do
WebView2); o nativo só toma o lugar quando fizer tudo o que o atual faz. O site continua existindo para
navegador, celular e, se for o caso, para a administração.

Peças novas:

- `desktop/rust-core` (`nimbo-core`): miolo sem interface.
  - `rtdb.rs`: cliente do Realtime Database por WebSocket (protocolo 5, o do SDK da web): login da conexão,
    escutas, gravações, "ao desconectar", mensagens em pedaços, reconexão que refaz login e escutas.
  - `auth.rs`: login pela API REST do Firebase (credencial do Google → token; renovação).
  - `community.rs`: o mesmo que `useCommunity`/`usePeople`/`useRoomsPresence` do site (proprietário lê as
    listas; os demais, item a item) e as contas de quem vê o quê.
  - `room.rs`: entrar e sair de um canal (presença, queda e volta, troca de sessão da mesma conta) e a
    sinalização das lives nativas, igual à do site: caixa de entrada, oferta de quem assiste, resposta de
    quem transmite, anúncio da própria live (reanunciada quando a conexão volta).
  - `presence.rs`: marca `community/presence/{uid}/sessions/{sid}` enquanto a conta aprovada está conectada;
    o servidor remove na queda e grava `seen`. Também o status que a pessoa escolhe (`PersonStatus`,
    `set_status`): quem está invisível não marca nada.
  - `group.rs`: o que o site ganhou em pessoas e grupos (03/12/2026): quem cuida de cada grupo, apelido dado
    pelo proprietário, banir e desbanir, bloquear e desbloquear num grupo, convite do grupo (criar, trocar,
    desligar), pedido de entrada pelo convite e a fila de quem cuida.
  - Binário `nimbo-core`: `selftest` (confere tudo contra o emulador), `sidebar <conta>` (a barra lateral em
    texto), `people <conta> [segundos]` (a barra de pessoas em texto) e `watch <conta> <caminho>`.
- `desktop/rust-ui` (`nimbo-native`): a janela, em egui 0.37 + wgpu. Cores e medidas copiadas de
  `src/style.css`, fonte Segoe UI lida do Windows, ícones lucide (os mesmos do site).
  - `live.rs`: quem assiste (uma conexão do player por live no palco, com as mesmas tentativas e prazos do
    `NativeReceiver` do site) e quem transmite (o motor responde a oferta de cada pessoa).
  - `stage.rs` e `video.rs`: o palco (etiquetas das lives, ladrilhos em grade) e o desenho do vídeo. Os
    dois planos do quadro (NV12) sobem para a placa e viram cor no desenho, num shader.
  - `picker.rs`: "O que você quer compartilhar?", com a lista de telas e janelas de `desktop/rust-native`.
  - `people.rs` e `group_panel.rs`: a barra de pessoas à direita e o painel "Meu grupo" de quem cuida.
- `desktop/rust-media`, módulo `viewer`: o player (receber, decodificar pela placa, tocar o som).

| # | Entrega | Estado |
|---|---|---|
| N1 | Cliente do banco e login no miolo | **Feito**: `nimbo-core selftest`, 17 passos contra o emulador com as regras de verdade (desde 17/11/2026 também plateia, prévia e administração) |
| N2 | Modelo da comunidade (níveis, cargos, quem vê o quê, presença) | **Feito**: conferido com 5 contas (proprietário, administrador, um membro de cada grupo, conta sem aprovação). Desde 17/11/2026 cargos são segredo do proprietário: quem não é proprietário não acompanha `roleDefs/{id}` nem `roleMembers/{id}` e não recebe nome, cor nem cadeado de cargo (conferido no `selftest` e nas fotos) |
| N3 | Janela: entrada, espera de aprovação, barra lateral, tela inicial | **Feito**, só com contas de teste do emulador; comparado com o site na mesma conta |
| N4 | Entrar e sair de canal | **Feito**: aparece para os outros com a versão do app, some ao fechar, e a sessão antiga sai quando a mesma conta entra em outro lugar |
| N5 | Player: receber, decodificar e tocar a live | **Feito** (`nimbo_media::viewer`). Contra o servidor de teste do motor, na mesma máquina: 48 q/s recebidos, decodificados e desenhados, sem perda; 0,17 ms por quadro sem cópia e 1,55 ms com a cópia para a memória; 3,3% e 7,3% de um núcleo; 71 e 92 MB. Não testado com perda de rede, fora da rede local, nem em placa Intel/AMD |
| N6 | Sinalização das lives no miolo (`native.ts` e o resto de `room.ts`) | **Feito para lives nativas** (as do motor), nos dois sentidos, no formato do site: anúncio da live (com `startedAt` na hora do servidor e `game`), oferta com código, resposta com o mesmo código, cada mensagem entregue uma vez e apagada, live reanunciada depois de uma queda; plateia (`watching/`) e prévias (`previews/`). Conferido no `selftest`, entre apps nativos e (a live) contra o site e o app atual em 15/11. Plateia e prévias **não foram conferidas com o site lendo** (o formato é o mesmo, conferido byte a byte no `selftest`). Falta atender as lives de navegador (N10) |
| N7 | Assistir dentro do app nativo (palco, várias lives, tela cheia) | **Feito**: as lives nativas abrem no palco (sozinhas ao entrar, pelo nome na barra ou pela etiqueta do topo), uma ou várias em grade, com som; "conectando", "não conectou" e "Tentar de novo". Desde 17/11/2026: tempo no ar, jogo, plateia (olho com número e nomes), "1032p · 60 fps", cartões "Ao vivo agora" com a prévia, prévia ao parar o mouse em quem está ao vivo na barra, aviso "Fulano começou uma live" com Assistir, tela cheia por duplo clique ou botão (Esc sai). A tela cheia de verdade (sem borda, cobrindo o monitor) **não foi testada**: os testes usam `--fullscreen-in-window` para não cobrir a tela de quem usa. Falta: volume por live e silenciar, destaque de uma live, diagnóstico, servidor de retransmissão (TURN) |
| N8 | Transmitir tela pelo motor, com o seletor | **Feito o essencial**: botão "Tela" abre a lista de telas e janelas (sem miniaturas), o motor captura e responde a cada pessoa que pede para assistir, "Encerrar" e sair do canal acabam com a live, e ela acaba sozinha se a janela fecha. O clique no seletor não foi testado (os testes começam a live por argumento). Desde 17/11/2026: prévia da própria live gravada no canal (3 s depois de começar e a cada 45 s; 16 a 20 ms por foto) e mostrada no próprio ladrilho; som padrão do seletor igual ao do site (só o do programa escolhido; na tela inteira, o do computador menos o do Nimbo), **sem teste com som de jogo de verdade**. Desde 04/12/2026 a qualidade (720p ou 1080p, 30 ou 60 quadros) e o som vêm da aba Transmissão das configurações. Falta: trocar de fonte sem encerrar, pausa quando o jogo sai da frente |
| N9 | Login de verdade do Google e sessão guardada entre aberturas | **Feito no emulador**: o app abre a página `/desktop-login` no navegador (mesmo módulo do app atual), recebe a credencial, e ao reabrir entra sozinho com a sessão guardada (cifrada pelo Windows, DPAPI). Falta um login real do Google (`--production`), que só o dono pode fazer |
| N10 | Webcam (enviar) e lives vindas de navegador (receber) | Falta |
| N11 | Apelido, perfil e foto; administração (no app ou só pelo site) | **Administração feita** (17/11/2026), igual ao site: menu do botão direito na pessoa (cargos, nível, revogar, remover sessão), no canal e na categoria; janela de configurações (Visão geral, Permissões, Excluir, barra de alterações não salvas); "Gerenciar comunidade" com Solicitações, Membros, Cargos (editor no estilo do Discord) e Canais. Fotos de perfil aparecem (data URL e Google). Clicado de verdade (roteiro `--clicks`) e conferido no banco: dar cargo pelo menu, salvar cargos e nível do canal, aprovar já num cargo, criar e renomear cargo, pôr pessoa no cargo, criar e excluir canal, remover sessão. Desde 04/12/2026: nome, cor do cartão, "sobre mim" e status personalizado na janela de configurações, e o cartão da pessoa. Falta: trocar a foto, aba Rede e quem pode configurar a rede |
| N12 | Atualização automática, instalador, instância única | Falta |
| N13 | Troca: o nativo vira o Nimbo | Falta (só com o OK do dono) |
| N14 | Pessoas e grupos (o que o site ganhou em 03/12/2026) | **Feito no emulador** (04/12/2026): presença, barra de pessoas, menu da pessoa (apelido, expulsar, banir; tirar do grupo e bloquear no grupo), painel "Meu grupo", entrada por convite, tela de acesso bloqueado e o status da pessoa (PR 39: online, ausente, não perturbe, invisível). Detalhes e o que ficou de fora logo abaixo |
| N15 | Paridade com o site, PRs 42 a 46 (app oficial 0.6.0) | **Feito no emulador** (04/12/2026): mover e desconectar, emoji e ordem de canais e categorias, ausente automático, perfil e cartão da pessoa, configurações num lugar só (aparência, avisos, transmissão), tela do primeiro nome, boas-vindas e atalhos globais. Sem o atalho da webcam (N10). Detalhes abaixo |
| N16 | O que a 0.6.1 do app oficial mudou | **Feito, sem teste com janela** (04/12/2026): o atalho de transmitir começa pela janela da frente, tecla que já tem dono pode ser atalho (o app só escuta) e invisível fica offline na barra de pessoas mesmo dentro de um canal. Testes unitários, `selftest` e duas contas no emulador; o que abre janela ou depende de tecla de verdade não foi testado. Detalhes abaixo |
| N17 | Aviso de live por categoria e sino por pessoa (PR 48 do site) | **Feito** (05/12/2026): conectada num canal, a conta é avisada das lives que começam nos outros canais da mesma categoria, com Assistir; sino por pessoa no cartão e no menu; os interruptores "Aviso de live" e "Notificação do Windows". Testes unitários, `selftest`, duas e três contas no emulador e, na janela de teste, o aviso com Assistir, o sino e os interruptores; a notificação do Windows de verdade não foi testada. Sem som (o nativo não toca sons). Detalhes abaixo |
| N18 | O que a 0.6.2 do app oficial mudou (PR 49 do site) | **Feito, sem teste com janela** (05/12/2026): atalho só escutado passa a valer também com o próprio Nimbo na frente (o app desfaz o pedido de teclado "cru" que a biblioteca de janela faz). O defeito da notificação do Windows era do WebView2 e não existe aqui. Um teste de unidade no Windows de verdade, sem janela; o caso em si (tecla de verdade com o Nimbo em foco) não foi testado nem medido no nativo. Detalhes abaixo |
| N19 | Atalho que disparava ao ser gravado (PR 50 do site) | **Feito** (05/12/2026): depois de gravar, os atalhos só voltam a valer quando a tecla gravada é solta (teto de 4 s; perder o foco também encerra). Testes unitários e quatro casos na janela de teste, com a tecla "segurada" como evento dentro do app; com uma tecla de verdade segurada no teclado não foi testado. Detalhes abaixo |
| N20 | A janela de teste pedia a frente ao entrar | **Corrigido** (05/12/2026): toda entrada pedia a frente para a janela, e no Windows a biblioteca de janela faz isso com um toque de ALT por software e `SetForegroundWindow`. Valia também para a conta de teste: os testes com janela feitos desde 15/11 tiravam o foco de quem usava o computador. Agora só quem volta do navegador pede a frente, e janela de teste nunca. Depois, com o dono usando o computador, a janela de teste ainda recebeu a frente pelo próprio Windows por 7 s (ela estava no Alt+Tab e na fila de janelas): agora ela não pode mais recebê-la (`WS_EX_NOACTIVATE`). Testes de unidade e medição por fora. Detalhes abaixo |
| N21 | Atalho de transmitir acha o jogo aberto (0.6.3 do app oficial, PR 51 do site) | **Feito** (05/12/2026): sem janela para transmitir na frente (o próprio Nimbo, a área de trabalho), a live começa pelo jogo aberto, se houver um só; sem jogo, ou com mais de um, a escolha abre com um aviso dizendo o motivo. Testes unitários (os três do app oficial e mais dois) e cinco casos na janela de teste, com um "jogo" de teste; com jogo de verdade e tecla de verdade não foi testado. Detalhes abaixo |
| N22 | Qualquer tecla como atalho, o atalho passa a live para a janela da frente e começo de captura mais firme (0.6.4 do app oficial, PR 52 do site) | **Feito** (05/12/2026): as três partes, com as regras do app oficial. Testes unitários e nove casos na janela de teste (gravação por roteiro e por mensagem de tecla do Windows, troca com quem assiste conectado). Tecla de verdade, gancho de teclado de verdade, jogo de verdade e janela minimizada voltando não foram testados. Detalhes abaixo |

Medido em 15/11/2026 (i5-14600KF + RTX 5070), app nativo parado na tela inicial, compilado em modo otimizado:

| Medida | Nativo | App atual (medido no mesmo dia) |
|---|---|---|
| Executável | 16 MB | - |
| Memória em uso | 203 MB (DX12), 146 MB (Vulkan), 156 MB (OpenGL) | 385 MB |
| CPU parado (um núcleo) | 0% a 1,5% | não medido |

A memória ficou menor que a do app atual, mas longe de "leve": quase tudo é da placa de vídeo (o driver e o
wgpu), não da interface. Fica para otimizar depois que o player entrar, porque é ele que decide como a placa
é usada. Ainda não mede nada de vídeo.

### Recursos de live e cargos no app nativo (medido em 17/11/2026)

Emulador próprio (banco 9001, login 9098) com as regras do repositório, 4 apps nativos na mesma máquina
(i5-14600KF + RTX 5070), compilados em modo otimizado, janela de teste com movimento (1920x1032, fora da
tela). Bia transmite; Caio e Ana já estavam no canal; o Dono entra e abre tudo.

| Medida | Resultado |
| --- | --- |
| Prévia da própria live (foto pelo GDI, JPEG, base64) | 20,2 ms a primeira e 15,7 ms a segunda; 12823 e 10827 caracteres (limite 14000); uma a cada 45 s, ou seja, perto de 0,04% de um núcleo |
| Quem assiste (Dono, uma live) | 60 quadros por segundo recebidos, decodificados e desenhados, "1032p · 60 fps" no ladrilho, 7,0% a 8,6% de um núcleo |
| Plateia | o olho mostrou 1 e depois 2 pessoas nos ladrilhos e nos cartões, com os nomes ao passar o mouse |
| Aviso de live nova | Caio (já no canal) recebeu "Bia começou uma live" com Assistir; Ana (idem) viu o cartão com a prévia de verdade |
| Prévia na barra | Ana, fora do canal, parou o mouse na Bia: a foto apareceu ao lado da barra (lida uma vez do banco) |
| Tela cheia | duplo clique abriu a live sozinha na janela; Esc voltou para o palco |

Cargos e permissões, clicados pelo roteiro `--clicks` (cliques e teclas entram no egui como se fossem
do mouse) e conferidos no banco por leitura direta: dar cargo pelo menu (as duas gravações,
`memberRoles` e `roleMembers`), marcar cargo num canal e salvar, administrador mudar o nível mínimo e
salvar, aprovar uma solicitação já num cargo, criar cargo, renomear e trocar a cor, pôr uma pessoa no
cargo pela busca, criar canal pela caixa de nome, excluir canal pela confirmação, remover sessão sem
perfil, e fechar a janela com alteração pendente (pede confirmação). O que o administrador não pode, o
banco recusa (no `selftest`): dar cargo, promover alguém, pôr "só o proprietário", marcar cargo,
aprovar, editar canal que não vê.

Não testado: o site lendo a plateia e as prévias gravadas pelo nativo (e o contrário); a tela cheia que
cobre o monitor; som de jogo de verdade no padrão novo; escala de tela diferente de 100%; as regras
endurecidas do site (`roleDefs` e `roleMembers` só para o proprietário), que o nativo já não lê para quem
não é proprietário.

### Pessoas e grupos no app nativo (04/12/2026)

O equivalente, no nativo, do que o site ganhou nos PRs 36 e 37. Nenhuma regra do banco mudou: o app só
espelha o que as regras deixam, e cada recusa foi conferida no `selftest` e por leitura direta com o token da
conta.

| Parte | O que faz |
| --- | --- |
| Presença | A conta aprovada marca `community/presence/{uid}/sessions/{sid}` ao conectar; o servidor remove na queda e grava `seen`. Conta sem aprovação ou banida não marca; ao ser banida com o app aberto, a marca some na hora |
| Status (PR 39 do site) | O app lê `community/prefs/{uid}/status` **antes** de marcar presença (leitura recusada vale como online). Invisível não grava sessão nem `seen`; ficar invisível com o app aberto apaga a sessão, grava `seen` e desfaz o que estava combinado para a queda, para o "visto há…" não ser regravado ao fechar. Clicar na própria foto ou no nome, no rodapé, abre o menu de status (online, ausente, não perturbe, invisível): a escolha e a marca pública `presence/{uid}/status` vão numa gravação só; invisível grava só a escolha. A bolinha (verde, lua amarela, vermelha com traço, cinza) aparece na barra de pessoas, no rodapé e no menu; a própria conta invisível se vê offline, com "invisível para os outros" |
| Barra de pessoas (à direita) | Online e offline com "visto há X", apelido do proprietário no lugar do nome, em que canal a pessoa está e se está ao vivo. Cada conta só recebe quem divide um grupo com ela; o proprietário recebe todos os aprovados. Some em janela estreita (menos de 1040 de largura) e pelo botão ao lado da engrenagem |
| Menu da pessoa | Proprietário: "Apelido…", "Expulsar" e "Banir" (além de cargos e nível). Quem cuida das pessoas de um grupo: "Tirar de {grupo}" e "Bloquear em {grupo}", só para os grupos de que cuida |
| "Meu grupo" (engrenagem, para quem cuida) | Fila de pedidos (aprovar e recusar), convite do grupo (copiar, gerar novo, desligar, criar), pessoas do grupo e bloqueados (desbloquear). Com mais de um grupo, uma fileira de botões troca de grupo |
| Entrada por convite | `--invite <link ou código>`, o campo na tela de espera e o botão "Usar convite" da barra de pessoas. O pedido vai para `requests/{uid}` e `roleRequests/{grupo}/{uid}` na mesma gravação; sem convite na sessão, um pedido que já existe não é regravado |
| Acesso bloqueado | Conta banida vê "Acesso bloqueado" no lugar da espera e não consegue pedir acesso |
| Para o proprietário | Solicitações mostra "pelo convite de {grupo}" com o grupo já marcado; aprovar quem já é membro só acrescenta o grupo (não mexe em nível nem nos outros cargos); Membros ganhou a lista "Banidos" com "Desbanir" |
| Categorias | Quem cuida de um grupo e é administrador cria categoria já presa ao grupo ("Nova categoria em {grupo}"), como as regras pedem |

Como foi testado, só nos emuladores (9000 e 9099) com as regras do repositório:

- `nimbo-core selftest`: 27 passos (10 novos), seis contas. O `selftest` pede um banco de teste em que a
  categoria padrão não esteja presa a um grupo: com dados de outro teste sobrando, ele para em "sala liberada".
- Sete contas de teste (proprietário, quem cuida de "Amigos", um membro de cada grupo, a convidada, uma banida
  e uma recusada), apps abertos fora da tela, cliques pelo roteiro `--clicks`, 38 fotos e o banco conferido
  por leitura direta depois de cada passo.
- A convidada (entrou pelo link, aprovada por quem cuida) viu só os canais do grupo dela e só as pessoas do
  grupo dela: nem o proprietário, nem o outro grupo. Lendo direto com o token dela, `roleMembers` do outro
  grupo, `memberRoles` de outra pessoa, `roleDefs`, `managers`, as filas, os bloqueados, `banned`, `approved`
  e a categoria e o canal do outro grupo voltaram recusados.
- Bloqueada no grupo, ela tentou o convite de novo: "Este convite não está disponível para a sua conta." e
  nada foi gravado. Banida com o app aberto, a outra conta caiu na tela de acesso bloqueado.
- Status, com as regras do PR 39: quem cuida de "Amigos" trocou de status pelo menu do rodapé enquanto o
  proprietário olhava a barra de pessoas em outro app. Ausente e não perturbe: a escolha em `prefs` e a marca
  em `presence` gravadas, sessão mantida, lua amarela e traço vermelho na barra do proprietário. Invisível
  com o app aberto: sessão apagada, a marca pública como estava, e o proprietário a viu offline com "visto há
  1 min"; ao fechar o app, `seen` não mudou; reaberto ainda invisível, nenhuma sessão foi gravada e `seen`
  continuou igual. De volta a online: escolha e marca apagadas, sessão de novo. Lendo direto com o token,
  só a própria conta leu a escolha dela; colega do grupo, outro grupo e o proprietário foram recusados.

Ficou de fora: a edição de quem cuida de cada grupo e a caixa de convite dentro do editor de cargos do
proprietário (o miolo tem `set_manager`, conferido no `selftest`; a tela não); lembrar entre aberturas se a
barra de pessoas estava aberta; o conserto de `roleMembers` que o site faz (`repairRoleMembers`); o cartão
de perfil do site (no nativo é um menu só com o status; "Editar perfil" e "Sair" continuam nos botões do
rodapé). "Não perturbe" no site silencia os sons de entrar, sair e live nova: o nativo ainda não tem esses
sons, então aqui ele só mostra a marca. Não
testado: o botão "Copiar" (mexeria na área de transferência de quem usa a máquina), login real do Google e
o banco de verdade, escala de tela diferente de 100%.

### Categorias e canais pelos índices escondidos (PR 41 do site, 04/12/2026)

As regras do PR 41 fecharam o que o nativo lia: `community/channelIds` não existe mais, e as listas inteiras
(`categories`, `channels`, `categoryRoles`, `channelRoles`, `categoryAccess`, `channelAccess`) só o
proprietário lê. O nativo passou a descobrir categorias e canais como o site (`useServed` em
`src/hooks/useCommunity.ts`), e a gravar os índices junto com cada mudança. Nenhuma regra mudou nesta parte.

| Parte | O que faz |
| --- | --- |
| Leitura de quem não é o proprietário (`community.rs`) | `categoryIds` (as abertas) + `roleCategories/{cargo}` de cada cargo que a conta tem ou de que cuida → ids de categoria, mais a padrão `lives`, sempre sondada direto → `categories/{id}` item por item → `categoryChannels/{id}` de cada categoria vista + `roleChannels/{cargo}` → ids de canal, mais `geral` e `competitivo`, sempre sondados direto → `channels/{id}` item por item. O nível (`categoryAccess/{id}`, `channelAccess/{id}`) só o administrador pede, e só do que enxerga |
| Recusa | Uma leitura negada é resposta ("não existe para mim"), não erro: conta como pedido respondido, nunca como valor. A tela só fica pronta quando todo pedido teve entrega ou recusa |
| Carimbo `accessRev` | O servidor corta a escuta de quem perde a permissão, mas não refaz sozinho uma leitura que foi negada. Quando o nível, os cargos da conta, os cargos de que ela cuida ou o carimbo mudam, todos os pedidos são refeitos; o que estava na tela fica até a resposta nova chegar (sumir por um instante tiraria a pessoa da live) |
| Proprietário | Continua lendo as listas inteiras, agora também `categoryRoles`, `channelRoles` e os dois níveis. Uma lista recusada não vira lista vazia |
| Gravações (`admin.rs`) | Criar, mover e excluir canal ou categoria, trocar os cargos de um lugar e excluir cargo gravam os índices na mesma operação, em duas fases: primeiro o que entra, depois o que sai (`enter_then_leave`), para ninguém que continua com acesso perder o lugar no meio. O que muda quem enxerga a categoria padrão ou um canal do sistema, e toda troca de nível, grava também o carimbo |
| Excluir cargo | Apaga os nós inteiros do cargo (`roleRequests/{id}`, `roleBans/{id}`, `roleCategories/{id}`, `roleChannels/{id}`), como o site, e devolve aos índices abertos a categoria ou o canal que só aquele cargo prendia |

Como foi testado, só nos emuladores (9000 e 9099) com as regras do PR 41:

- `nimbo-core selftest`: 30 passos (3 novos: índices, carimbo, troca de cargos), "tudo certo" duas vezes
  seguidas. O passo dos índices lê direto com cada conta: quem é de fora do grupo recebe recusa até nos
  códigos (`roleCategories/{cargo}`, `roleChannels/{cargo}`, `categoryChannels/{categoria}`).
- Os dois passos novos pegam o defeito de verdade: com as fases de `enter_then_leave` invertidas, o
  `selftest` parou em "trocar os cargos fez o lugar sumir por um instante para quem continua com acesso";
  sem o carimbo na troca de nível, parou em "o canal reaberto volta para os membros". As duas mudanças
  foram desfeitas depois.
- Testes unitários novos em `community.rs` (recusa conta como resposta e nunca como valor; índice por cargo
  virado para lugar → cargos; nível só do que a conta enxerga; leitura item por item): 20 no miolo, 28 na
  janela.
- Cinco contas no emulador (proprietário, quem cuida de "Amigos", um membro de cada grupo e uma conta sem
  grupo), apps fora da tela, cliques pelo roteiro `--clicks`, 16 fotos e o banco lido depois de cada passo.
  Cada conta viu só o dela; a conta sem grupo viu só a categoria aberta.
- Pela janela do proprietário: mover um canal de categoria e trancá-lo num cargo, desfazer, excluir um canal
  com cargo próprio, marcar um cargo na categoria padrão, num canal do sistema e numa categoria aberta, e
  excluir o cargo. Com o app de outra conta aberto durante a mudança, ela ganhou a categoria padrão (pelo
  carimbo) e, na exclusão do cargo, a conta sem grupo ganhou as categorias que voltaram a ficar abertas.
- Pela janela de uma administradora que cuida de um grupo: criar categoria presa ao grupo, criar canal
  nela, pôr o nível "Administradores" (um membro do grupo, com o app aberto, perdeu o canal), reabrir as
  permissões (o nível veio lido item por item) e excluir canal e categoria. Os índices ficaram limpos.

Ficou de fora: o conserto dos índices que o site do proprietário faz ao abrir (`repairIndexes`), como já
acontecia com `repairRoleMembers`. Administrador que não é o proprietário e exclui uma categoria deixa a
entrada em `categoryRoles/{id}` (as regras não deixam apagar; igual ao site). As escutas da sala (`room.rs`)
não mudaram. Não testado: o banco de verdade, login real do Google, e o site e o nativo mexendo nos mesmos
índices ao mesmo tempo.

### Paridade com o site: PRs 42 a 46 (04/12/2026)

O que o site ganhou nos PRs 42 a 46 (app oficial 0.6.0), feito também no nativo. Nenhuma regra do banco
mudou aqui: as da `main` já aceitam todos os campos.

| Parte | O que faz |
| --- | --- |
| Mover e desconectar (PR 44) | A equipe grava `rooms/{canal}/orders/{uid}` e o app da própria pessoa obedece. O nativo apaga uma ordem velha ao entrar, escuta a dele, apaga assim que chega e cumpre uma vez só (`room.rs`, `take_order`): sai do canal ou entra no destino, e só entra num destino que a própria conta enxerga (as regras não conferem isso). No menu da pessoa, para a equipe: "Mover para" e "Desconectar do canal" (`admin.rs`: grava a ordem, espera 3 s, tira a sessão se o app não saiu, limpa a ordem). Nunca para o proprietário |
| Emoji e ordem (PR 44) | `channels/{id}/icon`, `categories/{id}/icon`, `community/systemIcons/{id}` (lugares que vêm com o Nimbo, só o proprietário) e `order` em canais e categorias, com a mesma ordenação do site (canais do sistema e a categoria padrão sempre em cima). Emoji ao lado do nome na barra e uma grade de emoji nas configurações do canal e da categoria; a equipe arrasta canais (dentro da categoria ou para outra) e categorias, com a linha de destino e a etiqueta que segue o ponteiro. Só o que foi arrastado é gravado. Emoji em cores: recurso `color_fonts` do epaint (Segoe UI Emoji) |
| Ausente automático (PR 43) | Quem está "online" e fica 10 minutos sem tocar no computador aparece ausente para os outros e volta no primeiro toque. Só a marca pública `presence/{uid}/status` muda; a escolha em `prefs` continua "online". Quem escolheu ausente, não perturbe ou invisível não é mexido, ninguém fica ausente transmitindo, e a marca deixada por outro lugar da mesma conta é desfeita enquanto a pessoa está ativa aqui. `presence::AutoIdle` roda numa linha própria (vale com a janela escondida); o relógio é o `GetLastInputInfo` do Windows (`idle.rs`), o do computador inteiro |
| Perfil (PR 42) | Cor do cartão, "sobre mim", status personalizado (frase, emoji, quando limpar) e o cartão da pessoa: clicar em alguém na barra de pessoas abre o cartão (faixa na cor escolhida, foto com a bolinha, selo do nível, onde a pessoa está, status, sobre, membro desde, cargos que quem olha pode ver, ações). O botão direito continua abrindo o menu, que ganhou "Ver perfil"; o cartão tem "Mais opções…". A frase aparece sob o nome na barra só enquanto a pessoa está online, e o próprio app apaga o status quando o prazo passa (`profile.rs`, com os mesmos limites das regras) |
| Configurações num lugar só (PR 45) | A engrenagem do rodapé abre "Configurações" com cinco abas (`user_settings.rs`): Meu perfil; Aparência (tamanho de 80 a 150% pelo zoom do egui e modo compacto, com linhas mais baixas nos canais e nas pessoas); Avisos e status (ausente automático); Transmissão (720p ou 1080p, 30 ou 60 quadros, som do programa, do computador ou nenhum); Atalhos. Tudo menos o perfil fica neste aparelho (`preferencias.json`, ao lado da sessão guardada), vale na hora e na próxima abertura; valor desconhecido volta ao de fábrica. O seletor passa ao motor a escolha de Transmissão: 1080p a 60 é o teto de sempre (8 Mbps) e as outras escolhas descem na proporção do site (720p pede 3,5/6; 30 quadros, 70%) |
| Nome e boas-vindas (PR 45) | Conta sem perfil cai na tela "Seu nome no Nimbo" (3 a 24 caracteres; o nativo não tinha). Logo depois de salvar o primeiro nome aparece, uma vez só, a caixa de boas-vindas (`welcome.rs`), com o link "Abrir meu perfil" |
| Atalhos globais (PR 46) | Transmitir a tela (começa ou encerra), sair do canal e mostrar o Nimbo, com o Nimbo atrás de outro programa (`shortcuts.rs`). Nenhuma ação vem com atalho. A aba Atalhos grava: Ctrl ou Alt (com Shift, se quiser) e uma tecla, ou tecla de função sozinha; nunca a tecla Windows, nunca tecla sozinha, nunca as combinações que quase todo programa usa (copiar, colar, Alt+F4…). Uma combinação vale para uma ação só: dada a outra, a primeira fica sem atalho e um aviso diz qual. Esc ou clique fora desiste sem fechar a janela. O Windows registra (`RegisterHotKey`, sem repetição) numa linha própria, só enquanto há conta dentro e nunca durante a gravação. "Mostrar o Nimbo" e atalho usado fora de canal trazem a janela para a frente; sair e encerrar, não. Mudou com a 0.6.1 (seção seguinte): combinação que outro programa segura passou a ser só escutada, em vez de recusada, e começar a transmitir não traz mais a janela para a frente |
| Janela minimizada | Com a janela minimizada o eframe não desenha nada e só chama `App::logic`. As respostas do miolo, a presença, os atalhos e `--exit-after` passaram para lá: antes, um atalho apertado com o Nimbo minimizado esperava a janela voltar |

Como foi testado, só nos emuladores (9000 e 9099) com as regras da `main`:

- `nimbo-core selftest`: 34 passos (4 novos: ordens, emoji e ordem, ausente automático, perfil), "tudo
  certo". Testes unitários: 28 no miolo e 45 na janela; fmt e clippy `-D warnings` limpos nos dois.
- Apps de teste fora da tela, cliques pelo roteiro `--clicks`, 49 fotos (55 a 103) e o banco lido depois de
  cada passo.
- Mover e desconectar: o proprietário moveu e desconectou uma pessoa pelo menu, e o app dela obedeceu. Movida
  para um canal de outro grupo, ela ficou onde estava e a ordem foi apagada.
- Emoji e ordem: emoji salvo pelas configurações, canal arrastado dentro da categoria e para outra, categoria
  arrastada; membro não arrasta, e o clique simples continua entrando no canal.
- Ausente automático: com `--idle-after 4` e `--idle-window`, a marca apareceu em `presence/{uid}/status`
  depois do prazo, o proprietário viu a lua amarela em outro app, e ela sumiu no primeiro toque do roteiro;
  o interruptor desligado ficou guardado.
- Perfil: nome, cor e "sobre" salvos pela janela e conferidos em `profiles/{uid}`; status personalizado
  gravado com prazo e apagado pelo próprio app quando venceu; cartões de quem está online, offline e o
  próprio, vistos pelo proprietário, por quem cuida de um grupo e por um membro.
- Configurações: cada aba fotografada; modo compacto e tamanho 125% ligados por clique e mantidos na abertura
  seguinte; 720p, 30 quadros e "Sem áudio" escolhidos por clique ficaram no arquivo e chegaram ao motor
  (codificador da placa em 1108x720, alvo de 3,3 Mbps, quem assistia recebeu 1108x720).
- Nome e boas-vindas: nome curto recusado com "Use de 3 a 24 caracteres."; nome salvo abriu as boas-vindas;
  "Abrir meu perfil" abriu as configurações em Meu perfil; na abertura seguinte, nada de boas-vindas.
- Atalhos: tecla sozinha recusada, combinação gravada e guardada, Esc desiste, a mesma combinação em outra
  ação tira a primeira (com o aviso), o X tira o atalho. Dois apps de teste com a mesma combinação: o segundo
  mostrou "Esse atalho já está em uso por outro programa ou pelo Windows.", ou seja, o registro no Windows é
  de verdade. O aperto foi entregue por `--press` (uma mensagem para a linha dos atalhos, sem tocar no
  teclado): fora de canal, o aviso "Entre em um canal para usar este atalho."; no canal, "transmitir" abriu
  o seletor (dois apertos, um seletor só) e, com a live no ar, encerrou; "sair" tirou a conta do canal,
  inclusive com a janela minimizada.

Ficou de fora, por não existir no nativo: o atalho da webcam (não há webcam, N10), "Avisos sonoros" (o
nativo não toca sons), "O que compartilhar" (o seletor do nativo lista tudo) e trocar a foto. Teclas do
teclado numérico não dá para gravar (o egui não as distingue); um arquivo que já as tenha é aceito. O zoom
do egui pelo teclado (Ctrl + e Ctrl -) foi desligado para o tamanho ser só o das configurações. O texto das
boas-vindas foi adaptado (sem webcam e sem foto).

Não testado: **uma tecla apertada de verdade e entregue pelo Windows** (os testes nunca simulam teclado nem
mouse na máquina de quem usa); **a janela vindo mesmo para a frente** (com `--press` o app só imprime que
viria: o foco do winit simula um toque no Alt e tiraria o foco do que o dono estivesse fazendo); o teto de 30
quadros com uma fonte em movimento (a janela de teste estava parada e mandou perto de 5); o seletor "Outra
cor" por clique; os prazos "Hoje" e "Não limpar" do status personalizado; os 10 minutos de verdade do
ausente automático e a volta por um toque real; login real do Google e o banco de verdade.

Defeito conhecido, anterior a esta parte: o que vive no desenho da tela (cumprir a ordem de mover ou
desconectar, perceber que a sessão foi removida, apagar o status vencido, usar o convite) só anda quando a
janela é desenhada, então com o Nimbo minimizado espera a janela voltar. As respostas do miolo, a presença,
os atalhos e (desde 05/12/2026) o aviso de live já não esperam.

### O que a 0.6.1 do app oficial mudou, no nativo (04/12/2026)

Três pedidos do dono depois de usar a 0.6.0 (commit `93302cc` do site e do app oficial), feitos também aqui.
Nenhuma regra do banco mudou.

| Parte | O que faz |
| --- | --- |
| Transmitir pelo atalho começa pela janela da frente | No toque do atalho a thread dos atalhos anota a janela da frente e o processo dela (`GetForegroundWindow`; vale 3 s). O app procura essa janela entre as fontes do seletor, fora da thread que desenha (`picker::front_capture`), e a live começa por ela, com a qualidade e o som de Configurações > Transmissão, sem trazer o Nimbo para a frente e sem abrir a escolha; um aviso diz "Transmitindo {janela}". Se a janela da frente não está na lista (um diálogo, um menu), vale outra janela listada do mesmo programa. Jogo em tela cheia continua indo pelo monitor dele, com o som só do jogo. Com o próprio Nimbo ou a área de trabalho na frente não há janela: o Nimbo vem para a frente e abre a escolha, como antes (a tela inteira nunca vai ao ar sem a pessoa escolher). Se a live não começa, o Nimbo vem para a frente com o motivo. Apertar de novo encerra; apertar enquanto a live começa ou com a escolha aberta não faz nada |
| Tecla que já tem dono pode ser atalho | Primeiro o app tenta o registro de sempre (`RegisterHotKey`, a combinação fica só com o Nimbo). Quando o Windows recusa (F12 sozinho é reservado ao depurador; combinação que outro programa já registrou), o app só escuta a tecla (`listen.rs`: gancho `WH_KEYBOARD_LL` numa thread só dele) e ela vale nos dois programas. F1, F5, F11 e F12 sozinhas são sempre só escutadas. O gancho existe só enquanto há um atalho assim; compara o código da tecla e Ctrl, Alt e Shift exatos (com a tecla Windows apertada não vale); uma ação por toque (tecla segurada não repete); não guarda nem repassa o que foi digitado; sempre devolve a tecla ao Windows (`CallNextHookEx`), e só avisa a thread dos atalhos por uma mensagem. Combinações de todo programa (Ctrl+C…), tecla comum sozinha e a tecla Windows continuam recusadas; a mesma combinação em duas ações é recusada ("Essa combinação já é de outra ação."). Na aba Atalhos, embaixo da ação: "Outro programa também usa essa tecla: ela vale nos dois." |
| Invisível de verdade | Na barra de pessoas e no cartão, online é só a marca de presença (e, para a própria conta, "não está invisível"): estar num canal não conta mais. "em {canal}" e "ao vivo" só aparecem para quem está online. Quem vê o canal continua vendo a pessoa dentro dele, na barra lateral. A equipe ainda sabe em que canal a pessoa está, para mover ou desconectar (`Person::room`). No menu de status: "Você aparece offline para todos. Num canal, só quem vê o canal vê você nele." |

Limite conhecido do atalho só escutado: com a janela de um programa aberto como administrador na frente, o
gancho não recebe as teclas (os atalhos registrados recebem). A aba Atalhos diz isso.

Como foi testado. O dono estava jogando em tela cheia, então nada que abre janela nem que mexe no teclado
rodou; só o que segue:

- Testes unitários (29 no miolo, 55 na janela; fmt e clippy `-D warnings` limpos): o código do Windows de
  cada tecla aceita; uma ação por toque, com os modificadores exatos, e nunca com a tecla Windows; tecla que
  não é de atalho nem é olhada; F1, F5, F11 e F12 nunca são pedidas ao Windows; combinação recusada pelo
  Windows vai para a escuta; combinação repetida ou inválida sai com o motivo; a janela de um toque vale 3 s
  e "nenhuma janela" não vale; a janela da frente é a listada ou outra do mesmo programa, nunca uma tela;
  quem está num canal sem a marca de online fica offline, sem canal e sem "ao vivo", inclusive a própria
  conta invisível.
- `nimbo-core selftest`, 34 passos, "tudo certo": o passo do status agora põe o membro invisível num canal
  e confere que quem cuida do grupo o vê dentro do canal e offline na barra de pessoas, e que ele mesmo não
  se vê online; o passo das pessoas confere que o canal só aparece depois da marca de online.
- Duas contas no emulador, lidas em texto (`nimbo-core people` e `nimbo-core sidebar`): Bia invisível e
  transmitindo em Geral, Caio online no mesmo canal. O proprietário e o Caio viram "Bia · visto há 5 min"
  entre os offline e "Caio · em Geral" entre os online; a barra lateral do Caio mostrou "Bia AO VIVO" dentro
  de Geral; a Bia se viu offline, "invisível para os outros".

Não testado, por depender de janela ou de tecla de verdade: a live começando pela janela da frente no app
rodando (`--press "5000:screen" --front <janela>` entre dois apps de teste); a escolha abrindo com o Nimbo
na frente; o Nimbo vindo para a frente quando a live não começa; o gancho instalado e recebendo uma tecla
(há um teste que o põe e tira de verdade, sem tecla e sem janela, que só roda a pedido e **não foi rodado**:
`cargo test --release -- --ignored hook`); dois apps com a mesma combinação (o segundo deve mostrar "vale
nos dois"); a aba Atalhos e o menu de status desenhados com os textos novos.

Com o Nimbo minimizado a live começa pelo atalho, mas quem assiste só conecta quando a janela volta: a
entrega das ofertas de quem assiste ainda vive no desenho da tela (o defeito conhecido acima). Com o Nimbo
só atrás do jogo, sem minimizar, o eframe continua desenhando a tela e isso não deve acontecer; não foi
medido com um jogo em tela cheia de verdade na frente.

### Aviso de live por categoria e sino por pessoa, no nativo (05/12/2026)

O que o site ganhou no PR 48 (commit `f3d7743`), feito também aqui. Nada é gravado no banco e nenhuma regra
mudou: o aviso usa os `rooms/{canal}/streams` dos canais que a conta já enxerga, e as escolhas ficam neste
aparelho (`preferencias.json`: `liveAlerts`, `systemAlerts` e `mutedBells`).

| Parte | O que faz |
| --- | --- |
| Aviso de live | Com a conta conectada num canal, ela é avisada quando alguém começa uma live (tela ou webcam) em outro canal da mesma categoria: "Ana começou uma live em Competitivo" (webcam: "Ana ligou a webcam em Competitivo"), com o botão Assistir, que leva a conta para o canal da live com a live daquela pessoa aberta. Fora de um canal, ou conectada em outra categoria, nada é avisado. No próprio canal continua o aviso de antes ("Ana começou uma live", Assistir abre no palco). Não é novidade: o que já estava no ar ao entrar no canal; a lista de lives de um canal chegando pela primeira vez, ou voltando depois de acesso retirado; a própria live; a mesma live de novo em menos de 30 s (queda e volta de quem transmite). Ao trocar de canal a contagem recomeça. Canal que a conta não enxerga não avisa: a lista dele nem chega |
| Sino por pessoa | No cartão da pessoa e no menu do botão direito: "Avisar das lives" (caixa de marcar), ligado de fábrica. Desligado, as lives daquela pessoa não geram aviso nenhum para a conta, nem no próprio canal. No próprio cartão não há sino. Fica guardado no aparelho, por conta. No cartão, ligado: "Você é avisado quando esta pessoa começa uma live na categoria em que você está conectado."; desligado: "Sino desligado: as lives desta pessoa não geram aviso para você." |
| Configurações > Avisos e status | "Aviso de live" (ligado de fábrica; desligado, some o aviso dos outros canais da categoria e o do próprio canal fica) e "Notificação do Windows" (desligada de fábrica), com os textos do site |
| Notificação do Windows | Com o Nimbo minimizado ou atrás de outro programa, o aviso de live aparece também como notificação do Windows, sem som próprio, com "Clique para assistir no Nimbo."; clicar traz o Nimbo para a frente e faz o mesmo que Assistir. Em não perturbe não aparece. Uma notificação nova da mesma live toma o lugar da anterior |

Como foi feito:

- A regra mora no miolo (`desktop/rust-core/src/alerts.rs`). `started_lives` é a função do site
  (`src/lib/liveAlerts.ts`) e `Nearby::check` junta a categoria, o sino, o interruptor e os 30 s. O retrato
  de cada canal ganhou `known` (a lista de lives chegou; deixa de valer quando a leitura é negada), como no
  `useRoomsPresence` do site.
- Na janela, os avisos saem de `App::logic` (`sync_alerts`), que o eframe chama também com a janela
  minimizada: é quando a notificação do Windows serve. O aviso do próprio canal saiu do desenho da tela e
  foi para o mesmo lugar.
- A notificação (`desktop/rust-ui/src/notify.rs`) é um `ToastNotification` do WinRT, mostrado por uma
  thread só dela. O Windows só mostra notificação de programa que conhece pelo identificador, e o nativo
  não tem instalador: ao ligar a opção (e ao abrir com ela ligada) o app grava o nome e o ícone dele em
  `HKCU\Software\Classes\AppUserModelId\app.nimbo.nativo`. É a única coisa que o app escreve no registro, e
  só na parte do usuário. Se o Windows recusar, a opção volta a ficar desligada com "O Windows não deixou o
  Nimbo mostrar notificações.". O clique só chega com o app aberto (não há ativador COM registrado): com o
  Nimbo fechado, clicar numa notificação antiga não faz nada.

Diferenças do site: o nativo não toca sons, então não há o som de live nova, e em não perturbe a única
diferença é a notificação do Windows não sair. O site pede ao navegador a permissão de notificar; aqui não
há pergunta, ligar a opção só apresenta o app ao Windows. A webcam ainda não é enviada pelo nativo (N10),
mas a live de webcam vinda do site é avisada do mesmo jeito.

Como foi testado. Na primeira rodada o dono estava jogando em tela cheia, então nada que abre janela
rodou; a janela foi testada depois, sem jogo na frente (mais abaixo). Nenhuma notificação de verdade foi
disparada. Sem janela:

- Testes unitários (43 no miolo, 14 novos; 58 na janela, 3 novos; fmt e clippy `-D warnings` limpos). No
  miolo, os sete do site (`tests/live-alerts.test.mjs`) e mais: aviso só na mesma categoria; nada fora de
  canal nem em outra categoria; nada do próprio canal, da própria live nem de canal que a conta não
  enxerga; o sino cala só aquela pessoa; o interruptor cala tudo e, ligado de novo, o que já estava no ar
  não vira novidade; queda e volta em menos de 30 s conta uma vez; trocar de canal ou perder a lista
  recomeça a contagem; os textos. Na janela:
  o sino vem ligado, é guardado por conta e lido de volta; um nome com `<`, `&` ou aspas não quebra a
  notificação, que nunca toca som; a mesma live sempre dá a mesma etiqueta.
- `nimbo-core selftest`, 34 passos, "tudo certo" (nenhum passo novo: o banco não mudou).
- Contas de verdade do emulador, sem janela: `nimbo-core alerts <conta> <canal>` conecta a conta e imprime
  cada aviso que ela receberia, e `nimbo-core golive <conta> <canal>` anuncia uma live de outra conta.

| Caso | Resultado |
| --- | --- |
| Caio conectado em Geral; Bia começa uma live em Competitivo (mesma categoria) | "Bia começou uma live em Competitivo", Assistir para Competitivo com a live da Bia |
| Caio fora de qualquer canal | nenhum aviso |
| Caio conectado em Resenha (outra categoria) | nenhum aviso |
| Caio em Geral com o sino da Bia desligado; Bia e depois o proprietário começam lives em Competitivo | só "Rafa começou uma live em Competitivo" |
| Caio em Geral com "Aviso de live" desligado | nenhum aviso |
| A live da Bia já estava no ar quando Caio entrou em Geral | nenhum aviso |
| Duda começa uma live em Planilhas (só o grupo Trabalho); Fabio, sem o grupo, e o proprietário conectados em Aberto, na mesma categoria | Fabio: nenhum aviso; o proprietário: "Duda começou uma live em Planilhas" |
| A live da Bia cai e volta em menos de 30 s | um aviso só |

Na janela de teste (05/12/2026, sem jogo na frente): o app como Caio, contra o emulador, fora da tela, sem
som e com `--log-alerts`; os cliques são eventos entregues dentro do app (`--clicks`), não o mouse de
verdade, e a live da Bia é anunciada por `nimbo-core golive`. Conferido por foto, pelo registro do
`--log-alerts` e pelo arquivo de preferências. As primeiras rodadas foram feitas com o app de teste ainda
pedindo a frente ao entrar (ver "A janela de teste pedia a frente ao entrar"); os casos foram repetidos
depois da correção, com o mesmo resultado.

| Caso | Resultado |
| --- | --- |
| Configurações > Avisos e status | os dois interruptores com os textos do site, "Aviso de live" ligado e "Notificação do Windows" desligada de fábrica; um clique em cada um troca o desenho e grava `liveAlerts: false` e `systemAlerts: true` nas preferências |
| Cartão da Bia | "Avisar das lives" marcado, com o texto de ligado; um clique desmarca, mostra "Sino desligado: as lives desta pessoa não geram aviso para você." e grava a Bia em `mutedBells` da conta do Caio |
| Menu do botão direito na Bia | "Avisar das lives" com a marca; um clique desliga o sino (a Bia entra em `mutedBells`) e, com ele desligado, outro clique religa (`mutedBells` vazio de novo) |
| Caio em Geral; Bia começa uma live em Competitivo | aviso "Bia começou uma live em Competitivo" com o botão Assistir; Bia "AO VIVO" em Competitivo na barra lateral |
| Clique em Assistir | Caio passa para Competitivo com a live da Bia aberta no palco ("Conectando à transmissão…": a live de teste é só o anúncio, sem vídeo) |
| Caio em Competitivo; Bia começa uma live ali | aviso "Bia começou uma live"; o Assistir abriria no palco (não clicado) |
| Sino da Bia desligado pelo cartão segundos antes da live, com Caio em outro canal e no mesmo canal | a live aparece na barra lateral; nenhum aviso |
| "Aviso de live" desligado nas configurações segundos antes da live em outro canal | a live aparece na barra lateral; nenhum aviso |
| "Notificação do Windows" ligada pelo roteiro, com a janela de teste atrás de outro programa | o registro diz que a notificação iria (`"notificacao": true`); com a opção desligada, `false` |

Não testado, por depender de notificação de verdade: a notificação do Windows aparecer, ficar sem som e o
clique nela (o registro em `HKCU` nunca foi gravado por este código numa máquina: com `--log-alerts` o app
não escreve nele); a recusa do Windows; o não perturbe e a janela minimizada segurando ou soltando a
notificação no app rodando; a live de webcam vinda do site. `--log-alerts` imprime cada aviso (o texto, o
que o Assistir faria e se a notificação iria) e não mostra notificação de verdade.

### O que a 0.6.2 do app oficial mudou, no nativo (05/12/2026)

Dois defeitos achados ao testar a 0.6.1 dentro do app oficial (commit `9fbb6e8`, PR 49 do site, no `main`
pelo merge `dde573d`; 0.6.2 publicada em 05/12/2026). Só o primeiro diz respeito ao nativo. O resto do que
entrou no `main` com esse PR é do app oficial e do site e não tem o que levar para cá: a permissão dada
ao WebView2 (`permission.rs`, com o `network.rs` passando a usá-la), a opção de notificação desabilitada
em app oficial anterior ao 0.6.2 e a lista de novidades (o nativo não tem uma).

| Parte | No nativo |
| --- | --- |
| Atalho só escutado com o próprio Nimbo na frente | No app oficial, atalho só escutado (o F12, ou uma combinação que outro programa já registrou) não fazia nada com a janela do próprio app em foco. Causa medida lá: a biblioteca de janela (tao) pede ao Windows o teclado "cru" (raw input), e com esse pedido de pé o Windows não chama o gancho de teclado do programa que está em foco. O winit, que o nativo usa pelo eframe, faz o mesmo pedido ao abrir (`register_all_mice_and_keyboards_for_raw_input`, `DeviceEvents::WhenFocused`). O nativo agora desfaz o pedido logo que abre (`listen::release_raw_input`: `RegisterRawInputDevices` com `RIDEV_REMOVE` para o teclado e o mouse). É o que o `listen_device_events(DeviceEvents::Never)` do winit faz; o eframe não dá acesso ao laço de eventos para chamá-lo, e o pedido vale para o programa inteiro, então é desfeito direto no Windows. O app não usa esses eventos: o que deixa de chegar é o movimento "cru" do mouse (`egui::Event::MouseMoved`), que nenhuma tela lê |
| Notificação do Windows voltava para desligada | Não existe no nativo. Lá era o WebView2 negando a permissão sozinho; aqui o `notify.rs` fala direto com o Windows, e a opção não depende de versão |

Como foi testado: um teste novo (59 na janela; fmt e clippy `-D warnings` limpos), de verdade no Windows mas
sem janela, sem tecla e sem gancho. O programa de teste pede o teclado e o mouse "crus" como a biblioteca de
janela, confere pelo Windows (`GetRegisteredRawInputDevices`) que os dois pedidos estão de pé, chama
`release_raw_input`, confere que não sobrou nenhum e que desfazer de novo não é erro. O pedido é só do
programa de teste, que nunca tem o foco: nada chega a ele e nada muda para os outros programas.

Não testado: o caso em si, a tecla que outro programa segura (ou o F12) apertada com a janela do nativo em
foco. Precisa da janela na frente e de uma tecla de verdade; o dono estava jogando em tela cheia, e os
testes nunca simulam teclado. Também **não foi medido no nativo que o defeito existia**: a correção vem do
que foi medido no app oficial e de o winit fazer o mesmo pedido que o tao. Para conferir à mão: F12 como
atalho de transmitir a tela, clicar na janela do Nimbo e apertar F12; a escolha do que transmitir deve abrir.

### Atalho que disparava ao ser gravado, no nativo (05/12/2026)

Defeito medido no app oficial 0.6.2 e corrigido no site (PR 50, commit `574ef1f`, no `main` em `d39b6b3`):
gravar um atalho segurando a combinação meio segundo disparava o atalho novo na hora. A gravação lê a tecla
ao apertar e os atalhos voltavam a valer em seguida, com a tecla ainda no fundo: o Windows registrava a
combinação e a repetição do teclado já a disparava (o `MOD_NOREPEAT` só segura as repetições depois do
primeiro disparo). Como o Nimbo está na frente ao gravar, o atalho de transmitir abria a escolha do que
transmitir no meio das configurações.

O nativo tinha a mesma condição, por leitura do código: a aba Atalhos lê a tecla ao apertar e, no quadro
seguinte, `sync_hotkeys` registrava de novo os atalhos. Na tecla só escutada era igual: trocar a lista
escutada esquece as teclas apertadas, e a repetição seguinte contava como um toque novo. Não foi medido aqui
com uma tecla de verdade.

A regra agora é a do site (`holdShortcutsUntilReleased`), em `shortcuts::Hold`:

- Gravado o atalho, os atalhos continuam em pausa (soltos no Windows) até a tecla gravada ser solta. Teto de
  4 s, e perder o foco da janela também encerra: a tecla pode ser solta em outro programa.
- Até lá, a tecla não faz mais nada na janela: a repetição dela é tirada da entrada (a soltura passa).
- A pausa é do app, não da janela de configurações: fechar a janela com a tecla segurada não a encerra.
- Um toque que ainda estava a caminho quando a pausa começou não vale.

Como foi testado:

- Testes unitários (61 na janela, 2 novos; fmt e clippy `-D warnings` limpos): a pausa segue com a tecla no
  fundo, inclusive depois de 1,5 s; acaba ao soltar, ao perder o foco e no teto de 4 s; a repetição da tecla
  gravada é engolida, a soltura e as outras teclas não.
- Na janela de teste (emulador, fora da tela), com a tecla "segurada" como evento dentro do app
  (`segurar-tecla` e `soltar-tecla` do `--clicks`) e os apertos de atalho por `--press`. Na primeira rodada
  o app de teste ainda pedia a frente ao entrar (um toque de ALT por software e o foco do teclado; ver "A
  janela de teste pedia a frente ao entrar"). Os quatro casos foram repetidos depois da correção, sem a
  janela tomar a frente e sem nada tocar no teclado de verdade, com o mesmo resultado. Gravando
  Ctrl+Alt+Shift+F24 em "Transmitir a tela":

| Caso | Resultado |
| --- | --- |
| Segura 2,5 s e solta | pausa aos 7,0 s; aperto aos 8,5 s: nada; solta aos 9,5 s e os atalhos voltam; aperto aos 10,5 s: atendido |
| Nunca solta | apertos aos 8,5 s e 10,5 s: nada; os atalhos voltam aos 11,0 s (teto de 4 s); aperto aos 12,0 s: atendido |
| Toque curto | a pausa dura 7 ms; aperto 1 s depois: atendido |
| Fecha as configurações com a tecla segurada | a pausa continua; volta ao soltar |

Não testado: uma tecla de verdade segurada no teclado, com o Windows repetindo e entregando o atalho
registrado. Os testes deste app nunca simulam teclado nem mouse na máquina de quem usa, então o que foi
conferido é a regra (os atalhos só são registrados depois de a tecla ser solta), não a repetição do Windows.
Para conferir à mão: gravar um atalho em "Transmitir a tela" segurando a combinação por um segundo e meio;
a escolha do que transmitir não pode abrir, nem durante nem ao soltar, e um toque seguinte tem de abrir.

### A janela de teste pedia a frente ao entrar (05/12/2026)

Achado ao testar o aviso de live na janela: com "Notificação do Windows" ligada, o registro do teste dizia
que a notificação não iria, porque a janela de teste se via em foco.

Causa. Desde 15/11/2026 (commit `894f251`), toda entrada bem-sucedida pedia a frente para a janela
(`ViewportCommand::Focus`). O pedido foi escrito para quem volta do navegador depois do login do Google, mas
era feito também ao retomar a sessão guardada e ao entrar com a conta de teste (`--dev-user`). No Windows a
biblioteca de janela (winit 0.30.13, `focus_window`) atende a esse pedido apertando e soltando ALT por
software (`SendInput`) e chamando `SetForegroundWindow`.

O que isso quer dizer para os testes feitos até aqui: toda janela de teste aberta com `--dev-user`, mesmo
fora da tela e aberta sem foco (`--position`), dava um toque de ALT por software ao entrar e ficava com o
foco do teclado até fechar. Nada aparecia na tela, mas o programa que estava na frente perdia o foco durante
o teste. Onde este documento diz "sem foco" ou "nada tocou no teclado" sobre testes com janela, isso vale
para a abertura da janela e para o roteiro de cliques, não para esse pedido. Não foi medido por fora com o
app antigo (seria repetir o defeito de propósito): o que há é o código do winit, a janela de teste se
dizendo em foco e a medição depois da correção.

Correção:

- Só pede a frente quem entrou pelo navegador. Retomar a sessão guardada ao abrir o Nimbo e entrar com a
  conta de teste não pedem mais: se a pessoa abriu o Nimbo e já foi para outro programa, ele não pula na
  frente quando a sessão volta.
- Janela de teste (`--position`) e teste de atalhos (`--press`) nunca pedem a frente, em nenhum caminho
  (`Args::may_take_front`, usado por `take_front` e `come_forward`).
- Para o egui, o roteiro `--clicks` vale como janela em foco (`Script::feed`), só dentro do app: sem isso
  uma tecla segurada pelo roteiro não conta e a gravação de um atalho é cancelada na hora.

Como foi testado (sem jogo na frente):

- Um teste de unidade novo (62 na janela; fmt e clippy `-D warnings` limpos): a janela comum pode pedir a
  frente; a de `--position` e a de `--press`, não.
- Medido por fora, com o binário corrigido: um programa à parte leu, uma vez por segundo, qual programa
  estava na frente durante os testes com janela. Em 212 segundos de amostras (onze aberturas do app de
  teste), a janela de teste não esteve na frente nenhuma vez.
- Por dentro: com "Notificação do Windows" ligada pelo roteiro, o registro passou de `"notificacao": false`
  (antes) para `"notificacao": true` (a janela sabe que não está na frente).
- Os quatro casos da tecla segurada e os cliques do aviso de live foram repetidos com o binário corrigido,
  com o mesmo resultado.

Não testado: a volta do navegador depois do login de verdade do Google (continua pedindo a frente, pelo
mesmo comando de antes); abrir o Nimbo com sessão guardada e trocar de programa antes de a sessão voltar.

**Segunda parte: a janela de teste ainda podia receber a frente.** Mesmo sem pedir, uma janela comum fora
da tela continua na barra de tarefas, no Alt+Tab e na fila de janelas do Windows: quando a pessoa fecha ou
minimiza a janela em que está, ou troca de janela pelo teclado, o foco pode cair nela. Aconteceu num teste
do atalho de transmitir, com o dono usando o computador: em 70 s de amostras a janela de teste esteve na
frente em 7, em duas vezes (nas rodadas anteriores, com ele parado, nenhuma vez). Não dá para dizer por qual
desses caminhos foi.

Correção (`desktop/rust-ui/src/background.rs`): a janela aberta com `--position` ganha `WS_EX_NOACTIVATE`.
Com ele a janela não recebe o foco por clique, o Windows não a escolhe quando a janela da frente fecha ou é
minimizada, e ela não entra na barra de tarefas nem no Alt+Tab. Ela também vai para o fim da fila de janelas
e abre sem botão na barra de tarefas. Como o winit reescreve os estilos quando algo muda na janela (ao
mostrá-la, por exemplo), o app confere isso a cada quadro. As janelas auxiliares dos testes (o "jogo" de
teste) são criadas do mesmo jeito.

Como foi testado:

- Um teste de unidade com uma janela de verdade que nunca é mostrada (68 na janela; fmt e clippy limpos):
  ela sai do caminho, e sai de novo se os estilos forem reescritos.
- Por fora, em 74 s de amostras (quatro aberturas do app de teste e as duas janelas auxiliares, com o dono
  trocando entre o Claude, o Chrome e o CS2): nenhuma janela de teste na frente, e nenhuma das 202 amostras
  de janela de teste visível estava sem o estilo.
- Três casos do atalho de transmitir e um da tecla segurada deram o mesmo resultado na janela que não
  recebe o foco (o roteiro de cliques e as fotos não dependem dele).

Não testado: provocar o caso de propósito (fechar a janela da frente, trocar pelo Alt+Tab), que seria mexer
no computador do dono; aí vale o que a documentação do Windows diz do estilo.

### O atalho de transmitir e o jogo aberto, no nativo (05/12/2026)

O que a 0.6.3 do app oficial mudou (PR 51 do site, commit `ad1b9b2`, no `main` em `a9be2cf`), feito também
aqui. Pedido do dono: apertar o atalho com o jogo aberto e a live do jogo começar, sem menu ("ele abre o menu
e pede tela, aí fica difícil").

| Parte | O que faz |
| --- | --- |
| O jogo aberto | O atalho de transmitir continua começando pela janela em que a pessoa está. Sem janela para transmitir na frente (o próprio Nimbo, a área de trabalho, a barra de tarefas, ou nenhuma), a live começa pelo jogo aberto, se houver um só: é o caso de quem voltou do jogo para entrar no canal, ou tem o Nimbo em foco no segundo monitor. Jogo aqui é executável da tabela de jogos (`desktop/rust-native/src/games.rs`), com janela ou só pelo processo, ou janela da Unreal. Janela que só "parece jogo" por cobrir o monitor não entra: um navegador maximizado no segundo monitor não vai ao ar sozinho. O mesmo jogo listado duas vezes (a janela e o processo do lançador) conta como um. Jogo minimizado volta para a tela ao começar, como na escolha |
| Jogo só pelo processo | O jogo que só entra na lista pelo processo (o anticheat esconde a janela) passa a valer como "a janela da frente" quando a janela em foco é do processo dele |
| Aviso do motivo | Quando o atalho ainda cai na escolha, um aviso diz por quê, com os textos do site: "Atalho com o Nimbo em foco e nenhum jogo aberto: escolha o que transmitir." ou "O atalho não achou o que transmitir na janela em foco. Escolha aqui.". Com mais de um jogo aberto o nativo diz "Atalho com o Nimbo em foco e mais de um jogo aberto: escolha o que transmitir." (o site não sabe quantos jogos há e diz "nenhum jogo aberto") |
| Configurações > Atalhos | O texto de "Transmitir a tela" é o novo do site |

Como foi feito: a regra é a do app oficial (`shortcut_source`, `front_of` e `game_of` em
`desktop/rust-app/src/sources.rs`), em `desktop/rust-ui/src/picker.rs`. O atalho agora sempre procura o que
transmitir, fora da thread que desenha (antes, sem janela na frente, abria a escolha direto). O aviso sai de
`shortcuts::why_picker`.

Nos testes (`--press`), o atalho e a escolha só enxergam as janelas que o teste indica: `--front <janela>`
(ou `--front nimbo`, a do próprio app) e `--games <janela,janela>`. As janelas e os jogos de verdade de quem
usa o computador nunca entram. Sem isso, um teste rodado com o jogo do dono aberto começaria a transmitir o
jogo dele (o CS2 foi aberto durante uma das rodadas).

Como foi testado:

- Testes unitários (67 na janela, 5 novos; fmt e clippy `-D warnings` limpos): os três do app oficial (o
  jogo só pelo processo vale como janela da frente; a janela da frente vem antes do jogo aberto; o jogo
  aberto só vale quando é um só, com dois jogos, o mesmo jogo duas vezes, janela da Unreal e janela que só
  cobre o monitor), os textos do aviso com o toque dado com o próprio Nimbo na frente, e a lista de janelas
  que um teste enxerga.
- Na janela de teste (emulador, fora da tela, toques por `--press`), como Caio conectado em Geral, com duas
  janelas mínimas de teste, também fora da tela e sem foco: um "jogo" (`gtav.exe`, nome que está na tabela e
  não é o executável de verdade de nenhum jogo) e um programa qualquer (`janela.exe`):

| Caso | Resultado |
| --- | --- |
| Nimbo na frente, nenhum jogo aberto | a escolha abre (vazia: o teste não indicou janela nenhuma), com "Atalho com o Nimbo em foco e nenhum jogo aberto: escolha o que transmitir." |
| Nimbo na frente, o jogo aberto | "Transmitindo Jogo de teste": a live começa pelo jogo, sem escolha |
| Outro programa na frente, o jogo aberto | a live começa pelo programa da frente |
| Nada para transmitir na frente, só um programa comum aberto | a escolha abre (lista só o programa de teste), com "O atalho não achou o que transmitir na janela em foco. Escolha aqui." |
| Nenhuma janela na frente, o jogo aberto; o atalho de novo | a live começa pelo jogo; o segundo toque encerra |

Não testado: jogo de verdade (CS2, Valorant) e tecla de verdade; o jogo minimizado voltando para a tela
(traria uma janela para a frente no computador do dono); dois jogos abertos e o jogo que só aparece pelo
processo, na janela (só nos testes de unidade).

### O que a 0.6.4 do app oficial mudou, no nativo (05/12/2026)

O que a 0.6.4 do app oficial mudou (PR 52 do site, merge `629a90b`), feito também aqui. São três partes.

| Parte | O que faz |
| --- | --- |
| Qualquer tecla como atalho | Vale qualquer tecla, sozinha ou com Ctrl, Alt e Shift: letra, número, pontuação, teclado numérico (separado da fileira de números), Num Lock, Caps Lock, Scroll Lock, Print Screen, Pause, F1 a F24. Recusados: a tecla Windows, Ctrl+Alt+Delete e Ctrl, Alt ou Shift sozinhos. A tecla vale pela posição no teclado (código de varredura, mais a marca de tecla estendida), não pela letra: o atalho continua no mesmo lugar em outro layout. O nome mostrado é o do teclado da pessoa |
| Escutado ou registrado | A regra é a `shared` do app oficial: tecla sozinha, só com Shift e as combinações de uso comum (Ctrl+C e parecidas) são só escutadas pelo gancho de teclado, sem tirar a tecla dos outros programas; o resto é registrado no Windows, e o registro recusado cai na escuta. A aba Atalhos diz quando "o Nimbo só escuta essa tecla" e avisa que tecla de escrever dispara no meio de um texto |
| Atalho passa a live | Com a live no ar, o atalho de transmitir apertado em outra janela passa a live para ela (a regra `switchesTo` do oficial, em `source::switches_to`): quem assiste continua na mesma live, o anúncio no banco só troca o som e o jogo (`Room::update_stream`), e a prévia é refeita. Apertado na janela transmitida, com o Nimbo na frente, ou com uma tela inteira no ar, encerra como antes. Se a troca falha, a fonte anterior volta ao ar |
| Começo de captura mais firme | A janela minimizada volta para a tela e o app espera a volta de verdade (até 4 s, mais 300 ms) antes de capturar; a que cobre o monitor inteiro é capturada pelo monitor (conta refeita na hora, porque o jogo minimizado volta em tela cheia); quando o Windows recusa criar a captura (`CAPTURE_REFUSED` do motor), há até três novas tentativas (250, 600 e 1200 ms); o erro diz o que o app viu da fonte |

Como foi feito:

- `desktop/rust-ui/src/listen.rs`: `Key` é o código de varredura com a marca de estendida; a escuta compara
  a posição, com Num Lock, Pause, Print Screen e as outras teclas sem código de varredura fixo pelo código
  virtual.
- `desktop/rust-ui/src/typed.rs` (novo): a gravação do atalho lê a mensagem de tecla que o Windows manda para
  a própria janela (gancho no laço de mensagens do winit, `with_msg_hook`). O egui não serve para isso: junta
  o teclado numérico com a fileira de números e entrega pontuação pelo caractere. Só olha as teclas enquanto
  um atalho está sendo gravado, ou até a tecla gravada ser solta.
- `desktop/rust-ui/src/shortcuts.rs`: `parse`, `shared`, `problem_with`, `plan` e os textos novos.
- `desktop/rust-ui/src/source.rs` (novo): `ready`, `begin` (com as novas tentativas) e `switches_to`.
- `desktop/rust-ui/src/live.rs`: a ordem `Switch` na thread da live; enquanto a troca acontece, a live não é
  dada como "a janela fechou" (`source_gone`).
- A pausa da live quando o jogo sai da frente (`Started { monitor }` no oficial) não existe no nativo: nada
  a ligar.

Nos testes, a janela de teste nunca instala o gancho de teclado de verdade nem lê o estado das teclas de
quem usa o computador. As teclas entram pelo roteiro (`--clicks tecla:`, pelo nome do código, como
`Numpad5`), ou como mensagem de tecla posta na fila da própria janela (`mensagem:<código>`), que passa pelo
mesmo gancho do laço de mensagens. Cada toque de `--press` pode dizer que janela "está na frente"
(`ms:ação@janela`).

Como foi testado:

- Testes unitários: 83 na janela (1 ignorado), 43 no `rust-core`, 34 no `rust-media`; fmt e clippy
  `-D warnings` limpos nos três.
- Na janela de teste (emulador, fora da tela, sem foco e sem som; a janela da frente de verdade foi amostrada
  por fora e nenhuma janela de teste passou por ela):

| Caso | Resultado |
| --- | --- |
| Gravar pelo roteiro: Ctrl+Alt+Shift+F24, Shift+J, Num Lock | "Ctrl + Alt + Shift + F24" sem aviso; "Shift + J" com o aviso de só escutada e o de tecla de escrever; "Num Lock" com o aviso de só escutada |
| Gravar pela mensagem de tecla do Windows: 5 do numérico, Print Screen, Esc, a tecla do ponto e vírgula | "Num 5"; "Print Screen" (vale ao soltar); Esc desiste sem fechar as configurações; ";" |
| Num Lock segurado depois de gravar | os atalhos ficam parados até a tecla ser solta: o toque no meio é ignorado, o de depois é atendido |
| O mesmo com Ctrl+Alt+Shift+F24 | igual (regressão do N19) |
| Ctrl+Alt+Delete | recusado, com o texto de combinação reservada |
| Live no ar pelo programa de teste; atalho com o "jogo" de teste na frente | "passou a live para a janela da frente": o anúncio no banco é o mesmo (`streamId` e início) e ganha `game: "Jogo de teste"`; quem assiste (Bia) segue conectada e vê "Jogo de teste" |
| Atalho de novo na janela transmitida | encerra |
| Atalho com o programa na frente, sem live | começa outra live |
| Atalho com o Nimbo na frente, live no ar | encerra |

Não testado: tecla de verdade e o gancho de teclado de verdade (a escuta de tecla sozinha em outro programa),
e por isso também a tecla Windows recusada; jogo de verdade; a janela minimizada voltando para a tela (traria
uma janela para a frente no computador do dono); a recusa de captura do Windows, na janela (só nos testes de
unidade); a troca que falha e volta para a fonte anterior (nem na janela nem em teste de unidade).

### Live nativa de ponta a ponta (medido em 15/11/2026)

Dois `nimbo-native` no mesmo canal do emulador, na mesma máquina (i5-14600KF + RTX 5070), compilados em modo
otimizado: um transmite uma janela de teste com movimento (1920x1032, fora da tela), o outro assiste com o
som em volume zero. A janela de teste desenha a 75 quadros por segundo, mas o motor mandou 37,5: com o teto
de 60, ele descarta o quadro que chega cedo demais e, numa tela de 75 Hz, isso é um quadro sim, um não (numa
de 144 Hz dá os 48 das medições anteriores). É do motor, vale também para o app atual, e não foi mexido aqui.

| Medida (46 s, uma live) | Quem assiste | Quem transmite |
|---|---|---|
| Quadros por segundo | 37,5 recebidos, 37,5 decodificados, 37,5 desenhados | 37,5 codificados (placa NVIDIA) |
| Descartados, pacotes faltando | 0 e 0 (11 descartados só quando entra com a live já no ar, até o primeiro quadro completo) | - |
| Decodificar, com a cópia para a memória | 1,58 ms por quadro | - |
| Do primeiro pacote ao quadro pronto | 1,79 ms | - |
| Taxa | 5,3 Mbps recebidos | 5,0 Mbps produzidos (alvo de 8) |
| Som | 1000 ms de som por segundo entregues à saída, nenhuma falha | capturado e enviado |
| CPU (um núcleo), média e faixa | 12,5% (7,8% a 16,4%) | 6,3% (2,3% a 9,4%) |
| Memória em uso / privada | 215 a 262 MB / 433 a 451 MB | 213 a 249 MB / 469 a 484 MB |

- **Para onde vai a CPU de quem assiste**: o player gasta perto de 3% (decodificador 1,5%, rede 1,4%, som
  0,1%). O resto, uns 9%, é a interface redesenhando a janela inteira a cada quadro do vídeo. É o próximo
  lugar a otimizar; desenhar direto da textura do decodificador (sem a cópia de 3 MB por quadro) é o outro.
- **Conversão de cor na CPU** (`--cpu-video`, a reserva para quando a janela não está no wgpu): 31,0% de um
  núcleo (25,8% a 34,4%), com os mesmos 37,5 quadros desenhados. Por isso o caminho normal é o shader.
- **Duas lives ao mesmo tempo** (dois players no mesmo processo, 56 s): 37,5 quadros por segundo desenhados
  em cada uma, 18,0% de um núcleo (13,3% a 23,4%).
- **Comparação com o navegador**: não foi refeita aqui. Na bancada do player, um Chromium assistindo à
  mesma live gastou 8% a 10% de um núcleo e 563 MB; o app nativo inteiro gasta mais CPU que isso hoje (12,5%)
  e menos da metade da memória.

Situações conferidas (pelos números de `--stats` de quem assiste, a cada 2 s):

- quem assiste já está no canal e a live começa: o ladrilho aparece e toca em até 2 s;
- quem assiste entra com a live já no ar: abre sozinha, como no site;
- quem transmite fecha o app: o ladrilho some em até 2 s; quando a live recomeça, volta sozinho;
- a janela transmitida fecha: a live acaba dos dois lados;
- sair do canal ou clicar em "Encerrar" tira a live (no `selftest` do miolo).

Não testado: **o site ou o app atual assistindo a uma live do app nativo, e o app nativo assistindo a uma
live do app atual** (a sinalização segue o formato do site à risca, mas nenhum navegador entrou no teste);
duas máquinas, internet, NAT e perda de rede; "Tentar de novo" e a desistência depois de 3 tentativas (não
houve falha de conexão para exercitar); som audível; o clique no seletor; monitor inteiro como fonte; mais de
duas lives; janela visível na tela (os testes abrem fora dela); queda da conexão com o banco durante a live
(só no `selftest` do miolo).

Compatibilidade com o site e com o app atual, conferida em 15/11/2026 no emulador, nos dois sentidos:

| Quem transmite | Quem assiste | Resultado |
| --- | --- | --- |
| App nativo (`--broadcast`, janela de teste) | Site no navegador (a versão publicada naquele dia) | Conectou em 0,24 s; 1920x1032 a 37,5 quadros por segundo (o teto antigo do motor); o diagnóstico do site mostrou o transmissor como "0.1.0 (nativo)" |
| App atual (`desktop/rust-app`, compilado da branch da 0.5.6, escolhendo a janela pelo seletor) | App nativo | 60 quadros por segundo recebidos, decodificados e desenhados; 1920x1032; nenhum quadro descartado nem pacote faltando; som decodificado inteiro (volume 0); 1,6 ms para decodificar cada quadro |

Tudo na mesma máquina. Duas máquinas, internet e perda de rede continuam sem teste.

Conferido em 17/11/2026 com as regras de cargo endurecidas (nome, cor e membros de cargo só o proprietário lê):
`nimbo-core selftest` passa nos 17 passos; o site, assistindo a uma live transmitida pelo app nativo, mostrou o cartão
com a prévia gravada pelo nativo (12 mil caracteres, 11 ms para tirar) e o tempo no ar, recebeu 1920x1032 a 60 quadros
por segundo, e a plateia gravada pelo site (`watching`) ficou no formato que o nativo lê.

Como rodar (emuladores; `--production` fala com o Firebase de verdade e ainda está em validação):

```
npm run emulators
cargo run --manifest-path desktop/rust-core/Cargo.toml -- selftest
cargo run --manifest-path desktop/rust-core/Cargo.toml -- probe
cargo run --manifest-path desktop/rust-ui/Cargo.toml -- --dev-user owner [--join <canal>] [--screenshot foto.png]
cargo run --manifest-path desktop/rust-ui/Cargo.toml          # login pelo navegador, com `npm run dev:local` no ar
# live sem clicar (sempre com --mute nos testes: nenhum som audível):
cargo run --release --manifest-path desktop/rust-ui/Cargo.toml -- --dev-user a --join geral --broadcast <janela> --sound --stats
cargo run --release --manifest-path desktop/rust-ui/Cargo.toml -- --dev-user b --join geral --watch-all --mute --stats
```

`--broadcast` recebe o identificador da janela no Windows; `--position x,y` abre a janela do app onde for
pedido (os testes usam fora da tela; aberta assim ela não recebe o foco, não pede a frente e fica fora da
barra de tarefas e do Alt+Tab, e o roteiro
`--clicks` vale como janela em foco só dentro do app); `--stats` imprime os números a cada 2 s;
`--cpu-video` troca o desenho
pela conversão na CPU. Outro par de emuladores (para dois testes não dividirem o banco) entra por
`NIMBO_EMULATOR_DB` e `NIMBO_EMULATOR_AUTH` (`host:porta`).

Pessoas e grupos: `--invite <link ou código>` entra com um convite, `--people` e `--no-people` forçam a barra
de pessoas aberta ou fechada, `--open-admin grupo` abre "Meu grupo" (com `--open-role <nome>` para escolher
o grupo) e `nimbo-core people <conta>` imprime a barra de pessoas daquela conta. `nimbo-core alerts
<conta> <canal|-> [segundos] [--off] [--mute <uid>]` conecta a conta num canal (ou em nenhum) e imprime
cada aviso de live que ela receberia (`--off`: "Aviso de live" desligado; `--mute`: o sino daquela
pessoa desligado), e `nimbo-core golive <conta> <canal> [segundos]` anuncia uma live de teste naquele
canal (só o anúncio, sem vídeo).

Telas abertas sem clicar, para fotos de teste: `--open-admin solicitacoes|membros|cargos|canais|grupo`,
`--open-role <nome do cargo>` com `--role-tab exibicao|acesso|membros`, `--open-settings canal:<id ou
nome>[:permissoes]` (ou `categoria:`), `--open-menu <nome da pessoa | sem-perfil>`, `--no-auto-open`
(para ver os cartões) e `--fullscreen-in-window`. `--clicks "1500:dir:78,173;2500:esq:297,377"` clica e
digita sozinho (`esq`, `dir`, `duplo`, `mover`, `tecla:Enter`, `texto:...`, `tudo`).

`--clicks` também arrasta (`arrastar`, `segurar`, `soltar`) e aceita tecla com Ctrl, Alt e Shift
(`tecla:Ctrl+Alt+Shift+F24`). `segurar-tecla:Ctrl+Shift+F9` aperta e não solta, e `soltar-tecla:F9` solta (uma tecla
segurada, como evento dentro do app). `--press "5000:screen;7000:leave"` entrega apertos de atalho (`screen`,
`leave`, `show`) direto à linha dos atalhos, sem tocar no teclado; nesse modo a janela não vem para a
frente e o app imprime uma linha por aperto com o que fez. Nesse modo ele também imprime quando os
atalhos entram em pausa por causa de um atalho recém-gravado e quando voltam a valer, com o instante. `--front <janela>` diz qual janela esses
apertos tratam como "a da frente" (sem isso, nenhuma: a janela da frente de verdade nunca entra num
teste; `--front nimbo` é a do próprio app) e `--games <janela,janela>` diz quais janelas eles podem achar
como "o jogo aberto". Num teste de atalho o app só enxerga essas janelas, também na escolha do que
transmitir. Cada aperto pode dizer a sua janela da frente: `--press "6000:screen@<janela>;9000:screen@nimbo"`
(sem o `@`, vale a de `--front`); é assim que se testa a live passando de uma janela para outra. Em
`--clicks`, a tecla também pode vir pelo nome que o atalho guarda (`tecla:NumLock`, `tecla:Shift+KeyJ`,
`tecla:Ctrl+Numpad5`): enquanto um atalho é gravado ela vai para a leitura do atalho, como a de verdade, e
não para a interface. `mensagem:Numpad5` põe na fila da própria janela a mensagem de tecla que o Windows
mandaria (aperta e solta), para exercitar a leitura de ponta a ponta sem tocar no teclado. Em janela de
teste (`--position` ou `--press`) o app nunca escuta o teclado de verdade: atalho só escutado aparece como
tal e só dispara por `--press`. `--log-alerts` imprime uma linha por aviso de live (o texto, o que o Assistir faria e se a
notificação do Windows iria) e não mostra notificação de verdade. `--idle-after <segundos>` encurta o prazo do
ausente automático e `--idle-window` conta só o que acontece na janela de teste. As escolhas deste
aparelho ficam em `preferencias.json` (`preferencias-emulador.json` nos emuladores), ao lado da sessão.

`--dev-user nome` entra na mesma conta que `?devUser=nome` no site.

Banco de verdade: `nimbo-core probe` abre a conexão sem conta nenhuma (não lê nem grava nada). Em 15/11/2026
conectou em 0,5 s e a leitura sem login foi recusada pelas regras, como deve ser; o relógio do servidor estava
112 s atrás do da máquina do dono (o mesmo desvio já conhecido).

Não testado: banco de verdade com conta (só a conexão sem login), conta real do Google, token vencendo de
verdade (a renovação foi testada chamando direto), telas com escala diferente de 100%, sair da conta pelo botão
(apaga a sessão guardada; só o código foi revisto).
