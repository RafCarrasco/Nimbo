//! Estado do app e as telas: entrando, aguardando aprovação e a tela principal.
//!
//! O app entra com uma conta, espera a aprovação e mostra a comunidade ao vivo. Dentro de um canal,
//! assiste às lives nativas (as do motor do app) pelo player e transmite uma janela pelo motor
//! (`live.rs`). A equipe edita canais e categorias (`settings.rs`) e o proprietário cuida de cargos,
//! membros e solicitações (`admin.rs`, menus do botão direito em `menu.rs`). Pessoas e grupos: a
//! conta aprovada marca presença, a barra de pessoas fica à direita (`people.rs`), quem cuida de um
//! grupo tem o painel dele (`group_panel.rs`) e quem recebeu um convite pede a entrada por ele. O
//! que ainda falta está em `docs/rust-app.md`, seção "App full Rust".

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{Align2, Color32, Pos2, Rect, Sense, TextureHandle, Ui, pos2, vec2};
use lucide_icons::Icon;
use nimbo_core::admin::{is_system_channel, name_error};
use nimbo_core::alerts::{self, BELL_LABEL, Choices, Nearby};
use nimbo_core::auth::{self, Session};
use nimbo_core::community::{Community, CustomStatus, DEFAULT_CATEGORY, Level, Snapshot};
use nimbo_core::config::Project;
use nimbo_core::group;
use nimbo_core::presence::{AutoIdle, IDLE_MINUTES, PersonStatus, Presence};
use nimbo_core::profile::{self, NICKNAME_MAX};
use nimbo_core::room::{self, Room, RoomSnapshot, Signal};
use nimbo_core::rtdb::{Db, Event, Status};
use nimbo_media::engine::{AudioSource, Source};
use nimbo_media::viewer;
use serde_json::json;

use crate::admin::{Admin, Tab as AdminTab};
use crate::card::{self, Card};
use crate::clock;
use crate::custom_status::{self, CustomDialog};
use crate::dialogs::{Dialog, Then, Toasts, Tone};
use crate::images::Images;
use crate::live::{
    BroadcastState, Broadcasting, Capture, LiveState, Watching, live_key, parse_key,
};
use crate::login::{self, LoginManager, Outcome, Timing};
use crate::menu::{self, Entry, Item, Place};
use crate::notify::{self, Notifier};
use crate::ops::{Done, Op};
use crate::people::{self, People};
use crate::picker::{self, Choice, Front, Picker};
use crate::prefs::{self, Prefs};
use crate::script::Script;
use crate::session_store;
use crate::settings::{self, Settings};
use crate::shortcuts::{self, Hold, Hotkeys, Press, Shortcut};
use crate::sidebar::{Action, Connection, Drag, Hover, Sidebar};
use crate::source::switches_to;
use crate::stage::{Stage, notice_bar};
use crate::theme;
use crate::typed;
use crate::user_settings::{self, UserSettings};
use crate::video::Videos;
use crate::welcome;
use crate::widgets::{Dot, Kind, button, icon, text_field};

/// Como este app se apresenta aos outros no canal e no diagnóstico (o site mostra "0.5.5 (Rust)").
const APP_LABEL: &str = concat!(env!("CARGO_PKG_VERSION"), " (nativo)");
/// Depois de entrar num canal, por quanto tempo as lives que já estavam no ar abrem sozinhas.
const AUTO_OPEN: Duration = Duration::from_secs(5);
/// Quantas lives abrem sozinhas ao entrar.
const AUTO_OPEN_MAX: usize = 4;
/// Logo depois de entrar, as lives que já estavam no ar chegam aos poucos: não viram aviso.
const ANNOUNCE_AFTER: Duration = Duration::from_secs(4);
/// O mouse parado em quem está ao vivo por este tempo mostra a prévia (como no site).
const PEEK_AFTER: Duration = Duration::from_millis(350);
/// Prévia lida pelo mouse vale por este tempo (passar de novo em cima não relê do banco).
const PEEK_FRESH: Duration = Duration::from_secs(20);

#[derive(Default)]
pub struct Args {
    /// Conta de teste do emulador (a mesma de `?devUser=` no site).
    pub dev_user: Option<String>,
    /// Salva uma foto da janela neste arquivo depois de carregar, e fecha (para conferir a tela).
    pub screenshot: Option<PathBuf>,
    /// Entra neste canal assim que a comunidade carregar (para testar sem clicar).
    pub join: Option<String>,
    /// Fala com o Firebase de verdade em vez dos emuladores.
    pub production: bool,
    /// Endereço do site que faz o login do Google (a página `/desktop-login`).
    pub site: Option<String>,
    /// Começa o login pelo navegador ao abrir, como se a pessoa tivesse clicado (para testar).
    pub login: bool,
    /// Transmite esta janela (o identificador dela no Windows) assim que entrar no canal (para
    /// testar sem clicar).
    pub broadcast: Option<isize>,
    /// Junto com `broadcast`: manda também o som do computador, menos o do próprio app.
    pub sound: bool,
    /// Sem som: o volume de toda live fica em zero. Obrigatório nos testes automáticos.
    pub mute: bool,
    /// Abre no palco toda live do canal, também as que começarem depois (para testar sem clicar).
    pub watch_all: bool,
    /// Imprime os números das lives a cada 2 s, uma linha de JSON por vez.
    pub stats: bool,
    /// Fecha o app depois de tantos segundos.
    pub exit_after: Option<u64>,
    /// Espera pelo menos tantos segundos antes da foto.
    pub shot_after: Option<u64>,
    /// Converte o vídeo na CPU em vez de na placa (para medir os dois caminhos).
    pub cpu_video: bool,
    /// Abre o seletor do que transmitir assim que entrar no canal (para conferir a tela sem clicar).
    pub pick: bool,
    /// Telas novas abertas sem clicar, para as fotos de teste: "Gerenciar comunidade" numa aba
    /// (`solicitacoes`, `membros`, `cargos`, `canais`), o cargo selecionado e a aba dele
    /// (`exibicao`, `acesso`, `membros`), a janela de um canal ou categoria (`canal:<id>` ou
    /// `categoria:<id>`, com `:permissoes` no fim para abrir nas permissões) e o menu do botão direito
    /// de uma pessoa (pelo nome).
    pub open_admin: Option<String>,
    pub open_role: Option<String>,
    pub role_tab: Option<String>,
    pub open_settings: Option<String>,
    pub open_menu: Option<String>,
    /// Não abre sozinha no palco nenhuma live ao entrar (para ver os cartões "Ao vivo agora").
    pub no_auto_open: bool,
    /// Roteiro de cliques e teclas (`script.rs`), para testar as telas sem mão humana.
    pub clicks: Option<String>,
    /// Toques de atalho global para testar ("ms:ação;..."), sem tocar no teclado de verdade.
    pub press: Option<String>,
    /// A janela que os toques de teste tratam como "a da frente" (sem isto, nenhuma);
    /// `shortcuts::OWN_WINDOW` para a do próprio Nimbo.
    pub front: Option<isize>,
    /// As janelas que os toques de teste podem achar como "o jogo aberto". Num teste de atalho só
    /// entram na conta a janela da frente e estas: as de verdade de quem usa o computador, nunca.
    pub games: Vec<isize>,
    /// Imprime cada aviso de live (uma linha de JSON) e não mostra notificação do Windows de
    /// verdade: os testes não podem pôr nada na tela de quem usa o computador.
    pub log_alerts: bool,
    /// Janela de teste, aberta fora da tela e sem foco (`--position`): nunca pede a frente nem a
    /// recebe (`background.rs`).
    pub background: bool,
    /// A tela cheia fica só dentro da janela (os testes não podem cobrir o monitor de quem usa).
    pub windowed_fullscreen: bool,
    /// Convite de um grupo (o link ou só o código), como abrir `?convite=` no site.
    pub invite: Option<String>,
    /// Barra de pessoas aberta ou fechada ao abrir (sem isto, depende da largura da janela).
    pub people: Option<bool>,
    /// Ausente automático depois de tantos segundos, para testar (sem isto, 10 min).
    pub idle_after: Option<u64>,
    /// O ausente automático conta só o que acontece na janela do app (o roteiro de cliques conta como
    /// mexer), em vez do computador inteiro: os testes não dependem de quem está usando a máquina.
    pub idle_window: bool,
}

/// O atalho de transmitir foi apertado e o app está procurando a janela em que a pessoa está.
struct Lookup {
    found: Receiver<Front>,
    /// O próprio Nimbo estava na frente no toque (para dizer por que a escolha abriu).
    own: bool,
    /// Há live no ar: o que for achado é para onde a live passa, ou o atalho encerra.
    switch: bool,
}

impl Args {
    /// Num teste de atalho (`--press`), as únicas janelas que o atalho de transmitir e a escolha
    /// enxergam: as que o teste indicou. `None` fora de teste: vale a lista de verdade.
    pub fn test_windows(&self) -> Option<Vec<isize>> {
        self.press.as_ref()?;
        let mut windows: Vec<isize> = Vec::new();
        let named = self
            .test_presses()
            .into_iter()
            .filter_map(|(_, _, front)| front);
        for window in self.front.into_iter().chain(named) {
            if window != 0 && window != shortcuts::OWN_WINDOW && !windows.contains(&window) {
                windows.push(window);
            }
        }
        windows.extend(self.games.iter().copied());
        Some(windows)
    }

    /// Os toques de teste de `--press`: quando, a ação e a janela "da frente" daquele toque
    /// ("ms:ação@janela"; sem a janela vale a de `--front`).
    pub fn test_presses(&self) -> Vec<(Duration, Shortcut, Option<isize>)> {
        let step = |step: &str| {
            let (at, action) = step.trim().split_once(':')?;
            let (action, front) = match action.split_once('@') {
                Some((action, "nimbo")) => (action, Some(shortcuts::OWN_WINDOW)),
                Some((action, window)) => (action, Some(window.trim().parse().ok()?)),
                None => (action, None),
            };
            Some((
                Duration::from_millis(at.trim().parse().ok()?),
                Shortcut::from_key(action.trim())?,
                front,
            ))
        };
        self.press
            .as_deref()
            .unwrap_or_default()
            .split(';')
            .filter_map(step)
            .collect()
    }

    /// Se a janela pode pedir a frente. Num teste nunca: nem na janela aberta fora da tela
    /// (`--position`), nem com toques de atalho de teste (`--press`).
    pub fn may_take_front(&self) -> bool {
        !self.background && self.press.is_none()
    }
}

const PRODUCTION_SITE: &str = "https://golive-ad118.web.app";
const EMULATOR_SITE: &str = "http://localhost:5173";
/// A barra de pessoas abre sozinha em janelas desta largura para cima.
const PEOPLE_FROM_WIDTH: f32 = 1040.0;

/// Endereço do site: o do login pelo navegador e o dos links de convite.
fn site_of(args: &Args, project: &Project) -> String {
    args.site.clone().unwrap_or_else(|| {
        if project.emulator {
            EMULATOR_SITE
        } else {
            PRODUCTION_SITE
        }
        .to_owned()
    })
}

/// O que foi colado tem cara de convite? (o banco é quem diz se ele vale)
fn invite_error(text: &str) -> Option<&'static str> {
    group::invite_code(text)
        .is_none()
        .then_some("Cole o link ou o código do convite.")
}

enum Msg {
    /// Resultado de um login. `None` no erro: não havia sessão guardada, ou a pessoa cancelou.
    SignedIn(Result<Session, Option<String>>),
    /// Token renovado da mesma conta.
    Renewed(Session),
    Approved(bool),
    /// O proprietário baniu (ou desbaniu) esta conta.
    Banned(bool),
    /// O pedido de entrada foi feito: para qual grupo foi (vazio: só para o proprietário) e se veio
    /// de um convite colado na tela de espera.
    Requested {
        role: String,
        typed: bool,
    },
    Online(bool),
    /// Resultado de entrar num canal (o id do canal e a sala, ou o motivo de não ter dado).
    Joined(String, Result<Room, String>),
    /// Resultado de uma gravação da administração.
    Done(Done),
    /// Prévias de uma pessoa lidas para mostrar ao lado da barra (canal, pessoa, tipo → foto).
    Peek(String, String, BTreeMap<String, String>),
}

/// O que o "Assistir" de um aviso de live faz.
#[derive(Clone, Debug, PartialEq)]
enum Watch {
    /// Live do próprio canal: abre no palco.
    Stage(String),
    /// Live de outro canal da categoria: leva a conta para lá, com a live daquela pessoa aberta.
    Channel { channel: String, uid: String },
}

impl Watch {
    fn action(self) -> Action {
        match self {
            Watch::Stage(key) => Action::OpenLive(key),
            Watch::Channel { channel, uid } => Action::Watch(channel, uid),
        }
    }
}

/// Lives do canal em que a pessoa está: o que ela assiste, o que transmite e o que está no palco.
struct Lives {
    watching: Watching,
    broadcasting: Option<Broadcasting>,
    /// Lives abertas no palco, por chave "uid:screen" / "uid:camera".
    visible: Vec<String>,
    /// Logo depois de entrar, as lives que já estavam no ar (ou só as da pessoa escolhida) abrem
    /// sozinhas. A lista do canal chega um instante depois da entrada, por isso a janela de tempo.
    auto_open: Option<(Instant, Option<String>)>,
    reconnects: u64,
    /// Lives no ar (a própria e as dos outros), na ordem das etiquetas do topo.
    active: Vec<String>,
    /// As de `visible` que estão no ar: são os ladrilhos do palco.
    shown: Vec<String>,
    /// "1080p · 60 fps" de cada live que está chegando, refeito a cada 2 s.
    quality: HashMap<String, String>,
    quality_at: Instant,
    decoded: HashMap<String, u64>,
    /// Lives dos outros já conhecidas, e desde quando a pessoa está no canal (para o aviso de live nova).
    known: BTreeSet<String>,
    since: Instant,
}

impl Lives {
    fn new(
        room: Arc<Room>,
        uid: &str,
        volume: f32,
        watch: Option<String>,
        ctx: &egui::Context,
    ) -> Self {
        Self {
            watching: Watching::new(room, uid, volume, ctx),
            broadcasting: None,
            visible: Vec::new(),
            auto_open: Some((Instant::now() + AUTO_OPEN, watch)),
            reconnects: 0,
            active: Vec::new(),
            shown: Vec::new(),
            quality: HashMap::new(),
            quality_at: Instant::now(),
            decoded: HashMap::new(),
            known: BTreeSet::new(),
            since: Instant::now(),
        }
    }

    /// Lives dos outros que começaram agora (com a pessoa já no canal): viram um aviso com o botão
    /// Assistir, em vez de abrir sozinhas.
    fn fresh_lives(&mut self, snapshot: &RoomSnapshot, uid: &str) -> Vec<String> {
        let now: BTreeSet<String> = Self::keys_of(snapshot, uid, None).into_iter().collect();
        let fresh = if self.since.elapsed() >= ANNOUNCE_AFTER {
            now.difference(&self.known).cloned().collect()
        } else {
            Vec::new()
        };
        self.known = now;
        fresh
    }

    /// A cada 2 s: resolução e quadros por segundo que estão chegando em cada live.
    fn measure(&mut self) {
        let elapsed = self.quality_at.elapsed();
        if elapsed < Duration::from_secs(2) {
            return;
        }
        self.quality_at = Instant::now();
        let mut decoded = HashMap::new();
        let mut quality = HashMap::new();
        for (key, stats) in self.watching.stats() {
            let before = self
                .decoded
                .get(&key)
                .copied()
                .unwrap_or(stats.frames_decoded);
            let fps = (stats.frames_decoded.saturating_sub(before) as f64 / elapsed.as_secs_f64())
                .round();
            if stats.height > 0 {
                let text = if fps > 0.0 {
                    format!("{}p · {fps} fps", stats.height)
                } else {
                    format!("{}p", stats.height)
                };
                quality.insert(key.clone(), text);
            }
            decoded.insert(key, stats.frames_decoded);
        }
        self.decoded = decoded;
        self.quality = quality;
    }

    /// Lives dos outros no ar (de uma pessoa, ou de todos).
    fn keys_of(snapshot: &RoomSnapshot, uid: &str, member: Option<&str>) -> Vec<String> {
        snapshot
            .broadcasts
            .iter()
            .filter(|(id, _)| *id != uid && member.is_none_or(|member| *id == member))
            .flat_map(|(id, kinds)| kinds.keys().map(move |kind| live_key(id, kind)))
            .collect()
    }

    fn open(&mut self, keys: Vec<String>) {
        for key in keys {
            if !self.visible.contains(&key) {
                self.visible.push(key);
            }
        }
    }

