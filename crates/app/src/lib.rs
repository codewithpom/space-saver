//! Joins the scanner, index, recipes, cleaner and storage. The person's methods are on
//! `AppCore`; the AI sees only `AppBackend`, filtered by the hidden-from-AI list.

mod ai;
mod changes;
mod elevated;
mod events;
mod hidden;
mod system;

pub use changes::watch_changes;
pub use events::{AppEvent, Method};
pub use system::real;

use cleaner::{Approval, Cleaner};
use contracts::*;
use hidden::{key, overlaps};
use index::{DiskIndex, IndexOptions};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard, Weak};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use store::Store;

const SNAPSHOT_MIN: u64 = 50 * 1024 * 1024;
const HISTORY_LIMIT: usize = 500;
const SEARCH_LIMIT: usize = 20;
const GROWTH_LIMIT: usize = 50;
const HIDDEN_KEY: &str = "hidden_from_ai";
const DISABLED_KEY: &str = "disabled_recipes";
const NOT_IN_SCAN: &str = "It was not found in the last scan.";

pub type Env = Box<dyn Fn(&str) -> Option<String> + Send + Sync>;

pub struct Deps {
    pub store: Arc<Store>,
    pub cleaner: Cleaner,
    pub recipes: Vec<Recipe>,
    pub env: Env,
    pub drives: Box<dyn Fn() -> Vec<DriveInfo> + Send + Sync>,
    pub hidden_profiles: Vec<String>,
    pub emit: Box<dyn Fn(AppEvent) + Send + Sync>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ApprovalInput {
    pub item_id: String,
    pub permanent: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Settings {
    pub hidden_from_ai: Vec<String>,
    pub disabled_recipes: Vec<String>,
    /// Every Safe recipe, including those switched off.
    pub safe_recipes: Vec<SafeRecipe>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SafeRecipe {
    pub id: String,
    pub name: String,
    pub summary: String,
}

/// `env`, plus `SCAN_DRIVE` for the drive of the scanned `root`, such as `D:`.
pub fn scan_env<'a>(
    root: &str,
    env: &'a dyn Fn(&str) -> Option<String>,
) -> impl Fn(&str) -> Option<String> + 'a {
    let drive = drive_of(root);
    move |name| {
        if name.eq_ignore_ascii_case("SCAN_DRIVE") { Some(drive.clone()) } else { env(name) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct BinWaiting {
    pub count: usize,
    pub allocated: u64,
}

struct Disk {
    index: DiskIndex,
    root: String,
    scanned_at: Timestamp,
}

type Findings = Arc<Vec<Finding>>;

pub struct AppCore {
    deps: Deps,
    me: Weak<AppCore>,
    disk: RwLock<Option<Disk>>,
    /// Bumped whenever findings may have changed.
    generation: AtomicU64,
    findings_cache: Mutex<Option<(u64, Findings)>>,
    /// `Some` while a scan runs: the folders that changed meanwhile.
    deferred: Mutex<Option<BTreeSet<String>>>,
    /// Why live updates stopped, held back until the running scan ends.
    watch_lost: Mutex<Option<String>>,
    helper: Mutex<Option<elevated::Session>>,
    disk_notice: Mutex<changes::DiskNotice>,
    /// When the AI last asked something, while the "Claude is looking" line is shown.
    ai_seen: Mutex<Option<Instant>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn now() -> Timestamp {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as Timestamp)
}

/// `C:` for any path on that drive.
fn drive_of(path: &str) -> String {
    path.chars().take(2).collect::<String>().to_ascii_uppercase()
}

impl AppCore {
    pub fn new(deps: Deps) -> Arc<Self> {
        close_unfinished(&deps.store);
        Arc::new_cyclic(|me| AppCore {
            deps,
            me: me.clone(),
            disk: RwLock::new(None),
            generation: AtomicU64::new(0),
            findings_cache: Mutex::new(None),
            deferred: Mutex::new(None),
            watch_lost: Mutex::new(None),
            helper: Mutex::new(None),
            disk_notice: Mutex::default(),
            ai_seen: Mutex::new(None),
        })
    }

    fn read(&self) -> RwLockReadGuard<'_, Option<Disk>> {
        self.disk.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self) -> RwLockWriteGuard<'_, Option<Disk>> {
        self.disk.write().unwrap_or_else(PoisonError::into_inner)
    }

    fn with_disk<T>(&self, f: impl FnOnce(&Disk) -> AppResult<T>) -> AppResult<T> {
        f(self.read().as_ref().ok_or(AppError::NotScanned)?)
    }

    fn emit(&self, event: AppEvent) {
        (self.deps.emit)(event);
    }

    fn changed(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    // Scanning

    /// Scans with this process's own rights.
    pub fn scan_here(&self, root: &str) -> AppResult<()> {
        self.scan_with(|sink| scanner::scan(Path::new(root), &AtomicBool::new(false), sink))
    }

    /// Builds a new map from the events `run` produces, and swaps it in only if the
    /// scan succeeds.
    pub fn scan_with(&self, run: impl FnOnce(&mut dyn FnMut(ScanEvent))) -> AppResult<()> {
        {
            let mut deferred = lock(&self.deferred);
            if deferred.is_some() {
                return Err(AppError::Refused("A scan is already running.".into()));
            }
            *deferred = Some(BTreeSet::new());
        }
        // Dropping this applies what changed during the scan, to whichever map is current.
        let scanning = Scanning(self);
        let mut index = DiskIndex::new(IndexOptions { hidden: self.deps.hidden_profiles.clone() });
        let mut root = String::new();
        let mut end: Option<AppResult<Timestamp>> = None;
        run(&mut |event| {
            if end.is_some() {
                return;
            }
            if let Err(e) = index.apply(&event) {
                end = Some(Err(e));
                return;
            }
            match event {
                ScanEvent::Started { root: at, method } => {
                    root = at.clone();
                    self.emit(AppEvent::ScanStarted { root: at, method: method.into() });
                }
                ScanEvent::Progress { files, bytes } => self.emit(AppEvent::ScanProgress { files, bytes }),
                ScanEvent::Finished { at, .. } => end = Some(Ok(at)),
                ScanEvent::Failed { message } => end = Some(Err(AppError::Other(message))),
                _ => {}
            }
        });
        let at = match end.unwrap_or_else(|| Err(AppError::Other("The scan did not finish.".into()))) {
            Ok(at) => at,
            Err(e) => {
                // This failure is what the person needs to see, and the next scan watches again.
                lock(&self.watch_lost).take();
                self.emit(AppEvent::ScanFailed { message: e.to_string() });
                return Err(e);
            }
        };
        let totals = index.folder_totals(SNAPSHOT_MIN);
        let drive = drive_of(&root);
        let used = (self.deps.drives)()
            .into_iter()
            .find(|d| d.drive.eq_ignore_ascii_case(&drive))
            .map(|d| d.total.saturating_sub(d.free))
            .unwrap_or_else(|| index.item(&root).map_or(0, |r| r.allocated));
        *self.write() = Some(Disk { index, root, scanned_at: at });
        self.changed();
        drop(scanning);
        // A missing snapshot only affects "What grew", so it must not fail the scan.
        if let Err(e) = self.deps.store.save_snapshot(&drive, at, used, &totals) {
            eprintln!("could not save the snapshot: {e}");
        }
        self.emit(AppEvent::ScanFinished { at });
        if let Some(message) = lock(&self.watch_lost).take() {
            self.emit(AppEvent::ScanFailed { message });
        }
        Ok(())
    }

    /// The map stays, but no longer follows the disk.
    fn watch_stopped(&self, message: String) {
        if lock(&self.deferred).is_some() {
            *lock(&self.watch_lost) = Some(message);
        } else {
            self.emit(AppEvent::ScanFailed { message });
        }
    }

    // Looking

    fn disabled(&self) -> AppResult<Vec<String>> {
        Ok(self.deps.store.setting(DISABLED_KEY)?.unwrap_or_default())
    }

    fn enabled_recipes(&self) -> AppResult<Vec<Recipe>> {
        let off = self.disabled()?;
        Ok(self.deps.recipes.iter().filter(|r| !off.contains(&r.id)).cloned().collect())
    }

    fn matches(&self, recipes: &[Recipe], disk: &Disk) -> Vec<Finding> {
        recipes::find(recipes, &disk.index, &scan_env(&disk.root, &*self.deps.env), now())
    }

    pub fn findings(&self) -> AppResult<Vec<Finding>> {
        Ok(self.cached_findings()?.to_vec())
    }

    fn cached_findings(&self) -> AppResult<Findings> {
        // Read first, so a change made while matching leaves the cached list out of date.
        let generation = self.generation.load(Ordering::SeqCst);
        let recipes = self.enabled_recipes()?;
        self.with_disk(|disk| {
            let mut cache = lock(&self.findings_cache);
            if let Some((made_at, found)) = cache.as_ref()
                && *made_at == generation
            {
                return Ok(found.clone());
            }
            let found = Arc::new(self.matches(&recipes, disk));
            *cache = Some((generation, found.clone()));
            Ok(found)
        })
    }

    fn overview_of(&self, findings: &[Finding]) -> Overview {
        Overview {
            drives: (self.deps.drives)(),
            scanned_at: self.read().as_ref().map(|d| d.scanned_at),
            reclaimable: reclaimable(findings),
        }
    }

    pub fn overview(&self) -> AppResult<Overview> {
        match self.cached_findings() {
            Ok(found) => Ok(self.overview_of(&found)),
            Err(AppError::NotScanned) => Ok(self.overview_of(&[])),
            Err(e) => Err(e),
        }
    }

    pub fn treemap(&self, root: &str, width: f32, height: f32) -> AppResult<Vec<Tile>> {
        self.with_disk(|d| d.index.treemap(root, width, height, now()))
    }

    /// Largest first.
    pub fn children(&self, path: &str) -> AppResult<Vec<ItemRow>> {
        self.with_disk(|d| {
            d.index.item(path)?;
            let mut rows = d.index.view_children(path);
            rows.sort_by(|a, b| b.allocated.cmp(&a.allocated).then_with(|| a.path.cmp(&b.path)));
            Ok(rows)
        })
    }

    pub fn search_all(&self, text: &str) -> AppResult<Vec<ItemRow>> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(Vec::new());
        }
        let query = ItemQuery { name_contains: Some(text.into()), limit: SEARCH_LIMIT, ..Default::default() };
        self.with_disk(|d| Ok(d.index.query(&query, now())?.rows))
    }

    pub fn history(&self) -> AppResult<Vec<HistoryEntry>> {
        self.deps.store.history(HISTORY_LIMIT)
    }

    pub fn growth(&self, drive: &str, since_days: u32) -> AppResult<GrowthReport> {
        let (from, to) = self.deps.store.pick_since(&drive_of(drive), since_days, now())?;
        self.deps.store.compare(from.id, to.id, GROWTH_LIMIT)
    }

    // The cart

    pub fn cart(&self) -> Vec<CartItem> {
        self.deps.cleaner.cart()
    }

    /// Adds items with their sizes from the scan. `unseen` paths get the same answer as missing ones.
    fn propose(&self, items: Vec<ProposedItem>, actor: Actor, unseen: &[Vec<String>]) -> AppResult<ProposalResult> {
        let mut refused = Vec::new();
        let sized = self.with_disk(|disk| {
            let mut sized = Vec::new();
            for item in items {
                let path = key(&item.path);
                let found = if unseen.iter().any(|h| path.starts_with(h)) { None } else { disk.index.item(&item.path).ok() };
                match found {
                    Some(row) => sized.push((item, row.allocated)),
                    None => refused.push(Refusal { path: item.path, reason: NOT_IN_SCAN.into() }),
                }
            }
            Ok(sized)
        })?;
        let mut result = self.deps.cleaner.propose(sized, actor);
        result.refused.extend(refused);
        if !result.added.is_empty() {
            self.emit(AppEvent::CartChanged);
        }
        Ok(result)
    }

    pub fn add_to_cart(&self, items: Vec<ProposedItem>) -> AppResult<Vec<Refusal>> {
        Ok(self.propose(items, Actor::Person, &[])?.refused)
    }

    pub fn decline(&self, id: &str) -> AppResult<()> {
        self.deps.cleaner.decline(id)?;
        self.emit(AppEvent::CartChanged);
        Ok(())
    }

    // Removing

    pub fn approve(&self, approvals: &[ApprovalInput]) -> AppResult<CleanupReport> {
        let approvals: Vec<Approval> = approvals
            .iter()
            .map(|a| Approval { item_id: a.item_id.clone(), permanent: a.permanent })
            .collect();
        let run = Run::new(self);
        let report = self.deps.cleaner.approve_and_remove(&approvals, &|p| run.progress(p))?;
        self.after_removal(&report, &HashSet::new());
        Ok(report)
    }

    /// Checks every ID before anything runs.
    fn safe_recipes(&self, ids: &[String]) -> AppResult<Vec<&Recipe>> {
        if ids.is_empty() {
            return Err(AppError::Invalid("Name at least one recipe.".into()));
        }
        let off = self.disabled()?;
        let mut chosen: Vec<&Recipe> = Vec::new();
        for id in ids {
            let recipe = self
                .deps
                .recipes
                .iter()
                .find(|r| &r.id == id)
                .ok_or_else(|| AppError::NotFound(format!("recipe {id}")))?;
            if recipe.effective_tier() != Tier::Safe {
                return Err(AppError::Refused(format!("{} needs approval in the app.", recipe.name)));
            }
            if off.contains(id) {
                return Err(AppError::Refused(format!("{} is switched off.", recipe.name)));
            }
            if !chosen.iter().any(|r| r.id == recipe.id) {
                chosen.push(recipe);
            }
        }
        Ok(chosen)
    }

    /// Nothing that holds, or is inside, an `unseen` folder is touched or named.
    fn run_safe(&self, ids: &[String], actor: Actor, unseen: &[Vec<String>]) -> AppResult<CleanupReport> {
        let recipes = self.safe_recipes(ids)?;
        let mut command_paths = HashSet::new();
        let jobs = self.with_disk(|disk| {
            let mut jobs = Vec::new();
            for recipe in recipes {
                // The cleaner expands paths from the process environment, so hand it
                // the ones this app matched with.
                let env = scan_env(&disk.root, &*self.deps.env);
                let mut expanded = recipe.clone();
                expanded.paths = recipe.paths.iter().filter_map(|p| recipes::expand(p, &env).ok()).collect();
                let items: Vec<ItemRow> = self
                    .matches(std::slice::from_ref(recipe), disk)
                    .into_iter()
                    .flat_map(|f| f.items)
                    .collect();
                let is_unseen = |path: &str| unseen.iter().any(|h| overlaps(&key(path), h));
                let command = !recipe.command.is_empty();
                // A command cleans everything it knows about, so it cannot skip one folder.
                if command && expanded.paths.iter().any(|p| is_unseen(p)) {
                    continue;
                }
                let paths: Vec<_> = items
                    .into_iter()
                    .filter(|i| !is_unseen(&i.path))
                    .map(|i| (i.path.into(), i.allocated))
                    .collect();
                if paths.is_empty() {
                    continue;
                }
                let job = cleaner::SafeJob { recipe: expanded, paths };
                if command {
                    command_paths.extend(job.paths.iter().map(|(p, _)| key(&p.to_string_lossy())));
                }
                jobs.push(job);
            }
            Ok(jobs)
        })?;
        let run = Run::new(self);
        let report = self.deps.cleaner.run_safe(&jobs, actor, &|p| run.progress(p))?;
        self.after_removal(&report, &command_paths);
        Ok(report)
    }

    pub fn clean_safe_now(&self, recipe_ids: Vec<String>) -> AppResult<CleanupReport> {
        self.run_safe(&recipe_ids, Actor::Person, &[])
    }

    fn after_removal(&self, report: &CleanupReport, command_paths: &HashSet<Vec<String>>) {
        let mut removed = Vec::new();
        let mut gone = Vec::new();
        let mut look_again = BTreeSet::new();
        for outcome in &report.outcomes {
            match outcome.status {
                OutcomeStatus::Removed => {
                    // A command may leave some of the folder behind.
                    if command_paths.contains(&key(&outcome.path)) {
                        look_again.insert(&outcome.path);
                    } else {
                        gone.push(&outcome.path);
                    }
                    removed.push(outcome.path.clone());
                }
                // A failed removal can still have taken part of a folder.
                OutcomeStatus::Failed => {
                    look_again.insert(&outcome.path);
                }
                _ => {}
            }
        }
        if let Some(disk) = self.write().as_mut() {
            for path in gone {
                // Already gone from the map, for example after a new scan.
                let _ = disk.index.remove(path);
            }
        }
        for path in look_again {
            self.rescan(path);
        }
        self.changed();
        for path in removed {
            self.emit(AppEvent::ItemRemoved { path });
        }
        self.emit(AppEvent::CartChanged);
        self.disk_changed_now();
    }

    /// Reads a folder again, without holding the lock while reading.
    fn rescan(&self, path: &str) {
        match std::fs::symlink_metadata(path) {
            Ok(meta) if meta.is_dir() => {
                let mut events = Vec::new();
                scanner::scan(Path::new(path), &AtomicBool::new(false), &mut |e| events.push(e));
                if let Some(disk) = self.write().as_mut() {
                    // Fails if the folder left the map or could not be read; the old figures stay.
                    let _ = disk.index.attach_folder(path, &events);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if let Some(disk) = self.write().as_mut() {
                    let _ = disk.index.remove(path);
                }
            }
            _ => {}
        }
    }

    pub fn waiting_in_bin(&self) -> BinWaiting {
        let items = self.deps.cleaner.waiting_in_bin();
        BinWaiting {
            count: items.len(),
            allocated: items.iter().fold(0u64, |sum, i| sum.saturating_add(i.allocated)),
        }
    }

    pub fn free_waiting_space(&self) -> AppResult<CleanupReport> {
        let run = Run::new(self);
        let report = self.deps.cleaner.free_waiting_space(&|p| run.progress(p))?;
        self.emit(AppEvent::CartChanged);
        self.disk_changed_now();
        Ok(report)
    }

    // Settings

    pub fn settings(&self) -> AppResult<Settings> {
        let safe_recipes = self
            .deps
            .recipes
            .iter()
            .filter(|r| r.effective_tier() == Tier::Safe)
            .map(|r| SafeRecipe { id: r.id.clone(), name: r.name.clone(), summary: r.summary.clone() })
            .collect();
        Ok(Settings {
            hidden_from_ai: self.deps.store.setting(HIDDEN_KEY)?.unwrap_or_default(),
            disabled_recipes: self.disabled()?,
            safe_recipes,
        })
    }

    /// Nothing is saved unless every folder is a full path below a drive root.
    pub fn set_hidden_from_ai(&self, folders: Vec<String>) -> AppResult<()> {
        if let Some(bad) = folders.iter().find(|f| !is_folder_below_a_drive(f)) {
            return Err(AppError::Invalid(format!(
                "\"{bad}\" is not a full folder path, such as D:\\taxes."
            )));
        }
        self.deps.store.set_setting(HIDDEN_KEY, &folders)
    }

    pub fn set_disabled_recipes(&self, ids: Vec<String>) -> AppResult<()> {
        self.deps.store.set_setting(DISABLED_KEY, &ids)?;
        self.changed();
        Ok(())
    }
}

fn is_folder_below_a_drive(path: &str) -> bool {
    let path = path.replace('/', "\\");
    let path = path.strip_prefix(r"\\?\").unwrap_or(&path);
    let full = matches!(path.as_bytes(), [letter, b':', b'\\', ..] if letter.is_ascii_alphabetic());
    let mut parts = key(path).into_iter().skip(1).peekable();
    full && parts.peek().is_some() && parts.all(|p| p != "." && p != "..")
}

/// One cleanup. Once it has reported progress, dropping it says the run is over,
/// however it ended.
struct Run<'a> {
    core: &'a AppCore,
    started: AtomicBool,
}

impl<'a> Run<'a> {
    fn new(core: &'a AppCore) -> Self {
        Run { core, started: AtomicBool::new(false) }
    }

    fn progress(&self, progress: CleanupProgress) {
        self.started.store(true, Ordering::SeqCst);
        self.core.emit(AppEvent::CleanupProgress { progress: Some(progress) });
    }
}

impl Drop for Run<'_> {
    fn drop(&mut self) {
        // A refused run never looked busy, and must not end another one's display.
        if self.started.load(Ordering::SeqCst) {
            self.core.emit(AppEvent::CleanupProgress { progress: None });
        }
    }
}

struct Scanning<'a>(&'a AppCore);

