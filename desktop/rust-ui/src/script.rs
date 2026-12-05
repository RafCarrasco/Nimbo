//! Roteiro de cliques e teclas para os testes sem mão humana (`--clicks`). Os eventos entram na
//! entrada do egui como se viessem do mouse e do teclado, então passam pelo mesmo caminho dos
//! cliques de verdade (botão direito abre o menu, a caixa marca o cargo, Salvar grava no banco).
//!
//! Formato: passos separados por `;`, cada um `ms:tipo:valor`, com `ms` contado da abertura do app:
//! `1500:dir:120,173` (botão direito), `2500:esq:390,360` (esquerdo), `3000:duplo:700,400`,
//! `3500:tecla:Escape` (ou com Ctrl, Alt e Shift: `3500:tecla:Ctrl+Shift+L`), `4000:texto:Novo nome`,
//! `4500:tudo` (Ctrl+A), `5000:mover:120,143` (só passa o mouse), `5500:arrastar:60,150>60,300`
//! (aperta, leva e solta), `6000:segurar:60,150>60,300` (aperta e leva, sem soltar: a foto pega o
//! arrasto no meio) e `7000:soltar:60,300`. Tecla segurada: `3000:segurar-tecla:Ctrl+Shift+F9`
//! (aperta e não solta) e `4500:soltar-tecla:F9`.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, pos2};

enum Step {
    Click(PointerButton, Pos2),
    Move(Pos2),
    /// Aperta no primeiro ponto e leva até o segundo; solta lá se o terceiro campo mandar.
    Drag(Pos2, Pos2, bool),
    Release(Pos2),
    Double(Pos2),
    Key(Key, Modifiers),
    /// Só aperta (`true`) ou só solta (`false`) a tecla: uma tecla segurada.
    KeyHalf(Key, Modifiers, bool),
    Text(String),
}

/// `Ctrl+Shift+F9`: a tecla e os modificadores.
fn keys(text: &str) -> Option<(Key, Modifiers)> {
    let mut parts: Vec<&str> = text.split('+').map(str::trim).collect();
    let key = Key::from_name(parts.pop()?)?;
    let mut modifiers = Modifiers::NONE;
    for part in parts {
        modifiers |= match part {
            "Ctrl" => Modifiers::CTRL,
            "Alt" => Modifiers::ALT,
            "Shift" => Modifiers::SHIFT,
            _ => return None,
        };
    }
    Some((key, modifiers))
}

pub struct Script {
    steps: VecDeque<(Duration, Step)>,
    /// Eventos já gerados, um lote por quadro (apertar e soltar em quadros diferentes).
    frames: VecDeque<Vec<Event>>,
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
                "tecla" => {
                    let (key, modifiers) = keys(value)?;
                    Step::Key(key, modifiers)
                }
                "segurar-tecla" => {
                    let (key, modifiers) = keys(value)?;
                    Step::KeyHalf(key, modifiers, true)
                }
                "soltar-tecla" => {
                    let (key, modifiers) = keys(value)?;
                    Step::KeyHalf(key, modifiers, false)
                }
                "tudo" => Step::Key(Key::A, Modifiers::COMMAND),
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
            match step {
                Step::Click(button, pos) => {
                    self.frames.push_back(vec![Event::PointerMoved(pos)]);
                    self.frames.push_back(vec![press(pos, button, true)]);
                    self.frames.push_back(vec![press(pos, button, false)]);
                }
                Step::Double(pos) => {
                    self.frames.push_back(vec![Event::PointerMoved(pos)]);
                    for _ in 0..2 {
                        self.frames
                            .push_back(vec![press(pos, PointerButton::Primary, true)]);
                        self.frames
                            .push_back(vec![press(pos, PointerButton::Primary, false)]);
                    }
                }
                Step::Key(key, modifiers) => {
                    let event = |pressed| Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers,
                    };
                    self.frames.push_back(vec![event(true)]);
                    self.frames.push_back(vec![event(false)]);
                }
                Step::KeyHalf(key, modifiers, pressed) => self.frames.push_back(vec![Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers,
                }]),
                Step::Text(text) => self.frames.push_back(vec![Event::Text(text)]),
                Step::Move(pos) => self.frames.push_back(vec![Event::PointerMoved(pos)]),
                Step::Drag(from, to, release) => {
                    self.frames.push_back(vec![Event::PointerMoved(from)]);
                    self.frames
                        .push_back(vec![press(from, PointerButton::Primary, true)]);
                    // Aos poucos, como a mão: o arrasto só começa depois de alguns pixels.
                    const STEPS: u8 = 12;
                    for i in 1..=STEPS {
                        let pos = from + (to - from) * (f32::from(i) / f32::from(STEPS));
                        self.frames.push_back(vec![Event::PointerMoved(pos)]);
                    }
                    if release {
                        self.frames
                            .push_back(vec![press(to, PointerButton::Primary, false)]);
                    }
                }
                Step::Release(pos) => {
                    self.frames.push_back(vec![Event::PointerMoved(pos)]);
                    self.frames
                        .push_back(vec![press(pos, PointerButton::Primary, false)]);
                }
            }
        }
        if let Some(events) = self.frames.pop_front() {
            input.events.extend(events);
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
        assert!(matches!(
            held.steps[0].1,
            Step::KeyHalf(Key::F9, modifiers, true) if modifiers == Modifiers::CTRL | Modifiers::SHIFT
        ));
        assert!(matches!(held.steps[1].1, Step::KeyHalf(Key::F9, _, false)));
        assert!(Script::parse("100:segurar-tecla:Hyper+F9").is_none());
    }
}