    /// A cada quadro da interface: acerta o que está no palco, as conexões de quem assiste e
    /// entrega a sinalização que chegou. Devolve um aviso para a pessoa, se houver.
    fn update(
        &mut self,
        room: &Room,
        snapshot: &RoomSnapshot,
        uid: &str,
        watch_all: bool,
    ) -> Option<&'static str> {
        let mut notice = None;
        // A conexão com o banco caiu e voltou: as ofertas feitas durante a queda se perderam.
        if snapshot.reconnects != self.reconnects {
            self.reconnects = snapshot.reconnects;
            self.watching.reset(None);
        }
        // A transmissão acabou sozinha (não começou, ou foi encerrada): não fica um ladrilho morto.
        if self
            .broadcasting
            .as_ref()
            .is_some_and(|live| live.state() == BroadcastState::Stopped)
        {
            self.broadcasting = None;
        }
        // A janela (ou o jogo) que estava sendo transmitida fechou: a live acaba, como no site.
        if self
            .broadcasting
            .as_ref()
            .is_some_and(Broadcasting::source_gone)
        {
            self.broadcasting = None;
            notice = Some("A janela que você estava transmitindo fechou. A live foi encerrada.");
        }
        let others = Self::keys_of(snapshot, uid, None);
        if let Some((until, member)) = &self.auto_open {
            if Instant::now() > *until {
                self.auto_open = None;
            } else {
                let keys = Self::keys_of(snapshot, uid, member.as_deref());
                if !keys.is_empty() {
                    self.auto_open = None;
                    self.open(keys);
                    self.visible.truncate(AUTO_OPEN_MAX);
                }
            }
        }
        if watch_all {
            self.open(others.clone());
        }
        self.active = self
            .broadcasting
            .iter()
            .map(|_| live_key(uid, "screen"))
            .chain(others)
            .collect();
        self.shown = self
            .visible
            .iter()
            .filter(|key| self.active.contains(key))
            .cloned()
            .collect();
        let on_stage: BTreeSet<String> = self.shown.iter().cloned().collect();
        self.watching
            .sync(&snapshot.broadcasts, &snapshot.members, &on_stage);
        self.watching.tick();
        self.measure();
        // Plateia: o canal fica sabendo o que está aberto no palco (só lives dos outros, no ar).
        room.set_watching(&self.shown);
        // Os cartões "Ao vivo agora" mostram as prévias: lidas só enquanto eles estão na tela.
        room.watch_previews(self.shown.is_empty() && !self.active.is_empty());
        if let Some(live) = &self.broadcasting {
            live.set_members(&snapshot.members);
        }
        for signal in room.take_signals() {
            let Signal::Native {
                from,
                kind,
                answer,
                sdp,
                nonce,
            } = signal;
            if answer {
                self.watching.on_answer(&from, &kind, &sdp, &nonce);
            } else if kind == "screen"
                && let Some(live) = &self.broadcasting
            {
                live.offer(&from, &sdp, &nonce);
            }
        }
        notice
    }
}

/// Conta dentro do app: a conexão, a comunidade (depois de aprovada) e quem renova o token.
struct Account {
    session: Session,
    db: Db,
    approved: Option<bool>,
    requested: bool,
    /// O pedido de entrada foi para a fila de um grupo (veio de um convite).
    invited: bool,
    /// O proprietário bloqueou esta conta: ela não entra nem consegue pedir.
    banned: bool,
    online: bool,
    /// Marca de "online" na comunidade, só enquanto a conta está aprovada.
    presence: Option<Presence>,
    /// Ausente automático, só com a conta aprovada e a escolha em "online".
    auto_idle: Option<AutoIdle>,
    community: Option<Community>,
    room: Option<Arc<Room>>,
    lives: Option<Lives>,
    /// Canal em que o app está entrando agora, e a pessoa cuja live abrir ao entrar.
    joining: Option<String>,
    watch_on_join: Option<String>,
    stop: Arc<AtomicBool>,
}

impl Drop for Account {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.community = None;
        self.lives = None;
        // Fechar a conexão já tira a presença do canal e a marca de online, com a hora da saída: o
        // servidor cumpre os pedidos feitos ao entrar.
        self.room = None;
        self.presence = None;
        self.auto_idle = None;
        self.db.close();
    }
}

/// O que foi medido da última vez, para imprimir a diferença (`--stats`).
struct Meter {
    at: Instant,
    cpu: Duration,
    viewers: HashMap<String, viewer::Stats>,
    drawn: HashMap<String, u64>,
    encoded: usize,
}

pub struct Nimbo {
    args: Args,
    project: Project,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    account: Option<Account>,
    signing_in: bool,
    /// Login em andamento no navegador (a pessoa pode cancelar).
    in_browser: bool,
    logins: Arc<LoginManager>,
    error: String,
    logo: TextureHandle,
    collapsed: BTreeSet<String>,
    /// Aviso para a pessoa (não deu para entrar, saiu do canal...).
    notice: String,
    videos: Videos,
    /// Seletor do que transmitir, quando aberto.
    picker: Option<Picker>,
    /// Quadros de cada live que já foram para a tela (para medir o que foi desenhado de fato).
    drawn: HashMap<String, u64>,
    meter: Meter,
    started: Instant,
    shot_requested: bool,
    auto_joined: bool,
    auto_broadcast: bool,
    shot_done: Arc<AtomicBool>,
    images: Images,
    toasts: Toasts<Watch>,
    /// Menu do botão direito aberto: sobre quem (ou o quê) e onde.
    menu: Option<(MenuTarget, Place)>,
    dialog: Option<Dialog>,
    settings: Option<Settings>,
    admin: Option<Admin>,
    /// Live em tela cheia (a janela vira tela cheia sem borda e mostra só ela).
    fullscreen: Option<String>,
    /// Quem está ao vivo com o mouse em cima na barra, desde quando, e as prévias já lidas.
    hover: Option<(Hover, Instant)>,
    peeks: HashMap<(String, String), (Instant, BTreeMap<String, String>)>,
    peeking: BTreeSet<(String, String)>,
    /// Telas de teste já abertas (`--open-*`).
    opened_for_test: bool,
    script: Option<Script>,
    /// Convite ainda não usado nesta sessão (veio de `--invite`).
    invite: Option<String>,
    /// O que está digitado no campo de convite da tela de espera, e o aviso embaixo dele.
    invite_text: String,
    invite_note: String,
    /// Barra de pessoas aberta ou fechada por quem usa (sem escolha, depende da largura da janela).
    people_open: Option<bool>,
    /// Canal ou categoria que a equipe está arrastando na barra lateral.
    place_drag: Option<Drag>,
    /// Cartão de uma pessoa aberto, e o que um clique fora acabou de fechar (clicar de novo na mesma
    /// pessoa fecha o cartão dela, não reabre).
    card: Option<Card>,
    card_closed: Option<(String, Instant)>,
    /// Caixa do status personalizado.
    custom_dialog: Option<CustomDialog>,
    /// Configurações da pessoa.
    user_settings: Option<UserSettings>,
    /// Prazo do status personalizado que este app já mandou limpar (para não repetir a gravação).
    custom_cleared: f64,
    /// Escolhas guardadas neste aparelho.
    prefs: Prefs,
    /// Tela "Seu nome no Nimbo" (conta sem perfil): o que está digitado, se o campo já ganhou o
    /// cursor e quando o nome foi mandado gravar.
    first_name: String,
    first_name_focused: bool,
    naming: Option<Instant>,
    /// As boas-vindas, que aparecem uma vez, depois de a pessoa escolher o primeiro nome.
    greeting: Greeting,
    /// Atalhos globais registrados no Windows, e os toques de teste que ainda vão acontecer
    /// (`--press`).
    hotkeys: Hotkeys,
    presses: VecDeque<(Duration, Shortcut, Option<isize>)>,
    /// O atalho de transmitir foi apertado e o que pôr no ar (a janela da frente ou o jogo aberto)
    /// está sendo procurado entre as fontes, fora da thread que desenha.
    front_lookup: Option<Lookup>,
    /// A live está passando para outra janela pelo atalho: o nome dela, até o motor responder.
    switching: Option<String>,
    /// A live no ar começou pelo atalho, com a pessoa em outro programa: se ela não começar, o
    /// Nimbo vem para a frente com o motivo.
    front_live: bool,
    /// Um atalho acabou de ser gravado e a tecla dele ainda está apertada: os atalhos ficam em
    /// pausa até ela ser solta.
    hold: Option<Hold>,
    /// Avisos de live dos outros canais da categoria em que a conta está conectada.
    nearby: Nearby,
    /// Notificações do Windows do aviso de live, e o que os cliques nelas pedem.
    notifier: Notifier<Watch>,
    /// Última vez que alguém mexeu na janela (o relógio do ausente automático nos testes).
    last_input: Arc<Mutex<Instant>>,
}

/// Em que ponto estão as boas-vindas.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Greeting {
    No,
    /// A pessoa acabou de escolher o nome: aparecem assim que o perfil chegar do banco.
    AfterName,
    Open,
}

/// Sobre o que é o menu do botão direito.
#[derive(Clone, PartialEq)]
enum MenuTarget {
    /// O status da própria conta (clique na foto, no rodapé da barra lateral).
    Status,
    Person {
        channel: Option<String>,
        uid: String,
    },
    Channel(String),
    Category(String),
}

impl Nimbo {
    pub fn new(cc: &eframe::CreationContext<'_>, args: Args) -> Self {
        theme::install(&cc.egui_ctx);
        typed::start(cc.egui_ctx.clone(), args.background);
        // Num teste (`--position` ou `--press`) os atalhos nunca escutam o teclado de verdade.
        let hotkeys = Hotkeys::start(cc.egui_ctx.clone(), !args.may_take_front());
        let logo = image::load_from_memory(include_bytes!("../../../public/nimbo-icon-256.png"))
            .map(|img| img.to_rgba8())
            .map(|img| {
                egui::ColorImage::from_rgba_unmultiplied(
                    [img.width() as usize, img.height() as usize],
                    img.as_raw(),
                )
            })
            .unwrap_or_else(|_| egui::ColorImage::filled([1, 1], Color32::TRANSPARENT));
        let logo = cc
            .egui_ctx
            .load_texture("nimbo", logo, egui::TextureOptions::LINEAR);
        let (tx, rx) = channel();
        let project = if args.production {
            Project::production()
        } else {
            Project::emulator()
        };
        let videos = Videos::new(cc.wgpu_render_state.as_ref(), args.cpu_video);
        let prefs = prefs::load(project.emulator);
        // A biblioteca de janela pede ao Windows o teclado e o mouse "crus", que o app não usa. Com
        // esse pedido de pé, atalho só escutado (o F12, tecla que outro programa já pegou) não
        // faria nada com o próprio Nimbo na frente: o pedido é desfeito aqui, com a janela já
        // criada.
        crate::listen::release_raw_input();
        // Com a notificação do Windows ligada, o app se apresenta de novo ao Windows ao abrir (o
        // registro pode ter sido apagado). Nos testes, não.
        if prefs.system_alerts && !args.log_alerts {
            notify::register();
        }
        let presses = args.test_presses().into();
        // O tamanho da interface é o das configurações: o atalho de zoom do teclado fica desligado
        // para não haver dois lugares mandando nele.
        cc.egui_ctx
            .options_mut(|options| options.zoom_with_keyboard = false);
        cc.egui_ctx.set_zoom_factor(prefs.zoom as f32 / 100.0);
        let mut app = Self {
            args,
            project,
            tx,
            rx,
            account: None,
            signing_in: false,
            in_browser: false,
            logins: Arc::new(LoginManager::default()),
            error: String::new(),
            logo,
            collapsed: BTreeSet::new(),
            notice: String::new(),
            videos,
            picker: None,
            drawn: HashMap::new(),
            meter: Meter {
                at: Instant::now(),
                cpu: nimbo_media::process_cpu(),
                viewers: HashMap::new(),
                drawn: HashMap::new(),
                encoded: 0,
            },
            started: Instant::now(),
            shot_requested: false,
            auto_joined: false,
            auto_broadcast: false,
            shot_done: Arc::new(AtomicBool::new(false)),
            images: Images::new(),
            toasts: Toasts::new(),
            menu: None,
            dialog: None,
            settings: None,
            admin: None,
            fullscreen: None,
            hover: None,
            peeks: HashMap::new(),
            peeking: BTreeSet::new(),
            opened_for_test: false,
            script: None,
            invite: None,
            invite_text: String::new(),
            invite_note: String::new(),
            people_open: None,
            place_drag: None,
            card: None,
            card_closed: None,
            custom_dialog: None,
            user_settings: None,
            custom_cleared: 0.0,
            first_name: String::new(),
            first_name_focused: false,
            naming: None,
            greeting: Greeting::No,
            hotkeys,
            presses,
            front_lookup: None,
            switching: None,
            front_live: false,
            hold: None,
            nearby: Nearby::default(),
            notifier: Notifier::new(&cc.egui_ctx),
            prefs,
            last_input: Arc::new(Mutex::new(Instant::now())),
        };
        app.invite = app.args.invite.as_deref().and_then(group::invite_code);
        if app.args.invite.is_some() && app.invite.is_none() {
            eprintln!("convite inválido: {:?}", app.args.invite);
        }
        app.people_open = app.args.people;
        app.script = app.args.clicks.as_deref().and_then(Script::parse);
        if app.args.clicks.is_some() && app.script.is_none() {
            eprintln!("roteiro de cliques inválido: {:?}", app.args.clicks);
        }
        match app.args.dev_user.clone() {
            Some(name) if app.project.emulator => app.sign_in(&cc.egui_ctx, &name),
            _ => app.resume(&cc.egui_ctx),
        }
        if app.args.login && !app.signing_in {
            app.sign_in_with_browser(&cc.egui_ctx);
        }
        app
    }

    fn sign_in(&mut self, ctx: &egui::Context, dev_user: &str) {
        self.signing_in = true;
        self.error.clear();
        let (project, tx, ctx, credential) = (
            self.project.clone(),
            self.tx.clone(),
            ctx.clone(),
            auth::dev_credential(dev_user),
        );
        std::thread::spawn(move || {
            let result =
                auth::sign_in_google(&project, &credential, "").map_err(|e| Some(e.to_string()));
            let _ = tx.send(Msg::SignedIn(result));
            ctx.request_repaint();
        });
    }

