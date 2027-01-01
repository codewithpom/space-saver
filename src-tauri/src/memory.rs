//! Asks WebView2 to use less memory while the window cannot be seen.

use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{Manager, Runtime, Window, WindowEvent};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL, ICoreWebView2_19,
};
use windows_core::Interface;

static LOW: AtomicBool = AtomicBool::new(false);

pub fn follow<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    // Minimizing and restoring arrive as a resize; showing a window again gives it focus.
    if !matches!(event, WindowEvent::Resized(_) | WindowEvent::Focused(_)) {
        return;
    }
    let low = window.is_minimized().unwrap_or(false) || !window.is_visible().unwrap_or(true);
    if LOW.swap(low, Ordering::Relaxed) == low {
        return;
    }
    let Some(webview) = window.get_webview_window(window.label()) else { return };
    let level = if low {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
    } else {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
    };
    let asked = webview.with_webview(move |platform| {
        // SAFETY: Tauri runs this on the thread that owns the WebView2 controller.
        let set = unsafe {
            platform
                .controller()
                .CoreWebView2()
                .and_then(|view| view.cast::<ICoreWebView2_19>())
                .and_then(|view| view.SetMemoryUsageTargetLevel(level))
        };
        // Older WebView2 runtimes cannot do this, and the app works the same without it.
        let _ = set;
    });
    if let Err(e) = asked {
        eprintln!("could not set the window's memory target: {e}");
    }
}
