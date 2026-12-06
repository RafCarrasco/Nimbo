//! Roteiro de cliques e teclas para os testes sem mão humana (`--clicks`). Os eventos entram na
//! entrada do egui como se viessem do mouse e do teclado, então passam pelo mesmo caminho dos
//! cliques de verdade (botão direito abre o menu, a caixa marca o cargo, Salvar grava no banco).
//!
//! Formato: passos separados por `;`, cada um `ms:tipo:valor`, com `ms` contado da abertura do app:
//! `1500:dir:120,173` (botão direito), `2500:esq:390,360` (esquerdo), `3000:duplo:700,400`,
//! `3500:tecla:Escape` (ou com Ctrl, Alt e Shift: `3500:tecla:Ctrl+Shift+L`; a tecla também pode vir
//! pelo nome que o atalho guarda, para as que a interface não conhece: `3500:tecla:NumLock`,
//! `3500:tecla:Shift+Numpad5`), `4000:texto:Novo nome`,
//! `4500:tudo` (Ctrl+A), `5000:mover:120,143` (só passa o mouse), `5500:arrastar:60,150>60,300`
//! (aperta, leva e solta), `6000:segurar:60,150>60,300` (aperta e leva, sem soltar: a foto pega o
//! arrasto no meio) e `7000:soltar:60,300`. Tecla segurada: `3000:segurar-tecla:Ctrl+Shift+F9`
//! (aperta e não solta) e `4500:soltar-tecla:F9`.
//!
//! Enquanto a pessoa grava um atalho, a tecla do roteiro vai para a leitura do atalho (`typed.rs`) e
//! não para a interface, como a tecla de verdade. `5000:mensagem:NumLock` vai um passo além: põe na
//! fila da própria janela a mensagem de tecla que o Windows mandaria, para exercitar a leitura de
//! ponta a ponta sem tocar no teclado de quem usa o computador.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, pos2};

use crate::listen;
use crate::shortcuts;
use crate::typed::{self, Typed};

/// Uma tecla do roteiro: a da interface (quando ela conhece a tecla) e a mesma pela posição no
/// teclado, que é o que a gravação de atalho lê.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pressed {
    key: Option<Key>,
    place: Option<listen::Key>,
    modifiers: Modifiers,
}

enum Step {
    Click(PointerButton, Pos2),
    Move(Pos2),
    /// Aperta no primeiro ponto e leva até o segundo; solta lá se o terceiro campo mandar.
    Drag(Pos2, Pos2, bool),
    Release(Pos2),
    Double(Pos2),
    Key(Pressed),
    /// Só aperta (`true`) ou só solta (`false`) a tecla: uma tecla segurada.
    KeyHalf(Pressed, bool),
    /// A tecla chega como mensagem do Windows à própria janela (aperta e solta).
    Message(listen::Key),
    Text(String),
}

/// O que entra num quadro.
enum Frame {
    Events(Vec<Event>),
    /// Uma tecla que desce (`true`) ou sobe.
    Key(Pressed, bool),
    Message(listen::Key, bool),
}

/// `Ctrl+Shift+F9`: a tecla e os modificadores. A tecla vem pelo nome da interface ("L", "Escape")
/// ou pelo que o atalho guarda ("KeyL", "NumLock").
fn keys(text: &str) -> Option<Pressed> {
    let mut parts: Vec<&str> = text.split('+').map(str::trim).collect();
    let name = parts.pop()?;
    let key = Key::from_name(name);
    let place = listen::Key::named(name).or_else(|| {
        key.and_then(shortcuts::code_of)
            .and_then(|code| listen::Key::named(&code))
    });
    if key.is_none() && place.is_none() {
        return None;
    }
    let mut modifiers = Modifiers::NONE;
    for part in parts {
        modifiers |= match part {
            "Ctrl" => Modifiers::CTRL,
            "Alt" => Modifiers::ALT,
            "Shift" => Modifiers::SHIFT,
            _ => return None,
        };
    }
    Some(Pressed {
        key,
        place,
        modifiers,
    })
}

pub struct Script {
    steps: VecDeque<(Duration, Step)>,
    /// O que já foi gerado, um lote por quadro (apertar e soltar em quadros diferentes).
    frames: VecDeque<Frame>,
    started: Instant,
}

fn point(text: &str) -> Option<Pos2> {
    let (x, y) = text.split_once(',')?;
    Some(pos2(x.trim().parse().ok()?, y.trim().parse().ok()?))
}

/// `x1,y1>x2,y2`.
fn path(text: &str) -> Option<(Pos2, Pos2)> {
    let (from, to) = text.split_once('>')?;
    Some((point(from)?, point(to)?))
}