    /// Ao abrir: se há sessão guardada, entra com ela sem passar pelo navegador.
    fn resume(&mut self, ctx: &egui::Context) {
        let Some(saved) = session_store::load(self.project.emulator) else {
            return;
        };
        self.signing_in = true;
        let (project, tx, ctx) = (self.project.clone(), self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            // Sessão vencida ou revogada: volta para a tela de entrada, sem mensagem de erro.
            let result = auth::resume(&project, &saved.refresh_token, &saved.email, &saved.name)
                .map_err(|_| None);
            let _ = tx.send(Msg::SignedIn(result));
            ctx.request_repaint();
        });
    }

    /// "Entrar com Google": abre o navegador do sistema na página de login do site, que devolve a
    /// credencial do Google para uma porta local deste app (o mesmo caminho do app atual).
    fn sign_in_with_browser(&mut self, ctx: &egui::Context) {
        let login = match self.logins.begin(Timing::default()) {
            Ok(login) => login,
            Err(e) => {
                self.error = format!("Não foi possível iniciar o login: {e}");
                return;
            }
        };
        let site = site_of(&self.args, &self.project);
        let url = login::login_url(&site, login.port, &login.state);
        // O link leva só a porta e o código de uso único; a credencial nunca passa por aqui.
        if std::env::var_os("NIMBO_LOGIN_PRINT").is_some() {
            println!("{}", json!({ "login": url }));
        } else if let Err(e) = open::that_detached(&url) {
            self.error = format!("Não foi possível abrir o navegador: {e}");
            return;
        }
        self.signing_in = true;
        self.in_browser = true;
        self.error.clear();
        let (project, tx, ctx) = (self.project.clone(), self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let result = match login.wait() {
                Outcome::SignedIn(credentials) => {
                    auth::sign_in_google(&project, &credentials.id_token, &credentials.access_token)
                        .map_err(|e| Some(e.to_string()))
                }
                Outcome::MissingCredential => Err(Some(login::MISSING_CREDENTIAL.to_owned())),
                Outcome::Cancelled => Err(None),
                Outcome::Expired => Err(Some(login::EXPIRED.to_owned())),
            };
            let _ = tx.send(Msg::SignedIn(result));
            ctx.request_repaint();
        });
    }

    fn signed_in(&mut self, ctx: &egui::Context, session: Session) {
        let db = Db::connect(&self.project);
        db.set_token(Some(session.id_token.clone()));
        let (tx, repaint) = (self.tx.clone(), ctx.clone());
        db.on_status(move |status| {
            if let Status::Connected(online) = status {
                let _ = tx.send(Msg::Online(*online));
                repaint.request_repaint();
            }
        });
        let (tx, repaint) = (self.tx.clone(), ctx.clone());
        db.listen(
            &format!("community/approved/{}", session.uid),
            move |event| {
                let _ = tx.send(Msg::Approved(
                    matches!(event, Event::Value(value) if value.as_bool() == Some(true)),
                ));
                repaint.request_repaint();
            },
        );
        // Conta banida: a própria conta consegue ler a marca dela, para mostrar a tela certa.
        let (tx, repaint) = (self.tx.clone(), ctx.clone());
        db.listen(&format!("community/banned/{}", session.uid), move |event| {
            let _ = tx.send(Msg::Banned(
                matches!(event, Event::Value(value) if !value.is_null()),
            ));
            repaint.request_repaint();
        });
        // Renova o token antes de vencer (ele dura uma hora) e entrega o novo à conexão.
        let stop = Arc::new(AtomicBool::new(false));
        let (project, tx, repaint, renew_db, renew_stop, mut current) = (
            self.project.clone(),
            self.tx.clone(),
            ctx.clone(),
            db.clone(),
            stop.clone(),
            session.clone(),
        );
        std::thread::spawn(move || {
            while !renew_stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_secs(5));
                if !current.needs_refresh() {
                    continue;
                }
                if let Ok(renewed) = auth::refresh(&project, &current) {
                    current = renewed.clone();
                    renew_db.set_token(Some(renewed.id_token.clone()));
                    let _ = tx.send(Msg::Renewed(renewed));
                    repaint.request_repaint();
                }
            }
        });
        self.account = Some(Account {
            session,
            db,
            approved: None,
            requested: false,
            invited: false,
            banned: false,
            online: false,
            presence: None,
            auto_idle: None,
            community: None,
            room: None,
            lives: None,
            joining: None,
            watch_on_join: None,
            stop,
        });
    }

    fn drain(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::SignedIn(result) => {
                    self.signing_in = false;
                    let from_browser = std::mem::take(&mut self.in_browser);
                    match result {
                        Ok(session) => {
                            self.remember(&session);
                            self.signed_in(ctx, session);
                            // Volta para a frente só de quem entrou pelo navegador: a pessoa estava
                            // lá. Retomar a sessão guardada ou entrar com a conta de teste não pede
                            // a frente (ver `take_front`).
                            if from_browser {
                                self.take_front(ctx);
                            }
                        }
                        Err(error) => self.error = error.unwrap_or_default(),
                    }
                }
                Msg::Renewed(session) => {
                    self.remember(&session);
                    if let Some(account) = &mut self.account {
                        account.session = session;
                    }
                }
                Msg::Online(online) => {
                    if let Some(account) = &mut self.account {
                        account.online = online;
                    }
                }
                Msg::Banned(banned) => {
                    if let Some(account) = &mut self.account {
                        // Desbanida com o app aberto: o pedido que o banco recusou pode ser feito agora.
                        if account.banned
                            && !banned
                            && account.approved == Some(false)
                            && !account.session.email.is_empty()
                        {
                            Self::ask_access(&self.tx, ctx, account, None, false);
                        }
                        account.banned = banned;
                    }
                }
                Msg::Requested { role, typed } => {
                    if let Some(account) = &mut self.account {
                        if !role.is_empty() {
                            account.invited = true;
                            self.invite_text.clear();
                            self.invite_note.clear();
                        } else if typed {
                            self.invite_note =
                                "Este convite não vale mais, ou não está disponível para esta conta."
                                    .to_owned();
                        }
                    }
                }
                Msg::Done(done) => {
                    match done.result {
                        Ok(message) if !message.is_empty() => {
                            let tone = if done.info { Tone::Info } else { Tone::Success };
                            self.toasts.show_text(message, tone)
                        }
                        Ok(_) => {}
                        Err(error) => self.toasts.show_text(error, Tone::Error),
                    }
                    if let (Some(id), Some(admin)) = (done.created_role, self.admin.as_mut()) {
                        admin.select_role(&id);
                    }
                }
                Msg::Peek(channel, uid, previews) => {
                    self.peeking.remove(&(channel.clone(), uid.clone()));
                    self.peeks
                        .insert((channel, uid), (Instant::now(), previews));
                }
                Msg::Joined(channel, result) => {
                    let Some(account) = &mut self.account else {
                        continue;
                    };
                    if account.joining.as_deref() != Some(channel.as_str()) {
                        // A pessoa já pediu outra coisa: esta entrada não vale mais.
                        if let Ok(room) = result {
                            std::thread::spawn(move || room.leave());
                        }
                        continue;
                    }
                    account.joining = None;
                    match result {
                        Ok(room) => {
                            let room = Arc::new(room);
                            let volume = if self.args.mute { 0.0 } else { 1.0 };
                            let watch = account.watch_on_join.take();
                            let mut lives =
                                Lives::new(room.clone(), &account.session.uid, volume, watch, ctx);
                            if self.args.no_auto_open {
                                lives.auto_open = None;
                            }
                            account.lives = Some(lives);
                            account.room = Some(room);
                            self.notice.clear();
                        }
                        Err(error) => {
                            self.notice = format!("Não deu para entrar no canal: {error}")
                        }
                    }
                }
                Msg::Approved(approved) => {
                    let Some(account) = &mut self.account else {
                        continue;
                    };
                    account.approved = Some(approved);
                    if approved {
                        if account.community.is_none() {
                            let repaint = ctx.clone();
                            account.community = Some(Community::start(
                                &account.db,
                                &account.session.uid,
                                move || repaint.request_repaint(),
                            ));
                        }
                    } else {
                        account.community = None;
                        account.lives = None;
                        account.room = None;
                        // Perdeu o acesso com o app aberto: a marca de online sai na hora.
                        if let Some(presence) = account.presence.take() {
                            std::thread::spawn(move || presence.stop());
                        }
                        // Como no site: registra o pedido de acesso uma vez. Com o convite, ele vai
                        // também para a fila de quem cuida do grupo.
                        if !account.requested && !account.session.email.is_empty() {
                            account.requested = true;
                            Self::ask_access(&self.tx, ctx, account, self.invite.take(), false);
                        }
                    }
                }
            }
        }
    }

    /// Marca de online na comunidade. Só conta aprovada marca (as regras recusam as outras), e só
    /// depois de o banco dizer o status que ela escolheu: quem está invisível não grava sessão
    /// nenhuma, nem por um instante ao abrir. Ficar invisível com o app aberto tira a marca e desfaz
    /// o que estava combinado para a queda da conexão (igual a fechar o Nimbo).
    fn sync_presence(&mut self) {
        let Some(account) = &mut self.account else {
            return;
        };
        let status = account.community.as_ref().and_then(Community::own_status);
        let shown =
            account.approved == Some(true) && status.is_some_and(PersonStatus::shows_presence);
        if shown && account.presence.is_none() {
            account.presence = Some(Presence::start(&account.db, &account.session.uid));
        } else if !shown && let Some(presence) = account.presence.take() {
            std::thread::spawn(move || presence.stop());
        }
        // Ausente automático: só para quem está "online". Quem escolheu ausente, não perturbe ou
        // invisível não é tocado (a marca é a da escolha).
        if account.approved != Some(true) || status != Some(PersonStatus::Online) {
            account.auto_idle = None;
            return;
        }
        let auto = account.auto_idle.get_or_insert_with(|| {
            let (db, uid) = (&account.db, &account.session.uid);
            let after = Duration::from_secs(self.args.idle_after.unwrap_or(IDLE_MINUTES * 60));
            if self.args.idle_window {
                let last = Arc::clone(&self.last_input);
                AutoIdle::start(db, uid, after, move || {
                    last.lock().expect("última entrada").elapsed()
                })
            } else {
                AutoIdle::start(db, uid, after, crate::idle::system_idle)
            }
        });
        // Transmitindo, ninguém fica ausente (a pessoa está jogando, com o Nimbo atrás do jogo).
        let broadcasting = account
            .lives
            .as_ref()
            .is_some_and(|lives| lives.broadcasting.is_some());
        auto.set(self.prefs.auto_idle, broadcasting);
    }

    /// Pede a entrada, fora da thread que desenha. Com convite, o pedido vai também para a fila do
    /// grupo, na mesma gravação; sem convite, um pedido que já existe fica como está. `typed`: o
    /// convite foi colado na tela de espera (se não valer, nada é gravado: o pedido comum já existe).
    fn ask_access(
        tx: &Sender<Msg>,
        ctx: &egui::Context,
        account: &Account,
        invite: Option<String>,
        typed: bool,
    ) {
        let (db, uid, email, name, tx, repaint) = (
            account.db.clone(),
            account.session.uid.clone(),
            account.session.email.clone(),
            account.session.name.clone(),
            tx.clone(),
            ctx.clone(),
        );
        std::thread::spawn(move || {
            let invite = invite.unwrap_or_default();
            let role = group::request_access_with(&db, &uid, &email, &name, &invite, !typed)
                .unwrap_or_default();
            let _ = tx.send(Msg::Requested { role, typed });
            repaint.request_repaint();
        });
    }

    /// Entra num canal (saindo do atual, se houver); `watch` é a pessoa cuja live abrir ao entrar.
    /// A conversa com o servidor fica fora da thread que desenha; o resultado volta como Msg::Joined.
    fn join(&mut self, ctx: &egui::Context, channel: String, watch: Option<String>) {
        let Some(account) = &mut self.account else {
            return;
        };
        if let Some(room) = account.room.as_ref().filter(|room| room.id() == channel) {
            // Já está no canal: clicar em quem está ao vivo só abre a live dela no palco.
            if let (Some(member), Some(lives)) = (watch, account.lives.as_mut()) {
                let keys = Lives::keys_of(&room.snapshot(), &account.session.uid, Some(&member));
                lives.open(keys);
            }
            return;
        }
        if account.joining.is_some() {
            return;
        }
        account.joining = Some(channel.clone());
        account.watch_on_join = watch;
        // As lives do canal anterior param antes de sair dele.
        account.lives = None;
        let previous = account.room.take();
        let (db, uid, tx, repaint) = (
            account.db.clone(),
            account.session.uid.clone(),
            self.tx.clone(),
            ctx.clone(),
        );
        std::thread::spawn(move || {
            if let Some(room) = previous {
                room.leave();
            }
            let notify = repaint.clone();
            let result = Room::join(&db, &uid, &channel, APP_LABEL, move || {
                notify.request_repaint()
            });
            let _ = tx.send(Msg::Joined(channel, result.map_err(|e| e.to_string())));
            repaint.request_repaint();
        });
    }

    /// Faz uma gravação fora da thread que desenha; o resultado vira um aviso.
    fn run(&self, ctx: &egui::Context, op: Op) {
        let Some(account) = &self.account else { return };
        let (db, uid, tx, repaint) = (
            account.db.clone(),
            account.session.uid.clone(),
            self.tx.clone(),
            ctx.clone(),
        );
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Done(op.run(&db, &uid)));
            repaint.request_repaint();
        });
    }

    fn set_fullscreen(&mut self, ctx: &egui::Context, key: Option<String>) {
        if self.fullscreen.is_some() != key.is_some() && !self.args.windowed_fullscreen {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(key.is_some()));
        }
        self.fullscreen = key;
    }

    fn leave(&mut self) {
        let Some(account) = &mut self.account else {
            return;
        };
        account.joining = None;
        account.lives = None;
        if let Some(room) = account.room.take() {
            std::thread::spawn(move || room.leave());
        }
    }

    /// Guarda a sessão para a próxima abertura. Contas de teste (`--dev-user`) não são guardadas.
    fn remember(&self, session: &Session) {
        if self.args.dev_user.is_none() {
            let saved = session_store::Saved {
                refresh_token: session.refresh_token.clone(),
                email: session.email.clone(),
                name: session.name.clone(),
            };
            session_store::save(self.project.emulator, &saved);
        }
    }

    fn act(&mut self, ctx: &egui::Context, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::ToggleCategory(id) => {
                    if !self.collapsed.remove(&id) {
                        self.collapsed.insert(id);
                    }
                }
                Action::SignOut => {
                    self.account = None;
                    self.first_name.clear();
                    self.first_name_focused = false;
                    self.naming = None;
                    self.greeting = Greeting::No;
                    session_store::clear(self.project.emulator);
                }
                Action::Join(channel) => self.join(ctx, channel, None),
                Action::Watch(channel, member) => self.join(ctx, channel, Some(member)),
                Action::Leave => self.leave(),
                Action::ToggleLive(key) => {
                    if let Some(lives) = self
                        .account
                        .as_mut()
                        .and_then(|account| account.lives.as_mut())
                    {
                        match lives.visible.iter().position(|open| *open == key) {
                            Some(index) => drop(lives.visible.remove(index)),
                            None => lives.visible.push(key),
                        }
                    }
                }
                Action::OpenLive(key) => {
                    if let Some(lives) = self
                        .account
                        .as_mut()
                        .and_then(|account| account.lives.as_mut())
                    {
                        lives.open(vec![key]);
                    }
                }
                Action::Fullscreen(key) => {
                    let next = if self.fullscreen.as_deref() == Some(key.as_str()) {
                        None
                    } else {
                        Some(key)
                    };
                    self.set_fullscreen(ctx, next);
                }
                Action::PersonMenu { channel, uid, at } => {
                    self.card = None;
                    self.menu = Some((MenuTarget::Person { channel, uid }, Place::new(at)))
                }
                Action::PersonCard { uid, anchor } => {
                    // Clicar de novo em quem já está com o cartão aberto fecha (o clique fora que
                    // fechou o cartão chega antes deste).
                    let again = self.card.as_ref().is_some_and(|card| card.uid == uid)
                        || self.card_closed.take().is_some_and(|(closed, at)| {
                            closed == uid && at.elapsed() < Duration::from_millis(400)
                        });
                    self.menu = None;
                    self.card = (!again).then(|| Card::new(uid, anchor));
                }
                Action::CustomStatus => {
                    let current = self.snapshot().and_then(|data| self.own_custom(&data));
                    self.custom_dialog = Some(CustomDialog::open(current.as_ref()));
                }
                Action::StatusMenu { at } => {
                    self.menu = Some((MenuTarget::Status, Place::above(at)))
                }
                Action::ChannelMenu { id, at } => {
                    self.menu = Some((MenuTarget::Channel(id), Place::new(at)))
                }
                Action::CategoryMenu { id, at } => {
                    self.menu = Some((MenuTarget::Category(id), Place::new(at)))
                }
                Action::Settings { category, id, tab } => {
                    let data = self
                        .account
                        .as_ref()
                        .and_then(|account| account.community.as_ref())
                        .map(Community::snapshot);
                    if let Some(data) = data.filter(|data| data.level.is_staff()) {
                        self.settings = Settings::open(&data, category, &id, tab);
                    }
                }
                Action::CreateChannel(category) => {
                    self.dialog = Some(Dialog::prompt(
                        "Novo canal",
                        "Nome do canal",
                        "Criar",
                        name_error,
                        Then::CreateChannel(category),
                    ));
                }
                Action::CreateCategory => {
                    let data = self
                        .account
                        .as_ref()
                        .and_then(|account| account.community.as_ref())
                        .map(Community::snapshot)
                        .unwrap_or_default();
                    // Quem não é o proprietário cria a categoria já dentro de um grupo de que cuida
                    // (as regras do banco não deixam criar de outro jeito).
                    let group = data
                        .managed_roles()
                        .first()
                        .map(|(_, def, _)| def.name.clone());
                    let mut dialog = Dialog::prompt(
                        "Nova categoria",
                        "Nome da categoria",
                        "Criar",
                        name_error,
                        Then::CreateCategory,
                    );
                    if let Some(group) = group.filter(|_| !data.owner) {
                        dialog = dialog.with_message(&format!(
                            "Só as pessoas de {group} vão ver esta categoria."
                        ));
                    }
                    self.dialog = Some(dialog);
                }
                Action::Run(op) => self.run(ctx, op),
                Action::Ask(dialog) => self.dialog = Some(*dialog),
                Action::OpenAdmin => {
                    let data = self
                        .account
                        .as_ref()
                        .and_then(|account| account.community.as_ref())
                        .map(Community::snapshot);
                    // A equipe, e quem cuida de um grupo (que só vê o painel do grupo dela).
                    if let Some(data) = data
                        .filter(|data| data.level.is_staff() || !data.managed_roles().is_empty())
                    {
                        self.admin = Some(Admin::new(&data));
                    }
                }
                Action::TogglePeople => {
                    let open = self
                        .people_open
                        .unwrap_or(ctx.content_rect().width() >= PEOPLE_FROM_WIDTH);
                    self.people_open = Some(!open);
                }
                Action::AutoIdle(on) => {
                    self.prefs.auto_idle = on;
                    prefs::save(self.project.emulator, &self.prefs);
                }
                Action::Bell { uid, on } => {
                    if let Some(account) = &self.account {
                        self.prefs.set_bell(&account.session.uid, &uid, on);
                        prefs::save(self.project.emulator, &self.prefs);
                    }
                }
                Action::UseInvite => {
                    self.dialog = Some(
                        Dialog::prompt(
                            "Usar convite",
                            "Link ou código do convite",
                            "Pedir entrada",
                            invite_error,
                            Then::UseInvite,
                        )
                        .with_message(
                            "Cole o convite que você recebeu. O pedido vai para quem cuida do grupo, e você entra quando aprovarem.",
                        )
                        .with_value("", 200),
                    );
                }
                Action::Copy { text, message } => {
                    ctx.copy_text(text);
                    self.toasts.show_text(message, Tone::Success);
                }
                Action::CloseAdmin => self.admin = None,
                Action::RetryLive(uid) => {
                    if let Some(lives) = self
                        .account
                        .as_mut()
                        .and_then(|account| account.lives.as_mut())
                    {
                        lives.watching.reset(Some(&uid));
                    }
                }
                Action::PickSource => {
                    let in_room = self
                        .account
                        .as_ref()
                        .is_some_and(|account| account.room.is_some());
                    if in_room && self.picker.is_none() {
                        let only = self.args.test_windows();
                        self.picker = Some(Picker::open(ctx, self.prefs.audio, only));
                    }
                }
                Action::StopBroadcast => {
                    if let Some(lives) = self
                        .account
                        .as_mut()
                        .and_then(|account| account.lives.as_mut())
                    {
                        lives.broadcasting = None;
                    }
                }
                Action::EditProfile => {
                    if let Some(data) = self.snapshot().filter(|data| data.loaded) {
                        self.user_settings =
                            Some(UserSettings::open(&data, user_settings::Tab::Profile));
                    }
                }
            }
        }
    }

    /// Diz à leitura de teclas da janela (`typed.rs`) o que ela lê agora: tudo enquanto a pessoa
    /// grava um atalho, a tecla recém-gravada até ser solta, nada no resto do tempo. Chamado no
    /// começo do quadro e logo depois da tela de atalhos: a tecla seguinte ao clique em "Definir
    /// atalho" já tem de ser do atalho.
    fn watch_keys(&self) {
        let recording = self
            .user_settings
            .as_ref()
            .is_some_and(UserSettings::recording);
        typed::watch(match self.hold {
            _ if recording => typed::Watch::All,
            Some(hold) => typed::Watch::One(hold.key()),
            None => typed::Watch::Nothing,
        });
    }

    /// Atalhos globais: valem enquanto há conta dentro e ficam em pausa enquanto a pessoa grava um
    /// (sem a pausa, o atalho antigo dispararia a ação em vez de ser lido) e até a tecla do atalho
    /// recém-gravado ser solta (sem isso, o novo dispararia pela repetição do teclado). Devolve o
    /// que os atalhos apertados pedem.
    fn sync_hotkeys(&mut self, ctx: &egui::Context) -> Vec<Action> {
        let inside = self
            .account
            .as_ref()
            .is_some_and(|account| account.approved == Some(true));
        let recording = self
            .user_settings
            .as_ref()
            .is_some_and(UserSettings::recording);
        if let Some(hold) = self.hold {
            let now = Instant::now();
            // Até ser solta, a tecla gravada só chega aqui (`typed::Watch::One`), não à janela.
            let released = typed::take()
                .iter()
                .any(|typed| typed.key == hold.key() && !typed.down);
            let focused = ctx.input(|input| input.focused);
            if hold.over(released, focused, now) {
                self.hold = None;
                self.report_pause(false);
            } else {
                // O teto vale mesmo sem tecla nenhuma chegar.
                ctx.request_repaint_after(hold.left(now).min(Duration::from_millis(250)));
            }
        }
        self.watch_keys();
        let paused = recording || self.hold.is_some();
        if inside && !paused {
            self.hotkeys.set(&self.prefs.shortcuts);
        } else {
            self.hotkeys.set(&BTreeMap::new());
        }
        // Toques de teste: entram pela mesma thread que recebe os do Windows.
        while let Some((at, action, front)) = self.presses.front().copied() {
            if self.started.elapsed() < at {
                ctx.request_repaint_after(at - self.started.elapsed());
                break;
            }
            self.presses.pop_front();
            self.hotkeys
                .press_for_test(action, front.or(self.args.front).unwrap_or(0));
        }
        let mut actions = Vec::new();
        while let Some(press) = self.hotkeys.pressed() {
            // Em pausa as teclas já foram soltas no Windows; um toque que ainda estava a caminho
            // não vale.
            if paused {
                self.report_shortcut(press.action, "nada: os atalhos estão em pausa", false);
                continue;
            }
            self.shortcut(ctx, press, &mut actions);
        }
        self.sync_front(ctx, &mut actions);
        actions
    }

    /// Traz a janela do Nimbo para a frente. Nos testes só diz que traria (ver `take_front`).
    fn come_forward(&self, ctx: &egui::Context) {
        if self.args.may_take_front() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        }
        self.take_front(ctx);
    }

    /// Pede a frente para a janela do Nimbo. No Windows a biblioteca de janela faz isso apertando
    /// ALT por software e chamando `SetForegroundWindow`; num teste isso mexeria no teclado e
    /// tiraria o foco de quem usa o computador, então ali o pedido não é feito.
    fn take_front(&self, ctx: &egui::Context) {
        if self.args.may_take_front() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }

    /// A pausa dos atalhos depois de gravar um, para os testes (`--press`) lerem.
    fn report_pause(&self, on: bool) {
        if self.args.press.is_some() {
            let state = if on {
                "em pausa até soltar a tecla gravada"
            } else {
                "valendo de novo"
            };
            let at = self.started.elapsed().as_millis() as u64;
            println!("{}", json!({ "atalhos": state, "aos_ms": at }));
        }
    }

    /// O que um atalho fez, para os testes (`--press`) lerem.
    fn report_shortcut(&self, action: Shortcut, done: &str, forward: bool) {
        if self.args.press.is_some() {
            println!(
                "{}",
                json!({ "atalho": action.key(), "fez": done, "janela_para_a_frente": forward })
            );
        }
    }

    /// O atalho de transmitir, depois de procurado o que pôr no ar: a live começa pela janela da
    /// frente, sem tirar a pessoa de onde está, ou, sem janela para transmitir na frente (o próprio
    /// Nimbo ou a área de trabalho), pelo jogo aberto. Sem nenhum dos dois, o Nimbo vem para a
    /// frente e abre a escolha, dizendo o motivo: a tela inteira nunca vai ao ar sem a pessoa
    /// escolher. Se a live não começa, o Nimbo vem para a frente com o motivo.
    fn sync_front(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let found = self
            .front_lookup
            .as_ref()
            .and_then(|lookup| match lookup.found.try_recv() {
                Ok(found) => Some((found, lookup.own, lookup.switch)),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => {
                    Some((Front::Pick { games: 0 }, lookup.own, lookup.switch))
                }
            });
        if let Some((found, _, true)) = found {
            self.front_lookup = None;
            self.switch_or_stop(found, actions);
        } else if let Some((found, own, false)) = found {
            self.front_lookup = None;
            let ready = self.account.as_mut().and_then(|account| {
                let room = account.room.clone()?;
                let lives = account.lives.as_mut()?;
                // Saiu do canal, ou a live começou por outro caminho enquanto a lista era lida.
                lives
                    .broadcasting
                    .is_none()
                    .then_some((room, lives, account.session.uid.clone()))
            });
            match (found, ready) {
                (
                    Front::Live {
                        title,
                        mut capture,
                        open_game,
                    },
                    Some((room, lives, uid)),
                ) => {
                    // A qualidade e o som são os escolhidos em Configurações > Transmissão.
                    capture.quality = self.prefs.quality();
                    capture.audio = self.prefs.sound(capture.audio);
                    Self::start_broadcast(lives, &room, &uid, capture, ctx);
                    self.front_live = true;
                    let title: String = title.chars().take(60).collect();
                    self.toasts
                        .show_text(format!("Transmitindo {title}"), Tone::Success);
                    let done = if open_game {
                        "começou pelo jogo aberto"
                    } else {
                        "começou pela janela da frente"
                    };
                    self.report_shortcut(Shortcut::Screen, done, false);
                }
                (Front::Pick { games }, Some(_)) => {
                    actions.push(Action::PickSource);
                    self.come_forward(ctx);
                    // Quem aperta o atalho espera a live, não uma lista: o motivo vai junto.
                    let why = shortcuts::why_picker(own, games);
                    self.toasts.show_text(why.to_owned(), Tone::Info);
                    self.report_shortcut(
                        Shortcut::Screen,
                        &format!("abriu o seletor: {why}"),
                        true,
                    );
                }
                (_, None) => {}
            }
        }
        if self.front_live {
            let live = self
                .account
                .as_ref()
                .and_then(|account| account.lives.as_ref())
                .and_then(|lives| lives.broadcasting.as_ref());
            match live.map(|live| (live.state(), live.error())) {
                // Com a janela atrás de outro programa nada na tela muda: sem pedir, não haveria
                // um quadro para ver como a live começou.
                Some((BroadcastState::Starting, _)) => {
                    ctx.request_repaint_after(Duration::from_millis(200));
                }
                Some((BroadcastState::Failed, reason)) => {
                    // A pessoa está em outro programa: o Nimbo vem mostrar o motivo.
                    self.front_live = false;
                    let text = if reason.is_empty() {
                        "A transmissão não começou.".to_owned()
                    } else {
                        format!("A transmissão não começou: {reason}")
                    };
                    self.toasts.show_text(text, Tone::Error);
                    self.come_forward(ctx);
                    self.report_shortcut(Shortcut::Screen, "a transmissão não começou", true);
                }
                _ => self.front_live = false,
            }
        }
        self.sync_switch(ctx);
    }

    /// O atalho de transmitir, com a live no ar e a pessoa em outro programa, depois de procurada
    /// a janela em que ela está: se é outra que não a transmitida, a live passa para ela, sem
    /// encerrar (`switchesTo` do site); senão o atalho encerra, como sempre.
    fn switch_or_stop(&mut self, found: Front, actions: &mut Vec<Action>) {
        let live = self
            .account
            .as_ref()
            .and_then(|account| account.lives.as_ref())
            .and_then(|lives| lives.broadcasting.as_ref());
        // A live acabou enquanto a lista de janelas era lida: nada a fazer.
        let Some(live) = live else { return };
        match found {
            Front::Live {
                title, mut capture, ..
            } if switches_to(&live.on_air(), &capture) => {
                // A qualidade e o som são os escolhidos em Configurações > Transmissão.
                capture.quality = self.prefs.quality();
                capture.audio = self.prefs.sound(capture.audio);
                live.switch(capture);
                self.switching = Some(title.chars().take(60).collect());
                self.report_shortcut(Shortcut::Screen, "pediu a troca de fonte", false);
            }
            _ => {
                actions.push(Action::StopBroadcast);
                self.report_shortcut(Shortcut::Screen, "encerrou a transmissão", false);
            }
        }
    }

    /// A troca de fonte pedida pelo atalho, quando o motor responde: o aviso de que a live passou
    /// para a outra janela ou, se não deu (a live segue na fonte de antes), o Nimbo vem para a
    /// frente com o motivo, porque a pessoa está em outro programa.
    fn sync_switch(&mut self, ctx: &egui::Context) {
        let Some(title) = self.switching.clone() else {
            return;
        };
        let live = self
            .account
            .as_ref()
            .and_then(|account| account.lives.as_ref())
            .and_then(|lives| lives.broadcasting.as_ref());
        match live.map(Broadcasting::take_switch) {
            // Com a janela atrás de outro programa nada na tela muda: sem pedir, não haveria um
            // quadro para ver como a troca acabou.
            Some(None) => ctx.request_repaint_after(Duration::from_millis(200)),
            Some(Some(Ok(()))) => {
                self.switching = None;
                self.toasts
                    .show_text(format!("Transmitindo {title}"), Tone::Success);
                self.report_shortcut(
                    Shortcut::Screen,
                    "passou a live para a janela da frente",
                    false,
                );
            }
            Some(Some(Err(reason))) => {
                self.switching = None;
                self.toasts.show_text(reason, Tone::Error);
                self.come_forward(ctx);
                self.report_shortcut(
                    Shortcut::Screen,
                    "a troca não deu: a live segue na fonte de antes",
                    true,
                );
            }
            // A live acabou no meio da troca.
            None => self.switching = None,
        }
    }

    /// Um atalho global foi apertado, talvez com o Nimbo atrás de um jogo. Nada tira a pessoa do
    /// jogo: a live começa pela janela em que ela está ou, com o próprio Nimbo na frente, pelo jogo
    /// aberto. O Nimbo só vem para a frente quando precisa de uma escolha (não há janela nem jogo
    /// para transmitir) ou de explicação.
    fn shortcut(&mut self, ctx: &egui::Context, press: Press, actions: &mut Vec<Action>) {
        let action = press.action;
        let account = self.account.as_ref();
        let in_room = account.is_some_and(|account| account.room.is_some());
        // O que está no ar, se há live.
        let on_air = account
            .and_then(|account| account.lives.as_ref())
            .and_then(|lives| lives.broadcasting.as_ref())
            .map(Broadcasting::on_air);
        let mut forward = false;
        // Procura o que pôr no ar (a janela em que a pessoa está, ou o jogo aberto). Levanta a
        // lista de janelas: fora da thread que desenha.
        let lookup = |switch: bool| {
            let (front, only) = (press.front(), self.args.test_windows());
            let (send, found) = channel();
            let repaint = ctx.clone();
            std::thread::spawn(move || {
                let _ = send.send(picker::front_capture(front, only.as_deref()));
                repaint.request_repaint();
            });
            Lookup {
                found,
                own: press.own(),
                switch,
            }
        };
        let done = match action {
            Shortcut::Show => {
                forward = true;
                "janela"
            }
            _ if !in_room => {
                forward = true;
                self.toasts.show_text(
                    "Entre em um canal para usar este atalho.".to_owned(),
                    Tone::Info,
                );
                "fora de um canal"
            }
            Shortcut::Leave => {
                actions.push(Action::Leave);
                "saiu do canal"
            }
            // Apertado de novo enquanto a janela da frente é procurada ou a live troca de fonte:
            // uma vez só.
            Shortcut::Screen if self.front_lookup.is_some() || self.switching.is_some() => {
                "já estava cuidando do toque anterior"
            }
            // Live no ar. No próprio Nimbo, com uma tela inteira no ar (o que está na frente já
            // aparece) ou com uma live que não veio da escolha, o atalho encerra, como sempre.
            Shortcut::Screen
                if on_air.as_ref().is_some_and(|on_air| {
                    press.own() || on_air.id.is_empty() || on_air.id.starts_with("screen:")
                }) =>
            {
                actions.push(Action::StopBroadcast);
                "encerrou a transmissão"
            }
            // Live no ar e a pessoa em outro programa: se a janela em que ela está é outra que não
            // a transmitida, a live passa para ela; se é a mesma, encerra (`switch_or_stop`).
            Shortcut::Screen if on_air.is_some() => {
                self.front_lookup = Some(lookup(true));
                "procurou para onde passar a live"
            }
            // Apertado de novo com o seletor aberto: uma vez só.
            Shortcut::Screen if self.picker.is_some() => "já estava começando",
            // A live começa pela janela em que a pessoa está ou, sem janela para transmitir na
            // frente, pelo jogo aberto.
            Shortcut::Screen => {
                self.front_lookup = Some(lookup(false));
                "procurou o que transmitir"
            }
        };
        if forward {
            self.come_forward(ctx);
        }
        self.report_shortcut(action, done, forward);
    }

    /// Avisos de live: a que começou no próprio canal ("Assistir" abre no palco) e as dos outros
    /// canais da categoria em que a conta está conectada ("Assistir" leva para o canal). Anda também
    /// com a janela minimizada, que é quando a notificação do Windows serve. O sino desligado de uma
    /// pessoa tira os avisos dela, também no próprio canal.
    fn sync_alerts(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        // Clique numa notificação do Windows: o Nimbo vem para a frente e faz o mesmo que "Assistir".
        while let Some(watch) = self.notifier.clicked() {
            self.come_forward(ctx);
            actions.push(watch.action());
        }
        let Some(account) = self.account.as_mut() else {
            self.nearby.leave();
            return;
        };
        let Some(room) = account.room.clone() else {
            // Fora de um canal não há aviso; ao entrar, o que já estava no ar não é novidade.
            self.nearby.leave();
            return;
        };
        let me = account.session.uid.clone();
        let data = account
            .community
            .as_ref()
            .map(Community::snapshot)
            .unwrap_or_default();
        let muted = self.prefs.muted.get(&me).cloned().unwrap_or_default();
        // Cada aviso: o texto, a live ("uid:tipo") e o que o "Assistir" faz.
        let mut told: Vec<(String, String, Watch)> = Vec::new();
        if let Some(lives) = account.lives.as_mut() {
            for key in lives.fresh_lives(&room.snapshot(), &me) {
                let (uid, kind) = parse_key(&key);
                if muted.contains(uid) {
                    continue;
                }
                let name = data
                    .profiles
                    .get(uid)
                    .map_or("Participante", String::as_str);
                told.push((
                    alerts::text(name, kind, None),
                    key.clone(),
                    Watch::Stage(key.clone()),
                ));
            }
        }
        let choices = Choices {
            enabled: self.prefs.live_alerts,
            muted: &muted,
        };
        let now = account.db.server_now_ms();
        for alert in self.nearby.check(&data, Some(room.id()), &choices, now) {
            told.push((
                alert.text,
                live_key(&alert.uid, alert.kind),
                Watch::Channel {
                    channel: alert.channel,
                    uid: alert.uid,
                },
            ));
        }
        if told.is_empty() {
            return;
        }
        // A notificação do Windows só vai com o Nimbo minimizado ou atrás de outro programa (na
        // frente, o aviso da tela basta) e nunca em não perturbe.
        let quiet = data.own_status == Some(PersonStatus::Dnd);
        let away = ctx.input(|input| {
            let window = input.viewport();
            window.minimized == Some(true) || window.focused != Some(true)
        });
        let system = self.prefs.system_alerts && !quiet && away;
        for (text, key, watch) in told {
            if self.args.log_alerts {
                let opens = match &watch {
                    Watch::Stage(key) => json!({ "palco": key }),
                    Watch::Channel { channel, uid } => json!({ "canal": channel, "pessoa": uid }),
                };
                println!(
                    "{}",
                    json!({ "aviso": text, "assistir": opens, "notificacao": system })
                );
            } else if system {
                self.notifier.show(&text, &key, watch.clone());
            }
            self.toasts.with_action(text, "Assistir", watch);
        }
        ctx.request_repaint();
    }

    /// O retrato da comunidade, quando a conta já está nela.
    fn snapshot(&self) -> Option<Snapshot> {
        self.account
            .as_ref()
            .and_then(|account| account.community.as_ref())
            .map(Community::snapshot)
    }

    /// Hora do servidor (0 sem conta).
    fn now_ms(&self) -> i64 {
        self.account
            .as_ref()
            .map_or(0, |account| account.db.server_now_ms())
    }

    /// O status personalizado da própria conta, se está em vigor.
    fn own_custom(&self, data: &Snapshot) -> Option<CustomStatus> {
        let now = self.now_ms() as f64;
        data.cards
            .get(&data.uid)
            .and_then(|card| card.custom.clone())
            .filter(|custom| custom.active(now))
    }

    /// Começa a transmitir no canal atual e abre a própria live no palco.
    fn start_broadcast(
        lives: &mut Lives,
        room: &Arc<Room>,
        uid: &str,
        capture: Capture,
        ctx: &egui::Context,
    ) {
        lives.broadcasting = Some(Broadcasting::start(room.clone(), capture, ctx));
        lives.open(vec![live_key(uid, "screen")]);
    }

    /// Tela principal de uma conta aprovada: barra lateral e, à direita, a tela inicial ou o palco
    /// do canal. Devolve se já está tudo carregado (para a foto de teste).
    fn main_screen(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) -> bool {
        let ctx = ui.ctx().clone();
        let Self {
            account,
            args,
            videos,
            drawn,
            collapsed,
            logo,
            notice,
            auto_joined,
            auto_broadcast,
            meter,
            images,
            toasts,
            admin,
            fullscreen,
            hover,
            project,
            invite,
            people_open,
            place_drag,
            custom_cleared,
            prefs,
            first_name,
            first_name_focused,
            naming,
            greeting,
            ..
        } = self;
        let Some(account) = account.as_mut() else {
            return false;
        };
        let data = account
            .community
            .as_ref()
            .map(Community::snapshot)
            .unwrap_or_default();
        // O prazo do status personalizado venceu: o app da própria pessoa apaga (para os outros ele
        // já deixou de aparecer sozinho).
        if let Some(until) = data
            .cards
            .get(&data.uid)
            .and_then(|card| card.custom.as_ref())
            .map(|custom| custom.until)
            .filter(|until| *until > 0.0)
        {
            let left = until - account.db.server_now_ms() as f64;
            if left > 0.0 {
                ctx.request_repaint_after(Duration::from_millis((left as u64).clamp(200, 60_000)));
            } else if *custom_cleared != until {
                *custom_cleared = until;
                actions.push(Action::Run(Op::ClearExpiredCustom));
            }
        }
        // Quem já é membro e chegou com o convite de outro grupo: o pedido vai para a fila dele.
        if data.loaded
            && let Some(code) = invite.take()
        {
            actions.push(Action::Run(Op::UseInvite {
                code,
                email: account.session.email.clone(),
                name: data
                    .chosen_name(&data.uid)
                    .unwrap_or(&account.session.name)
                    .to_owned(),
            }));
        }
        let mut ready =
            data.loaded && account.online && (args.join.is_none() || account.room.is_some());
        if data.loaded
            && account.room.is_none()
            && account.joining.is_none()
            && !*auto_joined
            && let Some(channel) = args.join.clone()
        {
            *auto_joined = true;
            actions.push(Action::Join(channel));
        }
        let room = account.room.as_ref().map(|room| room.snapshot());
        // Saiu do canal sem pedir (perdeu o acesso ou entrou em outro lugar): avisa e sai.
        let kicked = room
            .as_ref()
            .and_then(|room| room.issue.clone())
            .filter(|issue| issue.fatal);
        if let Some(issue) = &kicked {
            *notice = issue.message.clone();
            actions.push(Action::Leave);
        }
        let room = room.filter(|_| kicked.is_none());
        // A equipe mandou sair do canal ou ir para outro: quem obedece é este app. Só entra no destino
        // quem tem acesso a ele (as regras não conferem isso; quem decide é o acesso de quem é movido).
        if room.is_some()
            && let Some(order) = account.room.as_ref().and_then(|room| room.take_order())
        {
            let who = data
                .profiles
                .get(&order.by)
                .cloned()
                .unwrap_or_else(|| "A equipe".to_owned());
            match order.to {
                None => {
                    toasts.show_text(format!("{who} desconectou você do canal."), Tone::Info);
                    actions.push(Action::Leave);
                }
                Some(to) if data.channel_allowed(&to, &data.uid) => {
                    let name = data
                        .channels
                        .get(&to)
                        .map_or("outro canal", |channel| channel.name.as_str());
                    toasts.show_text(format!("{who} moveu você para {name}."), Tone::Info);
                    actions.push(Action::Join(to));
                }
                Some(_) => {}
            }
        }
        if let (Some(snapshot), Some(handle), Some(lives)) =
            (&room, &account.room, account.lives.as_mut())
        {
            if args.pick && !*auto_broadcast {
                *auto_broadcast = true;
                actions.push(Action::PickSource);
            }
            if let Some(window) = args.broadcast.filter(|_| !*auto_broadcast) {
                *auto_broadcast = true;
                let audio = args.sound.then(|| AudioSource::SystemExcept {
                    own: std::process::id(),
                });
                let capture = Capture {
                    source: Source::Window(window),
                    quality: prefs.quality(),
                    audio,
                    game: String::new(),
                    id: String::new(),
                };
                Self::start_broadcast(lives, handle, &data.uid, capture, &ctx);
            }
            if let Some(message) = lives.update(handle, snapshot, &data.uid, args.watch_all) {
                *notice = message.to_owned();
            }
            for key in lives
                .shown
                .iter()
                .filter(|key| parse_key(key).0 != data.uid)
            {
                if let Some(frame) = lives.watching.frame(key)
                    && videos.upload(&ctx, key, &frame)
                {
                    *drawn.entry(key.clone()).or_default() += 1;
                }
            }
            videos.keep_only(&lives.shown);
            // Nos testes sem clique, a foto espera a live estar no palco.
            if args.watch_all {
                ready &= lives.shown.iter().any(|key| {
                    lives.watching.state(key) == LiveState::Playing && videos.size(key).is_some()
                });
            }
            if args.broadcast.is_some() {
                ready &= lives
                    .broadcasting
                    .as_ref()
                    .is_some_and(|live| live.state() == BroadcastState::Live);
            }
            if args.stats {
                report(meter, lives, videos, drawn);
            }
            // Os prazos das conexões e os números da transmissão andam mesmo com a tela parada.
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        let lives = account.lives.as_ref().filter(|_| room.is_some());
        let current = room
            .as_ref()
            .map_or(account.joining.as_deref().unwrap_or(""), |room| {
                room.room.as_str()
            });
        let channel_name = data
            .channels
            .get(current)
            .map_or("", |channel| channel.name.as_str());
        if !data.loaded {
            gate(ui, logo, 230.0, |ui| {
                ui.add_space(20.0);
                ui.add(egui::Spinner::new().size(28.0).color(theme::MUTED));
            });
            return ready;
        }
        // Primeira vez da conta: ela escolhe o nome antes de tudo (`NicknameScreen` no site), e as
        // boas-vindas aparecem em seguida, uma vez só.
        if data.chosen_name(&data.uid).is_none() {
            let sending = naming.is_some_and(|at| at.elapsed() < Duration::from_secs(5));
            let problem = profile::nickname_error(first_name);
            let mut send = false;
            gate(ui, logo, 366.0, |ui| {
                ui.label(egui::RichText::new("Seu nome no Nimbo").font(theme::bold(24.0)));
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new(
                        "Escolha um nickname para aparecer nos canais e nas transmissões.",
                    )
                    .color(theme::MUTED),
                );
                ui.add_space(18.0);
                let width = ui.available_width();
                let field = text_field(
                    ui,
                    first_name,
                    width,
                    NICKNAME_MAX,
                    "Como seus amigos vão te chamar?",
                );
                if !*first_name_focused {
                    *first_name_focused = true;
                    field.request_focus();
                }
                let enter = (field.has_focus() || field.lost_focus())
                    && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.add_space(6.0);
                // O aviso só aparece depois que a pessoa começou a escrever.
                let shown = problem.filter(|_| !first_name.trim().is_empty());
                ui.label(
                    egui::RichText::new(shown.unwrap_or(""))
                        .font(theme::regular(12.5))
                        .color(theme::DANGER),
                );
                ui.add_space(6.0);
                let ready = problem.is_none() && !sending;
                send = (button(ui, "Continuar", None, Kind::Primary, ready).clicked() || enter)
                    && ready;
            });
            if send {
                *naming = Some(Instant::now());
                *greeting = Greeting::AfterName;
                actions.push(Action::Run(Op::FirstName(first_name.trim().to_owned())));
            }
            if sending {
                ctx.request_repaint_after(Duration::from_millis(500));
            }
            return ready;
        }
        if *greeting == Greeting::AfterName {
            *greeting = Greeting::Open;
        }
        // Tela cheia: só a live, sem a barra.
        let full = fullscreen
            .clone()
            .filter(|key| lives.is_some_and(|lives| lives.shown.contains(key)));
        if fullscreen.is_some() && full.is_none() {
            actions.push(Action::Fullscreen(fullscreen.clone().unwrap_or_default()));
        }
        let now_ms = account.db.server_now_ms();
        let people_shown = people_open.unwrap_or(ctx.content_rect().width() >= PEOPLE_FROM_WIDTH);
        if full.is_none() {
            let mut sidebar = Sidebar {
                data: &data,
                collapsed,
                room: current,
                logo,
                version: env!("CARGO_PKG_VERSION"),
                connection: room.as_ref().map(|room| Connection {
                    online: room.online,
                    channel: channel_name,
                    broadcasting: lives
                        .and_then(|lives| lives.broadcasting.as_ref())
                        .map(Broadcasting::state),
                }),
                images,
                admin_open: admin.is_some(),
                people_open: people_shown,
                hover: None,
                drag: place_drag,
                compact: prefs.compact,
            };
            sidebar.show(ui, actions);
            // A prévia ao lado da barra espera o mouse parar um instante em quem está ao vivo.
            match (sidebar.hover, hover.as_ref()) {
                (Some(now), Some((before, _))) if now == *before => {}
                (Some(now), _) => *hover = Some((now, Instant::now())),
                (None, _) => *hover = None,
            }
            // Barra de pessoas, à direita. Em janela estreita ela não cabe ao lado do palco.
            if people_shown && ui.available_width() >= people::WIDTH + 320.0 {
                People {
                    data: &data,
                    images,
                    now_ms,
                    compact: prefs.compact,
                }
                .show(ui, actions);
            }
        }
        // O painel é da equipe e de quem cuida de um grupo; perdeu isso com ele aberto, ele fecha.
        if admin.is_some() && !data.level.is_staff() && data.managed_roles().is_empty() {
            *admin = None;
        }
        if let Some(panel) = admin.as_mut().filter(|_| full.is_none()) {
            let site = site_of(args, project);
            panel.show(ui, &data, images, now_ms, &account.db, &site, actions);
            return ready;
        }
        match (&room, lives) {
            (Some(room), Some(lives)) => {
                Stage {
                    data: &data,
                    room,
                    channel_name,
                    active: &lives.active,
                    shown: &lives.shown,
                    watching: &lives.watching,
                    broadcasting: lives.broadcasting.as_ref(),
                    videos,
                    logo,
                    notice,
                    images,
                    now_ms,
                    quality: &lives.quality,
                    fullscreen: full.as_deref(),
                }
                .show(ui, actions);
                // O tempo no ar anda de segundo em segundo.
                ctx.request_repaint_after(Duration::from_millis(500));
            }
            _ => {
                let nickname = data.profiles.get(&data.uid).cloned().unwrap_or_default();
                // Sem nenhum canal à vista: a pessoa ainda não está em grupo nenhum.
                let alone = !data.level.is_staff()
                    && !data.channels.iter().any(|(id, channel)| {
                        channel.enabled && data.channel_allowed(id, &data.uid)
                    });
                home(ui, logo, &nickname, notice, alone);
            }
        }
        ready
    }

    /// Itens do menu do botão direito, montados com os dados de agora (marcar um cargo atualiza a
    /// caixa sem fechar o menu). Cada item clicável tem a ação que ele dispara.
    fn menu_items(
        &mut self,
        ctx: &egui::Context,
        data: &Snapshot,
        target: &MenuTarget,
        at: Pos2,
    ) -> Vec<(Item, Option<Action>)> {
        let me = data.uid.as_str();
        let mut items: Vec<(Item, Option<Action>)> = Vec::new();
        match target {
            MenuTarget::Status => {
                let texture = data
                    .avatars
                    .get(me)
                    .and_then(|source| self.images.get(ctx, source));
                items.push((
                    Item::Header {
                        photo: texture,
                        name: data.profiles.get(me).cloned().unwrap_or_default(),
                        color: theme::TEXT,
                        detail: data.level.label().to_owned(),
                        tags: Vec::new(),
                    },
                    None,
                ));
                // O status personalizado em vigor, e os atalhos para ele e para o perfil.
                let custom = self.own_custom(data);
                if let Some(custom) = &custom {
                    items.push((
                        Item::Note {
                            emoji: custom.emoji.clone(),
                            text: custom.text.clone(),
                        },
                        None,
                    ));
                }
                items.push((Item::Separator, None));
                let label = if custom.is_some() {
                    "Editar status personalizado"
                } else {
                    "Definir status personalizado"
                };
                items.push((
                    Item::Action(Entry::new(label, Icon::Smile)),
                    Some(Action::CustomStatus),
                ));
                if custom.is_some() {
                    items.push((
                        Item::Action(Entry::new("Limpar status personalizado", Icon::X)),
                        Some(Action::Run(Op::SetCustom(None))),
                    ));
                }
                items.push((
                    Item::Action(Entry::new("Editar perfil", Icon::Pencil)),
                    Some(Action::EditProfile),
                ));
                items.push((Item::Label("Status".to_owned()), None));
                let current = data.own_status.unwrap_or_default();
                for status in PersonStatus::ALL {
                    let entry =
                        Entry::status(status.label(), Dot::choice(status), status == current);
                    let entry = match status {
                        PersonStatus::Invisible => entry.hint(
                            "Você aparece offline para todos. Num canal, só quem vê o canal vê \
                             você nele.",
                        ),
                        _ => entry,
                    };
                    // A escolha vale em todos os aparelhos da conta: quem decide é o banco.
                    let action = (status != current).then_some(Action::Run(Op::SetStatus(status)));
                    items.push((Item::Action(entry), action));
                }
                items.push((Item::Separator, None));
                let on = self.prefs.auto_idle;
                items.push((
                    Item::Action(Entry::check("Ausente automático", on).hint(&format!(
                        "Depois de {IDLE_MINUTES} min sem mexer no computador você aparece como \
                         ausente, e volta ao mexer. Transmitindo, não. Fica guardado neste aparelho."
                    ))),
                    Some(Action::AutoIdle(!on)),
                ));
                items.push((Item::Separator, None));
                items.push((
                    Item::Action(Entry::new("Sair da conta", Icon::LogOut).danger()),
                    Some(Action::SignOut),
                ));
            }
            MenuTarget::Person { channel, uid } => {
                let profile = data.profiles.get(uid);
                let name = profile
                    .cloned()
                    .unwrap_or_else(|| "Sessão sem perfil".to_owned());
                // Canal onde a pessoa está ao vivo (o do menu, ou qualquer um que a conta enxerga).
                let live_in = channel
                    .iter()
                    .chain(data.presence.keys())
                    .find(|id| {
                        data.channel_allowed(id, me)
                            && data
                                .presence
                                .get(*id)
                                .is_some_and(|room| room.streams.contains_key(uid))
                    })
                    .cloned();
                let known_level = data.owner || uid == me;
                let detail = if known_level {
                    data.level_of(uid).label().to_owned()
                } else if let Some(channel) = channel.as_ref().and_then(|id| data.channels.get(id))
                {
                    format!("No canal {}", channel.name)
                } else {
                    // Fora de um canal (a barra de pessoas, o painel do grupo): onde ela está agora,
                    // ou quando esteve por último.
                    let now_ms = self
                        .account
                        .as_ref()
                        .map_or(0, |account| account.db.server_now_ms());
                    data.people()
                        .iter()
                        .find(|person| person.id == *uid)
                        .map(|person| match people::status_of(person, now_ms) {
                            Some((status, _)) => status,
                            None if person.online => "online".to_owned(),
                            None => "offline".to_owned(),
                        })
                        .unwrap_or_default()
                };
                // Sem etiquetas de cargo no cabeçalho: os cargos já aparecem como caixas de marcar logo
                // abaixo, e a etiqueta sumindo ou aparecendo mudava a altura do menu a cada clique (o
                // clique seguinte caía no cargo errado; visto no site em 17/11/2026).
                let tags = Vec::new();
                let texture = data
                    .avatars
                    .get(uid)
                    .and_then(|source| self.images.get(ctx, source));
                // A cor é a do cargo que esta conta conhece (todos, para o proprietário; os de que
                // cuida, para quem cuida de grupo), a mesma da barra de pessoas.
                let color = data
                    .person_color(uid)
                    .and_then(theme::hex)
                    .unwrap_or(theme::TEXT);
                items.push((
                    Item::Header {
                        photo: texture,
                        name: name.clone(),
                        color,
                        detail,
                        tags,
                    },
                    None,
                ));
                let live_in = live_in.filter(|_| uid != me);
                if profile.is_some() || live_in.is_some() {
                    items.push((Item::Separator, None));
                }
                // "Ver perfil" abre o cartão onde o menu estava.
                if profile.is_some() {
                    items.push((
                        Item::Action(Entry::new("Ver perfil", Icon::UserRound)),
                        Some(Action::PersonCard {
                            uid: uid.clone(),
                            anchor: Rect::from_min_size(at, vec2(0.0, 0.0)),
                        }),
                    ));
                }
                if let Some(live) = live_in {
                    items.push((
                        Item::Action(Entry::new("Assistir live", Icon::MonitorPlay)),
                        Some(Action::Watch(live, uid.clone())),
                    ));
                }
                // O sino da pessoa: sem ele, as lives dela não geram aviso para esta conta.
                if profile.is_some() && uid != me {
                    let on = self.prefs.bell_on(me, uid);
                    items.push((
                        Item::Action(Entry::check(BELL_LABEL, on).hint(
                            "O sino desta pessoa: sem ele, as lives dela não geram aviso para você",
                        )),
                        Some(Action::Bell {
                            uid: uid.clone(),
                            on: !on,
                        }),
                    ));
                }
                // A pessoa está num canal que a equipe enxerga: mover para outro canal ou desconectar.
                // O proprietário não recebe ordem (o banco recusa); o nível dele só ele mesmo conhece.
                if data.level.is_staff()
                    && uid != me
                    && profile.is_some()
                    && data.level_of(uid) != Level::Owner
                    && let Some(room) = channel
                {
                    let others: Vec<_> = data
                        .ordered_channels()
                        .into_iter()
                        .filter(|(id, _)| *id != room && data.channel_allowed(id, me))
                        .collect();
                    items.push((Item::Separator, None));
                    if !others.is_empty() {
                        items.push((Item::Label("Mover para".into()), None));
                    }
                    for (id, other) in others {
                        let op = Op::Move {
                            room: room.clone(),
                            uid: uid.clone(),
                            to: id.clone(),
                            message: format!("Movendo {name} para {}", other.name),
                        };
                        items.push((
                            Item::Action(Entry::new(other.name.clone(), Icon::ArrowRightLeft)),
                            Some(Action::Run(op)),
                        ));
                    }
                    let op = Op::Disconnect {
                        room: room.clone(),
                        uid: uid.clone(),
                        message: format!("Você desconectou {name} do canal"),
                    };
                    items.push((
                        Item::Action(Entry::new("Desconectar do canal", Icon::PhoneOff).danger()),
                        Some(Action::Run(op)),
                    ));
                }
                // Só o proprietário mexe em cargos, nível e acesso, e nunca nele mesmo.
                if data.owner
                    && uid != me
                    && data.level_of(uid) != Level::Owner
                    && data.approved.contains(uid)
                {
                    items.push((Item::Separator, None));
                    items.push((Item::Label("Cargos".into()), None));
                    let roles = data.ordered_roles();
                    if roles.is_empty() {
                        let entry = Entry::new("Nenhum cargo criado", Icon::Tag)
                            .enabled(false, "Crie em Gerenciar comunidade → Cargos");
                        items.push((Item::Action(entry), None));
                    }
                    for (id, def) in roles {
                        let on = data
                            .member_roles
                            .get(uid)
                            .is_some_and(|set| set.contains(id));
                        let entry = Entry::check(def.name.clone(), on)
                            .dot(theme::hex(&def.color).unwrap_or(theme::MUTED));
                        let message = if on {
                            format!("{} removido de {name}", def.name)
                        } else {
                            format!("{name} agora é {}", def.name)
                        };
                        let op = Op::SetMemberRole {
                            uid: uid.clone(),
                            role: id.clone(),
                            on: !on,
                            message,
                        };
                        items.push((Item::Action(entry), Some(Action::Run(op))));
                    }
                    items.push((Item::Separator, None));
                    items.push((Item::Label("Nível".into()), None));
                    let level = data.level_of(uid);
                    for (option, label) in
                        [(Level::Member, "Membro"), (Level::Admin, "Administrador")]
                    {
                        let action = (level != option).then(|| {
                            Action::Run(Op::SetLevel {
                                uid: uid.clone(),
                                level: option,
                            })
                        });
                        items.push((Item::Action(Entry::check(label, level == option)), action));
                    }
                    items.push((Item::Separator, None));
                    items.push((
                        Item::Action(Entry::new("Apelido…", Icon::UserPen)),
                        Some(Action::Ask(Box::new(nick_dialog(data, uid)))),
                    ));
                    let roles = data.member_roles.get(uid).cloned().unwrap_or_default();
                    let dialog = Dialog::confirm(
                        "Revogar acesso?",
                        &format!(
                            "{name} sai da comunidade imediatamente, perde o nível e os cargos e precisará de uma nova aprovação."
                        ),
                        "Revogar",
                        true,
                        Then::Run(Op::Revoke {
                            uid: uid.clone(),
                            roles: roles.clone(),
                        }),
                    );
                    items.push((
                        Item::Action(
                            Entry::new("Expulsar", Icon::UserX)
                                .danger()
                                .hint("Tira o acesso; a pessoa pode pedir para entrar de novo"),
                        ),
                        Some(Action::Ask(Box::new(dialog))),
                    ));
                    let dialog = Dialog::confirm(
                        &format!("Banir {name}?"),
                        &format!(
                            "{name} sai da comunidade agora, perde o nível e os cargos, e não consegue pedir para entrar de novo. Dá para desfazer em Gerenciar comunidade → Membros → Banidos."
                        ),
                        "Banir",
                        true,
                        Then::Run(Op::Ban {
                            uid: uid.clone(),
                            name: name.clone(),
                            roles,
                        }),
                    );
                    items.push((
                        Item::Action(
                            Entry::new("Banir", Icon::Ban)
                                .danger()
                                .hint("Tira o acesso e impede novos pedidos"),
                        ),
                        Some(Action::Ask(Box::new(dialog))),
                    ));
                }
                // Quem cuida das pessoas de um grupo tira ou bloqueia quem está nele (nunca o
                // proprietário, nunca ela mesma). O banco confere: fora do grupo dela, ele recusa.
                if !data.owner && uid != me && data.level_of(uid) != Level::Owner {
                    for (role, def) in data.manageable_roles_of(uid) {
                        let group = &def.name;
                        items.push((Item::Separator, None));
                        items.push((Item::Label(group.clone()), None));
                        let dialog = Dialog::confirm(
                            &format!("Tirar {name} de {group}?"),
                            &format!(
                                "{name} deixa de ver os canais e as pessoas de {group}. Pode pedir para entrar de novo pelo convite."
                            ),
                            "Tirar",
                            true,
                            Then::Run(Op::SetMemberRole {
                                uid: uid.clone(),
                                role: role.clone(),
                                on: false,
                                message: format!("{name} saiu de {group}"),
                            }),
                        );
                        items.push((
                            Item::Action(
                                Entry::new(format!("Tirar de {group}"), Icon::UserMinus).danger(),
                            ),
                            Some(Action::Ask(Box::new(dialog))),
                        ));
                        let dialog = Dialog::confirm(
                            &format!("Bloquear {name} em {group}?"),
                            &format!(
                                "{name} sai de {group} e não consegue pedir para entrar nele de novo."
                            ),
                            "Bloquear",
                            true,
                            Then::Run(Op::Block {
                                uid: uid.clone(),
                                role: role.clone(),
                                message: format!("{name} foi bloqueado em {group}"),
                            }),
                        );
                        items.push((
                            Item::Action(
                                Entry::new(format!("Bloquear em {group}"), Icon::Ban)
                                    .danger()
                                    .hint("Tira do grupo e impede a volta"),
                            ),
                            Some(Action::Ask(Box::new(dialog))),
                        ));
                    }
                }
                // Sessão sem perfil (abandonada): a equipe limpa.
                if data.level.is_staff()
                    && profile.is_none()
                    && uid != me
                    && let Some(room) = channel
                {
                    items.push((Item::Separator, None));
                    let op = Op::RemoveSession {
                        room: room.clone(),
                        uid: uid.clone(),
                    };
                    items.push((
                        Item::Action(Entry::new("Remover sessão", Icon::Trash2).danger()),
                        Some(Action::Run(op)),
                    ));
                }
            }
            MenuTarget::Channel(id) => {
                let name = data
                    .channels
                    .get(id)
                    .map_or(id.as_str(), |channel| channel.name.as_str());
                items.push((Item::Label(name.to_owned()), None));
                let tab = |tab| Action::Settings {
                    category: false,
                    id: id.clone(),
                    tab,
                };
                items.push((
                    Item::Action(Entry::new("Editar canal", Icon::Pencil)),
                    Some(tab(settings::Tab::Overview)),
                ));
                items.push((
                    Item::Action(Entry::new("Permissões", Icon::Shield)),
                    Some(tab(settings::Tab::Permissions)),
                ));
                if !is_system_channel(id) {
                    items.push((Item::Separator, None));
                    let dialog = Dialog::confirm(
                        "Excluir canal?",
                        &format!("{name} some para todos. Quem estiver nele será desconectado."),
                        "Excluir",
                        true,
                        Then::Run(Op::delete_channel(data, id)),
                    );
                    items.push((
                        Item::Action(Entry::new("Excluir canal", Icon::Trash2).danger()),
                        Some(Action::Ask(Box::new(dialog))),
                    ));
                }
            }
            MenuTarget::Category(id) => {
                let name = data
                    .categories
                    .get(id)
                    .map_or(id.as_str(), |category| category.name.as_str());
                items.push((Item::Label(name.to_owned()), None));
                let tab = |tab| Action::Settings {
                    category: true,
                    id: id.clone(),
                    tab,
                };
                items.push((
                    Item::Action(Entry::new("Editar categoria", Icon::Pencil)),
                    Some(tab(settings::Tab::Overview)),
                ));
                items.push((
                    Item::Action(Entry::new("Criar canal", Icon::Plus)),
                    Some(Action::CreateChannel(id.clone())),
                ));
                items.push((
                    Item::Action(Entry::new("Permissões", Icon::Shield)),
                    Some(tab(settings::Tab::Permissions)),
                ));
                if id != DEFAULT_CATEGORY {
                    items.push((Item::Separator, None));
                    let empty = !data
                        .channels
                        .values()
                        .any(|channel| channel.category_id == *id);
                    let entry = Entry::new("Excluir categoria", Icon::Trash2)
                        .danger()
                        .enabled(empty, "Mova ou exclua os canais antes");
                    let dialog = Dialog::confirm(
                        "Excluir categoria?",
                        name,
                        "Excluir",
                        true,
                        Then::Run(Op::delete_category(data, id)),
                    );
                    items.push((
                        Item::Action(entry),
                        empty.then(|| Action::Ask(Box::new(dialog))),
                    ));
                }
            }
        }
        items
    }

    /// Por cima da tela principal: menu, janela do canal, caixa de confirmação, prévia ao lado da
    /// barra e avisos. Devolve as ações pedidas por eles.
    fn overlays(&mut self, ctx: &egui::Context) -> Vec<Action> {
        let mut actions = Vec::new();
        self.images.update(ctx);
        let Some(data) = self
            .account
            .as_ref()
            .and_then(|account| account.community.as_ref())
            .map(Community::snapshot)
        else {
            return actions;
        };
        if let Some((target, mut place)) = self.menu.take() {
            let items = self.menu_items(ctx, &data, &target, place.at);
            let (list, commands): (Vec<Item>, Vec<Option<Action>>) = items.into_iter().unzip();
            let shown = menu::show(ctx, "pessoa", &mut place, &list);
            let mut commands = commands;
            if let Some(action) = shown
                .clicked
                .and_then(|index| commands.get_mut(index).and_then(Option::take))
            {
                actions.push(action);
            }
            if !shown.close {
                self.menu = Some((target, place));
            }
        }
        let now_ms = self.now_ms();
        if let Some(mut card) = self.card.take() {
            let channel = data
                .people()
                .into_iter()
                .find(|person| person.id == card.uid)
                .and_then(|person| person.room);
            // "Mais opções" só aparece se o menu da pessoa tiver o que fazer além do que o cartão já
            // oferece.
            let target = MenuTarget::Person {
                channel: channel.clone(),
                uid: card.uid.clone(),
            };
            let more = self
                .menu_items(ctx, &data, &target, Pos2::ZERO)
                .iter()
                .any(|(item, _)| match item {
                    Item::Action(entry) => !["Ver perfil", "Assistir live", "Apelido…", BELL_LABEL]
                        .contains(&entry.label.as_str()),
                    _ => false,
                });
            let bell = self.prefs.bell_on(&data.uid, &card.uid);
            match card.show(ctx, &data, &mut self.images, now_ms, more, bell) {
                None => self.card = Some(card),
                // O sino troca e o cartão continua aberto.
                Some(card::Event::Bell) => {
                    actions.push(Action::Bell {
                        uid: card.uid.clone(),
                        on: !bell,
                    });
                    self.card = Some(card);
                }
                Some(card::Event::Close) => self.card_closed = Some((card.uid, Instant::now())),
                Some(card::Event::Watch(channel)) => actions.push(Action::Watch(channel, card.uid)),
                Some(card::Event::Edit) => actions.push(Action::EditProfile),
                Some(card::Event::Nick) => {
                    actions.push(Action::Ask(Box::new(nick_dialog(&data, &card.uid))))
                }
                Some(card::Event::More(at)) => actions.push(Action::PersonMenu {
                    channel,
                    uid: card.uid,
                    at,
                }),
            }
        }
        if self.user_settings.is_some() {
            let custom = self.own_custom(&data);
            let live = self
                .account
                .as_ref()
                .and_then(|account| account.lives.as_ref())
                .is_some_and(|lives| lives.broadcasting.is_some());
            let before = self.prefs.clone();
            let hotkeys = self.hotkeys.state();
            let mut recorded = None;
            let event = self.user_settings.as_mut().and_then(|window| {
                window.show(
                    ctx,
                    &data,
                    &mut self.images,
                    custom.as_ref(),
                    APP_LABEL,
                    user_settings::Device {
                        prefs: &mut self.prefs,
                        live,
                        problems: &hotkeys.problems,
                        shared: &hotkeys.shared,
                        recorded: &mut recorded,
                    },
                )
            });
            // Atalho gravado com a tecla ainda apertada: os atalhos esperam ela ser solta.
            if let Some(key) = recorded {
                self.hold = Some(Hold::new(key, Instant::now()));
                self.report_pause(true);
            }
            self.watch_keys();
            // As escolhas do aparelho valem na hora e ficam guardadas.
            if self.prefs != before {
                // Ligar a notificação do Windows: é nessa hora que o app se apresenta ao Windows.
                // Se ele não deixar, a opção volta a ficar desligada.
                if self.prefs.system_alerts
                    && !before.system_alerts
                    && !self.args.log_alerts
                    && !notify::register()
                {
                    self.prefs.system_alerts = false;
                    self.toasts.show_text(
                        "O Windows não deixou o Nimbo mostrar notificações.",
                        Tone::Info,
                    );
                }
                prefs::save(self.project.emulator, &self.prefs);
                if self.prefs.zoom != before.zoom {
                    ctx.set_zoom_factor(self.prefs.zoom as f32 / 100.0);
                }
            }
            match event {
                Some(user_settings::Event::Close) => self.user_settings = None,
                Some(user_settings::Event::AskClose) if self.dialog.is_none() => {
                    self.dialog = Some(Dialog::confirm(
                        "Sair sem salvar?",
                        "As alterações do seu perfil ainda não foram salvas.",
                        "Sair sem salvar",
                        true,
                        Then::DiscardProfile,
                    ));
                }
                Some(user_settings::Event::Save(op)) => actions.push(Action::Run(op)),
                Some(user_settings::Event::Custom) => actions.push(Action::CustomStatus),
                Some(user_settings::Event::SignOut) => {
                    self.user_settings = None;
                    actions.push(Action::SignOut);
                }
                Some(user_settings::Event::Notice(text)) => {
                    self.toasts.show_text(text, Tone::Info);
                }
                _ => {}
            }
        }
        if self.greeting == Greeting::Open {
            let name = data.chosen_name(&data.uid).unwrap_or_default().to_owned();
            match welcome::show(ctx, &name) {
                Some(welcome::Event::Close) => self.greeting = Greeting::No,
                Some(welcome::Event::Profile) => {
                    self.greeting = Greeting::No;
                    actions.push(Action::EditProfile);
                }
                None => {}
            }
        }
        if let Some(event) = self
            .custom_dialog
            .as_mut()
            .and_then(|dialog| dialog.show(ctx))
        {
            self.custom_dialog = None;
            match event {
                custom_status::Event::Close => {}
                custom_status::Event::Clear => actions.push(Action::Run(Op::SetCustom(None))),
                custom_status::Event::Save {
                    text,
                    emoji,
                    expiry,
                    kept,
                } => {
                    // "Hoje" vale até a meia-noite do relógio daqui.
                    let until = expiry.until(kept, now_ms as f64, clock::to_midnight_ms());
                    actions.push(Action::Run(Op::SetCustom(Some(CustomStatus {
                        text,
                        emoji,
                        until,
                    }))));
                }
            }
        }
        if let Some(window) = self.settings.as_mut() {
            match window.show(ctx, &data, &mut self.images) {
                Some(settings::Event::Close) => self.settings = None,
                Some(settings::Event::AskClose) if self.dialog.is_none() => {
                    self.dialog = Some(Dialog::confirm(
                        "Descartar alterações?",
                        "Você tem alterações que não foram salvas.",
                        "Descartar",
                        true,
                        Then::DiscardSettings,
                    ));
                }
                Some(settings::Event::Save(op)) => actions.push(Action::Run(op)),
                Some(settings::Event::AskDelete) if self.dialog.is_none() => {
                    let what = if window.category {
                        "Excluir categoria?"
                    } else {
                        "Excluir canal?"
                    };
                    let message = if window.category {
                        window.title().to_owned()
                    } else {
                        format!(
                            "{} some para todos. Quem estiver nele será desconectado.",
                            window.title()
                        )
                    };
                    self.dialog = Some(Dialog::confirm(
                        what,
                        &message,
                        "Excluir",
                        true,
                        Then::Run(window.delete_op()),
                    ));
                }
                _ => {}
            }
        }
        if let Some(dialog) = self.dialog.as_mut()
            && let Some(outcome) = dialog.show(ctx)
        {
            self.dialog = None;
            match outcome {
                Some((Then::Run(op), _)) => actions.push(Action::Run(op)),
                Some((Then::CreateChannel(category), name)) => {
                    actions.push(Action::Run(Op::CreateChannel { name, category }))
                }
                Some((Then::CreateCategory, name)) => {
                    // O proprietário cria categoria aberta; quem cuida de um grupo, dentro dele.
                    let roles = data
                        .managed_roles()
                        .first()
                        .map(|(id, ..)| (*id).clone())
                        .into_iter()
                        .collect();
                    actions.push(Action::Run(Op::CreateCategory { name, roles }))
                }
                Some((Then::DiscardSettings, _)) => self.settings = None,
                Some((Then::DiscardProfile, _)) => self.user_settings = None,
                Some((Then::SetNick(uid), name)) => {
                    actions.push(Action::Run(Op::SetNick { uid, name }))
                }
                Some((Then::UseInvite, text)) => {
                    if let (Some(code), Some(account)) =
                        (group::invite_code(&text), self.account.as_ref())
                    {
                        actions.push(Action::Run(Op::UseInvite {
                            code,
                            email: account.session.email.clone(),
                            name: data
                                .chosen_name(&data.uid)
                                .unwrap_or(&account.session.name)
                                .to_owned(),
                        }));
                    }
                }
                None => {}
            }
        }
        self.peek(ctx, &data);
        if let Some(watch) = self.toasts.draw(ctx) {
            actions.push(watch.action());
        }
        // Esc sai da tela cheia (as janelas por cima consomem o Esc antes).
        if self.fullscreen.is_some()
            && self.menu.is_none()
            && self.dialog.is_none()
            && ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            let key = self.fullscreen.clone().unwrap_or_default();
            actions.push(Action::Fullscreen(key));
        }
        actions
    }

    /// Prévia ao lado da barra, com o mouse parado em quem está ao vivo. A foto é lida do banco só
    /// nessa hora (e guardada por 20 s).
    fn peek(&mut self, ctx: &egui::Context, data: &Snapshot) {
        let Some((hover, since)) = self.hover.clone() else {
            return;
        };
        if since.elapsed() < PEEK_AFTER {
            ctx.request_repaint_after(PEEK_AFTER);
            return;
        }
        let key = (hover.channel.clone(), hover.uid.clone());
        let fresh = self
            .peeks
            .get(&key)
            .is_some_and(|(at, _)| at.elapsed() < PEEK_FRESH);
        if !fresh
            && !self.peeking.contains(&key)
            && let Some(account) = &self.account
        {
            self.peeking.insert(key.clone());
            let (db, tx, repaint) = (account.db.clone(), self.tx.clone(), ctx.clone());
            std::thread::spawn(move || {
                let previews = room::load_previews(&db, &key.0, &key.1);
                let _ = tx.send(Msg::Peek(key.0, key.1, previews));
                repaint.request_repaint();
            });
        }
        let Some((_, previews)) = self.peeks.get(&(hover.channel.clone(), hover.uid.clone()))
        else {
            return;
        };
        let textures: Vec<TextureHandle> = ["screen", "camera"]
            .iter()
            .filter_map(|kind| previews.get(*kind))
            .cloned()
            .collect::<Vec<_>>()
            .iter()
            .filter_map(|source| self.images.get(ctx, source))
            .collect();
        if textures.is_empty() {
            return;
        }
        let _ = data;
        let screen = ctx.content_rect();
        let height = textures.len() as f32 * (260.0 * 9.0 / 16.0 + 6.0) + 26.0;
        let top = (hover.anchor.top() - 8.0)
            .min(screen.bottom() - height - 8.0)
            .max(8.0);
        egui::Area::new(egui::Id::unique("previa-da-barra"))
            .order(egui::Order::Tooltip)
            .fixed_pos(pos2(hover.anchor.right() + 10.0, top))
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::SURFACE_2)
                    .stroke((1.0, theme::BORDER))
                    .corner_radius(12.0)
                    .inner_margin(egui::Margin::same(8))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 16],
                        blur: 40,
                        spread: 0,
                        color: Color32::from_black_alpha(115),
                    })
                    .show(ui, |ui| {
                        ui.set_width(260.0);
                        for texture in &textures {
                            let [width, height] = texture.size().map(|side| side.max(1) as f32);
                            let (rect, _) = ui.allocate_exact_size(
                                vec2(260.0, 260.0 * height / width),
                                Sense::hover(),
                            );
                            crate::widgets::cover(ui.painter(), rect, 6.0, texture);
                            ui.add_space(6.0);
                        }
                        let text = format!("{} · clique para assistir", hover.name);
                        let galley = theme::line(
                            ui.painter(),
                            &text,
                            theme::regular(12.0),
                            theme::MUTED,
                            260.0,
                        );
                        let (rect, _) =
                            ui.allocate_exact_size(vec2(260.0, galley.size().y), Sense::hover());
                        ui.painter().galley(rect.min, galley, theme::MUTED);
                    });
            });
    }

    /// `--open-*`: abre as telas novas sem clicar, para as fotos de teste.
    fn open_for_test(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if self.opened_for_test {
            return;
        }
        let Some(account) = &self.account else { return };
        let Some(data) = account
            .community
            .as_ref()
            .map(Community::snapshot)
            .filter(|data| data.loaded)
        else {
            return;
        };
        // Espera o canal (quando foi pedido) e os perfis das pessoas.
        if self.args.join.is_some() && account.room.is_none() {
            return;
        }
        if self.started.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.opened_for_test = true;
        if let Some(tab) = self.args.open_admin.clone() {
            actions.push(Action::OpenAdmin);
            self.act(ctx, std::mem::take(actions));
            if let Some(admin) = self.admin.as_mut() {
                admin.tab = match tab.as_str() {
                    "membros" => AdminTab::Members,
                    "cargos" => AdminTab::Roles,
                    "canais" => AdminTab::Channels,
                    "grupo" => AdminTab::Group,
                    _ => AdminTab::Requests,
                };
                // `--open-admin grupo --open-role <nome>`: o painel daquele grupo.
                if tab == "grupo"
                    && let Some(name) = &self.args.open_role
                {
                    admin.select_group(&data, name);
                } else if let Some(name) = &self.args.open_role
                    && let Some((id, _)) = data.role_defs.iter().find(|(_, def)| def.name == *name)
                {
                    admin.select_role(id);
                    admin.set_role_tab(self.args.role_tab.as_deref().unwrap_or("exibicao"));
                }
            }
        }
        if let Some(spec) = self.args.open_settings.clone() {
            let mut parts = spec.split(':');
            let (kind, id, tab) = (
                parts.next().unwrap_or(""),
                parts.next().unwrap_or(""),
                parts.next().unwrap_or(""),
            );
            let tab = if tab == "permissoes" {
                settings::Tab::Permissions
            } else {
                settings::Tab::Overview
            };
            // O nome também vale no lugar do id.
            let id = if kind == "categoria" {
                data.categories
                    .iter()
                    .find(|(key, c)| *key == id || c.name == id)
                    .map(|(key, _)| key.clone())
            } else {
                data.channels
                    .iter()
                    .find(|(key, c)| *key == id || c.name == id)
                    .map(|(key, _)| key.clone())
            };
            if let Some(id) = id {
                actions.push(Action::Settings {
                    category: kind == "categoria",
                    id,
                    tab,
                });
            }
        }
        // "sem-perfil" escolhe uma sessão abandonada (alguém no canal sem perfil).
        let menu_for = self.args.open_menu.clone().and_then(|name| {
            if name == "sem-perfil" {
                data.presence
                    .values()
                    .flat_map(|room| room.members.iter())
                    .find(|uid| !data.profiles.contains_key(*uid))
                    .cloned()
            } else {
                data.profiles
                    .iter()
                    .find(|(_, shown)| **shown == name)
                    .map(|(uid, _)| uid.clone())
            }
        });
        if let Some(uid) = &menu_for {
            let channel = data
                .presence
                .iter()
                .find(|(_, room)| room.members.contains(uid))
                .map(|(id, _)| id.clone());
            actions.push(Action::PersonMenu {
                channel,
                uid: uid.clone(),
                at: pos2(170.0, 180.0),
            });
        }
    }

    /// `--screenshot`: com a tela carregada e parada, salva a foto e fecha.
    fn screenshot(&mut self, ui: &Ui, ready: bool) {
        let Some(path) = self.args.screenshot.clone() else {
            return;
        };
        let ctx = ui.ctx().clone();
        if self.shot_done.load(Ordering::Relaxed) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        let waited = self.started.elapsed();
        let least = Duration::from_secs(self.args.shot_after.unwrap_or(3));
        // Com o login pelo navegador no meio, a espera é maior: alguém precisa terminar o login lá.
        let limit = least + Duration::from_secs(if self.args.login { 90 } else { 12 });
        if !self.shot_requested && ((ready && waited > least) || waited > limit) {
            self.shot_requested = true;
            let (done, repaint) = (self.shot_done.clone(), ctx.clone());
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |shot| {
                let [width, height] = shot.size;
                let pixels: Vec<u8> = shot.pixels.iter().flat_map(|pixel| pixel.to_array()).collect();
                let result = image::save_buffer(&path, &pixels, width as u32, height as u32, image::ColorType::Rgba8);
                println!("{}", json!({ "foto": path, "largura": width, "altura": height, "ok": result.is_ok(), "pronto": ready }));
                done.store(true, Ordering::Relaxed);
                repaint.request_repaint();
            })));
        }
        ctx.request_repaint_after(Duration::from_millis(200));
    }
}

