//! Adding this app to Claude Code and Claude's desktop app. Runs only when the person asks.

use crate::commands::{Reply, blocking};
use claude_link::desktop;
use contracts::{AppError, AppResult};
use serde::Serialize;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Serialize)]
pub struct Connection {
    command: String,
    /// For other MCP clients.
    config: String,
}

pub fn this_exe() -> AppResult<String> {
    std::env::current_exe()
        .map_err(|e| AppError::Other(format!("Could not find this app's own path: {e}")))?
        .into_os_string()
        .into_string()
        .map_err(|_| AppError::Other("This app's path cannot be written as text.".into()))
}

/// `claude.exe` on the path, or the one inside an npm install. Script wrappers are not
/// used, because running one would need a shell.
pub fn find_claude() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .flat_map(|dir| [dir.join("claude.exe"), dir.join(r"node_modules\@anthropic-ai\claude-code\bin\claude.exe")])
        .find(|file| file.is_file())
}

#[tauri::command]
pub async fn connect_claude() -> Reply<Connection> {
    blocking(|| {
        let exe = this_exe()?;
        let config = serde_json::json!({ "mcpServers": { "space-saver": { "command": exe, "args": ["mcp"] } } });
        Ok(Connection {
            command: format!("claude mcp add --scope user space-saver -- \"{exe}\" mcp"),
            config: format!("{config:#}"),
        })
    })
    .await
}

#[tauri::command]
pub async fn confirm_connect_claude() -> Reply<()> {
    blocking(|| {
        let exe = this_exe()?;
        let claude = find_claude().ok_or_else(|| {
            AppError::NotFound("Claude Code (claude.exe) was not found. Copy the command and run it yourself.".into())
        })?;
        let output = Command::new(claude)
            .args(["mcp", "add", "--scope", "user", "space-saver", "--", &exe, "mcp"])
            .stdin(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| AppError::Other(format!("Could not run Claude Code: {e}")))?;
        if output.status.success() {
            return Ok(());
        }
        let said = String::from_utf8_lossy(&output.stderr);
        Err(AppError::Other(format!("Claude Code did not add it: {}", said.trim())))
    })
    .await
}

#[derive(Serialize)]
pub struct Installed {
    found: bool,
    connected: bool,
}

#[derive(Serialize)]
pub struct ClaudeApps {
    code: Installed,
    desktop: Installed,
}

fn folder(variable: &str) -> AppResult<PathBuf> {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .ok_or_else(|| AppError::Other(format!("Windows did not set %{variable}%.")))
}

fn desktop_files() -> AppResult<Vec<PathBuf>> {
    Ok(desktop::config_files(&folder("APPDATA")?, &folder("LOCALAPPDATA")?))
}

#[tauri::command]
pub async fn claude_apps() -> Reply<ClaudeApps> {
    blocking(|| {
        let exe = this_exe()?;
        // Claude Code keeps its user-wide servers in the same shape as the desktop app.
        let code = Installed {
            found: find_claude().is_some(),
            connected: desktop::is_connected(&folder("USERPROFILE")?.join(".claude.json"), &exe),
        };
        let files = desktop_files()?;
        let desktop = Installed {
            found: !files.is_empty(),
            connected: !files.is_empty() && files.iter().all(|f| desktop::is_connected(f, &exe)),
        };
        Ok(ClaudeApps { code, desktop })
    })
    .await
}

#[tauri::command]
pub async fn connect_claude_desktop() -> Reply<()> {
    blocking(|| {
        let exe = this_exe()?;
        let files = desktop_files()?;
        if files.is_empty() {
            return Err(AppError::NotFound("Claude's desktop app was not found on this computer.".into()));
        }
        files.iter().try_for_each(|file| desktop::add_server(file, &exe))
    })
    .await
}
