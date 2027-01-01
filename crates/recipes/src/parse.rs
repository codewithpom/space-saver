use crate::paths::{is_recipe_tier, validate_path};
use contracts::{AppError, AppResult, Recipe, RecipeOrigin, Tier};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const ALLOWED_KEYS: &[&str] = &[
    "id", "name", "summary", "tier", "paths", "folder_names", "sibling_files", "contents_only",
    "min_age_days", "command", "restore", "skip_if_running",
];
const SHELLS: &[&str] = &[
    "cmd", "powershell", "pwsh", "wscript", "cscript", "mshta", "bash", "sh", "rundll32", "regsvr32",
];

/// Reads one recipe file. Local recipes are always Review, whatever they declare.
pub fn parse(text: &str, origin: RecipeOrigin) -> AppResult<Recipe> {
    let table: toml::Table = toml::from_str(text).map_err(|e| invalid(e.to_string()))?;
    if let Some(key) = table.keys().find(|k| !ALLOWED_KEYS.contains(&k.as_str())) {
        return Err(invalid(format!("unknown field `{key}`")));
    }
    let mut recipe: Recipe = toml::from_str(text).map_err(|e| invalid(e.to_string()))?;
    recipe.origin = origin;
    validate(&recipe).map_err(invalid)?;
    Ok(recipe)
}

/// Loads `*.toml` recipes from a folder. Bad files are reported by name and skipped.
pub fn load_local(dir: &Path) -> (Vec<Recipe>, Vec<AppError>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Vec::new(), Vec::new()),
        Err(e) => return (Vec::new(), vec![AppError::Other(format!("cannot read {}: {e}", dir.display()))]),
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|p| p.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("toml")))
        .collect();
    files.sort();

    let mut taken: HashSet<String> = crate::built_in().into_iter().map(|r| r.id).collect();
    let (mut ok, mut errors) = (Vec::new(), Vec::new());
    for file in files {
        let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let loaded = std::fs::read_to_string(&file)
            .map_err(|e| e.to_string())
            .and_then(|text| parse(&text, RecipeOrigin::Local).map_err(plain));
        match loaded {
            Ok(recipe) if taken.contains(&recipe.id) => {
                errors.push(invalid(format!("{name}: the ID `{}` is already used", recipe.id)));
            }
            Ok(recipe) => {
                taken.insert(recipe.id.clone());
                ok.push(recipe);
            }
            Err(message) => errors.push(invalid(format!("{name}: {message}"))),
        }
    }
    (ok, errors)
}

fn validate(r: &Recipe) -> Result<(), String> {
    if r.id.is_empty() || r.id.len() > 40 || !r.id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
        return Err(format!("ID `{}` must use lowercase letters, digits, and dashes", r.id));
    }
    if r.name.trim().is_empty() {
        return Err("name is empty".into());
    }
    if r.summary.trim().is_empty() || r.summary.len() > 200 {
        return Err("summary must be one to 200 characters".into());
    }
    if r.restore.trim().is_empty() {
        return Err("restore is empty; say how to get the item back".into());
    }
    if !is_recipe_tier(r.tier) {
        return Err("tier must be `safe` or `review`".into());
    }
    if r.paths.is_empty() && r.folder_names.is_empty() {
        return Err("nothing to match; add paths or folder_names".into());
    }
    for path in &r.paths {
        validate_path(path, r.contents_only, r.min_age_days)?;
    }
    if !r.folder_names.is_empty() {
        if r.effective_tier() == Tier::Safe {
            return Err("only Review recipes can match folder names".into());
        }
        if r.sibling_files.is_empty() {
            return Err("folder_names need sibling_files, so only the right folders match".into());
        }
    }
    for name in &r.folder_names {
        if !is_plain_name(name) {
            return Err(format!("folder name `{name}` must be a single name without slashes"));
        }
    }
    for name in &r.sibling_files {
        if !is_plain_name(name) {
            return Err(format!("sibling file `{name}` must be a single file name"));
        }
    }
    if r.contents_only && !r.command.is_empty() {
        return Err("contents_only cannot be used with a command".into());
    }
    if let Some(program) = r.command.first()
        && (program.trim().is_empty() || is_shell(program)) {
            return Err(format!("`{program}` is a shell or an empty program; commands cannot run through one"));
        }
    for name in &r.skip_if_running {
        if !is_plain_name(name) {
            return Err(format!("skip_if_running entry `{name}` must be a program name"));
        }
    }
    Ok(())
}

fn is_plain_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':', '%', '*', '?'])
}

fn is_shell(program: &str) -> bool {
    let base = program.rsplit(['/', '\\']).next().unwrap_or(program).to_ascii_lowercase();
    let base = base.strip_suffix(".exe").unwrap_or(&base);
    SHELLS.contains(&base)
}

fn invalid(message: String) -> AppError {
    AppError::Invalid(message)
}

fn plain(error: AppError) -> String {
    match error {
        AppError::Invalid(m) | AppError::Other(m) | AppError::Refused(m) | AppError::NotFound(m) => m,
        AppError::NotScanned => "no scan yet".into(),
    }
}
