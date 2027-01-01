//! The cart, approval, and the removal steps.

use crate::guard::{Checked, Guard};
use crate::paths;
use crate::progress::{self, Unit};
use contracts::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::UNIX_EPOCH;
use uuid::Uuid;

pub struct Parts {
    pub guard: Guard,
    pub remover: Arc<dyn Remover>,
    pub system: Arc<dyn SystemProbe>,
    pub history: Arc<dyn HistorySink>,
}

pub struct Approval {
    pub item_id: String,
    pub permanent: bool,
}

pub struct SafeJob {
    pub recipe: Recipe,
    pub paths: Vec<(PathBuf, u64)>,
}

struct Entry {
    item: CartItem,
    /// Recycled by us and not yet purged.
    in_bin: bool,
}

pub struct Cleaner {
    parts: Parts,
    cart: Mutex<Vec<Entry>>,
    /// Held while removing, so two runs never work on the same item.
    removing: Mutex<()>,
}

/// What one history record and outcome describe.
struct Task<'a> {
    path: &'a str,
    allocated: u64,
    actor: Actor,
    method: RemovalMethod,
    recipe_id: Option<&'a str>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn outcome(path: &str, status: OutcomeStatus, allocated: u64, note: Option<String>) -> Outcome {
    Outcome { path: path.into(), status, allocated, note }
}

/// Still in the cart and open to a decision.
fn is_open(state: CartState) -> bool {
    matches!(state, CartState::Waiting | CartState::Changed | CartState::Skipped | CartState::Failed)
}

fn path_key(path: &str) -> Vec<String> {
    paths::parts(Path::new(path)).map(|p| paths::key(&p)).unwrap_or_default()
}

impl Cleaner {
    pub fn new(parts: Parts) -> Self {
        Self { parts, cart: Mutex::new(Vec::new()), removing: Mutex::new(()) }
    }

    pub fn cart(&self) -> Vec<CartItem> {
        lock(&self.cart).iter().map(|e| e.item.clone()).collect()
    }

    /// Whether the guard would allow removing this path. Changes nothing.
    pub fn check(&self, path: &Path) -> Result<(), Refusal> {
        self.parts.guard.check(path).map(|_| ())
    }

    pub fn propose(&self, items: Vec<(ProposedItem, u64)>, actor: Actor) -> ProposalResult {
        let mut result = ProposalResult { added: Vec::new(), refused: Vec::new() };
        for (proposed, allocated) in items {
            let checked = match self.parts.guard.check(Path::new(&proposed.path)) {
                Ok(checked) => checked,
                Err(refusal) => {
                    result.refused.push(refusal);
                    continue;
                }
            };
            let path = checked.path.to_string_lossy().into_owned();
            let key = path_key(&path);
            let mut cart = lock(&self.cart);
            let overlapping = cart.iter_mut().filter(|e| is_open(e.item.state)).find(|e| {
                let other = path_key(&e.item.path);
                other.starts_with(&key) || key.starts_with(&other)
            });
            match overlapping {
                Some(entry) if path_key(&entry.item.path) == key => {
                    // The approved identity is never replaced here, so an approval already
                    // on its way cannot land on something the person has not seen.
                    if entry.item.identity != checked.identity {
                        entry.item.state = CartState::Changed;
                        entry.item.note = Some("Something else is now at this path.".into());
                    }
                    result.added.push(entry.item.clone());
                }
                Some(entry) => result.refused.push(Refusal {
                    path: proposed.path,
                    reason: format!("It overlaps {}, which is already in the list.", entry.item.path),
                }),
                None => {
                    let item = CartItem {
                        id: Uuid::new_v4().to_string(),
                        path,
                        is_dir: checked.is_dir,
                        allocated,
                        reason: proposed.reason,
                        added_by: actor,
                        identity: checked.identity,
                        state: CartState::Waiting,
                        note: None,
                    };
                    cart.push(Entry { item: item.clone(), in_bin: false });
                    result.added.push(item);
                }
            }
        }
        result
    }

    pub fn decline(&self, id: &str) -> AppResult<()> {
        let mut cart = lock(&self.cart);
        let entry = cart.iter_mut().find(|e| e.item.id == id).ok_or_else(|| AppError::NotFound(id.into()))?;
        if !is_open(entry.item.state) {
            return Err(AppError::Invalid("This item is already finished.".into()));
        }
        entry.item.state = CartState::Declined;
        Ok(())
    }

