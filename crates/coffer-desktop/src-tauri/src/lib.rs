//! Tauri 2 desktop shell assembly for `Coffer.app`.

mod health_watch;
mod presence;
mod tray;
mod uds_bridge;
mod uninstall;
mod updater;

use tauri::{Manager, RunEvent};

pub fn run_gui() -> Result<(), Box<dyn std::error::Error>> {
    let mut builder = tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(tauri::generate_handler![
            uds_bridge::daemon_request,
            presence::resolve_approval_with_presence,
            presence::reveal_secret_with_presence,
            presence::export_key_with_presence,
            presence::import_key_with_presence,
            presence::approve_pair_with_presence,
            updater::update_check,
            updater::update_install,
            uninstall::uninstall_coffer
        ])
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            tray::setup(app)?;
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.set_focus();
            }
            health_watch::spawn(app.handle().clone());
            updater::spawn_post_upgrade_selfcheck(app.handle().clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        });
    if updater::updater_configured()
        && let Some(pubkey) = option_env!("COFFER_UPDATER_PUBKEY")
    {
        builder = builder.plugin(tauri_plugin_updater::Builder::new().pubkey(pubkey).build());
    }
    let app = builder
        .build(tauri::generate_context!())
        .map_err(|err| Box::new(err) as Box<dyn std::error::Error>)?;
    app.run(|app_handle, event| {
        #[cfg(target_os = "macos")]
        if let RunEvent::Reopen { .. } = event {
            if let Some(window) = app_handle.get_webview_window("main") {
                let _ = window.show();
                let _ = window.set_focus();
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (app_handle, event);
    });
    Ok(())
}
