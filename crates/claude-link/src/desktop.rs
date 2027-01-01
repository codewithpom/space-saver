//! The settings file of Claude's desktop app. It may hold secrets, so its contents are
//! never logged or put in an error.

use crate::ordered::Json;
use contracts::{AppError, AppResult};
use serde_json::Value;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const FILE: &str = "claude_desktop_config.json";
const SERVER: &str = "space-saver";

/// Where the desktop app may read its settings, given `%APPDATA%` and `%LOCALAPPDATA%`.
/// Empty if the app is not installed.
pub fn config_files(roaming: &Path, local: &Path) -> Vec<PathBuf> {
    let classic = roaming.join("Claude");
    let store: Vec<PathBuf> = fs::read_dir(local.join("Packages"))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().starts_with("Claude_") && e.path().is_dir())
        .map(|e| e.path())
        .collect();
    let mut files = Vec::new();
    if classic.is_dir() || !store.is_empty() {
        files.push(classic.join(FILE));
    }
    // The Store version reads its private copy when it has one.
    files.extend(
        store
            .iter()
            .map(|package| package.join("LocalCache").join("Roaming").join("Claude"))
            .filter(|folder| folder.is_dir())
            .map(|folder| folder.join(FILE)),
    );
    files
}

/// Whether `file` already starts this `exe`.
pub fn is_connected(file: &Path, exe: &str) -> bool {
    let Ok(text) = fs::read_to_string(file) else { return false };
    let Ok(value) = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) else { return false };
    let server = &value["mcpServers"][SERVER];
    server["command"].as_str().is_some_and(|c| c.to_lowercase() == exe.to_lowercase())
        && server["args"] == serde_json::json!(["mcp"])
}

/// Adds or updates only the `space-saver` entry, and keeps everything else.
pub fn add_server(file: &Path, exe: &str) -> AppResult<()> {
    let failed = |what: &str, e: io::Error| AppError::Other(format!("Could not {what} {}: {e}", file.display()));
    // Writing goes to where a link points, so the link itself survives.
    let target = match fs::symlink_metadata(file) {
        Ok(meta) if meta.is_symlink() => fs::canonicalize(file).map_err(|e| failed("follow", e))?,
        _ => file.to_path_buf(),
    };
    let before = match fs::read(&target) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(failed("read", e)),
    };
    let unknown = || {
        AppError::Invalid(format!(
            "{} is not in a form Space Saver understands, so it was left unchanged.",
            file.display()
        ))
    };
    let text = std::str::from_utf8(before.as_deref().unwrap_or_default()).map_err(|_| unknown())?;
    let text = text.trim_start_matches('\u{feff}').trim();
    let mut settings = match text {
        "" => Json::Object(Vec::new()),
        _ => serde_json::from_str(text).map_err(|_| unknown())?,
    };
    let Json::Object(top) = &mut settings else { return Err(unknown()) };
    let Json::Object(servers) = crate::ordered::entry(top, "mcpServers", || Json::Object(Vec::new())) else {
        return Err(unknown());
    };
    let server = crate::ordered::entry(servers, SERVER, || Json::Object(Vec::new()));
    if !matches!(server, Json::Object(_)) {
        *server = Json::Object(Vec::new());
    }
    if let Json::Object(fields) = server {
        *crate::ordered::entry(fields, "command", || Json::Null) = Json::String(exe.into());
        *crate::ordered::entry(fields, "args", || Json::Null) = Json::Array(vec![Json::String("mcp".into())]);
    }
    let mut after = serde_json::to_string_pretty(&settings).map_err(|_| unknown())?;
    after.push('\n');

    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder).map_err(|e| failed("create the folder for", e))?;
    }
    if let Some(before) = &before {
        let backup = file.with_extension("before-space-saver.json");
        match write_new(&backup, before) {
            // The first backup is the one from before this app touched the file.
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(failed("back up", e)),
            _ => {}
        }
    }
    let temporary = target.with_extension(format!("space-saver-{}.tmp", std::process::id()));
    write_new(&temporary, after.as_bytes())
        .and_then(|()| fs::rename(&temporary, &target).inspect_err(|_| discard(&temporary)))
        .map_err(|e| failed("write", e))
}

/// Never replaces a file, and leaves nothing half written.
fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes).and_then(|()| file.sync_all()).inspect_err(|_| discard(path))
}

fn discard(path: &Path) {
    // Already failing; the first error is the one worth reporting.
    let _ = fs::remove_file(path);
}