impl Drop for Scanning<'_> {
    fn drop(&mut self) {
        let changed = lock(&self.0.deferred).take();
        if let Some(changed) = changed.filter(|c| !c.is_empty()) {
            self.0.folders_changed(&changed.into_iter().collect::<Vec<_>>());
        }
    }
}

/// An item inside another one, found by a second recipe, is counted once.
fn reclaimable(findings: &[Finding]) -> u64 {
    let mut items: Vec<(Vec<String>, u64)> =
        findings.iter().flat_map(|f| &f.items).map(|i| (key(&i.path), i.allocated)).collect();
    items.sort();
    let mut outer: Option<&Vec<String>> = None;
    let mut total = 0u64;
    for (path, size) in &items {
        if !outer.is_some_and(|o| path.starts_with(o)) {
            total = total.saturating_add(*size);
            outer = Some(path);
        }
    }
    total
}

/// A `Started` entry at startup means the app stopped in the middle of a removal.
fn close_unfinished(store: &Store) {
    let closed = store.unfinished().and_then(|entries| {
        entries.into_iter().try_for_each(|mut entry| {
            entry.status = OutcomeStatus::Failed;
            entry.note = Some("Space Saver closed before this finished.".into());
            store.record(&entry)
        })
    });
    if let Err(e) = closed {
        eprintln!("could not update the history: {e}");
    }
}