impl eframe::App for Nimbo {
    /// `--clicks`: o roteiro de teste entra aqui, como se viesse do mouse e do teclado.
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if let Some(script) = self.script.as_mut() {
            script.feed(raw_input);
            if !script.done() {
                ctx.request_repaint_after(Duration::from_millis(30));
            }
        }
        let touched = raw_input.events.iter().any(|event| {
            matches!(
                event,
                egui::Event::PointerMoved(_)
                    | egui::Event::PointerButton { .. }
                    | egui::Event::MouseWheel { .. }
                    | egui::Event::Key { .. }
                    | egui::Event::Text(_)
            )
        });
        if touched {
            *self.last_input.lock().expect("última entrada") = Instant::now();
        }
    }

    /// O que anda mesmo com a janela minimizada ou escondida (aí o eframe não desenha nada e só
    /// chama isto): as respostas das threads, a marca de online e os atalhos globais, que servem
    /// justamente para quando o Nimbo não está na frente.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // A janela de teste fica fora do caminho de quem usa o computador (ver `background.rs`).
        if self.args.background {
            crate::background::keep_away();
        }
        self.drain(ctx);
        // A marca de online segue a aprovação e o status que a conta escolheu.
        self.sync_presence();
        let mut actions = self.sync_hotkeys(ctx);
        self.sync_alerts(ctx, &mut actions);
        self.act(ctx, actions);
        if let Some(seconds) = self.args.exit_after {
            if self.started.elapsed() >= Duration::from_secs(seconds) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                // Sem nada na tela mudando, não haveria um quadro para ver que a hora chegou.
                ctx.request_repaint_after(Duration::from_millis(200));
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let mut actions = Vec::new();
        let mut ready = false;
        match &self.account {
            None => {
                let (signing_in, in_browser, error) =
                    (self.signing_in, self.in_browser, self.error.clone());
                let (mut start, mut cancel) = (false, false);
                gate(
                    ui,
                    &self.logo,
                    if signing_in && !in_browser {
                        230.0
                    } else {
                        400.0
                    },
                    |ui| {
                        if signing_in && !in_browser {
                            ui.add_space(20.0);
                            ui.add(egui::Spinner::new().size(28.0).color(theme::MUTED));
                            return;
                        }
                        wordmark(ui);
                        ui.add_space(14.0);
                        ui.label(
                            egui::RichText::new("Suas lives. Sua comunidade.").color(theme::MUTED),
                        );
                        ui.add_space(20.0);
                        if in_browser {
                            ui.add(egui::Spinner::new().size(22.0).color(theme::MUTED));
                            ui.add_space(12.0);
                            ui.label(
                                egui::RichText::new(
                                    "Termine o login na janela do navegador que abriu.",
                                )
                                .font(theme::regular(12.0))
                                .color(theme::MUTED),
                            );
                            ui.add_space(10.0);
                            cancel = ghost_button(ui, "Cancelar");
                        } else {
                            start = google_button(ui);
                            ui.add_space(14.0);
                            ui.label(
                                egui::RichText::new(
                                    "O acesso depende da aprovação de um administrador.",
                                )
                                .font(theme::regular(12.0))
                                .color(theme::MUTED),
                            );
                        }
                        if !error.is_empty() {
                            ui.add_space(10.0);
                            ui.label(
                                egui::RichText::new(error)
                                    .font(theme::regular(13.0))
                                    .color(theme::DANGER),
                            );
                        }
                    },
                );
                if start {
                    self.sign_in_with_browser(&ctx);
                }
                if cancel {
                    self.logins.cancel();
                }
            }
            Some(account) if account.approved != Some(true) => {
                let (waiting, email) = (account.approved.is_none(), account.session.email.clone());
                let (banned, invited) = (account.banned, account.invited);
                // Sem convite ainda, a pessoa pode colar o que recebeu: o pedido vai para o grupo.
                let ask_invite = !waiting && !banned && !invited;
                let (mut text, note) = (
                    std::mem::take(&mut self.invite_text),
                    self.invite_note.clone(),
                );
                let (mut leave, mut send) = (false, false);
                let height = match (waiting, ask_invite) {
                    (true, _) => 230.0,
                    (false, true) if note.is_empty() => 478.0,
                    (false, true) => 516.0,
                    (false, false) => 384.0,
                };
                gate(ui, &self.logo, height, |ui| {
                    if waiting {
                        ui.add_space(20.0);
                        ui.add(egui::Spinner::new().size(28.0).color(theme::MUTED));
                        return;
                    }
                    let (title, line, glyph, tone, message) = if banned {
                        (
                            "Acesso bloqueado",
                            "Esta conta não pode entrar",
                            Icon::Ban,
                            theme::DANGER,
                            "O dono da comunidade bloqueou o acesso desta conta. Se foi engano, fale com ele.",
                        )
                    } else if invited {
                        (
                            "Quase lá",
                            "Aguardando aprovação",
                            Icon::Clock,
                            theme::PRIMARY,
                            "Seu pedido foi enviado para quem cuida do grupo do convite. Esta tela atualiza sozinha quando aprovarem.",
                        )
                    } else {
                        (
                            "Quase lá",
                            "Aguardando aprovação",
                            Icon::Clock,
                            theme::PRIMARY,
                            "Sua solicitação foi enviada. Esta tela atualiza sozinha quando um administrador liberar o acesso.",
                        )
                    };
                    ui.label(egui::RichText::new(title).font(theme::bold(24.0)));
                    ui.add_space(14.0);
                    let (row, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
                    let title = ui.painter().layout_no_wrap(
                        line.to_owned(),
                        theme::bold(14.0),
                        theme::TEXT,
                    );
                    let x = row.center().x - (20.0 + 8.0 + title.size().x) / 2.0;
                    icon(
                        ui.painter(),
                        pos2(x + 10.0, row.center().y),
                        glyph,
                        20.0,
                        tone,
                    );
                    ui.painter().galley(
                        pos2(x + 28.0, row.center().y - title.size().y / 2.0),
                        title,
                        theme::TEXT,
                    );
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(message).color(theme::MUTED));
                    ui.add_space(14.0);
                    ui.label(
                        egui::RichText::new(email)
                            .font(theme::regular(12.0))
                            .color(theme::MUTED),
                    );
                    if ask_invite {
                        ui.add_space(14.0);
                        ui.label(
                            egui::RichText::new("Recebeu um convite? Cole o link ou o código:")
                                .font(theme::regular(12.5))
                                .color(theme::MUTED),
                        );
                        ui.add_space(6.0);
                        let width = ui.available_width();
                        let field = text_field(ui, &mut text, width, 200, "Convite do grupo");
                        let enter = (field.has_focus() || field.lost_focus())
                            && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        ui.add_space(8.0);
                        let ready = group::invite_code(&text).is_some();
                        send =
                            (button(ui, "Usar convite", Some(Icon::Ticket), Kind::Primary, ready)
                                .clicked()
                                || enter)
                                && ready;
                        if !note.is_empty() {
                            ui.add_space(6.0);
                            ui.label(
                                egui::RichText::new(&note)
                                    .font(theme::regular(12.5))
                                    .color(theme::DANGER),
                            );
                        }
                    }
                    ui.add_space(14.0);
                    leave = ghost_button(ui, "Usar outra conta");
                });
                if send {
                    self.invite_note.clear();
                    Self::ask_access(&self.tx, &ctx, account, group::invite_code(&text), true);
                }
                self.invite_text = text;
                if leave {
                    actions.push(Action::SignOut);
                }
            }
            Some(_) => ready = self.main_screen(ui, &mut actions),
        }
        self.act(&ctx, actions);
        let mut actions = self.overlays(&ctx);
        self.open_for_test(&ctx, &mut actions);
        self.act(&ctx, actions);
        if let Some(choice) = self.picker.as_mut().and_then(|picker| picker.show(&ctx)) {
            self.picker = None;
            if let Choice::Start(mut capture) = choice
                && let Some(account) = self.account.as_mut()
                && let (Some(room), Some(lives)) = (&account.room, account.lives.as_mut())
            {
                // A qualidade e o som são os escolhidos em Configurações > Transmissão.
                capture.quality = self.prefs.quality();
                capture.audio = self.prefs.sound(capture.audio);
                Self::start_broadcast(lives, room, &account.session.uid, capture, &ctx);
            }
        }
        // Com roteiro de cliques, a foto espera o roteiro acabar.
        let ready = ready && self.script.as_ref().is_none_or(Script::done);
        self.screenshot(ui, ready);
        // O roteiro anda de quadro em quadro: pedir daqui, de dentro do quadro, não se perde.
        if self.script.as_ref().is_some_and(|script| !script.done()) {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
    }
}

