//! Lazy main-window lifecycle and anchored native macOS Menu Bar popover positioning.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use tauri::{
    Emitter, Manager, PhysicalPosition, PhysicalSize, Position, Rect, Size, WebviewUrl,
    WebviewWindowBuilder,
};

pub const MAIN_LABEL: &str = "main";
pub const MENUBAR_LABEL: &str = "menubar";

const MAIN_WIDTH: f64 = 960.0;
const MAIN_HEIGHT: f64 = 640.0;
const MAIN_MIN_WIDTH: f64 = 780.0;
const MAIN_MIN_HEIGHT: f64 = 520.0;
const MENUBAR_DEFAULT_WIDTH: i32 = 360;
const MENUBAR_DEFAULT_HEIGHT: i32 = 540;
const MENUBAR_GAP_LOGICAL: f64 = 4.0;
const MENUBAR_MARGIN_LOGICAL: f64 = 8.0;
const BLUR_DEBOUNCE_MS: u64 = 180;

static LAST_MENUBAR_BLUR_MS: AtomicU64 = AtomicU64::new(0);
static PRESENCE_IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

pub struct PresenceFlightGuard;

impl PresenceFlightGuard {
    #[must_use]
    pub fn enter() -> Self {
        PRESENCE_IN_FLIGHT.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for PresenceFlightGuard {
    fn drop(&mut self) {
        let _ = PRESENCE_IN_FLIGHT.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |v| {
            Some(v.saturating_sub(1))
        });
    }
}

#[must_use]
pub fn is_presence_in_flight() -> bool {
    PRESENCE_IN_FLIGHT.load(Ordering::SeqCst) > 0
}

pub fn refocus_menubar_if_visible(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window(MENUBAR_LABEL)
        && window.is_visible().unwrap_or(false)
    {
        let _ = window.set_focus();
    }
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

pub fn record_menubar_blur() {
    LAST_MENUBAR_BLUR_MS.store(now_millis(), Ordering::Relaxed);
}

fn recently_blurred(now_ms: u64, last_ms: u64, threshold_ms: u64) -> bool {
    last_ms > 0 && now_ms.saturating_sub(last_ms) <= threshold_ms
}

/// Lazily create (or focus existing) main window, optionally navigating to a hash route.
pub fn ensure_main_window(app: &tauri::AppHandle, route: Option<&str>) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window(MAIN_LABEL) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        if let Some(target) = route {
            let _ = app.emit("axrel://navigate", target);
        }
        return Ok(());
    }
    let url = match route {
        Some(target) => {
            let clean = target.trim_start_matches('#');
            if clean.starts_with('/') {
                format!("index.html#{clean}")
            } else {
                format!("index.html#/{clean}")
            }
        }
        None => "index.html".to_owned(),
    };
    let mut builder = WebviewWindowBuilder::new(app, MAIN_LABEL, WebviewUrl::App(url.into()))
        .title("Axrel")
        .inner_size(MAIN_WIDTH, MAIN_HEIGHT)
        .min_inner_size(MAIN_MIN_WIDTH, MAIN_MIN_HEIGHT)
        .visible(true);
    #[cfg(target_os = "macos")]
    {
        builder = builder
            .title_bar_style(tauri::TitleBarStyle::Overlay)
            .hidden_title(true);
    }
    let window = builder.build()?;
    let _ = window.set_focus();
    Ok(())
}

/// Open/focus main window on Settings → About and immediately trigger an update check.
pub fn open_check_updates(app: &tauri::AppHandle) {
    let existed = app.get_webview_window(MAIN_LABEL).is_some();
    if ensure_main_window(app, Some("/settings/about?check=1")).is_ok() && existed {
        let _ = app.emit("axrel://check-updates", serde_json::json!({}));
    }
}

/// Pure anchor geometry in physical pixels: center `win` directly beneath `tray`,
/// clamped to the active monitor's safe work area.
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn compute_menubar_anchor(
    tray_x: i32,
    tray_y: i32,
    tray_w: i32,
    tray_h: i32,
    win_w: i32,
    win_h: i32,
    work_x: i32,
    work_y: i32,
    work_w: i32,
    work_h: i32,
    gap: i32,
    margin: i32,
) -> (i32, i32) {
    let center_x = tray_x.saturating_add(tray_w / 2);
    let ideal_x = center_x.saturating_sub(win_w / 2);
    let min_x = work_x.saturating_add(margin);
    let max_x = work_x
        .saturating_add(work_w)
        .saturating_sub(win_w)
        .saturating_sub(margin)
        .max(min_x);
    let x = ideal_x.clamp(min_x, max_x);

    let below_tray = tray_y.saturating_add(tray_h).saturating_add(gap);
    let top_safe = work_y.saturating_add(gap);
    let ideal_y = below_tray.max(top_safe);
    let max_y = work_y
        .saturating_add(work_h)
        .saturating_sub(win_h)
        .saturating_sub(margin)
        .max(top_safe);
    let y = ideal_y.clamp(top_safe, max_y);
    (x, y)
}

