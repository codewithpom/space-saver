//! Follows a volume's change journal and reports which folders changed.

use crate::helper::Replies;
use crate::pipe::Handle;
use contracts::{HelperReply, ScanEvent};
use ntfs_reader::{Journal, JournalOptions, Volume};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const INTERVAL: Duration = Duration::from_millis(500);

/// Starts watching `drive` unless it is already watched.
pub(crate) fn start(
    drive: &str,
    watchers: &mut HashMap<char, JoinHandle<()>>,
    replies: &Arc<Replies>,
    stop: &Arc<Handle>,
) -> io::Result<()> {
    let mut chars = drive.chars();
    let letter = match (chars.next(), chars.as_str()) {
        (Some(c), ":" | r":\") if c.is_ascii_alphabetic() => c.to_ascii_uppercase(),
        _ => {
            replies.send(&lost(format!("{drive} is not a drive")));
            return Ok(());
        }
    };
    if watchers.get(&letter).is_some_and(|w| !w.is_finished()) {
        return Ok(());
    }
    let (replies, stop) = (replies.clone(), stop.clone());
    let watcher = thread::Builder::new()
        .name(format!("helper-watch-{letter}"))
        .spawn(move || {
            if let Err(e) = follow(letter, &replies, &stop) {
                replies.send(&lost(format!("Stopped watching {letter}: {e}")));
            }
        })?;
    watchers.insert(letter, watcher);
    Ok(())
}

fn lost(message: String) -> HelperReply {
    HelperReply::Event(ScanEvent::WatchLost { message })
}

/// Reports from now on until `stop` is set. An error means changes were missed.
fn follow(
    letter: char,
    replies: &Replies,
    stop: &Handle,
) -> Result<(), Box<dyn std::error::Error>> {
    let volume = Volume::new(format!(r"\\.\{letter}:"))?;
    let mut journal = Journal::new(volume, JournalOptions::default())?;
    while !stop.wait(INTERVAL) {
        let mut paths = BTreeSet::new();
        let mut resolved = HashSet::new();
        let began = Instant::now();
        loop {
            let read = journal.read_sized(1 << 16)?;
            for record in &read.records {
                // Looking a folder up opens a handle, so do it once per burst.
                if resolved.contains(&record.parent_id) {
                    continue;
                }
                let path = journal.resolve_path(record);
                if let Some(folder) = path.as_deref().and_then(Path::parent) {
                    resolved.insert(record.parent_id);
                    paths.insert(plain_path(folder));
                }
            }
            // A busy volume may never be caught up, so report regularly anyway.
            if read.caught_up || began.elapsed() >= INTERVAL {
                break;
            }
        }
        if !paths.is_empty() {
            let paths = paths.into_iter().collect();
            if !replies.send(&HelperReply::Event(ScanEvent::FoldersChanged { paths })) {
                break;
            }
        }
    }
    Ok(())
}

/// `\\.\C:\Users` becomes `C:\Users`; a drive root keeps its backslash.
fn plain_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    let mut plain = text.strip_prefix(r"\\.\").unwrap_or(&text).to_string();
    if plain.ends_with(':') {
        plain.push('\\');
    }
    plain
}
