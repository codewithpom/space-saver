use contracts::{CleanupProgress, ScanMethod, Timestamp};
use serde::Serialize;

/// The same union as `AppEvent` in the interface.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AppEvent {
    ScanStarted { root: String, method: Method },
    ScanProgress { files: u64, bytes: u64 },
    ScanFinished { at: Timestamp },
    ScanFailed { message: String },
    DiskChanged,
    CartChanged,
    ItemRemoved { path: String },
    /// `None` when the run has ended.
    CleanupProgress { progress: Option<CleanupProgress> },
    ClaudeActive { what: Option<String> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    Mft,
    FolderWalk,
}

impl From<ScanMethod> for Method {
    fn from(method: ScanMethod) -> Self {
        match method {
            ScanMethod::Mft => Method::Mft,
            ScanMethod::FolderWalk => Method::FolderWalk,
        }
    }
}
