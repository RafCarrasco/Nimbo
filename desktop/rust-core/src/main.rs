//! `nimbo-core`: ferramenta de teste do miolo, sem interface. Só fala com os emuladores locais.
//!
//! - `nimbo-core watch <conta> <caminho>...`: entra como a conta de teste (a mesma de `?devUser=`
//!   no site) e imprime cada mudança dos caminhos, uma linha de JSON por vez.
//! - `nimbo-core sidebar <conta> [segundos]`: imprime a barra lateral que essa conta enxerga (categorias,
//!   canais e quem está em cada um), para comparar com o site.
//! - `nimbo-core people <conta> [segundos]`: imprime a barra de pessoas que essa conta enxerga (quem
//!   está online, em que canal, quem está offline e há quanto tempo), para comparar com o site.
//! - `nimbo-core alerts <conta> <canal|-> [segundos] [--off] [--mute <uid>]...`: entra no canal como a
//!   conta (`-`: fica fora de qualquer canal) e imprime, uma linha de JSON por vez, cada aviso de live
//!   que essa conta receberia (`alerts.rs`). `--off` é o interruptor "Aviso de live" desligado e
//!   `--mute` o sino de uma pessoa desligado.
//! - `nimbo-core golive <conta> <canal> [segundos]`: entra no canal como a conta, anuncia uma live de
//!   tela (sem vídeo: só o anúncio) pelo tempo dado e sai. É a outra ponta do teste do aviso.
//! - `nimbo-core probe`: abre a conexão com o banco de verdade, sem conta: confere o caminho de rede
//!   (TLS, boas-vindas, troca de máquina) e que as regras recusam quem não entrou. Não lê nem grava nada.
//! - `nimbo-core selftest`: confere o protocolo contra o emulador (ver `selftest.rs`).

mod selftest;

use std::time::Duration;

