use crate::*;
use std::path::Path;

#[derive(Debug, thiserror::Error, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "code", content = "message", rename_all = "snake_case")]
pub enum AppError {
    #[error("No scan yet. Scan a drive first.")]
    NotScanned,
    #[error("Not found: {0}")]
    NotFound(String),
    #[error("Not allowed: {0}")]
    Refused(String),
    #[error("Invalid request: {0}")]
    Invalid(String),
    #[error("{0}")]
    Other(String),
}
pub type AppResult<T> = Result<T, AppError>;

/// Everything an AI client can reach. There is deliberately no approve or remove method.
pub trait AppBackend: Send + Sync {
    fn disk_overview(&self) -> AppResult<Overview>;
    fn top_items(&self, query: ItemQuery) -> AppResult<Page>;
    fn search(&self, query: ItemQuery) -> AppResult<Page>;
    fn explain_path(&self, path: &str) -> AppResult<Explanation>;
    fn find_junk(&self) -> AppResult<Vec<Finding>>;
    fn what_grew(&self, drive: &str, since_days: u32, limit: usize) -> AppResult<GrowthReport>;
    fn propose_cleanup(&self, items: Vec<ProposedItem>) -> AppResult<ProposalResult>;
    /// Recipe IDs only, never paths.
    fn clean_safe(&self, recipe_ids: Vec<String>) -> AppResult<CleanupReport>;
    fn cleanup_status(&self) -> AppResult<Vec<CartItem>>;
}

pub trait HistorySink: Send + Sync {
    /// Adds the entry, or replaces the one with the same ID.
    fn record(&self, entry: &HistoryEntry) -> AppResult<()>;
}

/// The only way files leave the disk. Tests replace it.
pub trait Remover: Send + Sync {
    /// Fails, without removing anything, if Windows would delete it for good instead of recycling.
    fn recycle(&self, path: &Path) -> AppResult<()>;
    fn remove_for_good(&self, path: &Path) -> AppResult<()>;
    /// Permanently removes one item from the Recycle Bin, found by where it used to be.
    fn purge_recycled(&self, original: &Path) -> AppResult<()>;
}

/// Questions about the running system. Tests replace it.
pub trait SystemProbe: Send + Sync {
    fn free_space(&self, path: &Path) -> AppResult<u64>;
    /// Names of apps using the path, when Windows can tell.
    fn used_by(&self, path: &Path) -> Vec<String>;
    /// Case-insensitive executable name, such as `node.exe`.
    fn is_running(&self, executable: &str) -> bool;
    /// `None` if the program is not installed.
    fn run(&self, program: &str, args: &[String]) -> Option<AppResult<()>>;
    fn now(&self) -> Timestamp;
}

/// Read-only view of the scanned disk, used to match recipes.
pub trait DiskView {
    fn view_item(&self, path: &str) -> Option<ItemRow>;
    /// Direct contents of a folder.
    fn view_children(&self, path: &str) -> Vec<ItemRow>;
    /// Folders with one of these names, case-insensitive. Outermost only, so a
    /// `node_modules` inside another `node_modules` is not listed.
    fn view_folders_named(&self, names: &[String]) -> Vec<ItemRow>;
}
