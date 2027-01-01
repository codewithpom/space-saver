//! Events about the window and the chat, which the app core knows nothing of.

use serde::Serialize;
use tauri::{AppHandle, Emitter};

#[derive(Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    ChatText { text: String },
    ChatTool { name: String },
    WindowMoving { moving: bool },
}

impl Event {
    pub fn emit(self, app: &AppHandle) {
        if let Err(e) = app.emit("app-event", self) {
            eprintln!("could not send an event to the window: {e}");
        }
    }
}
