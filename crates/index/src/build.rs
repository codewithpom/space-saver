//! Everything that changes the tree.

use crate::*;
use mathom_core::FileEntry;
use std::collections::HashMap;

/// How far past the entries received so far a scan id may point. Bounds the memory a bad id can claim.
const ID_SLACK: u64 = 1 << 20;

fn file_entry(id: NodeId, parent: NodeId, flags: u16, logical: u64, allocated: u64, modified: Timestamp) -> FileEntry {
    FileEntry {
        path_id: id,
        parent_id: parent,
        name_off: 0,
        name_len: 0,
        flags: EntryFlags(flags),
        size: logical,
        allocated_size: allocated,
        mtime: modified,
    }
}

fn invalid(what: &str) -> AppError {
    AppError::Invalid(format!("bad scan data: {what}"))
}

fn entry_name<'a>(batch: &'a ScanBatch, entry: &WireEntry) -> AppResult<&'a str> {
    batch.name(entry).ok_or_else(|| invalid("name outside the buffer"))
}

fn check_name(name: &str) -> AppResult<()> {
    if name.is_empty() || name == "." || name == ".." || name.contains(['\\', '/']) {
        return Err(invalid("unusable name"));
    }
    Ok(())
}

impl DiskIndex {
    /// `Started` clears everything.
    pub fn apply(&mut self, event: &ScanEvent) -> AppResult<()> {
        match event {
            ScanEvent::Started { root, .. } => {
                self.clear();
                self.root = Some(normalize(root));
            }
            ScanEvent::Batch(batch) => self.add_scan_batch(batch)?,
            ScanEvent::Finished { at, .. } => {
                if !self.tree().is_live(Tree::ROOT) {
                    return Err(invalid("scan finished without a root"));
                }
                drop(self.builder.release_name_index());
                self.builder.shrink_to_fit();
                self.scanned_at = Some(*at);
            }
            ScanEvent::Failed { .. } => self.clear(),
            ScanEvent::Progress { .. } | ScanEvent::FoldersChanged { .. } | ScanEvent::WatchLost { .. } => {}
        }
        Ok(())
    }

    fn clear(&mut self) {
        let hidden = std::mem::take(&mut self.hidden);
        *self = DiskIndex::new(IndexOptions::default());
        self.hidden = hidden;
    }

    /// The whole batch is checked before any of it is added, because mathom asserts on bad input.
    fn add_scan_batch(&mut self, batch: &ScanBatch) -> AppResult<()> {
        if self.root.is_none() || self.is_ready() {
            return Err(invalid("entries outside a scan"));
        }
        let received = self.received.saturating_add(batch.entries.len() as u64);
        let limit = received.saturating_mul(2).saturating_add(ID_SLACK).min(u64::from(u32::MAX - 1));
        // Ids added by this batch, and whether each is a folder.
        let mut added: HashMap<u32, bool> = HashMap::with_capacity(batch.entries.len());
        let tree = self.tree();
        for entry in &batch.entries {
            let name = entry_name(batch, entry)?;
            if u64::from(entry.id) >= limit {
                return Err(invalid("id out of range"));
            }
            if tree.is_live(entry.id) || added.contains_key(&entry.id) {
                return Err(invalid("id used twice"));
            }
            if entry.id == 0 {
                if entry.parent != 0 || entry.flags & flags::DIR == 0 {
                    return Err(invalid("root must be a folder"));
                }
            } else {
                check_name(name)?;
                let parent_is_dir = added
                    .get(&entry.parent)
                    .copied()
                    .unwrap_or_else(|| tree.is_live(entry.parent) && tree.node(entry.parent).is_dir());
                if !parent_is_dir {
                    return Err(invalid("unknown parent"));
                }
            }
            added.insert(entry.id, entry.flags & flags::DIR != 0);
        }
        self.received = received;
        for entry in &batch.entries {
            let node = file_entry(entry.id, entry.parent, entry.flags, entry.logical, entry.allocated, entry.modified);
            self.add(entry_name(batch, entry)?, &node);
        }
        Ok(())
    }

    /// The parent must already be there.
    fn add(&mut self, name: &str, entry: &FileEntry) {
        self.builder.add_entry(name, entry);
        let node = self.node(entry.path_id);
        if node.is_dir() {
            return;
        }
        let time = node.newest_file;
        let mut up = node.parent();
        while let Some(id) = up {
            let folder = self.node(id);
            if folder.newest_file != NO_FILE && folder.newest_file >= time {
                break;
            }
            up = folder.parent();
            self.builder.set_newest_file(id, time);
        }
    }

    /// Adds a new direct or indirect child and returns its id.
    fn add_new(&mut self, name: &str, mut entry: FileEntry, next: &mut u32) -> NodeId {
        entry.path_id = self.take_id(next);
        self.add(name, &entry);
        entry.path_id
    }

    fn take_id(&mut self, next: &mut u32) -> NodeId {
        self.free.pop().unwrap_or_else(|| {
            let id = *next;
            *next += 1;
            id
        })
    }

    fn detach(&mut self, id: NodeId) {
        let mut stack = vec![id];
        let mut ids = Vec::new();
        while let Some(current) = stack.pop() {
            ids.push(current);
            stack.extend(self.tree().children(current));
        }
        if self.builder.remove(id).is_some() {
            self.free.append(&mut ids);
        }
    }

    /// Recomputes the newest file time of `dir` and every folder above it.
    fn refresh_newest(&mut self, dir: NodeId) {
        let mut current = Some(dir);
        while let Some(id) = current {
            let newest = self.tree().children(id).map(|c| self.node(c).newest_file).filter(|&t| t != NO_FILE).max();
            self.builder.set_newest_file(id, newest.unwrap_or(NO_FILE));
            current = self.node(id).parent();
        }
    }

