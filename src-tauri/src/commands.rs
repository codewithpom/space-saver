//! One command per method of the interface's `Api`, each run off the main thread.

use crate::Core;
use app::{AppCore, ApprovalInput, BinWaiting, Settings};
use contracts::*;
use serde::Serialize;
use std::sync::Arc;
use tauri::State;

/// What a rejected call looks like in the interface.
#[derive(Debug, Serialize)]
pub struct Failure {
    code: &'static str,
    message: String,
}

impl From<AppError> for Failure {
    fn from(error: AppError) -> Self {
        let code = match error {
            AppError::NotScanned => "not_scanned",
            AppError::NotFound(_) => "not_found",
            AppError::Refused(_) => "refused",
            AppError::Invalid(_) => "invalid",
            AppError::Other(_) => "other",
        };
        Failure { code, message: error.to_string() }
    }
}

pub type Reply<T> = Result<T, Failure>;

pub async fn blocking<T: Send + 'static>(work: impl FnOnce() -> AppResult<T> + Send + 'static) -> Reply<T> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .unwrap_or_else(|e| Err(AppError::Other(format!("The app hit an internal error: {e}"))))
        .map_err(Failure::from)
}

async fn with<T: Send + 'static>(
    core: State<'_, Core>,
    work: impl FnOnce(Arc<AppCore>) -> AppResult<T> + Send + 'static,
) -> Reply<T> {
    let core = core.0.clone()?;
    blocking(move || work(core)).await
}

#[tauri::command]
pub async fn overview(core: State<'_, Core>) -> Reply<Overview> {
    with(core, |c| c.overview()).await
}

#[tauri::command]
pub async fn start_scan(core: State<'_, Core>, drive: String, as_admin: bool) -> Reply<()> {
    with(core, move |c| {
        let exe = std::env::current_exe().map_err(|e| AppError::Other(e.to_string()))?;
        c.scan_drive(&drive, as_admin, &exe.with_file_name("space-saver-helper.exe"))
    })
    .await
}

#[tauri::command]
pub async fn treemap(core: State<'_, Core>, root: String, width: f32, height: f32) -> Reply<Vec<Tile>> {
    with(core, move |c| c.treemap(&root, width, height)).await
}

#[tauri::command]
pub async fn children(core: State<'_, Core>, path: String) -> Reply<Vec<ItemRow>> {
    with(core, move |c| c.children(&path)).await
}

#[tauri::command]
pub async fn search(core: State<'_, Core>, text: String) -> Reply<Vec<ItemRow>> {
    with(core, move |c| c.search_all(&text)).await
}

#[tauri::command]
pub async fn findings(core: State<'_, Core>) -> Reply<Vec<Finding>> {
    with(core, |c| match c.findings() {
        // The panel can open before the first scan.
        Err(AppError::NotScanned) => Ok(Vec::new()),
        other => other,
    })
    .await
}

#[tauri::command]
pub async fn cart(core: State<'_, Core>) -> Reply<Vec<CartItem>> {
    with(core, |c| Ok(c.cart())).await
}

#[tauri::command]
pub async fn add_to_cart(core: State<'_, Core>, items: Vec<ProposedItem>) -> Reply<Vec<Refusal>> {
    with(core, move |c| c.add_to_cart(items)).await
}

#[tauri::command]
pub async fn decline(core: State<'_, Core>, id: String) -> Reply<()> {
    with(core, move |c| c.decline(&id)).await
}

#[tauri::command]
pub async fn approve(core: State<'_, Core>, items: Vec<ApprovalInput>) -> Reply<CleanupReport> {
    with(core, move |c| c.approve(&items)).await
}

#[tauri::command]
pub async fn clean_safe(core: State<'_, Core>, recipe_ids: Vec<String>) -> Reply<CleanupReport> {
    with(core, move |c| c.clean_safe_now(recipe_ids)).await
}

#[tauri::command]
pub async fn waiting_in_bin(core: State<'_, Core>) -> Reply<BinWaiting> {
    with(core, |c| Ok(c.waiting_in_bin())).await
}

#[tauri::command]
pub async fn free_waiting_space(core: State<'_, Core>) -> Reply<CleanupReport> {
    with(core, |c| c.free_waiting_space()).await
}

#[tauri::command]
pub async fn history(core: State<'_, Core>) -> Reply<Vec<HistoryEntry>> {
    with(core, |c| c.history()).await
}

#[tauri::command]
pub async fn growth(core: State<'_, Core>, drive: String, since_days: u32) -> Reply<GrowthReport> {
    with(core, move |c| c.growth(&drive, since_days)).await
}

#[tauri::command]
pub async fn settings(core: State<'_, Core>) -> Reply<Settings> {
    with(core, |c| c.settings()).await
}

#[tauri::command]
pub async fn set_hidden_from_ai(core: State<'_, Core>, folders: Vec<String>) -> Reply<()> {
    with(core, move |c| c.set_hidden_from_ai(folders)).await
}

#[tauri::command]
pub async fn set_disabled_recipes(core: State<'_, Core>, ids: Vec<String>) -> Reply<()> {
    with(core, move |c| c.set_disabled_recipes(ids)).await
}
