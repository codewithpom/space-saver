//! Queries that answer as if the folders hidden from the AI were not there.

use contracts::*;
use index::DiskIndex;

/// A path as comparable parts, read the way the index reads it.
pub(crate) fn key(path: &str) -> Vec<String> {
    let path = path.replace('/', "\\");
    path.strip_prefix(r"\\?\")
        .unwrap_or(&path)
        .split('\\')
        .filter(|part| !part.is_empty())
        .map(|part| part.chars().flat_map(char::to_lowercase).collect())
        .collect()
}

/// One is the other, or is inside it.
pub(crate) fn overlaps(a: &[String], b: &[String]) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

/// Whether the folder at the top of a query's results would itself be a result.
fn is_match(row: &ItemRow, q: &ItemQuery, now: Timestamp) -> bool {
    let name = row.path.rsplit('\\').next().unwrap_or(&row.path).to_lowercase();
    let kind = match q.kind {
        ItemKind::Any => true,
        ItemKind::File => !row.is_dir,
        ItemKind::Folder => row.is_dir,
    };
    kind && row.allocated >= q.min_allocated
        && q.unchanged_for_days.is_none_or(|days| {
            let limit = now.saturating_sub(i64::from(days).saturating_mul(DAY));
            row.last_changed.is_some_and(|t| t <= limit)
        })
        && q.extension.as_deref().is_none_or(|wanted| {
            name.rsplit_once('.').is_some_and(|(stem, ext)| !stem.is_empty() && ext == wanted.to_lowercase())
        })
        && q.name_contains.as_deref().is_none_or(|part| name.contains(&part.to_lowercase()))
}

pub(crate) fn query(
    index: &DiskIndex,
    root: &str,
    hidden: &[Vec<String>],
    q: &ItemQuery,
    now: Timestamp,
) -> AppResult<Page> {
    let is_hidden = |path: &str| {
        let path = key(path);
        hidden.iter().any(|h| path.starts_with(h))
    };
    if let Some(under) = &q.under
        && is_hidden(under)
    {
        return Err(AppError::NotFound(under.clone()));
    }
    if hidden.is_empty() {
        return index.query(q, now);
    }

    let want = match q.limit {
        0 => DEFAULT_LIMIT,
        n => n.min(MAX_LIMIT),
    };
    let batch = |cursor: &Option<String>, limit| index.query(&ItemQuery { cursor: cursor.clone(), limit, ..q.clone() }, now);
    let mut cursor = q.cursor.clone();
    let mut rows = Vec::new();
    // The batch that held the last wanted row, and how far into it that row was.
    let mut last = (None, 0);
    let mut next_cursor = None;
    let (total, scanned_at) = loop {
        let page = batch(&cursor, MAX_LIMIT)?;
        let mut more = false;
        for (at, row) in page.rows.into_iter().enumerate() {
            if is_hidden(&row.path) {
                continue;
            }
            if rows.len() == want {
                more = true;
                break;
            }
            rows.push(row);
            if rows.len() == want {
                last = (cursor.clone(), at + 1);
            }
        }
        if more {
            // Asking again up to that row gives a cursor that names only a visible one.
            next_cursor = batch(&last.0, last.1)?.next_cursor;
        }
        if more || page.next_cursor.is_none() {
            break (page.total_matches, page.scanned_at);
        }
        cursor = page.next_cursor;
    };

    // Take the hidden matches out of the count.
    let start = key(q.under.as_deref().unwrap_or(root));
    let mut total = if is_hidden(root) { 0 } else { total };
    let mut outermost: Vec<&Vec<String>> = hidden.iter().filter(|h| h.len() > start.len() && h.starts_with(&start)).collect();
    outermost.sort();
    outermost.dedup_by(|inner, outer| inner.starts_with(outer));
    for folder in outermost {
        let path = folder.join("\\");
        let Ok(row) = index.item(&path) else { continue };
        let inside = index.query(&ItemQuery { under: Some(path), cursor: None, limit: 1, ..q.clone() }, now)?;
        total = total.saturating_sub(inside.total_matches + u64::from(is_match(&row, q, now)));
    }
    Ok(Page { rows, total_matches: total, next_cursor, scanned_at })
}
