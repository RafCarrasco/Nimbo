//! Permissões que o app concede à página do Nimbo no navegador embutido, e só a ela (nunca a outra
//! origem). O app não tem a barra de permissões de um navegador: o que não é concedido aqui o
//! WebView2 nega sozinho, sem perguntar.
//!
//! São duas: a câmera, que abre os caminhos de rede das lives (o motivo está em `network.rs`), e
//! as notificações, para o aviso de live aparecer com o Nimbo minimizado ou atrás de outro
//! programa. Medido em 05/12/2026 no app 0.6.1, que não concedia a segunda: ligar "Notificação do
//! Windows" nas configurações voltava para desligado na hora, com a permissão negada.
//!
//! Conceder não liga nada: a notificação continua desligada até a pessoa ligar nas configurações.

use tauri::WebviewWindow;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_PERMISSION_KIND, COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS,
    COREWEBVIEW2_PERMISSION_STATE_ALLOW, ICoreWebView2_13, ICoreWebView2Profile4,
};
use webview2_com::SetPermissionStateCompletedHandler;
use windows::core::{HSTRING, Interface};

/// Concede `kind` à origem do Nimbo no perfil do navegador embutido. A escolha fica guardada no
/// perfil e é refeita a cada partida, então vale também para quem já teve a permissão negada.
/// Falhar só mantém o comportamento padrão do WebView2; `lost` diz, no registro, o que se perde.
pub fn allow(
    window: &WebviewWindow,
    origin: String,
    kind: COREWEBVIEW2_PERMISSION_KIND,
    lost: &'static str,
) {
    let granted = window.with_webview(move |webview| {
        // SAFETY: chamadas COM no navegador embutido, feitas na thread da interface (é onde o
        // Tauri roda este bloco); as interfaces são contadas por referência pelos próprios tipos.
        let result = unsafe {
            (|| -> windows::core::Result<()> {
                let profile = webview
                    .controller()
                    .CoreWebView2()?
                    .cast::<ICoreWebView2_13>()?
                    .Profile()?
                    .cast::<ICoreWebView2Profile4>()?;
                let done = SetPermissionStateCompletedHandler::create(Box::new(move |result| {
                    if let Err(e) = result {
                        eprintln!("[nimbo] permissão não aplicada ({lost}): {e}");
                    }
                    Ok(())
                }));
                profile.SetPermissionState(
                    kind,
                    &HSTRING::from(origin),
                    COREWEBVIEW2_PERMISSION_STATE_ALLOW,
                    &done,
                )
            })()
        };
        if let Err(e) = result {
            eprintln!("[nimbo] {lost} (WebView2 antigo?): {e}");
        }
    });
    if let Err(e) = granted {
        eprintln!("[nimbo] {lost}: {e}");
    }
}

/// As notificações do aviso de live (`src/lib/liveAlerts.ts`, que usa a API de notificação da página).
pub fn notifications(window: &WebviewWindow, origin: String) {
    allow(
        window,
        origin,
        COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS,
        "sem notificações do Windows",
    );
}
