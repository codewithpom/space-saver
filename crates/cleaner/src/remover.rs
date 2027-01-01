//! Removing files for real.

use crate::{paths, tree};
use contracts::{AppError, AppResult, Remover};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

/// Allowance for rounding in the deletion time Windows records.
const CLOCK_SLACK: i64 = 2;

#[derive(Default)]
pub struct WindowsRemover {
    recycled: Mutex<Vec<Recycled>>,
}

/// When we recycled a path, so a purge cannot take someone else's item with the same name.
struct Recycled {
    path: PathBuf,
    from: i64,
    to: i64,
}

impl WindowsRemover {
    fn log(&self) -> MutexGuard<'_, Vec<Recycled>> {
        self.recycled.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Remover for WindowsRemover {
    fn recycle(&self, path: &Path) -> AppResult<()> {
        let parts = item_parts(path)?;
        if paths::drive_type(&parts[0]) != paths::DRIVE_FIXED {
            return Err(AppError::Refused("This drive may have no Recycle Bin.".into()));
        }
        let plain = paths::plain(&parts);
        let from = now();
        // `trash` uses ITransferSource::RecycleItem, which fails rather than delete for good.
        // A thread of its own avoids clashing with however the caller set up COM.
        let target = plain.clone();
        std::thread::spawn(move || trash::delete(target))
            .join()
            .map_err(|_| AppError::Other("Moving to the Recycle Bin stopped unexpectedly.".into()))?
            .map_err(|e| AppError::Other(format!("Not moved to the Recycle Bin: {e}")))?;
        self.log().push(Recycled { path: plain, from, to: now() });
        Ok(())
    }

    fn remove_for_good(&self, path: &Path) -> AppResult<()> {
        let target = paths::verbatim(&item_parts(path)?);
        let failed = |e: io::Error| AppError::Other(format!("Could not remove it completely: {e}"));
        let info = fs::symlink_metadata(&target).map_err(failed)?;
        if info.file_type().is_symlink() {
            return Err(AppError::Refused("It is now a link.".into()));
        }
        tree::remove(&target, info.is_dir())
    }

    fn purge_recycled(&self, original: &Path) -> AppResult<()> {
        let original = paths::plain(&item_parts(original)?);
        let (index, from, to) = self
            .log()
            .iter()
            .enumerate()
            .rev()
            .find(|(_, r)| r.path == original)
            .map(|(i, r)| (i, r.from, r.to))
            .ok_or_else(|| AppError::NotFound("This app has no record of recycling it.".into()))?;
        std::thread::spawn(move || purge(&original, from, to))
            .join()
            .map_err(|_| AppError::Other("Emptying from the Recycle Bin stopped unexpectedly.".into()))??;
        let mut log = self.log();
        if log.get(index).is_some_and(|r| r.from == from && r.to == to) {
            log.remove(index);
        }
        Ok(())
    }
}

fn purge(original: &Path, from: i64, to: i64) -> AppResult<()> {
    let failed = |e: trash::Error| AppError::Other(format!("Could not empty it from the Recycle Bin: {e}"));
    let newest = trash::os_limited::list()
        .map_err(failed)?
        .into_iter()
        .filter(|item| item.original_path().as_os_str() == original.as_os_str())
        .filter(|item| (from - CLOCK_SLACK..=to + CLOCK_SLACK).contains(&item.time_deleted))
        .max_by_key(|item| item.time_deleted)
        .ok_or_else(|| AppError::NotFound("It is no longer in the Recycle Bin.".into()))?;
    trash::os_limited::purge_all([newest]).map_err(failed)
}

fn item_parts(path: &Path) -> AppResult<Vec<String>> {
    let parts = paths::parts(path).map_err(|reason| AppError::Refused(reason.into()))?;
    if parts.len() < 2 {
        return Err(AppError::Refused("A whole drive is never removed.".into()));
    }
    Ok(parts)
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}
