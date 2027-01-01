use crate::paths::expand;
use contracts::{DAY, DiskView, Finding, ItemRow, Recipe, Timestamp};
use std::collections::HashSet;

/// Everything the recipes can remove on this disk, largest first.
/// An item inside another item is dropped, so nothing is counted twice.
pub fn find(recipes: &[Recipe], view: &dyn DiskView, env: &dyn Fn(&str) -> Option<String>, now: Timestamp) -> Vec<Finding> {
    let guard = Guard::new(env);
    let mut candidates = Vec::new();
    for (index, recipe) in recipes.iter().enumerate() {
        for item in matched_items(recipe, view, env, now, &guard) {
            candidates.push((index, item));
        }
    }
    let all: HashSet<String> = candidates.iter().map(|(_, item)| key(&item.path)).collect();
    let mut emitted = HashSet::new();
    let mut kept: Vec<Vec<ItemRow>> = vec![Vec::new(); recipes.len()];
    for (index, item) in candidates {
        let k = key(&item.path);
        if has_ancestor(&k, &all) || !emitted.insert(k) {
            continue;
        }
        kept[index].push(item);
    }

    let mut findings: Vec<Finding> = recipes
        .iter()
        .zip(kept)
        .filter(|(_, items)| !items.is_empty())
        .map(|(recipe, items)| {
            let allocated = items.iter().fold(0u64, |sum, item| sum.saturating_add(item.allocated));
            Finding {
                recipe_id: recipe.id.clone(),
                name: recipe.name.clone(),
                summary: recipe.summary.clone(),
                restore: recipe.restore.clone(),
                tier: recipe.effective_tier(),
                items,
                allocated,
            }
        })
        .collect();
    findings.sort_by(|a, b| b.allocated.cmp(&a.allocated).then_with(|| a.recipe_id.cmp(&b.recipe_id)));
    findings
}

/// The recipe that covers this path, if any. Checks fixed paths and folder names.
pub fn recipe_for<'a>(path: &str, recipes: &'a [Recipe], view: &dyn DiskView, env: &dyn Fn(&str) -> Option<String>) -> Option<&'a Recipe> {
    let guard = Guard::new(env);
    recipes.iter().find(|recipe| {
        let fixed = recipe
            .paths
            .iter()
            .filter_map(|pattern| expand(pattern, env).ok())
            .any(|root| is_within(path, &root));
        fixed || (!recipe.folder_names.is_empty() && ancestors_match(path, recipe, view, &guard))
    })
}

fn matched_items(recipe: &Recipe, view: &dyn DiskView, env: &dyn Fn(&str) -> Option<String>, now: Timestamp, guard: &Guard) -> Vec<ItemRow> {
    let mut items = Vec::new();
    for pattern in &recipe.paths {
        let Ok(path) = expand(pattern, env) else { continue };
        if recipe.contents_only {
            items.extend(view.view_children(&path));
        } else if let Some(row) = view.view_item(&path) {
            items.push(row);
        }
    }
    if !recipe.folder_names.is_empty() {
        for folder in view.view_folders_named(&recipe.folder_names) {
            if !guard.excludes(&folder.path) && has_sibling(&folder.path, &recipe.sibling_files, view) {
                items.push(folder);
            }
        }
    }
    let mut seen = HashSet::new();
    items.retain(|item| !item.is_link && old_enough(item, recipe.min_age_days, now) && seen.insert(key(&item.path)));
    items
}

fn old_enough(item: &ItemRow, min_age_days: u32, now: Timestamp) -> bool {
    if min_age_days == 0 {
        return true;
    }
    match item.last_changed {
        Some(changed) => now.saturating_sub(changed) >= i64::from(min_age_days) * DAY,
        None => false,
    }
}

fn has_sibling(path: &str, siblings: &[String], view: &dyn DiskView) -> bool {
    let Some((parent, _)) = path.rsplit_once('\\') else { return false };
    view.view_children(parent).iter().any(|child| {
        let name = child.path.rsplit('\\').next().unwrap_or(&child.path);
        siblings.iter().any(|s| s.eq_ignore_ascii_case(name))
    })
}

fn ancestors_match(path: &str, recipe: &Recipe, view: &dyn DiskView, guard: &Guard) -> bool {
    let mut current = path;
    loop {
        let name = current.rsplit('\\').next().unwrap_or(current);
        if recipe.folder_names.iter().any(|f| f.eq_ignore_ascii_case(name))
            && !guard.excludes(current)
            && has_sibling(current, &recipe.sibling_files, view)
        {
            return true;
        }
        match current.rsplit_once('\\') {
            Some((parent, _)) => current = parent,
            None => return false,
        }
    }
}

/// Folders that never count as folder-name matches: app data, dot folders in the
/// profile, and Program Files and ProgramData at the top of a drive.
struct Guard {
    roots: Vec<String>,
    profile: Option<String>,
}

impl Guard {
    fn new(env: &dyn Fn(&str) -> Option<String>) -> Self {
        Guard {
            roots: ["LOCALAPPDATA", "APPDATA"].iter().filter_map(|name| env(name)).map(|v| key(&v)).collect(),
            profile: env("USERPROFILE").map(|v| key(&v)),
        }
    }

    fn excludes(&self, folder: &str) -> bool {
        let f = key(folder);
        if self.roots.iter().any(|root| is_within(&f, root)) {
            return true;
        }
        if let Some(profile) = &self.profile
            && let Some(rest) = f.strip_prefix(profile.as_str()).and_then(|r| r.strip_prefix('\\'))
                && rest.starts_with('.') {
                    return true;
                }
        let mut parts = f.split('\\');
        let drive = parts.next().unwrap_or("");
        let top = parts.next().unwrap_or("");
        drive.len() == 2 && drive.ends_with(':') && matches!(top, "program files" | "program files (x86)" | "programdata")
    }
}

/// Normalized form for comparing paths: backslashes, no trailing slash, lower case.
fn key(path: &str) -> String {
    path.replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

fn is_within(path: &str, root: &str) -> bool {
    let (path, root) = (key(path), key(root));
    path == root || path.starts_with(&format!("{root}\\"))
}

/// True if a proper ancestor of `k` is one of the paths in `all`. Compares whole parts.
fn has_ancestor(k: &str, all: &HashSet<String>) -> bool {
    k.match_indices('\\').any(|(i, _)| all.contains(&k[..i]))
}