    pub fn approve_and_remove(&self, approvals: &[Approval], progress: ProgressSink) -> AppResult<CleanupReport> {
        let _running = lock(&self.removing);
        let chosen = {
            let cart = lock(&self.cart);
            let mut chosen: Vec<(CartItem, bool)> = Vec::new();
            for approval in approvals {
                let id = &approval.item_id;
                let entry = cart.iter().find(|e| &e.item.id == id).ok_or_else(|| AppError::NotFound(id.clone()))?;
                if !is_open(entry.item.state) {
                    return Err(AppError::Invalid(format!("{} can no longer be approved.", entry.item.path)));
                }
                match chosen.iter_mut().find(|(item, _)| &item.id == id) {
                    // Conflicting duplicates settle on the recoverable choice.
                    Some((_, permanent)) => *permanent &= approval.permanent,
                    None => chosen.push((entry.item.clone(), approval.permanent)),
                }
            }
            chosen
        };
        let measured: Vec<&str> = chosen.iter().map(|(item, _)| item.path.as_str()).collect();
        let (drives, free_before) = self.measure(&measured)?;
        let expected = chosen.iter().filter(|(_, permanent)| *permanent).map(|(item, _)| item.allocated).sum();
        let units: Vec<Unit> = measured.iter().map(|path| Unit::new(vec![(*path).to_string()])).collect();
        let run = Run { progress, drives: &drives, free_before, expected, workers: crate::workers() };
        let (outcomes, free_after) = self.run_units(run, &units, |index| {
            let (item, permanent) = &chosen[index];
            self.remove_approved(item, *permanent)
        });
        let waiting_in_bin = outcomes
            .iter()
            .zip(&chosen)
            .filter(|(result, (_, permanent))| result.status == OutcomeStatus::Removed && !*permanent)
            .fold(0u64, |sum, (_, (item, _))| sum.saturating_add(item.allocated));
        Ok(CleanupReport { outcomes, free_before, free_after, waiting_in_bin })
    }

    fn remove_approved(&self, item: &CartItem, permanent: bool) -> Outcome {
        let finish = |state: CartState, status, note: Option<String>, identity: Option<&Checked>| {
            let mut cart = lock(&self.cart);
            if let Some(entry) = cart.iter_mut().find(|e| e.item.id == item.id) {
                entry.item.state = state;
                entry.item.note = note.clone();
                if let Some(new) = identity {
                    entry.item.identity = new.identity;
                    entry.item.is_dir = new.is_dir;
                }
                entry.in_bin |= state == CartState::Removed && !permanent;
            }
            outcome(&item.path, status, item.allocated, note)
        };
        let skip = |reason: String| finish(CartState::Skipped, OutcomeStatus::Skipped, Some(reason), None);

        if !lock(&self.cart).iter().any(|e| e.item.id == item.id && is_open(e.item.state)) {
            return outcome(&item.path, OutcomeStatus::Skipped, item.allocated, Some("It was declined.".into()));
        }
        let path = Path::new(&item.path);
        let checked = match self.parts.guard.check(path) {
            Ok(checked) => checked,
            Err(refusal) => return skip(refusal.reason),
        };
        if checked.identity != item.identity {
            let note = "Something else is now at this path. Approve it again if you still want it removed.";
            return finish(CartState::Changed, OutcomeStatus::Changed, Some(note.into()), Some(&checked));
        }
        if let Some(note) = self.in_use(path) {
            return skip(note);
        }
        let task = Task {
            path: &item.path,
            allocated: item.allocated,
            actor: item.added_by,
            method: if permanent { RemovalMethod::Permanent } else { RemovalMethod::RecycleBin },
            recipe_id: None,
        };
        let result = self.logged(&task, || {
            if permanent { self.parts.remover.remove_for_good(path) } else { self.parts.remover.recycle(path) }
        });
        let state = if result.status == OutcomeStatus::Removed { CartState::Removed } else { CartState::Failed };
        finish(state, result.status, result.note, None)
    }

