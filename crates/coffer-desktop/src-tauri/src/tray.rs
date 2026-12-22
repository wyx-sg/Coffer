//! Native macOS Menu Bar tray icon and context menu.

use tauri::Manager;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

fn tray_image(alert: bool) -> Image<'static> {
    let size = 18u32;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let dx = x as i32 - 9;
            let dy = y as i32 - 9;
            let inside = dx * dx + dy * dy <= 42;
            if inside || (alert && dx * dx + dy * dy <= 60 && y < 8) {
                let idx = ((y * size + x) * 4) as usize;
                if let Some(pixel) = rgba.get_mut(idx..idx + 4) {
                    pixel.copy_from_slice(&[0, 0, 0, 255]);
                }
            }
        }
    }
    Image::new_owned(rgba, size, size)
}

pub fn setup(app: &tauri::App) -> tauri::Result<()> {
    let status = MenuItem::with_id(app, "status", "Coffer daemon", false, None::<&str>)?;
    let open = MenuItem::with_id(app, "open", "Open Coffer", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let updates = MenuItem::with_id(
        app,
        "check_updates",
        "Check for Updates…",
        true,
        None::<&str>,
    )?;
    let restart = MenuItem::with_id(app, "restart_daemon", "Restart Daemon", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Coffer", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&status, &sep, &open, &updates, &restart, &quit])?;
    TrayIconBuilder::with_id("coffer-tray")
        .icon_templated(tray_image(false))
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show_window(app, "main"),
            "check_updates" => show_window(app, "main"),
            "restart_daemon" => {
                let paths = coffer_infra::CofferPaths::default_for_build();
                let sock = if paths.admin_sock().exists() {
                    paths.admin_sock()
                } else {
                    paths.daemon_sock()
                };
                tauri::async_runtime::spawn(async move {
                    let _ = crate::uds_bridge::request_on_socket(
                        &sock,
                        "POST",
                        "/v1/admin/shutdown",
                        Some("{}".to_owned()),
                        None,
                    )
                    .await;
                });
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let app = tray.app_handle();
                if let Some(window) = app.get_webview_window("menubar") {
                    let visible = window.is_visible().unwrap_or(false);
                    if visible {
                        let _ = window.hide();
                    } else {
                        let _ = window.show();
                        let _ = window.set_focus();
                    }
                }
            }
        })
        .build(app)?;
    Ok(())
}

fn show_window(app: &tauri::AppHandle, label: &str) {
    if let Some(window) = app.get_webview_window(label) {
        let _ = window.show();
        let _ = window.set_focus();
    }
}