/// Caixa do apelido que o proprietário dá a alguém: o nome que todo mundo passa a ver no lugar do
/// que a pessoa escolheu.
fn nick_dialog(data: &Snapshot, uid: &str) -> Dialog {
    let chosen = data
        .chosen_name(uid)
        .or_else(|| data.profiles.get(uid).map(String::as_str))
        .unwrap_or_default();
    let nick = data.nicks.get(uid).cloned().unwrap_or_default();
    Dialog::prompt(
        "Apelido",
        &format!(
            "Como {chosen} aparece para todo mundo (vazio volta ao nome que a pessoa escolheu)"
        ),
        "Salvar",
        |text| {
            if text.trim().is_empty() {
                None
            } else {
                group::nick_error(text)
            }
        },
        Then::SetNick(uid.to_owned()),
    )
    .with_value(&nick, 24)
}

/// `--stats`: a cada 2 s, uma linha de JSON com os números das lives (o que chegou, o que foi
/// decodificado, o que foi desenhado) e da transmissão, mais a CPU do processo.
fn report(meter: &mut Meter, lives: &Lives, videos: &Videos, drawn: &HashMap<String, u64>) {
    let elapsed = meter.at.elapsed();
    if elapsed < Duration::from_secs(2) {
        return;
    }
    let seconds = elapsed.as_secs_f64();
    let cpu = nimbo_media::process_cpu();
    let per_second =
        |now: u64, before: u64| (now.saturating_sub(before) as f64 / seconds * 10.0).round() / 10.0;
    let percent = |now: Duration, before: Option<Duration>| {
        (now.saturating_sub(before.unwrap_or(Duration::ZERO))
            .as_secs_f64()
            / seconds
            * 1000.0)
            .round()
            / 10.0
    };
    let mut watching = Vec::new();
    let mut current = HashMap::new();
    for (key, stats) in lives.watching.stats() {
        let before = meter.viewers.get(&key);
        let decoded = stats
            .frames_decoded
            .saturating_sub(before.map_or(0, |old| old.frames_decoded));
        let time = stats
            .decode_time
            .saturating_sub(before.map_or(Duration::ZERO, |old| old.decode_time));
        let delay = stats
            .latency
            .saturating_sub(before.map_or(Duration::ZERO, |old| old.latency));
        let each = |total: Duration| {
            if decoded == 0 {
                0.0
            } else {
                (total.as_secs_f64() * 1000.0 / decoded as f64 * 100.0).round() / 100.0
            }
        };
        watching.push(json!({
            "live": key.chars().take(6).collect::<String>() + ":" + parse_key(&key).1,
            "estado": stats.state.as_str(),
            "rota": stats.route,
            "decodificador": stats.decoder,
            "resolucao": format!("{}x{}", stats.width, stats.height),
            "recebidos_por_s": per_second(stats.frames_received, before.map_or(0, |old| old.frames_received)),
            "decodificados_por_s": per_second(stats.frames_decoded, before.map_or(0, |old| old.frames_decoded)),
            "desenhados_por_s": per_second(drawn.get(&key).copied().unwrap_or(0), meter.drawn.get(&key).copied().unwrap_or(0)),
            "descartados": stats.frames_dropped,
            "pacotes_faltando": stats.packets_missing,
            "quadros_completos_pedidos": stats.keyframes_requested,
            "decodificar_ms_por_quadro": each(time),
            "do_pacote_ao_quadro_ms": each(delay),
            "mbps": (f64::from(stats.bitrate) / 1e5).round() / 10.0,
            "som_ms_por_s": per_second(stats.audio_played, before.map_or(0, |old| old.audio_played)) / 48.0,
            "som_secas": stats.audio_underruns,
            // Para onde vai a CPU do player (o resto do processo é a interface e o desenho).
            "cpu_rede_pct": percent(stats.cpu_network, before.map(|old| old.cpu_network)),
            "cpu_decodificador_pct": percent(stats.cpu_decoder, before.map(|old| old.cpu_decoder)),
            "cpu_som_pct": percent(stats.cpu_audio, before.map(|old| old.cpu_audio)),
        }));
        current.insert(key, stats);
    }
    let broadcast = lives.broadcasting.as_ref().map(|live| {
        let stats = live.stats();
        let encoded = stats.frames_encoded;
        let preview = live.preview_cost();
        let line = json!({
            "previa_ms": (preview.millis * 100.0).round() / 100.0,
            "previa_caracteres": preview.chars,
            "previas_gravadas": preview.sent,
            "estado": format!("{:?}", live.state()),
            "espectadores": stats.viewers,
            "codificador": stats.encoder,
            "alvo_mbps": (f64::from(stats.target_bitrate) / 1e5).round() / 10.0,
            "produzido_mbps": (f64::from(stats.produced_bitrate) / 1e5).round() / 10.0,
            "quadros_codificados_por_s": per_second(encoded as u64, meter.encoded as u64),
            "som": stats.audio,
        });
        meter.encoded = encoded;
        line
    });
    println!(
        "{}",
        json!({
            "pid": std::process::id(),
            "cpu_um_nucleo_pct": (cpu.saturating_sub(meter.cpu).as_secs_f64() / seconds * 1000.0).round() / 10.0,
            "desenho": videos.path(),
            "lives_no_ar": lives.active.len(),
            "ladrilhos_no_palco": lives.shown.len(),
            "qualidade": lives.quality,
            "assistindo": watching,
            "transmitindo": broadcast,
        })
    );
    meter.at = Instant::now();
    meter.cpu = cpu;
    meter.viewers = current;
    meter.drawn = drawn.clone();
}

