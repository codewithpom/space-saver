//! Filtering, sorting and paging.

use crate::*;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// Largest first, then by path.
type Key = (u64, String);

fn comes_before(a: &Key, b: &Key) -> std::cmp::Ordering {
    b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1))
}

/// FNV-1a. Detects damaged or foreign cursors; it is not a secret.
fn checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

fn fingerprint(q: &ItemQuery) -> u64 {
    let filters = (&q.under, &q.name_contains, &q.extension, q.min_allocated, q.unchanged_for_days, q.kind);
    checksum(format!("{filters:?}").as_bytes())
}

fn encode_cursor(query: u64, last: &Key) -> String {
    let mut bytes = Vec::new();
    bytes.extend(query.to_le_bytes());
    bytes.extend(last.0.to_le_bytes());
    bytes.extend(last.1.as_bytes());
    bytes.extend(checksum(&bytes).to_le_bytes());
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn decode_cursor(query: u64, cursor: &str) -> Option<Key> {
    if !cursor.len().is_multiple_of(2) || !cursor.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let bytes = (0..cursor.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(cursor.get(i..i + 2)?, 16).ok())
        .collect::<Option<Vec<u8>>>()?;
    let (body, sum) = bytes.split_last_chunk::<8>()?;
    if checksum(body) != u64::from_le_bytes(*sum) {
        return None;
    }
    let (made_for, rest) = body.split_first_chunk::<8>()?;
    let (allocated, path) = rest.split_first_chunk::<8>()?;
    if u64::from_le_bytes(*made_for) != query {
        return None;
    }
    Some((u64::from_le_bytes(*allocated), String::from_utf8(path.to_vec()).ok()?))
}

fn has_extension(name: &str, wanted: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(stem, ext)| !stem.is_empty() && same_name(ext, wanted))
}

/// Whether the lowercased `name` contains `wanted`, which is already lowercase.
fn contains_ignoring_case(name: &str, wanted: &str) -> bool {
    if !name.is_ascii() {
        return lower(name).contains(wanted);
    }
    wanted.is_empty() || name.as_bytes().windows(wanted.len()).any(|w| w.eq_ignore_ascii_case(wanted.as_bytes()))
}

impl DiskIndex {
    pub fn query(&self, query: &ItemQuery, now: Timestamp) -> AppResult<Page> {
        self.require_ready()?;
        let hidden = self.hidden_ids();
        let start = match &query.under {
            Some(path) => self.find_visible(path, &hidden)?,
            None => Tree::ROOT,
        };
        let print = fingerprint(query);
        let after = match &query.cursor {
            Some(c) => Some(decode_cursor(print, c).ok_or_else(|| AppError::Invalid("unknown cursor".into()))?),
            None => None,
        };
        let limit = match query.limit {
            0 => DEFAULT_LIMIT,
            n => n.min(MAX_LIMIT),
        };
        let wanted_name = query.name_contains.as_deref().map(lower);
        let oldest_allowed = query.unchanged_for_days.map(|d| now.saturating_sub(i64::from(d).saturating_mul(DAY)));

        let tree = self.tree();
        let mut total = 0u64;
        let mut found: Vec<(u64, NodeId)> = Vec::new();
        // One extra row shows whether there is a next page.
        let wanted = limit + 1;
        // The largest sizes seen that are certainly on this page or later. Once it is
        // full, anything smaller than its smallest can't make this page.
        let mut largest: BinaryHeap<Reverse<u64>> = BinaryHeap::with_capacity(wanted + 1);
        let mut floor = 0u64;
        let mut consider = |id: NodeId| {
            let node = tree.node(id);
            let kind_matches = match query.kind {
                ItemKind::Any => true,
                ItemKind::File => !node.is_dir(),
                ItemKind::Folder => node.is_dir(),
            };
            let matches = kind_matches
                && node.allocated >= query.min_allocated
                && oldest_allowed.is_none_or(|limit| self.last_changed(id).is_some_and(|t| t <= limit))
                && query.extension.as_deref().is_none_or(|e| has_extension(tree.name(id), e))
                && wanted_name.as_deref().is_none_or(|n| contains_ignoring_case(tree.name(id), n));
            if matches {
                total += 1;
                let size = node.allocated;
                if size >= floor && after.as_ref().is_none_or(|a| size <= a.0) {
                    found.push((size, id));
                    // A tie with the cursor's size may belong to an earlier page.
                    if after.as_ref().is_none_or(|a| size < a.0) {
                        largest.push(Reverse(size));
                        if largest.len() > wanted {
                            largest.pop();
                        }
                        if largest.len() == wanted {
                            floor = largest.peek().map_or(0, |smallest| smallest.0);
                        }
                    }
                }
            }
        };
        // The starting folder is not itself a result.
        if start == Tree::ROOT && !hidden.contains(&start) {
            // Everything is wanted, and reading the nodes in turn is much faster
            // than following the links between them.
            let mut skipped = HashSet::new();
            let mut stack: Vec<NodeId> = hidden.iter().copied().collect();
            while let Some(id) = stack.pop() {
                if skipped.insert(id) {
                    stack.extend(tree.children(id));
                }
            }
            (1..tree.len() as NodeId)
                .filter(|&id| tree.is_live(id) && (skipped.is_empty() || !skipped.contains(&id)))
                .for_each(consider);
        } else {
            let mut stack: Vec<NodeId> = if hidden.contains(&start) { Vec::new() } else { tree.children(start).collect() };
            while let Some(id) = stack.pop() {
                if hidden.contains(&id) {
                    continue;
                }
                stack.extend(tree.children(id));
                consider(id);
            }
        }

        // Paths are costly to build, so only build them for sizes that can reach this page.
        found.retain(|&(size, _)| size >= floor);
        let mut rows: Vec<(Key, NodeId)> = Vec::new();
        found.sort_unstable_by_key(|&(size, _)| Reverse(size));
        for group in found.chunk_by(|a, b| a.0 == b.0) {
            if rows.len() >= wanted {
                break;
            }
            let mut keyed: Vec<(Key, NodeId)> = group
                .iter()
                .map(|&(size, id)| ((size, self.path_of(id)), id))
                .filter(|(key, _)| after.as_ref().is_none_or(|a| comes_before(key, a).is_gt()))
                .collect();
            keyed.sort_unstable_by(|a, b| comes_before(&a.0, &b.0));
            keyed.truncate(wanted - rows.len());
            rows.append(&mut keyed);
        }

        let more = rows.len() > limit;
        rows.truncate(limit);
        let next_cursor = rows.last().filter(|_| more).map(|(key, _)| encode_cursor(print, key));
        Ok(Page {
            rows: rows.into_iter().map(|((_, path), id)| self.row(id, path)).collect(),
            total_matches: total,
            next_cursor,
            scanned_at: self.scanned_at,
        })
    }
}
