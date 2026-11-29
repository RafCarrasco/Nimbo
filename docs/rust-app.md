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