/// Fundo e cartão central das telas de entrada, como `.gate` no site.
fn gate(ui: &mut Ui, logo: &TextureHandle, height: f32, add: impl FnOnce(&mut Ui)) {
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(theme::BG))
        .show(ui, |ui| {
            let area = ui.max_rect();
            let card = Rect::from_center_size(
                area.center(),
                vec2(400.0_f32.min(area.width() - 32.0), height),
            );
            let painter = ui.painter().clone();
            painter.rect_filled(card, 18.0, Color32::from_rgb(0x13, 0x1a, 0x2e));
            painter.rect_stroke(card, 18.0, (1.0, theme::BORDER), egui::StrokeKind::Inside);
            let mascot = Rect::from_center_size(
                pos2(card.center().x, card.top() + 36.0 + 42.0),
                vec2(84.0, 84.0),
            );
            painter.image(
                logo.id(),
                mascot,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
            let inner = Rect::from_min_max(
                pos2(card.left() + 30.0, mascot.bottom() + 14.0),
                pos2(card.right() - 30.0, card.bottom() - 30.0),
            );
            let mut content = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(inner)
                    .layout(egui::Layout::top_down(egui::Align::Center)),
            );
            add(&mut content);
        });
}

/// Tela inicial, antes de entrar num canal.
fn home(ui: &mut Ui, logo: &TextureHandle, nickname: &str, notice: &str, alone: bool) {
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(theme::BG))
        .show(ui, |ui| {
            let area = ui.max_rect();
            let painter = ui.painter().clone();
            let title =
                painter.layout_no_wrap(format!("Olá, {nickname}"), theme::bold(28.0), theme::TEXT);
            let text = if alone {
                "Você ainda não participa de nenhum grupo. Peça o link de convite a quem cuida do grupo."
            } else {
                "Escolha um canal na barra lateral para assistir às lives ou transmitir."
            };
            let hint = painter.layout(
                text.to_owned(),
                theme::regular(14.0),
                theme::MUTED,
                (area.width() - 48.0).max(120.0),
            );
            let height = 110.0 + 10.0 + title.size().y + 10.0 + hint.size().y;
            let mut y = area.center().y - height / 2.0;
            let mascot = Rect::from_min_size(pos2(area.center().x - 55.0, y), vec2(110.0, 110.0));
            painter.image(
                logo.id(),
                mascot,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE.gamma_multiply(0.95),
            );
            y += 120.0;
            painter.galley(
                pos2(area.center().x - title.size().x / 2.0, y),
                title.clone(),
                theme::TEXT,
            );
            y += title.size().y + 10.0;
            painter.galley(
                pos2(area.center().x - hint.size().x / 2.0, y),
                hint,
                theme::MUTED,
            );
            if !notice.is_empty() {
                notice_bar(ui, area, notice);
            }
        });
}

