//! A janela de teste (`--position`): fora da tela e fora do caminho de quem usa o computador.
//!
//! Abrir sem foco e nunca pedir a frente não basta. Uma janela comum, mesmo fora da tela, continua
//! na barra de tarefas, no Alt+Tab e na fila de janelas do Windows: quando a pessoa fecha ou
//! minimiza a janela em que está, ou troca de janela pelo teclado, o foco pode cair na de teste
//! (medido em 05/12/2026: 7 s com o foco, com o dono trocando de janela). Com `WS_EX_NOACTIVATE` a
//! janela não recebe o foco por clique, o Windows não a escolhe quando a da frente fecha ou é
//! minimizada, e ela não entra na barra de tarefas nem no Alt+Tab. Ela também vai para o fim da
//! fila de janelas.
//!
//! A biblioteca de janela reescreve os estilos sempre que algo muda na janela (ao mostrá-la, por
//! exemplo). Por isso `keep_away` é chamada a cada quadro, e só mexe no que estiver faltando.

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumThreadWindows, GWL_EXSTYLE, GetWindowLongPtrW, HWND_BOTTOM, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SetWindowLongPtrW, SetWindowPos, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
};
use windows::core::BOOL;

/// Se a janela já está fora do caminho: não recebe o foco e não pede lugar na barra de tarefas.
fn away(window: HWND) -> bool {
    // SAFETY: consulta sobre um HWND; janela que já fechou devolve zero.
    let style = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32;
    style & WS_EX_NOACTIVATE.0 != 0 && style & WS_EX_APPWINDOW.0 == 0
}

/// Tira a janela do caminho. `true` se precisou mexer.
fn quiet(window: HWND) -> bool {
    if away(window) {
        return false;
    }
    // SAFETY: pedidos sobre um HWND desta thread; se a janela já fechou, o Windows só recusa. Nada
    // aqui ativa a janela nem a muda de lugar ou de tamanho.
    unsafe {
        let style = GetWindowLongPtrW(window, GWL_EXSTYLE);
        let wanted = (style | WS_EX_NOACTIVATE.0 as isize) & !(WS_EX_APPWINDOW.0 as isize);
        SetWindowLongPtrW(window, GWL_EXSTYLE, wanted);
        let _ = SetWindowPos(
            window,
            Some(HWND_BOTTOM),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
    true
}

unsafe extern "system" fn each(window: HWND, changed: LPARAM) -> BOOL {
    if quiet(window) {
        // SAFETY: `changed` é o contador de `keep_away`, vivo durante a enumeração.
        unsafe { *(changed.0 as *mut usize) += 1 };
    }
    true.into()
}

/// Tira do caminho as janelas desta thread. Chamar da thread que desenha, que é a dona da janela
/// do app. Devolve em quantas janelas precisou mexer.
pub fn keep_away() -> usize {
    let mut changed = 0usize;
    // SAFETY: a enumeração é síncrona; o contador vive até ela terminar.
    unsafe {
        let _ = EnumThreadWindows(
            GetCurrentThreadId(),
            Some(each),
            LPARAM(&raw mut changed as isize),
        );
    }
    changed
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WS_EX_APPWINDOW, WS_OVERLAPPED,
    };
    use windows::core::w;

    use super::*;

    #[test]
    fn a_test_window_is_kept_out_of_the_way() {
        // Uma janela de verdade, mas nunca mostrada: nada aparece e nada recebe o foco.
        // SAFETY: cria e destrói uma janela escondida nesta thread, com uma classe do Windows.
        let window = unsafe {
            CreateWindowExW(
                WS_EX_APPWINDOW,
                w!("STATIC"),
                w!("janela de teste"),
                WS_OVERLAPPED,
                0,
                0,
                10,
                10,
                None,
                None,
                None,
                None,
            )
        }
        .expect("janela");
        assert!(!away(window));
        // A biblioteca de janela pode ter outras janelas na mesma thread: todas saem do caminho.
        assert!(keep_away() >= 1);
        assert!(away(window));
        // Já fora do caminho, nada a fazer.
        assert_eq!(keep_away(), 0);
        // Se os estilos forem reescritos (a biblioteca de janela faz isso), volta a valer.
        unsafe { SetWindowLongPtrW(window, GWL_EXSTYLE, WS_EX_APPWINDOW.0 as isize) };
        assert!(!away(window));
        assert_eq!(keep_away(), 1);
        assert!(away(window));
        unsafe {
            let _ = DestroyWindow(window);
        }
    }
}