    pub fn run_safe(&self, jobs: &[SafeJob], actor: Actor, progress: ProgressSink) -> AppResult<CleanupReport> {
        if let Some(job) = jobs.iter().find(|j| j.recipe.effective_tier() != Tier::Safe) {
            return Err(AppError::Refused(format!("{} needs approval in the app.", job.recipe.name)));
        }
        let _running = lock(&self.removing);
        let measured: Vec<&str> =
            jobs.iter().flat_map(|j| &j.paths).filter_map(|(path, _)| path.to_str()).collect();
        let (drives, free_before) = self.measure(&measured)?;
        // A command covers all its paths at once; otherwise each path is worked on by itself.
        let work: Vec<(&SafeJob, &[(PathBuf, u64)])> = jobs
            .iter()
            .flat_map(|job| {
                let size = if job.recipe.command.is_empty() { 1 } else { job.paths.len().max(1) };
                job.paths.chunks(size).map(move |paths| (job, paths))
            })
            .collect();
        let units: Vec<Unit> = work
            .iter()
            .map(|(_, paths)| Unit::new(paths.iter().map(|(p, _)| p.to_string_lossy().into_owned()).collect()))
            .collect();
        let expected = jobs.iter().flat_map(|j| &j.paths).fold(0u64, |sum, (_, size)| sum.saturating_add(*size));
        let run = Run { progress, drives: &drives, free_before, expected, workers: crate::workers() };
        let (results, free_after) = self.run_units(run, &units, |index| {
            let (job, paths) = work[index];
            self.safe_unit(job, paths, actor)
        });
        let outcomes = results.into_iter().flatten().collect();
        Ok(CleanupReport { outcomes, free_before, free_after, waiting_in_bin: 0 })
    }

    fn safe_unit(&self, job: &SafeJob, paths: &[(PathBuf, u64)], actor: Actor) -> Vec<Outcome> {
        let recipe = &job.recipe;
        let mut outcomes = Vec::new();
        if let Some(app) = recipe.skip_if_running.iter().find(|app| self.parts.system.is_running(app)) {
            let note = format!("{app} is running. Close it and try again.");
            outcomes.extend(paths.iter().map(|(path, size)| {
                outcome(&path.to_string_lossy(), OutcomeStatus::Skipped, *size, Some(note.clone()))
            }));
        } else if recipe.command.is_empty() {
            for (path, size) in paths {
                self.remove_safe(recipe, path, *size, actor, &mut outcomes);
            }
        } else {
            self.run_command(job, actor, &mut outcomes);
        }
        outcomes
    }

    fn remove_safe(&self, recipe: &Recipe, path: &Path, size: u64, actor: Actor, outcomes: &mut Vec<Outcome>) {
        let shown = path.to_string_lossy().into_owned();
        let skip = |note: String| outcome(&shown, OutcomeStatus::Skipped, size, Some(note));
        let checked = match self.parts.guard.check(path) {
            Ok(checked) => checked,
            Err(refusal) => return outcomes.push(skip(refusal.reason)),
        };
        let Some(is_root) = place_in_recipe(recipe, &checked.path) else {
            return outcomes.push(skip("It is not one of this recipe's places.".into()));
        };
        if !(recipe.contents_only && is_root) {
            return outcomes.push(self.remove_one(recipe, &checked, size, actor));
        }
        let children = fs::read_dir(&checked.path).and_then(|entries| {
            entries.map(|entry| entry.map(|e| e.path())).collect::<std::io::Result<Vec<_>>>()
        });
        match children {
            Err(e) => outcomes.push(skip(format!("Could not list its contents: {e}"))),
            Ok(children) => {
                for child in children {
                    let size = newest_and_size(&child).map_or(0, |(_, size)| size);
                    outcomes.push(match self.parts.guard.check(&child) {
                        Ok(checked) => self.remove_one(recipe, &checked, size, actor),
                        Err(refusal) => {
                            outcome(&child.to_string_lossy(), OutcomeStatus::Skipped, size, Some(refusal.reason))
                        }
                    });
                }
            }
        }
    }

    fn remove_one(&self, recipe: &Recipe, first: &Checked, size: u64, actor: Actor) -> Outcome {
        let path = first.path.as_path();
        let shown = path.to_string_lossy().into_owned();
        let skip = |note: String| outcome(&shown, OutcomeStatus::Skipped, size, Some(note));
        if recipe.min_age_days > 0 {
            let limit = self.parts.system.now() - i64::from(recipe.min_age_days) * DAY;
            if !newest_and_size(path).is_some_and(|(newest, _)| newest <= limit) {
                return skip("It changed too recently.".into());
            }
        }
        if let Some(note) = self.in_use(path) {
            return skip(note);
        }
        match self.parts.guard.check(path) {
            Err(refusal) => return skip(refusal.reason),
            Ok(now) if now.identity != first.identity => {
                return outcome(&shown, OutcomeStatus::Changed, size, Some("Something else is now at this path.".into()));
            }
            Ok(_) => {}
        }
        let task = Task {
            path: &shown,
            allocated: size,
            actor,
            method: RemovalMethod::Permanent,
            recipe_id: Some(&recipe.id),
        };
        self.logged(&task, || self.parts.remover.remove_for_good(path))
    }