impl Script {
    pub fn parse(text: &str) -> Option<Self> {
        let mut steps = VecDeque::new();
        for part in text
            .split(';')
            .map(str::trim)
            .filter(|part| !part.is_empty())
        {
            let mut fields = part.splitn(3, ':');
            let at = Duration::from_millis(fields.next()?.trim().parse().ok()?);
            let kind = fields.next()?.trim();
            let value = fields.next().unwrap_or("");
            let step = match kind {
                "esq" => Step::Click(PointerButton::Primary, point(value)?),
                "dir" => Step::Click(PointerButton::Secondary, point(value)?),
                "duplo" => Step::Double(point(value)?),
                "mover" => Step::Move(point(value)?),
                "arrastar" => {
                    let (from, to) = path(value)?;
                    Step::Drag(from, to, true)
                }
                "segurar" => {
                    let (from, to) = path(value)?;
                    Step::Drag(from, to, false)
                }
                "soltar" => Step::Release(point(value)?),
                "tecla" => Step::Key(keys(value)?),
                "segurar-tecla" => Step::KeyHalf(keys(value)?, true),
                "soltar-tecla" => Step::KeyHalf(keys(value)?, false),
                "mensagem" => Step::Message(listen::Key::named(value.trim())?),
                "tudo" => Step::Key(Pressed {
                    key: Some(Key::A),
                    place: None,
                    modifiers: Modifiers::COMMAND,
                }),
                "texto" => Step::Text(value.to_owned()),
                _ => return None,
            };
            steps.push_back((at, step));
        }
        Some(Self {
            steps,
            frames: VecDeque::new(),
            started: Instant::now(),
        })
    }

    pub fn done(&self) -> bool {
        self.steps.is_empty() && self.frames.is_empty()
    }