fn rect_to_physical(rect: &Rect, scale: f64) -> (i32, i32, i32, i32) {
    let (x, y) = match rect.position {
        Position::Physical(p) => (p.x, p.y),
        Position::Logical(l) => ((l.x * scale).round() as i32, (l.y * scale).round() as i32),
    };
    let (w, h) = match rect.size {
        Size::Physical(s) => (
            i32::try_from(s.width).unwrap_or(0),
            i32::try_from(s.height).unwrap_or(0),
        ),
        Size::Logical(l) => (
            (l.width * scale).round() as i32,
            (l.height * scale).round() as i32,
        ),
    };
    (x, y, w, h)
}

/// Toggle the `menubar` popover and anchor it beneath the clicked tray icon.
pub fn toggle_menubar_anchored(
    app: &tauri::AppHandle,
    rect: &Rect,
    click_pos: PhysicalPosition<f64>,
) {
    let Some(window) = app.get_webview_window(MENUBAR_LABEL) else {
        return;
    };
    if window.is_visible().unwrap_or(false) {
        let _ = window.hide();
        return;
    }
    let last_blur = LAST_MENUBAR_BLUR_MS.load(Ordering::Relaxed);
    if recently_blurred(now_millis(), last_blur, BLUR_DEBOUNCE_MS) {
        return;
    }

    let monitor = app
        .monitor_from_point(click_pos.x, click_pos.y)
        .ok()
        .flatten()
        .or_else(|| window.current_monitor().ok().flatten())
        .or_else(|| window.primary_monitor().ok().flatten());

    if let Some(monitor) = monitor {
        let scale = monitor.scale_factor().max(1.0);
        let (tray_x, tray_y, tray_w, tray_h) = rect_to_physical(rect, scale);
        let win_size: PhysicalSize<u32> = window.outer_size().unwrap_or_else(|_| {
            PhysicalSize::new(
                (f64::from(MENUBAR_DEFAULT_WIDTH) * scale).round() as u32,
                (f64::from(MENUBAR_DEFAULT_HEIGHT) * scale).round() as u32,
            )
        });
        let work = monitor.work_area();
        let gap = (MENUBAR_GAP_LOGICAL * scale).round() as i32;
        let margin = (MENUBAR_MARGIN_LOGICAL * scale).round() as i32;
        let (x, y) = compute_menubar_anchor(
            tray_x,
            tray_y,
            tray_w,
            tray_h,
            i32::try_from(win_size.width).unwrap_or(MENUBAR_DEFAULT_WIDTH),
            i32::try_from(win_size.height).unwrap_or(MENUBAR_DEFAULT_HEIGHT),
            work.position.x,
            work.position.y,
            i32::try_from(work.size.width).unwrap_or(1440),
            i32::try_from(work.size.height).unwrap_or(900),
            gap,
            margin,
        );
        let _ = window.set_position(Position::Physical(PhysicalPosition::new(x, y)));
    }
    let _ = window.show();
    let _ = window.set_focus();
}

#[tauri::command]
pub fn hide_menubar(app: tauri::AppHandle) {
    if let Some(window) = app.get_webview_window(MENUBAR_LABEL) {
        let _ = window.hide();
    }
}

#[tauri::command]
pub fn open_main_window(app: tauri::AppHandle, route: Option<String>) -> Result<(), String> {
    if let Some(window) = app.get_webview_window(MENUBAR_LABEL) {
        let _ = window.hide();
    }
    ensure_main_window(&app, route.as_deref()).map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centers_menubar_below_tray_within_work_area() {
        let (x, y) = compute_menubar_anchor(
            1200, 0, 44, 48, // tray icon @2x
            720, 1080, // 360x540 window @2x
            0, 48, 2880, 1752, // 1440x900 @2x work area
            8, 16,
        );
        // center_x = 1222 -> 1222 - 360 = 862
        assert_eq!(x, 862);
        // below_tray = 0 + 48 + 8 = 56
        assert_eq!(y, 56);
    }

    #[test]
    fn clamps_right_and_left_edges_on_secondary_display() {
        // Near right edge of monitor offset at x = 2880
        let (x_right, _) =
            compute_menubar_anchor(5700, 0, 44, 48, 720, 1080, 2880, 48, 2880, 1752, 8, 16);
        assert_eq!(x_right, 2880 + 2880 - 720 - 16);

        // Near left edge of monitor offset at x = -1920
        let (x_left, _) =
            compute_menubar_anchor(-1910, 0, 30, 48, 720, 1080, -1920, 48, 1920, 1032, 8, 16);
        assert_eq!(x_left, -1920 + 16);
    }

    #[test]
    fn blur_debounce_window_matches_threshold() {
        assert!(!recently_blurred(1_000, 0, 180));
        assert!(recently_blurred(1_150, 1_000, 180));
        assert!(!recently_blurred(1_250, 1_000, 180));
    }
}
