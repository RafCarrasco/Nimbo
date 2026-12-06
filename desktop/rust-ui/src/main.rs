//! Nimbo nativo: a interface desenhada em Rust (egui), sem navegador embutido.
//!
//! Em construção, numa branch à parte. O app oficial continua sendo `desktop/rust-app` (o site
//! dentro do WebView2); este aqui só substitui o outro quando fizer tudo o que ele faz.
//! Ver `docs/rust-app.md`, seção "App full Rust".
//!
//! Uso nesta etapa:
//!   nimbo-native --dev-user owner [--join <id do canal>] [--screenshot foto.png]
//!     conta de teste dos emuladores (`npm run emulators`), sem passar pelo navegador
//!   nimbo-native
//!     emuladores, com o login pelo navegador (`npm run dev:local` precisa estar no ar)
//!   nimbo-native --production
//!     Firebase de verdade, com a conta Google de quem usa. Ainda em validação.
//!
//!   nimbo-native --dev-user ana --invite <link ou código>
//!     entra já com o convite de um grupo: o pedido vai para a fila de quem cuida dele
//!
//! Para testar lives sem clicar (sempre com `--mute`: nenhum som audível em teste):
//!   nimbo-native --dev-user a --join geral --broadcast <janela> [--sound] [--stats] [--exit-after 60]
//!     transmite a janela (o identificador dela no Windows) assim que entra no canal
//!   nimbo-native --dev-user b --join geral --watch-all --mute [--stats] [--shot-after 30 --screenshot foto.png]
//!     abre no palco toda live do canal; `--cpu-video` troca o desenho pela conversão na CPU

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use winit::platform::windows::EventLoopBuilderExtWindows;

mod admin;
mod app;
mod background;
mod card;
mod clock;
mod custom_status;
mod dialogs;
mod emoji;
mod group_panel;
mod idle;
mod images;
mod listen;
mod live;
// O login pelo navegador é o do app atual, sem cópia: mesma porta local, mesmo código de uso único.
#[allow(dead_code)]
#[path = "../../rust-app/src/login.rs"]
mod login;
mod menu;
mod notify;
mod ops;
mod people;
mod picker;
mod prefs;
mod script;
mod session_store;
mod settings;
mod shortcuts;
mod sidebar;
mod source;
mod stage;
mod theme;
mod typed;
mod user_settings;
mod video;
mod welcome;
mod widgets;