    /// Chamado antes de cada quadro: põe na entrada o que está na hora.
    pub fn feed(&mut self, input: &mut RawInput) {
        // A janela de teste abre sem foco e nunca o pede (tiraria o de quem usa o computador). Para
        // o egui, o roteiro vale como a janela em foco: sem isso uma tecla segurada não conta e
        // gravar um atalho é cancelado na hora. Só dentro do app; o Windows não fica sabendo.
        input.focused = true;
        if self.frames.is_empty()
            && let Some((at, _)) = self.steps.front()
            && self.started.elapsed() >= *at
            && let Some((_, step)) = self.steps.pop_front()
        {
            let press = |pos: Pos2, button: PointerButton, pressed: bool| Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: Modifiers::NONE,
            };
            let mut frame = |events: Vec<Event>| self.frames.push_back(Frame::Events(events));
            match step {
                Step::Click(button, pos) => {
                    frame(vec![Event::PointerMoved(pos)]);
                    frame(vec![press(pos, button, true)]);
                    frame(vec![press(pos, button, false)]);
                }
                Step::Double(pos) => {
                    frame(vec![Event::PointerMoved(pos)]);
                    for _ in 0..2 {
                        frame(vec![press(pos, PointerButton::Primary, true)]);
                        frame(vec![press(pos, PointerButton::Primary, false)]);
                    }
                }
                Step::Key(pressed) => {
                    self.frames.push_back(Frame::Key(pressed, true));
                    self.frames.push_back(Frame::Key(pressed, false));
                }
                Step::KeyHalf(pressed, down) => self.frames.push_back(Frame::Key(pressed, down)),
                Step::Message(key) => {
                    self.frames.push_back(Frame::Message(key, true));
                    self.frames.push_back(Frame::Message(key, false));
                }
                Step::Text(text) => frame(vec![Event::Text(text)]),
                Step::Move(pos) => frame(vec![Event::PointerMoved(pos)]),
                Step::Drag(from, to, release) => {
                    frame(vec![Event::PointerMoved(from)]);
                    frame(vec![press(from, PointerButton::Primary, true)]);
                    // Aos poucos, como a mão: o arrasto só começa depois de alguns pixels.
                    const STEPS: u8 = 12;
                    for i in 1..=STEPS {
                        let pos = from + (to - from) * (f32::from(i) / f32::from(STEPS));
                        frame(vec![Event::PointerMoved(pos)]);
                    }
                    if release {
                        frame(vec![press(to, PointerButton::Primary, false)]);
                    }
                }
                Step::Release(pos) => {
                    frame(vec![Event::PointerMoved(pos)]);
                    frame(vec![press(pos, PointerButton::Primary, false)]);
                }
            }
        }
        match self.frames.pop_front() {
            Some(Frame::Events(events)) => input.events.extend(events),
            Some(Frame::Key(pressed, down)) => {
                // Gravando um atalho, a tecla é dele e não chega à interface, como a de verdade.
                let taken = pressed.place.is_some_and(|key| {
                    typed::push(Typed {
                        key,
                        down,
                        mods: shortcuts::mods_of(pressed.modifiers),
                        win: false,
                    })
                });
                if !taken && let Some(key) = pressed.key {
                    input.events.push(Event::Key {
                        key,
                        physical_key: None,
                        pressed: down,
                        repeat: false,
                        modifiers: pressed.modifiers,
                    });
                }
            }
            Some(Frame::Message(key, down)) => {
                typed::post_for_test(key, down);
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_steps() {
        let script = Script::parse(
            "100:dir:10,20; 200:esq:5,5;300:tecla:Escape;400:texto:a:b;500:tudo;600:duplo:1,2",
        )
        .expect("roteiro");
        assert_eq!(script.steps.len(), 6);
        assert!(matches!(script.steps[3].1, Step::Text(ref text) if text == "a:b"));
        assert!(Script::parse("100:voar:1,1").is_none());
        let drag = Script::parse("100:arrastar:1,2>3,4;200:segurar:1,2>3,4;300:soltar:3,4")
            .expect("arrasto");
        assert!(matches!(
            drag.steps[0].1,
            Step::Drag(from, to, true) if from == pos2(1.0, 2.0) && to == pos2(3.0, 4.0)
        ));
        assert!(matches!(drag.steps[1].1, Step::Drag(_, _, false)));
        assert!(Script::parse("100:arrastar:1,2").is_none());
        let held = Script::parse("100:segurar-tecla:Ctrl+Shift+F9;200:soltar-tecla:F9")
            .expect("tecla segurada");
        let f9 = listen::Key::named("F9");
        assert!(matches!(
            held.steps[0].1,
            Step::KeyHalf(Pressed { key: Some(Key::F9), place, modifiers }, true)
                if place == f9 && modifiers == Modifiers::CTRL | Modifiers::SHIFT
        ));
        assert!(matches!(
            held.steps[1].1,
            Step::KeyHalf(
                Pressed {
                    key: Some(Key::F9),
                    ..
                },
                false
            )
        ));
        assert!(Script::parse("100:segurar-tecla:Hyper+F9").is_none());
    }

    #[test]
    fn a_key_is_named_as_the_interface_or_as_the_shortcut_names_it() {
        let place = |name| listen::Key::named(name);
        // Pelo nome da interface: a posição no teclado vem junto.
        assert_eq!(
            keys("Ctrl+L"),
            Some(Pressed {
                key: Some(Key::L),
                place: place("KeyL"),
                modifiers: Modifiers::CTRL,
            })
        );
        assert_eq!(keys("Escape").and_then(|key| key.place), place("Escape"));
        // Pelo nome que o atalho guarda: a interface junta o 5 do teclado numérico com o da
        // fileira, e a posição diz qual dos dois é.
        assert_eq!(
            keys("Shift+Numpad5"),
            Some(Pressed {
                key: Some(Key::Num5),
                place: place("Numpad5"),
                modifiers: Modifiers::SHIFT,
            })
        );
        assert_ne!(place("Numpad5"), place("Digit5"));
        assert_eq!(keys("NumLock").and_then(|key| key.place), place("NumLock"));
        // Tecla que a interface não conhece (a barra a mais do ABNT2): só pela posição.
        assert_eq!(
            keys("IntlRo"),
            Some(Pressed {
                key: None,
                place: place("IntlRo"),
                modifiers: Modifiers::NONE,
            })
        );
        assert_eq!(keys("Nada"), None);
        let message = Script::parse("100:mensagem:NumLock").expect("mensagem");
        assert!(matches!(message.steps[0].1, Step::Message(key) if Some(key) == place("NumLock")));
        assert!(Script::parse("100:mensagem:Nada").is_none());
    }

    /// O único teste que mexe no que a janela está lendo do teclado (`typed::watch` é do programa
    /// inteiro).
    #[test]
    fn while_a_shortcut_is_recorded_the_key_is_its_and_not_the_interfaces() {
        let run = |text: &str| {
            let mut script = Script::parse(text).expect("roteiro");
            let mut events = Vec::new();
            while !script.done() {
                let mut input = RawInput::default();
                script.feed(&mut input);
                events.extend(input.events);
            }
            events
        };
        let key_events = |events: &[Event]| {
            events
                .iter()
                .filter_map(|event| match event {
                    Event::Key { key, pressed, .. } => Some((*key, *pressed)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        // Fora da gravação: a tecla vai para a interface (a que ela não conhece não vai a lugar
        // nenhum).
        let events = run("0:tecla:Ctrl+IntlRo;0:tecla:F9");
        assert_eq!(key_events(&events), [(Key::F9, true), (Key::F9, false)]);
        assert!(typed::take().is_empty());
        // Gravando: tudo vai para a leitura do atalho, com os modificadores do passo.
        typed::watch(typed::Watch::All);
        let events = run("0:tecla:Ctrl+NumLock;0:segurar-tecla:F9");
        let read = typed::take();
        typed::watch(typed::Watch::Nothing);
        assert!(events.is_empty());
        let (num_lock, f9) = (
            listen::Key::named("NumLock").expect("NumLock"),
            listen::Key::named("F9").expect("F9"),
        );
        let typed = |key, down, mods| Typed {
            key,
            down,
            mods,
            win: false,
        };
        assert_eq!(
            read,
            [
                typed(num_lock, true, listen::CTRL),
                typed(num_lock, false, listen::CTRL),
                typed(f9, true, 0),
            ]
        );
    }
}
