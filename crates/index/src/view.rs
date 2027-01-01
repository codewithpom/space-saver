//! Treemap tiles, folder totals and the read-only view used by recipes.

use crate::*;
use mathom_core::{TreemapOptions, Viewport, treemap};
use std::collections::HashMap;

/// Smallest tile worth drawing, in square pixels.
const MIN_TILE_AREA: f32 = 64.0;
/// Room for the names of the larger open folders.
const FOLDER_HEADER: f32 = 20.0;

impl DiskIndex {
    /// Tiles for one folder, parents before children.
    pub fn treemap(&self, root: &str, w: f32, h: f32, now: Timestamp) -> AppResult<Vec<Tile>> {
        let hidden = self.hidden_ids();
        let start = self.find_visible(root, &hidden)?;
        if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
            return Ok(Vec::new());
        }
        let tree = self.tree();
        let bytes_of = |id: NodeId| if hidden.contains(&id) { 0 } else { tree.node(id).allocated };
        let options = TreemapOptions { min_area_px: MIN_TILE_AREA, header_px: FOLDER_HEADER, ..TreemapOptions::default() };
        let rects = treemap::layout_by(tree, start, Viewport { w, h }, &options, &bytes_of);

        let mut tiles: Vec<Tile> = Vec::with_capacity(rects.len());
        let mut folders: HashMap<NodeId, usize> = HashMap::new();
        for rect in rects {
            let parent = tree.node(rect.id).parent().and_then(|p| folders.get(&p));
            let (path, name) = match parent {
                Some(&index) => {
                    let name = tree.name(rect.id);
                    (join(&tiles[index].path, name), name.to_string())
                }
                None => {
                    let path = self.path_of(rect.id);
                    let name = match tree.node(rect.id).parent() {
                        Some(_) => tree.name(rect.id).to_string(),
                        None => path.clone(),
                    };
                    (path, name)
                }
            };
            if rect.is_dir {
                folders.insert(rect.id, tiles.len());
            }
            tiles.push(Tile {
                path,
                name,
                x: rect.x,
                y: rect.y,
                w: rect.w,
                h: rect.h,
                depth: rect.depth,
                is_dir: rect.is_dir,
                expanded: rect.expanded,
                allocated: tree.node(rect.id).allocated,
                age: AgeBucket::of(self.last_changed(rect.id), now),
            });
        }
        Ok(tiles)
    }

    /// Every folder in the tree, in no particular order. Reading the nodes in turn
    /// is much faster than following the links between them.
    fn folders(&self) -> impl Iterator<Item = (NodeId, &Node)> {
        let tree = self.tree();
        let len = if self.is_ready() { tree.len() as NodeId } else { 0 };
        (0..len)
            .map(move |id| (id, tree.node(id)))
            .filter(move |(id, node)| node.is_dir() && tree.is_live(*id))
    }

    fn ancestors(&self, id: NodeId) -> impl Iterator<Item = NodeId> {
        std::iter::successors(self.node(id).parent(), |&up| self.node(up).parent())
    }

    fn is_hidden(&self, id: NodeId, hidden: &HashSet<NodeId>) -> bool {
        !hidden.is_empty() && (hidden.contains(&id) || self.ancestors(id).any(|up| hidden.contains(&up)))
    }

    /// Every folder, including the root, that uses at least `min_allocated`.
    pub fn folder_totals(&self, min_allocated: u64) -> Vec<FolderTotal> {
        let hidden = self.hidden_ids();
        self.folders()
            .filter(|&(id, node)| node.allocated >= min_allocated && !self.is_hidden(id, &hidden))
            .map(|(id, node)| FolderTotal { path: self.path_of(id), allocated: node.allocated })
            .collect()
    }
}

impl DiskView for DiskIndex {
    fn view_item(&self, path: &str) -> Option<ItemRow> {
        self.item(path).ok()
    }

    fn view_children(&self, path: &str) -> Vec<ItemRow> {
        let hidden = self.hidden_ids();
        let Ok(dir) = self.find_visible(path, &hidden) else {
            return Vec::new();
        };
        let base = self.path_of(dir);
        self.tree()
            .children(dir)
            .filter(|id| !hidden.contains(id))
            .map(|id| self.row(id, join(&base, self.tree().name(id))))
            .collect()
    }

    fn view_folders_named(&self, names: &[String]) -> Vec<ItemRow> {
        let hidden = self.hidden_ids();
        let tree = self.tree();
        let named = |id: NodeId| names.iter().any(|n| same_name(tree.name(id), n));
        self.folders()
            .filter(|&(id, _)| id != Tree::ROOT && named(id) && !self.is_hidden(id, &hidden))
            // Outermost only. The root's own name does not count.
            .filter(|&(id, _)| !self.ancestors(id).any(|up| up != Tree::ROOT && named(up)))
            .map(|(id, _)| self.row(id, self.path_of(id)))
            .collect()
    }
}
