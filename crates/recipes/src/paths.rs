use contracts::{AppError, AppResult, Tier};

/// Expands `%NAME%` variables and uses Windows separators.
pub fn expand(pattern: &str, env: &dyn Fn(&str) -> Option<String>) -> AppResult<String> {
    let mut out = String::with_capacity(pattern.len());
    let mut rest = pattern;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let end = after
            .find('%')
            .ok_or_else(|| AppError::Invalid(format!("`{pattern}` has a % that is never closed")))?;
        let name = &after[..end];
        if !is_var_name(name) {
            return Err(AppError::Invalid(format!("`%{name}%` is not a valid variable name")));
        }
        let value = env(name)
            .ok_or_else(|| AppError::Invalid(format!("`%{name}%` is not set on this computer")))?;
        out.push_str(&value);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Ok(out.replace('/', "\\"))
}

fn is_var_name(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Checks a recipe path before it is accepted. Returns a plain message on failure.
pub(crate) fn validate_path(path: &str, contents_only: bool, min_age_days: u32) -> Result<(), String> {
    if path.chars().any(|c| matches!(c, '*' | '?' | '"' | '<' | '>' | '|')) {
        return Err(format!("`{path}` has a wildcard or a character that is not allowed"));
    }
    let norm = path.replace('\\', "/");
    let tail = if let Some(after) = norm.strip_prefix('%') {
        let end = after.find('%').ok_or_else(|| format!("`{path}` has a % that is never closed"))?;
        let name = &after[..end];
        if !is_var_name(name) {
            return Err(format!("`{path}` has an invalid variable name"));
        }
        let tail = &after[end + 1..];
        if tail.is_empty() {
            let temp_only_old = name.eq_ignore_ascii_case("TEMP") && contents_only && min_age_days >= 2;
            return if temp_only_old {
                Ok(())
            } else {
                Err(format!("`{path}` must name a folder below the variable"))
            };
        }
        tail.strip_prefix('/')
            .ok_or_else(|| format!("`{path}` must have a / after the variable"))?
    } else {
        let bytes = norm.as_bytes();
        let is_drive = bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'/';
        if !is_drive {
            return Err(format!("`{path}` must start with a variable such as %LOCALAPPDATA% or a drive letter"));
        }
        &norm[3..]
    };
    let tail = tail.trim_end_matches('/');
    if tail.is_empty() {
        return Err(format!("`{path}` must name a folder, not a drive or a variable alone"));
    }
    for part in tail.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err(format!("`{path}` has an empty, `.`, or `..` part"));
        }
        if part.contains('%') {
            return Err(format!("`{path}` may use a variable only at the start"));
        }
    }
    Ok(())
}

/// Tiers a recipe file may declare. Protected is never a recipe tier.
pub(crate) fn is_recipe_tier(tier: Tier) -> bool {
    matches!(tier, Tier::Safe | Tier::Review)
}