/// "Nimbo" com o "bo" na cor principal, como o título da tela de entrada do site.
fn wordmark(ui: &mut Ui) {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::hover());
    let painter = ui.painter();
    let first = painter.layout_no_wrap("Nim".to_owned(), theme::bold(40.0), theme::TEXT);
    let second = painter.layout_no_wrap("bo".to_owned(), theme::bold(40.0), theme::PRIMARY);
    let x = row.center().x - (first.size().x + second.size().x) / 2.0;
    let y = row.center().y - first.size().y / 2.0;
    let split = x + first.size().x;
    painter.galley(pos2(x, y), first, theme::TEXT);
    painter.galley(pos2(split, y), second, theme::PRIMARY);
}

/// Botão branco "Entrar com Google" (`.google-button` no site).
fn google_button(ui: &mut Ui) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
    let painter = ui.painter();
    let fill = if response.hovered() {
        Color32::from_rgb(0xf1, 0xf3, 0xf9)
    } else {
        Color32::WHITE
    };
    painter.rect_filled(rect, 10.0, fill);
    let dark = Color32::from_rgb(0x1f, 0x23, 0x33);
    let label = painter.layout_no_wrap("Entrar com Google".to_owned(), theme::semibold(14.0), dark);
    let mark = painter.layout_no_wrap(
        "G".to_owned(),
        theme::bold(17.0),
        Color32::from_rgb(0x19, 0x76, 0xd2),
    );
    let x = rect.center().x - (mark.size().x + 10.0 + label.size().x) / 2.0;
    let label_x = x + mark.size().x + 10.0;
    painter.galley(pos2(x, rect.center().y - mark.size().y / 2.0), mark, dark);
    painter.galley(
        pos2(label_x, rect.center().y - label.size().y / 2.0),
        label,
        dark,
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// Botão discreto (`.button.ghost` no site).
fn ghost_button(ui: &mut Ui, label: &str) -> bool {
    let text = ui
        .painter()
        .layout_no_wrap(label.to_owned(), theme::semibold(14.0), theme::TEXT);
    let (rect, response) = ui.allocate_exact_size(vec2(text.size().x + 32.0, 38.0), Sense::click());
    let fill = if response.hovered() {
        theme::SURFACE_3
    } else {
        theme::SURFACE_2
    };
    ui.painter().rect_filled(rect, 8.0, fill);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        theme::semibold(14.0),
        theme::TEXT,
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_window_never_asks_for_the_front() {
        assert!(Args::default().may_take_front());
        let off_screen = Args {
            background: true,
            ..Args::default()
        };
        assert!(!off_screen.may_take_front());
        let presses = Args {
            press: Some("1000:screen".to_owned()),
            ..Args::default()
        };
        assert!(!presses.may_take_front());
    }

    #[test]
    fn a_shortcut_test_only_sees_the_windows_it_names() {
        // Fora de teste vale a lista de verdade.
        assert_eq!(Args::default().test_windows(), None);
        let named = Args {
            press: Some("1000:screen".to_owned()),
            front: Some(10),
            games: vec![20, 30],
            ..Args::default()
        };
        assert_eq!(named.test_windows(), Some(vec![10, 20, 30]));
        // A janela do próprio Nimbo na frente não é uma janela para transmitir; sem nenhuma
        // indicada, o teste não enxerga janela nenhuma.
        let own = Args {
            press: Some("1000:screen".to_owned()),
            front: Some(shortcuts::OWN_WINDOW),
            ..Args::default()
        };
        assert_eq!(own.test_windows(), Some(Vec::new()));
    }

    #[test]
    fn a_test_press_can_name_its_own_front_window() {
        let args = Args {
            press: Some("1000:screen@10; 2000:screen@20;3000:screen;4000:leave@nimbo".to_owned()),
            front: Some(10),
            games: vec![30],
            ..Args::default()
        };
        let at = Duration::from_millis;
        assert_eq!(
            args.test_presses(),
            [
                (at(1000), Shortcut::Screen, Some(10)),
                (at(2000), Shortcut::Screen, Some(20)),
                // Sem janela no toque: vale a de `--front`.
                (at(3000), Shortcut::Screen, None),
                (at(4000), Shortcut::Leave, Some(shortcuts::OWN_WINDOW)),
            ]
        );
        // As janelas dos toques entram na conta do teste, uma vez cada; a do Nimbo, não.
        assert_eq!(args.test_windows(), Some(vec![10, 20, 30]));
        // Passo torto é ignorado.
        let odd = Args {
            press: Some("abc:screen;1000:voar;1000:screen@x".to_owned()),
            ..Args::default()
        };
        assert!(odd.test_presses().is_empty());
    }
}
