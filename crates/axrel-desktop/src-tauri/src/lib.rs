//! Tauri 2 desktop shell assembly for `Axrel.app`.

mod daemon_control;
mod health_sse;
mod health_watch;
mod presence;
mod tray;
pub mod uds_bridge;
mod uninstall;
mod updater;
mod window_mgr;

use tauri::RunEvent;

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
            presence::consume_pair_with_presence,
            presence::recover_rotation_with_presence,
            presence::rotate_key_with_presence,
            updater::update_check,
            updater::update_install,
            uninstall::uninstall_axrel,
            window_mgr::hide_menubar,
            window_mgr::open_main_window
        ])
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            tray::setup(app)?;
            daemon_control::spawn_ensure_running(app.handle().clone());
            health_watch::spawn(app.handle().clone());
            updater::spawn_post_upgrade_selfcheck(app.handle().clone());
            Ok(())
        })
        .on_window_event(|window, event| match (window.label(), event) {
            (window_mgr::MENUBAR_LABEL, tauri::WindowEvent::CloseRequested { api, .. }) => {
                api.prevent_close();
                let _ = window.hide();
            }
            (window_mgr::MENUBAR_LABEL, tauri::WindowEvent::Focused(false))
                if !window_mgr::is_presence_in_flight() =>
            {
                window_mgr::record_menubar_blur();
                let _ = window.hide();
            }
            // Main window intentionally closes & destroys its WKWebView to keep RSS minimal.
            _ => {}
        });
    if updater::updater_configured()
        && let Some(pubkey) = option_env!("AXREL_UPDATER_PUBKEY")
    {
        builder = builder.plugin(tauri_plugin_updater::Builder::new().pubkey(pubkey).build());
    }
    let app = builder
        .build(tauri::generate_context!())
        .map_err(|err| Box::new(err) as Box<dyn std::error::Error>)?;
    app.run(|app_handle, event| match event {
        RunEvent::ExitRequested { api, code, .. } => {
            if code.is_none() {
                api.prevent_exit();
            }
        }
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => {
            let _ = window_mgr::ensure_main_window(app_handle, None);
        }
        _ => {}
    });
    Ok(())
}