fn main() -> eframe::Result {
    let mut args = app::Args::default();
    let (mut position, mut size) = (None, [1280.0, 800.0]);
    let pair = |text: &str| -> Option<[f32; 2]> {
        let (a, b) = text.split_once(',')?;
        Some([a.trim().parse().ok()?, b.trim().parse().ok()?])
    };
    let mut list = std::env::args().skip(1);
    while let Some(arg) = list.next() {
        match arg.as_str() {
            "--dev-user" => args.dev_user = list.next(),
            "--screenshot" => args.screenshot = list.next().map(Into::into),
            "--join" => args.join = list.next(),
            "--production" => args.production = true,
            "--login" => args.login = true,
            "--broadcast" => args.broadcast = list.next().and_then(|window| window.parse().ok()),
            "--sound" => args.sound = true,
            "--mute" => args.mute = true,
            "--watch-all" => args.watch_all = true,
            "--stats" => args.stats = true,
            "--exit-after" => {
                args.exit_after = list.next().and_then(|seconds| seconds.parse().ok())
            }
            "--shot-after" => {
                args.shot_after = list.next().and_then(|seconds| seconds.parse().ok())
            }
            // Ausente automático depois de tantos segundos (para testar; no uso normal são 10 min) e,
            // com `--idle-window`, contando só o que acontece na janela (o roteiro de cliques conta
            // como mexer) em vez do computador inteiro.
            "--idle-after" => {
                args.idle_after = list.next().and_then(|seconds| seconds.parse().ok())
            }
            "--idle-window" => args.idle_window = true,
            "--cpu-video" => args.cpu_video = true,
            "--pick" => args.pick = true,
            // Telas abertas sem clicar, para as fotos de teste (ver `Args` em app.rs).
            "--open-admin" => args.open_admin = list.next(),
            "--open-role" => args.open_role = list.next(),
            "--role-tab" => args.role_tab = list.next(),
            "--open-settings" => args.open_settings = list.next(),
            "--open-menu" => args.open_menu = list.next(),
            "--no-auto-open" => args.no_auto_open = true,
            "--clicks" => args.clicks = list.next(),
            // Toques de atalho global sem tocar no teclado: "ms:ação" separados por `;` (as ações são
            // `screen`, `leave` e `show`). A janela não vem para a frente de verdade nesses testes.
            // Um toque pode dizer a janela "da frente" dele: "ms:ação@janela" (o identificador, ou
            // `nimbo`); sem isso vale a de `--front`.
            "--press" => args.press = list.next(),
            // A janela que os toques de teste tratam como "a da frente": o identificador dela no
            // Windows, ou `nimbo` para a do próprio app. Sem isto, nenhuma: a janela da frente de
            // verdade nunca entra num teste.
            "--front" => {
                args.front = list.next().and_then(|window| match window.as_str() {
                    "nimbo" => Some(shortcuts::OWN_WINDOW),
                    window => window.parse().ok(),
                })
            }
            // As janelas que os toques de teste podem achar como "o jogo aberto" (identificadores
            // separados por vírgula). Num teste de atalho só entram na conta a da frente e estas.
            "--games" => {
                args.games = list
                    .next()
                    .map(|text| {
                        text.split(',')
                            .filter_map(|window| window.trim().parse().ok())
                            .collect()
                    })
                    .unwrap_or_default()
            }
            // Aviso de live: uma linha de JSON por aviso (o texto, o que o "Assistir" faria e se a
            // notificação do Windows seria mostrada), e nenhuma notificação de verdade na tela de
            // quem usa o computador.
            "--log-alerts" => args.log_alerts = true,
            "--fullscreen-in-window" => args.windowed_fullscreen = true,
            "--site" => args.site = list.next(),
            // Convite de um grupo (o link ou o código), como abrir `?convite=` no site.
            "--invite" => args.invite = list.next(),
            // Barra de pessoas aberta ou fechada, sem depender do tamanho da janela.
            "--people" => args.people = Some(true),
            "--no-people" => args.people = Some(false),
            // Onde abrir a janela ("x,y") e de que tamanho ("largura,altura"): os testes abrem fora da
            // tela, para não aparecer para quem está usando o computador. Aberta assim a janela não
            // recebe o foco (`background.rs`) nem o pede depois (`Args::may_take_front`).
            "--position" => position = list.next().and_then(|text| pair(&text)),
            "--size" => size = list.next().and_then(|text| pair(&text)).unwrap_or(size),
            _ => {}
        }
    }
    let icon = image::load_from_memory(include_bytes!("../../../public/nimbo-icon-64.png"))
        .map(|img| img.to_rgba8())
        .map(|img| egui::IconData {
            width: img.width(),
            height: img.height(),
            rgba: img.into_raw(),
        })
        .unwrap_or_default();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Nimbo")
        .with_inner_size(size)
        .with_min_inner_size([760.0, 520.0])
        .with_icon(icon);
    if let Some(at) = position {
        // Fora da tela, sem foco e sem botão na barra de tarefas (ver `background.rs`).
        viewport = viewport
            .with_position(at)
            .with_active(false)
            .with_taskbar(false);
        args.background = true;
    }
    let options = eframe::NativeOptions {
        viewport,
        // As teclas de um atalho sendo gravado são lidas na mensagem do Windows, um passo antes
        // de a janela recebê-las (`typed.rs`).
        event_loop_builder: Some(Box::new(|builder| {
            builder.with_msg_hook(typed::on_message);
        })),
        ..Default::default()
    };
    eframe::run_native(
        "Nimbo",
        options,
        Box::new(|cc| Ok(Box::new(app::Nimbo::new(cc, args)))),
    )
}
