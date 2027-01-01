//! The acrylic behind the window. On Windows 10 it makes dragging and resizing lag
//! badly, so it is off while the person moves the window.

use crate::commands::{Reply, blocking};
use crate::event::Event;
use contracts::AppError;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::window::{Color, Effect, EffectsBuilder};
use tauri::{AppHandle, Manager, WebviewWindow};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_NCDESTROY};

const SUBCLASS: usize = 1;

/// The window starts see-through, as its configuration says.
static SEE_THROUGH: AtomicBool = AtomicBool::new(true);

fn set_acrylic(window: &WebviewWindow, on: bool) -> tauri::Result<()> {
    let effects = on.then(|| EffectsBuilder::new().effect(Effect::Acrylic).color(Color(128, 128, 128, 1)).build());
    window.set_effects(effects)
}

#[tauri::command]
pub async fn set_see_through(window: WebviewWindow, on: bool) -> Reply<()> {
    blocking(move || {
        SEE_THROUGH.store(on, Ordering::SeqCst);
        set_acrylic(&window, on).map_err(|e| AppError::Other(format!("Could not change the window: {e}")))
    })
    .await
}

/// Starts following moves. Must be called on the thread that made the window.
pub fn follow_moves(app: &AppHandle) {
    let Some(hwnd) = app.get_webview_window("main").and_then(|w| w.hwnd().ok()) else {
        eprintln!("could not find the window, so it may move slowly");
        return;
    };
    let data = Box::into_raw(Box::new(app.clone()));
    // SAFETY: the window belongs to this thread; `data` stays valid until the subclass
    // is removed, where it is freed.
    let added = unsafe { SetWindowSubclass(hwnd, Some(on_message), SUBCLASS, data as usize) };
    if !added.as_bool() {
        // SAFETY: the subclass was not added, so nothing else holds `data`.
        drop(unsafe { Box::from_raw(data) });
        eprintln!("could not watch the window, so it may move slowly");
    }
}

fn moving(app: &AppHandle, moving: bool) {
    // The page paints its own background first, and drops it only once the glass is back.
    if moving {
        Event::WindowMoving { moving }.emit(app);
    }
    if SEE_THROUGH.load(Ordering::SeqCst)
        && let Some(window) = app.get_webview_window("main")
        && let Err(e) = set_acrylic(&window, !moving)
    {
        eprintln!("could not change the window: {e}");
    }
    if !moving {
        Event::WindowMoving { moving }.emit(app);
    }
}

unsafe extern "system" fn on_message(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    let app = data as *mut AppHandle;
    match message {
        WM_ENTERSIZEMOVE | WM_EXITSIZEMOVE => {
            // SAFETY: `data` is the handle boxed in `follow_moves`, freed only below.
            let app = unsafe { &*app };
            // A panic must not cross into Windows.
            let _ = catch_unwind(AssertUnwindSafe(|| moving(app, message == WM_ENTERSIZEMOVE)));
        }
        WM_NCDESTROY => {
            // SAFETY: removes this same subclass; after that no message can reach `data`.
            unsafe {
                if RemoveWindowSubclass(hwnd, Some(on_message), id).as_bool() {
                    drop(Box::from_raw(app));
                }
            }
        }
        _ => {}
    }
    // SAFETY: passes the message on unchanged.
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}