    /// A command cleans everything it knows about, so one refused path stops the whole job.
    fn run_command(&self, job: &SafeJob, actor: Actor, outcomes: &mut Vec<Outcome>) {
        let Some((program, args)) = job.recipe.command.split_first() else { return };
        if job.paths.is_empty() {
            return;
        }
        let mut targets = Vec::new();
        let mut problem = None;
        for (path, size) in &job.paths {
            let shown = match self.parts.guard.check(path) {
                Ok(checked) => {
                    if place_in_recipe(&job.recipe, &checked.path).is_none() {
                        problem.get_or_insert("A path is not one of this recipe's places.".to_string());
                    } else if let Some(note) = self.in_use(&checked.path) {
                        problem.get_or_insert(note);
                    }
                    checked.path.to_string_lossy().into_owned()
                }
                Err(refusal) => {
                    problem.get_or_insert(refusal.reason);
                    path.to_string_lossy().into_owned()
                }
            };
            targets.push((shown, *size));
        }
        let task = |(path, size): &(String, u64)| Logged {
            id: Uuid::new_v4().to_string(),
            path: path.clone(),
            size: *size,
        };
        let entries: Vec<Logged> = targets.iter().map(task).collect();
        let record = |entry: &Logged, status, note: &Option<String>| {
            let task = Task {
                path: &entry.path,
                allocated: entry.size,
                actor,
                method: RemovalMethod::Command,
                recipe_id: Some(&job.recipe.id),
            };
            self.record(&entry.id, &task, status, note.clone())
        };

        let (status, note) = if let Some(note) = problem {
            (OutcomeStatus::Skipped, Some(note))
        } else if let Some(e) =
            entries.iter().find_map(|entry| record(entry, OutcomeStatus::Started, &None).err())
        {
            (OutcomeStatus::Failed, Some(format!("Not run, because history could not be written: {e}")))
        } else {
            let (status, note) = match self.parts.system.run(program, args) {
                Some(Ok(())) => (OutcomeStatus::Removed, None),
                Some(Err(e)) => (OutcomeStatus::Failed, Some(e.to_string())),
                None => (
                    OutcomeStatus::Skipped,
                    Some(format!("{program} is not installed, so this needs your review instead.")),
                ),
            };
            let mut unrecorded = None;
            for entry in &entries {
                if let Err(e) = record(entry, status, &note) {
                    unrecorded = Some(format!("History could not be updated: {e}"));
                }
            }
            (status, note.or(unrecorded))
        };
        outcomes.extend(entries.iter().map(|e| outcome(&e.path, status, e.size, note.clone())));
    }

    pub fn waiting_in_bin(&self) -> Vec<CartItem> {
        lock(&self.cart).iter().filter(|e| e.in_bin).map(|e| e.item.clone()).collect()
    }

    pub fn free_waiting_space(&self, progress: ProgressSink) -> AppResult<CleanupReport> {
        let _running = lock(&self.removing);
        let items = self.waiting_in_bin();
        let measured: Vec<&str> = items.iter().map(|i| i.path.as_str()).collect();
        let (drives, free_before) = self.measure(&measured)?;
        let expected = items.iter().fold(0u64, |sum, item| sum.saturating_add(item.allocated));
        let units: Vec<Unit> = items.iter().map(|item| Unit::new(vec![item.path.clone()])).collect();
        // Purges stay one at a time: each reads the whole Recycle Bin.
        let run = Run { progress, drives: &drives, free_before, expected, workers: 1 };
        let (outcomes, free_after) = self.run_units(run, &units, |index| self.purge(&items[index]));
        Ok(CleanupReport { outcomes, free_before, free_after, waiting_in_bin: 0 })
    }

    fn purge(&self, item: &CartItem) -> Outcome {
        let task = Task {
            path: &item.path,
            allocated: item.allocated,
            actor: Actor::Person,
            method: RemovalMethod::Permanent,
            recipe_id: None,
        };
        let result = self.logged(&task, || self.parts.remover.purge_recycled(Path::new(&item.path)));
        if result.status == OutcomeStatus::Removed
            && let Some(entry) = lock(&self.cart).iter_mut().find(|e| e.item.id == item.id)
        {
            entry.in_bin = false;
        }
        result
    }

    fn in_use(&self, path: &Path) -> Option<String> {
        let apps = self.parts.system.used_by(path);
        (!apps.is_empty()).then(|| format!("In use by {}.", apps.join(", ")))
    }

