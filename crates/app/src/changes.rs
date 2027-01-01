//! Keeping the map current while the disk changes.

use crate::hidden::key;
use crate::{AppCore, AppEvent, lock};
use contracts::{DiskView, ScanBatch, flags};
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

const GATHER: Duration = Duration::from_millis(500);
/// The shortest time between two `DiskChanged` events for background changes, as each
/// one makes the window ask for everything again.
const QUIET: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(crate) struct DiskNotice {
    sent: Option<Instant>,
    /// The number of the delayed send that is still wanted.
    waiting: Option<u64>,
    delays: u64,
}

impl AppCore {
    /// Tells the window at once, which also covers any change still waiting to be sent.
    pub(crate) fn disk_changed_now(&self) {
        {
            let mut notice = lock(&self.disk_notice);
            notice.sent = Some(Instant::now());
            notice.waiting = None;
        }
        self.emit(AppEvent::DiskChanged);
    }

    /// Tells the window now if it has not heard for a while, and otherwise once that
    /// time is up. The timer thread only exists while a change is waiting.
    fn disk_changed_soon(&self) {
        let (delay, number) = {
            let mut notice = lock(&self.disk_notice);
            if notice.waiting.is_some() {
                return;
            }
            let left = notice.sent.and_then(|at| QUIET.checked_sub(at.elapsed()));
            let Some(delay) = left else {
                drop(notice);
                return self.disk_changed_now();
            };
            notice.delays += 1;
            notice.waiting = Some(notice.delays);
            (delay, notice.delays)
        };
        let me = self.me.clone();
        let timer = thread::Builder::new().name("disk-notice".into()).spawn(move || {
            thread::sleep(delay);
            let Some(core) = me.upgrade() else { return };
            let wanted = lock(&core.disk_notice).waiting == Some(number);
            if wanted {
                core.disk_changed_now();
            }
        });
        if timer.is_err() {
            self.disk_changed_now();
        }
    }
}

impl AppCore {
    /// Reads these folders again and updates the map. Folders not in the map are skipped.
    pub fn folders_changed(&self, paths: &[String]) {
        // The scan may already have read these folders, so apply them to its result.
        if let Some(deferred) = lock(&self.deferred).as_mut() {
            deferred.extend(paths.iter().cloned());
            return;
        }
        if self.read().is_none() {
            return;
        }
        // Writing our own data would otherwise cause endless updates.
        let own = (self.deps.env)("LOCALAPPDATA").map(|dir| {
            let mut own = key(&dir);
            own.push("space-saver".into());
            own
        });
        let mut synced = false;
        for path in paths.iter().collect::<BTreeSet<_>>() {
            if own.as_ref().is_some_and(|own| key(path).starts_with(own)) {
                continue;
            }
            // A folder that is gone shows up as a change in its parent.
            let Ok(mut direct) = scanner::list_folder(Path::new(path)) else { continue };
            let new_folders = {
                let mut disk = self.write();
                let Some(disk) = disk.as_mut() else { return };
                keep_scan_figures(&disk.index.view_children(path), &mut direct);
                disk.index.sync_folder(path, &direct)
            };
            let Ok(new_folders) = new_folders else { continue };
            synced = true;
            for folder in new_folders {
                self.rescan(&folder);
            }
        }
        if synced {
            self.changed();
            self.disk_changed_soon();
        }
    }
}

/// A folder listing cannot see hard links, so an unchanged file keeps the size on disk
/// that the scan gave it.
fn keep_scan_figures(known: &[contracts::ItemRow], direct: &mut ScanBatch) {
    let known: HashMap<&str, &contracts::ItemRow> = known
        .iter()
        .filter(|row| !row.is_dir)
        .map(|row| (row.path.rsplit('\\').next().unwrap_or(&row.path), row))
        .collect();
    let names = &direct.names;
    for entry in &mut direct.entries {
        if entry.flags & (flags::DIR | flags::LINK) != 0 {
            continue;
        }
        let start = entry.name_off as usize;
        let Some(name) = names.get(start..start + entry.name_len as usize) else { continue };
        let Some(row) = known.get(name) else { continue };
        if row.logical == entry.logical && row.last_changed.unwrap_or(0) == entry.modified.max(0) {
            entry.allocated = row.allocated;
            if row.is_hard_linked {
                entry.flags |= flags::HARD_LINK;
            }
        }
    }
}

/// Gathers bursts of changes, and rests in proportion to the work done so a busy disk
/// never takes a whole core.
pub fn watch_changes(core: Arc<AppCore>) -> std::io::Result<mpsc::Sender<Vec<String>>> {
    let (sender, receiver) = mpsc::channel::<Vec<String>>();
    thread::Builder::new().name("disk-changes".into()).spawn(move || {
        while let Ok(first) = receiver.recv() {
            thread::sleep(GATHER);
            let mut paths: BTreeSet<String> = first.into_iter().collect();
            paths.extend(receiver.try_iter().flatten());
            let began = Instant::now();
            core.folders_changed(&paths.into_iter().collect::<Vec<_>>());
            thread::sleep(began.elapsed() * 3);
        }
    })?;
    Ok(sender)
}
