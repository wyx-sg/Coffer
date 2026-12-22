//! Native macOS Menu Bar tray icon (Retina @2x Template) and context menu.

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

pub const TRAY_ID: &str = "coffer-tray";

const TRAY_TEMPLATE_PNG: &[u8] = include_bytes!("../icons/tray-template@2x.png");
const TRAY_ALERT_TEMPLATE_PNG: &[u8] = include_bytes!("../icons/tray-alert-template@2x.png");

static ALERT_ACTIVE: AtomicBool = AtomicBool::new(false);

fn fallback_tray_image() -> Image<'static> {
    Image::new_owned(vec![0u8; 4], 1, 1)
}

fn tray_image(alert: bool) -> Image<'static> {
    let bytes = if alert {
        TRAY_ALERT_TEMPLATE_PNG
    } else {
        TRAY_TEMPLATE_PNG
    };
    Image::from_bytes(bytes)
        .map(|img| img.to_owned())
        .unwrap_or_else(|_| fallback_tray_image())
}

/// Dynamically toggle the macOS Template tray icon between normal and alert/pending states.
pub fn set_alert_state(app: &tauri::AppHandle, alert: bool) {
    if ALERT_ACTIVE.swap(alert, Ordering::Relaxed) == alert {
        return;
    }
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_icon_templated(Some(tray_image(alert)));
    }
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
    TrayIconBuilder::with_id(TRAY_ID)
        .icon_templated(tray_image(false))
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => {
                let _ = crate::window_mgr::ensure_main_window(app, None);
            }
            "check_updates" => crate::window_mgr::open_check_updates(app),
            "restart_daemon" => crate::daemon_control::spawn_restart(app.clone()),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                rect,
                position,
                ..
            } = event
            {
                crate::window_mgr::toggle_menubar_anchored(tray.app_handle(), &rect, position);
            }
        })
        .build(app)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_retina_template_icons_decode_at_36x36() {
        let normal = tray_image(false);
        assert_eq!(normal.width(), 36);
        assert_eq!(normal.height(), 36);
        let alert = tray_image(true);
        assert_eq!(alert.width(), 36);
        assert_eq!(alert.height(), 36);
        assert_ne!(normal.rgba(), alert.rgba());
    }
}