    fn record(&self, id: &str, task: &Task, status: OutcomeStatus, note: Option<String>) -> AppResult<()> {
        self.parts.history.record(&HistoryEntry {
            id: id.into(),
            at: self.parts.system.now(),
            path: task.path.into(),
            allocated: task.allocated,
            asked_by: task.actor,
            method: task.method,
            status,
            note,
            recipe_id: task.recipe_id.map(Into::into),
        })
    }

    /// Writes history, removes, and updates history. Without history nothing is removed.
    fn logged(&self, task: &Task, remove: impl FnOnce() -> AppResult<()>) -> Outcome {
        let id = Uuid::new_v4().to_string();
        if let Err(e) = self.record(&id, task, OutcomeStatus::Started, None) {
            let note = format!("Not removed, because history could not be written: {e}");
            return outcome(task.path, OutcomeStatus::Failed, task.allocated, Some(note));
        }
        let (status, mut note) = match remove() {
            Ok(()) => (OutcomeStatus::Removed, None),
            Err(e) => (OutcomeStatus::Failed, Some(e.to_string())),
        };
        if let Err(e) = self.record(&id, task, status, note.clone()) {
            note.get_or_insert(format!("History could not be updated: {e}"));
        }
        outcome(task.path, status, task.allocated, note)
    }

    /// Free space of every drive involved, added up.
    fn measure(&self, measured: &[&str]) -> AppResult<(Vec<PathBuf>, u64)> {
        let mut drives: Vec<PathBuf> = Vec::new();
        for parts in measured.iter().filter_map(|p| paths::parts(Path::new(p)).ok()) {
            let drive = paths::plain(&parts[..1]);
            if !drives.contains(&drive) {
                drives.push(drive);
            }
        }
        let free = self.free(&drives)?;
        Ok((drives, free))
    }

    fn free(&self, drives: &[PathBuf]) -> AppResult<u64> {
        drives.iter().try_fold(0u64, |sum, drive| Ok(sum.saturating_add(self.parts.system.free_space(drive)?)))
    }

    /// Works through the units, reporting as it goes. Returns the results in order and the free
    /// space afterwards.
    fn run_units<T: Send + Sync>(
        &self,
        run: Run,
        units: &[Unit],
        work: impl Fn(usize) -> T + Sync,
    ) -> (Vec<T>, u64) {
        let free = || self.free(run.drives).ok();
        // A failed measurement must not hide what was removed.
        progress::run(run.progress, units, run.expected, run.workers, run.free_before, &free, work)
    }
}

struct Run<'a> {
    progress: ProgressSink<'a>,
    drives: &'a [PathBuf],
    free_before: u64,
    expected: u64,
    workers: usize,
}

struct Logged {
    id: String,
    path: String,
    size: u64,
}

/// `Some(true)` if `path` is one of the recipe's own folders, `Some(false)` if it is inside one,
/// and `None` if it is elsewhere. A recipe without fixed paths treats the given path as its folder.
fn place_in_recipe(recipe: &Recipe, path: &Path) -> Option<bool> {
    if recipe.paths.is_empty() {
        return Some(true);
    }
    let key = paths::key(&paths::parts(path).ok()?);
    let mut inside = None;
    for pattern in &recipe.paths {
        let Some(root) = expand(pattern).and_then(|root| fs::canonicalize(root).ok()) else { continue };
        let Ok(root) = paths::parts(&root).map(|p| paths::key(&p)) else { continue };
        if key == root {
            return Some(true);
        }
        if key.starts_with(&root) {
            inside = Some(false);
        }
    }
    // Folder-name matches can be anywhere.
    inside.or_else(|| (!recipe.folder_names.is_empty()).then_some(false))
}

fn expand(pattern: &str) -> Option<String> {
    let mut pieces = pattern.split('%');
    let mut out = pieces.next()?.to_string();
    while let Some(name) = pieces.next() {
        out.push_str(&std::env::var(name).ok()?);
        out.push_str(pieces.next()?);
    }
    Some(out.replace('/', "\\"))
}

/// Newest change anywhere in the item, and its total size. Links are not followed.
fn newest_and_size(path: &Path) -> Option<(Timestamp, u64)> {
    let (mut newest, mut size) = (0, 0u64);
    let mut pending = vec![path.to_path_buf()];
    while let Some(path) = pending.pop() {
        let info = fs::symlink_metadata(&path).ok()?;
        let changed = info.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs() as Timestamp;
        newest = newest.max(changed);
        if info.is_dir() {
            for entry in fs::read_dir(&path).ok()? {
                pending.push(entry.ok()?.path());
            }
        } else {
            size = size.saturating_add(info.len());
        }
    }
    Some((newest, size))
}
