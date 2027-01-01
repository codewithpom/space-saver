use serde::{Deserialize, Serialize};

/// Seconds since the Unix epoch.
pub type Timestamp = i64;
pub const DAY: i64 = 86_400;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    /// Rebuilds itself. May be cleaned without approval, only through a built-in recipe.
    Safe,
    /// Only the person can approve, in the app.
    Review,
    /// Never removed.
    Protected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Actor {
    Person,
    Claude,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DriveInfo {
    /// For example `C:`.
    pub drive: String,
    pub file_system: String,
    pub total: u64,
    pub free: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Overview {
    pub drives: Vec<DriveInfo>,
    pub scanned_at: Option<Timestamp>,
    pub reclaimable: u64,
}

/// One file or folder. `allocated` is space used on disk and is the number to show people.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ItemRow {
    pub path: String,
    pub is_dir: bool,
    pub allocated: u64,
    pub logical: u64,
    /// Files and folders inside. 0 for files.
    pub items: u32,
    /// Newest change of the file, or of any file inside the folder.
    pub last_changed: Option<Timestamp>,
    /// Symbolic link or junction. Never followed.
    pub is_link: bool,
    pub is_hard_linked: bool,
    pub is_cloud_only: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    #[default]
    Any,
    File,
    Folder,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ItemQuery {
    /// Limit results to this folder's contents. The folder itself is not returned.
    pub under: Option<String>,
    /// Case-insensitive part of the file or folder name.
    pub name_contains: Option<String>,
    /// Without the dot, case-insensitive.
    pub extension: Option<String>,
    pub min_allocated: u64,
    pub unchanged_for_days: Option<u32>,
    pub kind: ItemKind,
    /// 0 means `DEFAULT_LIMIT`. Values above `MAX_LIMIT` are lowered to it.
    pub limit: usize,
    pub cursor: Option<String>,
}
pub const DEFAULT_LIMIT: usize = 50;
pub const MAX_LIMIT: usize = 500;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Page {
    /// Largest allocated first, ties broken by path.
    pub rows: Vec<ItemRow>,
    pub total_matches: u64,
    pub next_cursor: Option<String>,
    pub scanned_at: Option<Timestamp>,
}

/// How long ago something last changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgeBucket {
    /// Under 30 days, or unknown.
    Recent,
    /// 30 to 181 days.
    Months,
    /// 182 to 364 days.
    HalfYear,
    /// 365 days or more.
    Year,
}
impl AgeBucket {
    pub fn of(last_changed: Option<Timestamp>, now: Timestamp) -> Self {
        match last_changed.map(|t| (now - t) / DAY) {
            Some(d) if d >= 365 => Self::Year,
            Some(d) if d >= 182 => Self::HalfYear,
            Some(d) if d >= 30 => Self::Months,
            _ => Self::Recent,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tile {
    pub path: String,
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub depth: u8,
    pub is_dir: bool,
    /// Folder whose contents are also in the list.
    pub expanded: bool,
    pub allocated: u64,
    pub age: AgeBucket,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecipeOrigin {
    BuiltIn,
    /// Added by the person. Always treated as Review.
    Local,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recipe {
    pub id: String,
    pub name: String,
    pub summary: String,
    /// As written in the file. Use `effective_tier` for decisions.
    pub tier: Tier,
    /// Fixed locations. May contain `%VARIABLE%`.
    #[serde(default)]
    pub paths: Vec<String>,
    /// Folder names to find anywhere, such as `node_modules`.
    #[serde(default)]
    pub folder_names: Vec<String>,
    /// For `folder_names`: the folder next to it must contain one of these files.
    #[serde(default)]
    pub sibling_files: Vec<String>,
    /// Remove what is inside the path, not the path itself.
    #[serde(default)]
    pub contents_only: bool,
    /// Only items unchanged for this many days.
    #[serde(default)]
    pub min_age_days: u32,
    /// Program and arguments. Never run through a shell.
    #[serde(default)]
    pub command: Vec<String>,
    pub restore: String,
    #[serde(default)]
    pub skip_if_running: Vec<String>,
    #[serde(skip, default = "local")]
    pub origin: RecipeOrigin,
}
fn local() -> RecipeOrigin {
    RecipeOrigin::Local
}
impl Recipe {
    /// Only recipes shipped with the app can be Safe.
    pub fn effective_tier(&self) -> Tier {
        match (self.tier, self.origin) {
            (Tier::Safe, RecipeOrigin::Local) => Tier::Review,
            (tier, _) => tier,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub recipe_id: String,
    pub name: String,
    pub summary: String,
    pub restore: String,
    pub tier: Tier,
    pub items: Vec<ItemRow>,
    pub allocated: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Explanation {
    pub item: ItemRow,
    pub tier: Tier,
    /// Why it has this tier, in plain words.
    pub reason: String,
    pub recipe_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FolderTotal {
    pub path: String,
    pub allocated: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SnapshotInfo {
    pub id: i64,
    pub drive: String,
    pub taken_at: Timestamp,
    pub used: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Growth {
    pub path: String,
    pub before: u64,
    pub after: u64,
}
impl Growth {
    pub fn delta(&self) -> i64 {
        self.after as i64 - self.before as i64
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GrowthReport {
    pub from: SnapshotInfo,
    pub to: SnapshotInfo,
    /// Largest growth first.
    pub rows: Vec<Growth>,
}

/// Identifies a file or folder even if another one later takes its path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FileIdentity {
    pub volume: u64,
    pub file: [u8; 16],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CartState {
    Waiting,
    Declined,
    /// Something else is now at this path. Needs approval again.
    Changed,
    Removed,
    Skipped,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CartItem {
    pub id: String,
    pub path: String,
    pub is_dir: bool,
    pub allocated: u64,
    pub reason: String,
    pub added_by: Actor,
    pub identity: FileIdentity,
    pub state: CartState,
    /// Why it was skipped, failed, or changed.
    pub note: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemovalMethod {
    RecycleBin,
    Permanent,
    /// A tool's own cleanup command.
    Command,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeStatus {
    /// Written before removal starts. Seeing it later means the app stopped midway.
    Started,
    Removed,
    Skipped,
    Changed,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    pub path: String,
    pub status: OutcomeStatus,
    pub allocated: u64,
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CleanupReport {
    pub outcomes: Vec<Outcome>,
    pub free_before: u64,
    pub free_after: u64,
    /// Sent to the Recycle Bin in this run. Still uses space.
    pub waiting_in_bin: u64,
}
/// Where a running cleanup stands.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CleanupProgress {
    /// Items finished, whatever the result, out of `total`.
    pub done: u32,
    pub total: u32,
    /// Measured growth of free space so far. Never falls during a run.
    pub freed: u64,
    /// Scanned size of everything in this run that frees space. 0 when it all goes to the Recycle Bin.
    pub expected: u64,
    /// Paths being removed right now.
    pub active: Vec<String>,
}
/// Called from several threads during a cleanup.
pub type ProgressSink<'a> = &'a (dyn Fn(CleanupProgress) + Sync);

impl CleanupReport {
    /// Measured, not estimated.
    pub fn freed(&self) -> u64 {
        self.free_after.saturating_sub(self.free_before)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: String,
    pub at: Timestamp,
    pub path: String,
    pub allocated: u64,
    pub asked_by: Actor,
    pub method: RemovalMethod,
    pub status: OutcomeStatus,
    pub note: Option<String>,
    pub recipe_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProposedItem {
    pub path: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProposalResult {
    pub added: Vec<CartItem>,
    pub refused: Vec<Refusal>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Refusal {
    pub path: String,
    pub reason: String,
}