use nimbo_core::auth;
use nimbo_core::config::Project;
use nimbo_core::rtdb::{Db, Event};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("watch") if args.len() >= 3 => watch(&args[1], &args[2..]),
        Some("sidebar") if args.len() >= 2 => sidebar(&args[1], args.get(2).and_then(|s| s.parse().ok()).unwrap_or(3)),
        Some("people") if args.len() >= 2 => people(&args[1], args.get(2).and_then(|s| s.parse().ok()).unwrap_or(3)),
        Some("alerts") if args.len() >= 3 => alerts(&args[1], &args[2], &args[3..]),
        Some("golive") if args.len() >= 3 => golive(&args[1], &args[2], args.get(3).and_then(|s| s.parse().ok()).unwrap_or(5)),
        Some("probe") => probe(),
        Some("selftest") => selftest::run(),
        _ => Err("uso: nimbo-core watch <conta> <caminho>... | nimbo-core sidebar <conta> [segundos] | nimbo-core people <conta> [segundos] | nimbo-core alerts <conta> <canal|-> [segundos] [--off] [--mute <uid>]... | nimbo-core golive <conta> <canal> [segundos] | nimbo-core probe | nimbo-core selftest".into()),
    };
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn watch(name: &str, paths: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let project = Project::emulator();
    let session = auth::sign_in_google(&project, &auth::dev_credential(name), "")?;
    println!(
        "{}",
        serde_json::json!({ "conta": session.email, "uid": session.uid })
    );
    let db = Db::connect(&project);
    db.set_token(Some(session.id_token));
    for path in paths {
        let label = path.clone();
        db.listen(path, move |event| match event {
            Event::Value(value) => println!(
                "{}",
                serde_json::json!({ "caminho": label, "valor": value })
            ),
            Event::Denied(reason) => println!(
                "{}",
                serde_json::json!({ "caminho": label, "recusado": reason })
            ),
        });
    }
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

/// A barra lateral em texto, com as mesmas contas do site (Sidebar.tsx): o que aparece, em que ordem.
fn sidebar(name: &str, seconds: u64) -> Result<(), Box<dyn std::error::Error>> {
    let project = Project::emulator();
    let session = auth::sign_in_google(&project, &auth::dev_credential(name), "")?;
    let db = Db::connect(&project);
    db.set_token(Some(session.id_token));
    let community = nimbo_core::community::Community::start(&db, &session.uid, || {});
    std::thread::sleep(Duration::from_secs(seconds));
    let data = community.snapshot();
    println!(
        "{} · {}{}",
        session.email,
        data.level.label(),
        if data.loaded {
            ""
        } else {
            " · ainda carregando"
        }
    );
    let uid = session.uid.as_str();
    let staff = data.level.is_staff();
    for (category_id, category) in data.ordered_categories() {
        let channels: Vec<_> = data
            .ordered_channels()
            .into_iter()
            .filter(|(id, c)| {
                c.enabled
                    && c.category_id == *category_id
                    && (data.owner || data.channel_allowed(id, uid))
            })
            .collect();
        if !data.owner
            && (!data.category_allowed(category_id, uid) || (!staff && channels.is_empty()))
        {
            continue;
        }
        let lock = data.restricted_label(
            data.category_access.get(category_id).copied(),
            data.category_roles.get(category_id),
        );
        println!(
            "{}{}",
            category.name.to_uppercase(),
            if lock.is_empty() {
                String::new()
            } else {
                format!(" [{lock}]")
            }
        );
        for (id, channel) in channels {
            let allowed = data.channel_allowed(id, uid);
            let lock = data.restricted_label(
                data.channel_access.get(id).copied(),
                data.channel_roles.get(id),
            );
            println!(
                "  {}{}{}",
                channel.name,
                if allowed { "" } else { " (trancado)" },
                if lock.is_empty() {
                    String::new()
                } else {
                    format!(" [{lock}]")
                }
            );
            let Some(here) = data.presence.get(id).filter(|_| allowed) else {
                continue;
            };
            for member in &here.members {
                let known = data.profiles.get(member);
                if member != uid && known.is_none() && !(staff && !data.resolving.contains(member))
                {
                    continue;
                }
                let live = here.streams.get(member).copied().unwrap_or_default();
                println!(
                    "    {}{}{}{}",
                    known.map_or("Sessão sem perfil", String::as_str),
                    if member == uid { " (você)" } else { "" },
                    if live.screen || live.camera {
                        " AO VIVO"
                    } else {
                        ""
                    },
                    data.role_color(member)
                        .map(|c| format!(" {c}"))
                        .unwrap_or_default(),
                );
            }
        }
    }
    Ok(())
}

/// A barra de pessoas em texto (MemberList.tsx): quem esta conta pode ver, online e offline. A conta
/// não marca presença aqui: só lê.
fn people(name: &str, seconds: u64) -> Result<(), Box<dyn std::error::Error>> {
    let project = Project::emulator();
    let session = auth::sign_in_google(&project, &auth::dev_credential(name), "")?;
    let db = Db::connect(&project);
    db.set_token(Some(session.id_token));
    let community = nimbo_core::community::Community::start(&db, &session.uid, || {});
    std::thread::sleep(Duration::from_secs(seconds));
    let data = community.snapshot();
    println!(
        "{} · {}{}",
        session.email,
        data.level.label(),
        if data.loaded {
            ""
        } else {
            " · ainda carregando"
        }
    );
    for (id, def, perms) in data.managed_roles() {
        println!(
            "cuida de {} ({id}){}{}",
            def.name,
            if perms.accept {
                " · aceita pedidos"
            } else {
                ""
            },
            if perms.members {
                " · cuida das pessoas"
            } else {
                ""
            },
        );
    }
    let list = data.people();
    let now = db.server_now_ms();
    for (title, online) in [("ONLINE", true), ("OFFLINE", false)] {
        let group: Vec<_> = list.iter().filter(|p| p.online == online).collect();
        if group.is_empty() {
            continue;
        }
        println!("{title} — {}", group.len());
        for person in group {
            let status = match (&person.channel, person.live, online) {
                (Some((_, channel)), true, _) => format!(" · ao vivo em {channel}"),
                (Some((_, channel)), false, _) => format!(" · em {channel}"),
                (None, ..) if person.invisible => " · invisível para os outros".to_owned(),
                (None, _, true) => person
                    .status
                    .map(|status| format!(" · {}", status.label().to_lowercase()))
                    .unwrap_or_default(),
                (None, _, false) if person.seen > 0.0 => format!(
                    " · visto {}",
                    nimbo_core::community::seen_ago(person.seen, now)
                ),
                _ => String::new(),
            };
            println!(
                "  {}{}{status}{}",
                person.name,
                if person.id == session.uid {
                    " (você)"
                } else {
                    ""
                },
                person
                    .color
                    .as_deref()
                    .map(|c| format!(" {c}"))
                    .unwrap_or_default(),
            );
        }
    }
    Ok(())
}

/// Os avisos de live que a conta receberia, conectada no canal dado (ou fora de qualquer canal),
/// pela mesma regra do app (`alerts::Nearby`). Entra no canal de verdade, como o app.
fn alerts(name: &str, channel: &str, rest: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    use nimbo_core::alerts::{Choices, Nearby};
    use nimbo_core::room::Room;
    use std::collections::BTreeSet;
    use std::time::Instant;

    let mut seconds = 10;
    let mut enabled = true;
    let mut muted = BTreeSet::new();
    let mut rest = rest.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--off" => enabled = false,
            "--mute" => muted.extend(rest.next().cloned()),
            other => seconds = other.parse().map_err(|_| format!("não entendi: {other}"))?,
        }
    }
    let project = Project::emulator();
    let session = auth::sign_in_google(&project, &auth::dev_credential(name), "")?;
    let db = Db::connect(&project);
    db.set_token(Some(session.id_token));
    let community = nimbo_core::community::Community::start(&db, &session.uid, || {});
    let room = match channel {
        "-" => None,
        id => Some(Room::join(&db, &session.uid, id, "teste do aviso", || {})?),
    };
    println!(
        "{}",
        serde_json::json!({
            "conta": session.email,
            "uid": session.uid,
            "conectada_em": room.as_ref().map(Room::id),
            "aviso_de_live": enabled,
            "sinos_desligados": muted,
        })
    );
    let mut nearby = Nearby::default();
    let started = Instant::now();
    let mut told = 0;
    while started.elapsed() < Duration::from_secs(seconds) {
        let choices = Choices {
            enabled,
            muted: &muted,
        };
        let connected = room.as_ref().map(Room::id);
        for alert in nearby.check(
            &community.snapshot(),
            connected,
            &choices,
            db.server_now_ms(),
        ) {
            told += 1;
            println!(
                "{}",
                serde_json::json!({
                    "aviso": alert.text,
                    "assistir": { "canal": alert.channel, "pessoa": alert.uid, "tipo": alert.kind },
                    "aos_s": (started.elapsed().as_secs_f64() * 10.0).round() / 10.0,
                })
            );
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    println!("{}", serde_json::json!({ "avisos": told }));
    if let Some(room) = room {
        room.leave();
    }
    db.close();
    Ok(())
}

/// A outra ponta do teste do aviso: a conta entra no canal, anuncia uma live de tela e sai.
fn golive(name: &str, channel: &str, seconds: u64) -> Result<(), Box<dyn std::error::Error>> {
    use nimbo_core::room::Room;

    let project = Project::emulator();
    let session = auth::sign_in_google(&project, &auth::dev_credential(name), "")?;
    let db = Db::connect(&project);
    db.set_token(Some(session.id_token));
    let room = Room::join(&db, &session.uid, channel, "teste do aviso", || {})?;
    let stream_id = format!("teste-{}", db.server_now_ms());
    room.publish_stream("screen", &stream_id, false, "")?;
    println!(
        "{}",
        serde_json::json!({ "conta": session.email, "uid": session.uid, "ao_vivo_em": channel })
    );
    std::thread::sleep(Duration::from_secs(seconds));
    room.unpublish_stream("screen");
    room.leave();
    db.close();
    println!("{}", serde_json::json!({ "encerrou": channel }));
    Ok(())
}

/// Conexão com o banco de verdade, sem login: tem de conectar e ter a leitura recusada pelas regras.
fn probe() -> Result<(), Box<dyn std::error::Error>> {
    use nimbo_core::rtdb::Status;
    use std::sync::mpsc::channel;
    use std::time::Instant;

    let started = Instant::now();
    let db = Db::connect(&Project::production());
    let (tx, status) = channel();
    db.on_status(move |s| drop(tx.send(s.clone())));
    loop {
        match status.recv_timeout(Duration::from_secs(20)) {
            Ok(Status::Connected(true)) => break,
            Ok(_) => {}
            Err(_) => return Err("não conectou ao banco de verdade em 20 s".into()),
        }
    }
    let connected = started.elapsed();
    let (tx, events) = channel();
    db.listen("community/turn", move |event| drop(tx.send(event.clone())));
    let answer = events
        .recv_timeout(Duration::from_secs(10))
        .map_err(|_| "o servidor não respondeu à leitura")?;
    let offset = db.server_now_ms()
        - std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis() as i64;
    println!(
        "{}",
        serde_json::json!({
            "conectou_em_ms": connected.as_millis() as u64,
            "leitura_sem_login": match &answer { Event::Denied(reason) => format!("recusada ({reason})"), Event::Value(_) => "ENTREGUE (não deveria)".into() },
            "relogio_do_servidor_menos_o_local_ms": offset,
        })
    );
    db.close();
    match answer {
        Event::Denied(_) => Ok(()),
        Event::Value(_) => Err("as regras deixaram ler sem login".into()),
    }
}
