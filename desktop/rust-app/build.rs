fn main() {
    // Declarar os comandos faz o Tauri exigir uma permissão para cada um: sem isso, comando do
    // app fica liberado para qualquer janela. Quem recebe a permissão está em src/main.rs.
    let commands = tauri_build::AppManifest::new().commands(&[
        "sign_in",
        "cancel_sign_in",
        "media_start",
        "media_accept",
        "media_close",
        "media_stop",
        "media_pause",
        "media_state",
        "media_sources",
        "media_thumbnail",
        "media_icon",
        "media_front",
        "watch_update",
        "install_update",
        "check_update",
        "shortcuts_set",
        "focus_window",
        "idle_seconds",
    ]);
    let attributes = tauri_build::Attributes::new().app_manifest(commands);
    if let Err(e) = tauri_build::try_build(attributes) {
        panic!("falha ao preparar o build do Tauri: {e:#}");
    }
}
