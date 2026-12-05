//! Há quanto tempo ninguém mexe no computador: teclado ou mouse, em qualquer programa (o mesmo
//! `GetLastInputInfo` do app oficial). É o relógio do ausente automático: quem está jogando com o
//! Nimbo atrás do jogo está mexendo, e quem largou o computador com o Nimbo na frente, não.

use std::time::Duration;

use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

pub fn system_idle() -> Duration {
    let mut last = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: `last` é uma estrutura válida, com o tamanho preenchido, e vive até a chamada voltar.
    if !unsafe { GetLastInputInfo(&mut last) }.as_bool() {
        // Sem resposta do Windows, ninguém é marcado como ausente.
        return Duration::ZERO;
    }
    // SAFETY: função sem argumentos nem estado; só lê o relógio do sistema.
    let now = unsafe { GetTickCount() };
    // Os dois contadores dão a volta juntos (a cada ~49 dias): a diferença continua certa.
    Duration::from_millis(u64::from(now.wrapping_sub(last.dwTime)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_time_is_less_than_the_counter_wrap() {
        assert!(system_idle() < Duration::from_secs(49 * 24 * 60 * 60));
    }
}
