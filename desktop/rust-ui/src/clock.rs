//! Datas e horas no relógio deste aparelho, para o que a pessoa lê na tela (o banco guarda instantes,
//! em ms desde 1970).

use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

const MONTHS: [&str; 12] = [
    "janeiro",
    "fevereiro",
    "março",
    "abril",
    "maio",
    "junho",
    "julho",
    "agosto",
    "setembro",
    "outubro",
    "novembro",
    "dezembro",
];

/// Um instante no fuso deste aparelho.
fn local(ms: f64) -> Option<SYSTEMTIME> {
    if !ms.is_finite() || ms < 0.0 {
        return None;
    }
    // O Windows conta de 100 em 100 ns desde 1601.
    let ticks = (ms as u64)
        .checked_mul(10_000)?
        .checked_add(116_444_736_000_000_000)?;
    let file = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut utc, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: os três ponteiros apontam para valores vivos nesta função.
    unsafe {
        FileTimeToSystemTime(&file, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut here).ok()?;
    }
    Some(here)
}

/// "4 de dezembro de 2026", como o site escreve a data de entrada. Vazio para perfis sem data de
/// verdade (antigos, de teste).
pub fn long_date(ms: f64) -> String {
    if ms <= 1e12 {
        return String::new();
    }
    local(ms)
        .and_then(|at| {
            let month = MONTHS.get(usize::from(at.wMonth).checked_sub(1)?)?;
            Some(format!("{} de {month} de {}", at.wDay, at.wYear))
        })
        .unwrap_or_default()
}

/// "18:05".
pub fn hour_minute(ms: f64) -> String {
    local(ms)
        .map(|at| format!("{:02}:{:02}", at.wHour, at.wMinute))
        .unwrap_or_default()
}

/// Quanto falta para a meia-noite daqui, em ms.
pub fn to_midnight_ms() -> f64 {
    // SAFETY: a função só devolve a hora do sistema.
    let now = unsafe { GetLocalTime() };
    let passed = ((f64::from(now.wHour) * 60.0 + f64::from(now.wMinute)) * 60.0
        + f64::from(now.wSecond))
        * 1000.0
        + f64::from(now.wMilliseconds);
    (86_400_000.0 - passed).clamp(0.0, 86_400_000.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_written_like_the_site() {
        // Perfil sem data de verdade: sem a linha.
        assert_eq!(long_date(0.0), "");
        assert_eq!(long_date(1.0), "");
        // 15/06/2026 12:00 UTC: o dia não muda em nenhum fuso do Brasil.
        let noon = 1_781_524_800_000.0;
        let date = long_date(noon);
        assert!(date.ends_with(" de junho de 2026"), "{date}");
        let clock = hour_minute(noon);
        assert!(clock.len() == 5 && clock.ends_with(":00"), "{clock}");
        let left = to_midnight_ms();
        assert!((0.0..=86_400_000.0).contains(&left));
    }
}
