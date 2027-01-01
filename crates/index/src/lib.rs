//! The in-memory disk, built from scan events.

mod build;
mod query;
mod view;

use contracts::*;
use mathom_core::{EntryFlags, NO_FILE, Node, NodeId, Tree, TreeBuilder};
use std::collections::HashSet;

#[derive(Default)]
pub struct IndexOptions {
    /// Folders whose contents count in totals but are never named.
    pub hidden: Vec<String>,
}

pub struct DiskIndex {
    hidden: Vec<String>,
    builder: TreeBuilder,
    /// Full path of the scanned folder; `None` until a scan starts.
    root: Option<String>,
    scanned_at: Option<Timestamp>,
    /// Ids of removed nodes, ready for reuse.
    free: Vec<NodeId>,
    received: u64,
}

fn normalize(path: &str) -> String {
    let mut p = path.replace('/', "\\");
    if let Some(rest) = p.strip_prefix(r"\\?\")
        && !rest.starts_with(r"UNC\")
    {
        p = rest.to_string();
    }
    p.truncate(p.trim_end_matches('\\').len());
    if p.ends_with(':') {
        p.push('\\');
    }
    p
}

fn lower(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}

fn same_name(a: &str, b: &str) -> bool {
    if a.is_ascii() && b.is_ascii() {
        a.eq_ignore_ascii_case(b)
    } else {
        a.chars().flat_map(char::to_lowercase).eq(b.chars().flat_map(char::to_lowercase))
    }
}

fn join(base: &str, name: &str) -> String {
    let separator = if base.ends_with('\\') { "" } else { "\\" };
    format!("{base}{separator}{name}")
}

impl DiskIndex {
    pub fn new(options: IndexOptions) -> Self {
        DiskIndex {
            hidden: options.hidden.iter().map(|p| normalize(p)).collect(),
            builder: TreeBuilder::new(),
            root: None,
            scanned_at: None,
            free: Vec::new(),
            received: 0,
        }
    }

    pub fn is_ready(&self) -> bool {
        self.scanned_at.is_some()
    }

    pub fn item(&self, path: &str) -> AppResult<ItemRow> {
        let id = self.find_visible(path, &self.hidden_ids())?;
        Ok(self.row(id, self.path_of(id)))
    }

    fn tree(&self) -> &Tree {
        self.builder.tree()
    }

    fn node(&self, id: NodeId) -> &Node {
        self.tree().node(id)
    }

    fn require_ready(&self) -> AppResult<()> {
        if self.is_ready() { Ok(()) } else { Err(AppError::NotScanned) }
    }

    fn child_named(&self, dir: NodeId, name: &str) -> Option<NodeId> {
        let tree = self.tree();
        // Case-sensitive folders can hold names that differ only in case.
        tree.children(dir)
            .find(|&c| tree.name(c) == name)
            .or_else(|| tree.children(dir).find(|&c| same_name(tree.name(c), name)))
    }

    /// Walks `path` from the root, giving up at any node in `blocked`.
    fn find(&self, path: &str, blocked: &HashSet<NodeId>) -> Option<NodeId> {
        let root = self.root.as_deref()?;
        if !self.tree().is_live(Tree::ROOT) {
            return None;
        }
        let path = normalize(path);
        let base = root.trim_end_matches('\\');
        let depth = base.split('\\').count();
        let mut parts = path.split('\\');
        let mut head = parts.by_ref().take(depth);
        if !base.split('\\').all(|b| head.next().is_some_and(|p| same_name(b, p))) {
            return None;
        }
        let mut id = Tree::ROOT;
        if blocked.contains(&id) {
            return None;
        }
        for part in parts.filter(|p| !p.is_empty()) {
            id = self.child_named(id, part)?;
            if blocked.contains(&id) {
                return None;
            }
        }
        Some(id)
    }

    fn hidden_ids(&self) -> HashSet<NodeId> {
        let none = HashSet::new();
        self.hidden.iter().filter_map(|p| self.find(p, &none)).collect()
    }

    fn find_visible(&self, path: &str, hidden: &HashSet<NodeId>) -> AppResult<NodeId> {
        self.require_ready()?;
        self.find(path, hidden).ok_or_else(|| AppError::NotFound(path.to_string()))
    }

    fn path_of(&self, id: NodeId) -> String {
        let mut names = Vec::new();
        let mut current = id;
        while let Some(parent) = self.node(current).parent() {
            names.push(self.tree().name(current));
            current = parent;
        }
        let root = self.root.as_deref().unwrap_or_default();
        let length = root.len() + names.iter().map(|n| n.len() + 1).sum::<usize>();
        let mut path = String::with_capacity(length);
        path.push_str(root);
        for name in names.into_iter().rev() {
            if !path.ends_with('\\') {
                path.push('\\');
            }
            path.push_str(name);
        }
        path
    }

    fn last_changed(&self, id: NodeId) -> Option<Timestamp> {
        let node = self.node(id);
        let time = match node.newest_file {
            NO_FILE => node.mtime,
            newest => newest,
        };
        (time > 0).then_some(Timestamp::from(time))
    }

    fn row(&self, id: NodeId, path: String) -> ItemRow {
        let node = self.node(id);
        let flags = node.flags;
        ItemRow {
            path,
            is_dir: node.is_dir(),
            allocated: node.allocated,
            logical: node.size,
            items: if node.is_dir() { node.items } else { 0 },
            last_changed: self.last_changed(id),
            is_link: flags.contains(EntryFlags::REPARSE),
            is_hard_linked: flags.contains(EntryFlags::HARDLINK),
            is_cloud_only: flags.contains(EntryFlags::PLACEHOLDER),
        }
    }
}
