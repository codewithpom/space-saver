#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod chat;
mod claude;
mod commands;
mod event;
mod job;
mod memory;
mod window;

use app::AppCore;
use contracts::{AppError, AppResult};
use mcp::pipe::{PipeServer, serve_app};
use std::process::ExitCode;
use std::sync::Arc;
use tauri::{Emitter, Manager};

/// The app, or why it could not start, which every command then reports.
struct Core(AppResult<Arc<AppCore>>);

/// Held so the pipe lasts as long as the app.
struct Pipe(#[allow(dead_code)] Option<PipeServer>);

fn main() -> ExitCode {
    // The MCP bridge: no window, and nothing but MCP on stdout.
    let result = if std::env::args_os().nth(1).is_some_and(|a| a == "mcp") { bridge() } else { run_app() };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("space-saver: {e}");
            ExitCode::FAILURE
        }
    }
}

fn bridge() -> AppResult<()> {
    let exe = std::env::current_exe().map_err(|e| AppError::Other(e.to_string()))?;
    mcp::run_bridge(&mcp::default_pipe_name()?, Some(&exe))
}

fn run_app() -> AppResult<()> {
    tauri::Builder::default()
        // First, so a second start does nothing but show the window.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                // Only bring it forward; there is nothing to do if Windows refuses.
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .on_window_event(memory::follow)
        .setup(|app| {
            let handle = app.handle().clone();
            let core = app::real(move |event| {
                if let Err(e) = handle.emit("app-event", event) {
                    eprintln!("could not send an event to the window: {e}");
                }
            });
            let pipe = core.as_ref().ok().and_then(|core| {
                mcp::default_pipe_name()
                    .and_then(|name| serve_app(core.clone(), &name))
                    .inspect_err(|e| eprintln!("Claude cannot connect: {e}"))
                    .ok()
            });
            app.manage(Core(core));
            app.manage(Pipe(pipe));
            app.manage(chat::Chat::default());
            window::follow_moves(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::overview,
            commands::start_scan,
            commands::treemap,
            commands::children,
            commands::search,
            commands::findings,
            commands::cart,
            commands::add_to_cart,
            commands::decline,
            commands::approve,
            commands::clean_safe,
            commands::waiting_in_bin,
            commands::free_waiting_space,
            commands::history,
            commands::growth,
            commands::settings,
            commands::set_hidden_from_ai,
            commands::set_disabled_recipes,
            claude::connect_claude,
            claude::confirm_connect_claude,
            claude::claude_apps,
            claude::connect_claude_desktop,
            chat::chat_send,
            chat::chat_stop,
            chat::chat_reset,
            window::set_see_through,
        ])
        .run(tauri::generate_context!())
        .map_err(|e| AppError::Other(format!("Space Saver could not start: {e}")))
}