    pub fn remove(&mut self, path: &str) -> AppResult<()> {
        let id = self.find_visible(path, &self.hidden_ids())?;
        let Some(parent) = self.node(id).parent() else {
            return Err(AppError::Refused("the scanned root can't be removed".into()));
        };
        self.detach(id);
        self.refresh_newest(parent);
        Ok(())
    }

    fn find_folder(&self, path: &str) -> AppResult<NodeId> {
        // Hidden folders still change on disk, and their sizes must stay right.
        let id = self.find_visible(path, &HashSet::new())?;
        if !self.node(id).is_dir() {
            return Err(AppError::Invalid(format!("not a folder: {path}")));
        }
        Ok(id)
    }

    /// Makes the direct contents of a folder match `direct`, keeping what is inside
    /// subfolders that stayed. Returns new folders that need scanning.
    pub fn sync_folder(&mut self, path: &str, direct: &ScanBatch) -> AppResult<Vec<String>> {
        let dir = self.find_folder(path)?;
        let mut own = None;
        let mut incoming = Vec::with_capacity(direct.entries.len());
        for entry in &direct.entries {
            let name = entry_name(direct, entry)?;
            if entry.id == 0 {
                own = Some(entry);
                continue;
            }
            check_name(name)?;
            if entry.parent != 0 {
                return Err(invalid("entry is not directly inside the folder"));
            }
            incoming.push((entry, name));
        }

        let mut existing: HashMap<String, Vec<NodeId>> = HashMap::new();
        for child in self.tree().children(dir) {
            existing.entry(lower(self.tree().name(child))).or_default().push(child);
        }

        let mut stale = Vec::new();
        let mut fresh = Vec::new();
        for (entry, name) in incoming {
            let matched = existing.get_mut(&lower(name)).and_then(|ids| {
                let exact = ids.iter().position(|&id| self.tree().name(id) == name);
                let at = exact.or_else(|| (!ids.is_empty()).then_some(0))?;
                Some(ids.swap_remove(at))
            });
            let Some(id) = matched else {
                fresh.push((entry, name));
                continue;
            };
            let node = self.node(id);
            let is_dir = entry.flags & flags::DIR != 0;
            let same_kind = node.is_dir() == is_dir
                && (node.flags.0 ^ entry.flags) & flags::LINK == 0;
            let unchanged = is_dir
                || (node.size == entry.logical && node.allocated == entry.allocated && self.tree().name(id) == name);
            if same_kind && unchanged {
                self.builder.set_meta(id, EntryFlags(entry.flags), entry.modified);
            } else {
                stale.push(id);
                fresh.push((entry, name));
            }
        }
        stale.extend(existing.into_values().flatten());
        for id in stale {
            self.detach(id);
        }

        let mut next = self.tree().len() as u32;
        for &(entry, name) in &fresh {
            let node = file_entry(0, dir, entry.flags, entry.logical, entry.allocated, entry.modified);
            self.add_new(name, node, &mut next);
        }
        if let Some(entry) = own {
            let flags = self.node(dir).flags;
            self.builder.set_meta(dir, flags, entry.modified);
        }
        self.refresh_newest(dir);

        let base = self.path_of(dir);
        Ok(fresh
            .iter()
            .filter(|(entry, _)| entry.flags & flags::DIR != 0 && entry.flags & flags::LINK == 0)
            .map(|(_, name)| join(&base, name))
            .collect())
    }

    /// Replaces the contents of a folder with a finished scan of it.
    pub fn attach_folder(&mut self, path: &str, events: &[ScanEvent]) -> AppResult<()> {
        let dir = self.find_folder(path)?;
        let mut scan = DiskIndex::new(IndexOptions::default());
        for event in events {
            if let ScanEvent::Failed { message } = event {
                return Err(AppError::Other(message.clone()));
            }
            scan.apply(event)?;
        }
        if !scan.is_ready() {
            return Err(invalid("folder scan did not finish"));
        }
        let base = self.path_of(dir);
        if !scan.root.as_deref().is_some_and(|r| same_name(r, &base)) {
            return Err(invalid("scan is of a different folder"));
        }

        let old: Vec<NodeId> = self.tree().children(dir).collect();
        for id in old {
            self.detach(id);
        }

        let source = scan.tree();
        let mut next = self.tree().len() as u32;
        let mut queue = vec![(Tree::ROOT, dir)];
        while let Some((from, to)) = queue.pop() {
            for child in source.children(from) {
                let node = source.node(child);
                let (logical, allocated) = match node.is_dir() {
                    true => (0, own_allocated(source, child)),
                    false => (node.size, node.allocated),
                };
                let entry = file_entry(0, to, node.flags.0, logical, allocated, node.mtime.into());
                let id = self.add_new(source.name(child), entry, &mut next);
                if node.is_dir() {
                    queue.push((child, id));
                }
            }
        }
        let flags = self.node(dir).flags;
        self.builder.set_meta(dir, flags, source.node(Tree::ROOT).mtime.into());
        self.refresh_newest(dir);
        Ok(())
    }
}

/// A folder's node holds the total of everything inside; this is its own share.
fn own_allocated(tree: &Tree, dir: NodeId) -> u64 {
    let inside = tree.children(dir).fold(0u64, |sum, c| sum.saturating_add(tree.node(c).allocated));
    tree.node(dir).allocated.saturating_sub(inside)
}
