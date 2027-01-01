use contracts::{fake::*, *};
use recipes::{built_in, expand, find, load_local, parse, recipe_for};
use std::collections::HashMap;

fn env(k: &str) -> Option<String> {
    Some(match k { "LOCALAPPDATA" => r"C:\Users\dev\AppData\Local", "USERPROFILE" => r"C:\Users\dev", "TEMP" => r"C:\Users\dev\AppData\Local\Temp", "APPDATA" => r"C:\Users\dev\AppData\Roaming", _ => return None }.into())
}
#[derive(Default)]
struct View { items: HashMap<String, ItemRow>, children: HashMap<String, Vec<ItemRow>>, named: Vec<ItemRow> }
impl DiskView for View {
    fn view_item(&self, p: &str) -> Option<ItemRow> { self.items.get(&p.to_lowercase()).cloned() }
    fn view_children(&self, p: &str) -> Vec<ItemRow> { self.children.get(&p.to_lowercase()).cloned().unwrap_or_default() }
    fn view_folders_named(&self, names: &[String]) -> Vec<ItemRow> {
        self.named.iter().filter(|r| names.iter().any(|n| r.path.to_lowercase().ends_with(&format!("\\{}", n.to_lowercase())))).cloned().collect()
    }
}
fn view(rows: &[(&str, u64, i64)]) -> View {
    let mut v = View::default();
    for (p, size, days) in rows {
        let r = ItemRow { last_changed: Some(NOW - days * DAY), ..row(p, *size) };
        v.items.insert(p.to_lowercase(), r.clone());
        v.children.entry(p.rsplit_once('\\').unwrap().0.to_lowercase()).or_default().push(r.clone());
        v.named.push(r);
    }
    v
}
const GOOD: &str = r#"
id = "npm-cache"
name = "npm download cache"
summary = "Downloaded packages. They download again when needed."
tier = "safe"
paths = ["%LOCALAPPDATA%/npm-cache"]
command = ["npm", "cache", "clean", "--force"]
restore = "Automatic on next install"
"#;
fn local(s: &str) -> AppResult<Recipe> { parse(s, RecipeOrigin::Local) }

#[test]
fn parses_the_spec_example() {
    let r = parse(GOOD, RecipeOrigin::BuiltIn).unwrap();
    assert_eq!((r.id.as_str(), r.effective_tier()), ("npm-cache", Tier::Safe));
    assert_eq!(local(GOOD).unwrap().effective_tier(), Tier::Review);
}

#[test]
fn rejects_bad_files_with_a_useful_message() {
    for (what, text) in [
        ("unknown field", GOOD.replace("restore", "extra = 1\nrestore")),
        ("bad id", GOOD.replace("npm-cache\"\nname", "NPM cache!\"\nname")),
        ("empty summary", GOOD.replace("Downloaded packages. They download again when needed.", "")),
        ("nothing to match", GOOD.replace("paths = [\"%LOCALAPPDATA%/npm-cache\"]", "")),
        ("drive root", GOOD.replace("%LOCALAPPDATA%/npm-cache", "C:/")),
        ("bare variable", GOOD.replace("%LOCALAPPDATA%/npm-cache", "%LOCALAPPDATA%")),
        ("parent steps", GOOD.replace("%LOCALAPPDATA%/npm-cache", "%LOCALAPPDATA%/../..")),
        ("relative", GOOD.replace("%LOCALAPPDATA%/npm-cache", "npm-cache")),
        ("wildcard", GOOD.replace("%LOCALAPPDATA%/npm-cache", "%LOCALAPPDATA%/*")),
        ("protected", GOOD.replace("\"safe\"", "\"protected\"")),
        ("folder name with a slash", GOOD.replace("paths = [\"%LOCALAPPDATA%/npm-cache\"]", "folder_names = [\"a/b\"]")),
        ("shell", GOOD.replace("\"npm\", \"cache\"", "\"cmd\", \"/c\"")),
        ("shell path", GOOD.replace("\"npm\", \"cache\"", "\"C:/Windows/System32/PowerShell.exe\", \"-c\"")),
    ] {
        match local(&text) { Ok(_) => panic!("{what} should be rejected"), Err(AppError::Invalid(m)) => assert!(!m.is_empty()), Err(e) => panic!("{what}: {e:?}") }
    }
}

#[test]
fn bare_temp_is_allowed_only_as_old_contents() {
    let t = |extra: &str| local(&GOOD.replace("%LOCALAPPDATA%/npm-cache", "%TEMP%").replace("command = [\"npm\", \"cache\", \"clean\", \"--force\"]", extra));
    assert!(t("").is_err());
    assert!(t("contents_only = true").is_err());
    assert!(t("contents_only = true\nmin_age_days = 2").is_ok());
}

#[test]
fn safe_recipes_cannot_match_folder_names() {
    assert!(parse(&GOOD.replace("paths = [\"%LOCALAPPDATA%/npm-cache\"]", "folder_names = [\"node_modules\"]"), RecipeOrigin::BuiltIn).is_err());
}

#[test]
fn expands_variables() {
    assert_eq!(expand("%LOCALAPPDATA%/npm-cache", &env).unwrap(), r"C:\Users\dev\AppData\Local\npm-cache");
    assert!(expand("%NOPE%/x", &env).is_err());
    assert!(expand("%BROKEN/x", &env).is_err());
}

#[test]
fn built_in_set_is_valid_and_complete() {
    let all = built_in();
    let ids: Vec<_> = all.iter().map(|r| r.id.as_str()).collect();
    let unique: std::collections::HashSet<_> = ids.iter().collect();
    assert_eq!(unique.len(), ids.len());
    let safe: Vec<_> = all.iter().filter(|r| r.effective_tier() == Tier::Safe).map(|r| r.id.as_str()).collect();
    // uv says its cache must only be cleared by uv; the others are plain folders.
    assert_eq!(built_in().iter().filter(|r| !r.command.is_empty()).map(|r| r.id.as_str()).collect::<Vec<_>>(), ["uv-cache"]);
    for id in ["npm-cache", "uv-cache", "pip-cache", "user-temp"] { assert!(safe.contains(&id), "{id} should be safe"); }
    assert_eq!(safe.len(), 4, "adding a Safe recipe is a maintainer decision: {safe:?}");
    for id in ["node-modules", "rust-target", "python-venv", "gradle-cache", "cargo-registry", "pnpm-store", "nuget-cache", "npx-cache"] { assert!(ids.contains(&id), "{id}"); }
    for r in &all {
        assert_eq!(r.origin, RecipeOrigin::BuiltIn);
        assert!(r.summary.ends_with('.') && r.summary.len() < 120, "{}", r.id);
        let p = format!("{:?}", r.paths).to_lowercase();
        for bad in ["chrome", "firefox", "edge", "\\windows", ".ssh", ".git"] { assert!(!p.contains(bad), "{} touches {bad}", r.id); }
    }
    let temp = all.iter().find(|r| r.id == "user-temp").unwrap();
    assert!(temp.contents_only && temp.min_age_days >= 2 && temp.command.is_empty());
    for (id, file) in [("node-modules", "package.json"), ("rust-target", "Cargo.toml")] {
        assert!(all.iter().find(|r| r.id == id).unwrap().sibling_files.iter().any(|f| f == file), "{id} needs {file} beside it");
    }
}

#[test]
fn local_files_load_and_bad_ones_are_reported() {
    let t = tempfile::tempdir().unwrap();
    std::fs::write(t.path().join("good.toml"), GOOD.replace("npm-cache\"\nname", "mine\"\nname")).unwrap();
    std::fs::write(t.path().join("clash.toml"), GOOD).unwrap();
    std::fs::write(t.path().join("bad.toml"), "nope").unwrap();
    std::fs::write(t.path().join("notes.txt"), "ignored").unwrap();
    let (ok, errors) = load_local(t.path());
    assert_eq!(ok.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["mine"]);
    assert_eq!(errors.len(), 2, "bad.toml, and clash.toml which reuses a built-in ID: {errors:?}");
    assert!(format!("{errors:?}").contains("bad.toml"));
    assert_eq!(load_local(&t.path().join("missing")), (vec![], vec![]));
}

#[test]
fn finds_fixed_paths_and_old_temp_contents() {
    let v = view(&[
        (r"C:\Users\dev\AppData\Local\npm-cache\_cacache", 500 * MB, 1),
        (r"C:\Users\dev\AppData\Local\Temp\old", 30 * MB, 9),
        (r"C:\Users\dev\AppData\Local\Temp\fresh", 70 * MB, 0),
    ]);
    let f = find(&built_in(), &v, &env, NOW);
    let npm = f.iter().find(|f| f.recipe_id == "npm-cache").unwrap();
    assert_eq!((npm.allocated, npm.tier), (500 * MB, Tier::Safe));
    let temp = f.iter().find(|f| f.recipe_id == "user-temp").unwrap();
    assert_eq!(temp.items.iter().map(|i| i.path.as_str()).collect::<Vec<_>>(), [r"C:\Users\dev\AppData\Local\Temp\old"]);
    assert!(f.windows(2).all(|w| w[0].allocated >= w[1].allocated), "largest first");
    assert!(f.iter().all(|f| !f.items.is_empty()), "no empty findings");
}

#[test]
fn folder_names_need_their_sibling_file() {
    let v = view(&[
        (r"C:\work\app\node_modules", 400 * MB, 400), (r"C:\work\app\package.json", 1, 400),
        (r"C:\work\misc\target", 90 * MB, 400),
    ]);
    let f = find(&built_in(), &v, &env, NOW);
    assert_eq!(f.iter().map(|f| f.recipe_id.as_str()).collect::<Vec<_>>(), ["node-modules"]);
    assert_eq!(f[0].tier, Tier::Review);
}

/// Seen on a real disk: VS Code, editor extensions, and Claude plugins ship a node_modules
/// folder that nothing would put back.
#[test]
fn packages_inside_installed_apps_are_not_suggested() {
    let apps = [
        r"C:\Users\dev\AppData\Local\Programs\Microsoft VS Code\resources\app",
        r"C:\Users\dev\AppData\Roaming\Claude\Extensions\files",
        r"C:\Users\dev\.vscode\extensions\live-server",
        r"c:\users\DEV\.claude\plugins\cache\mem",
        r"C:\Program Files\Tool",
        r"C:\ProgramData\Tool",
    ];
    let mut rows = vec![(r"C:\Users\dev\web\node_modules".to_string(), 5 * MB, 400), (r"C:\Users\dev\web\package.json".to_string(), 1, 400)];
    for a in apps { rows.push((format!(r"{a}\node_modules"), 90 * MB, 400)); rows.push((format!(r"{a}\package.json"), 1, 400)); }
    let v = view(&rows.iter().map(|(p, s, d)| (p.as_str(), *s, *d)).collect::<Vec<_>>());
    let all = built_in();
    let f = find(&all, &v, &env, NOW);
    assert_eq!(f.iter().flat_map(|f| &f.items).map(|i| i.path.as_str()).collect::<Vec<_>>(), [r"C:\Users\dev\web\node_modules"]);
    for a in apps { assert_eq!(recipe_for(&format!(r"{a}\node_modules"), &all, &v, &env), None, "{a}"); }
}

#[test]
fn nothing_is_counted_in_two_findings() {
    let v = view(&[
        (r"C:\Users\dev\AppData\Local\npm-cache\_npx", 50 * MB, 9), (r"C:\Users\dev\AppData\Local\Temp\old", 30 * MB, 9),
        (r"C:\work\.venv", 80 * MB, 9), (r"C:\work\.venv\pyvenv.cfg", 1, 9), (r"C:\work\requirements.txt", 1, 9), (r"C:\work\pyproject.toml", 1, 9),
        (r"C:\work\.venv\web\node_modules", 20 * MB, 9), (r"C:\work\.venv\web\package.json", 1, 9),
    ]);
    let f = find(&built_in(), &v, &env, NOW);
    assert_eq!(f.iter().map(|f| f.allocated).sum::<u64>(), 160 * MB);
    assert!(f.iter().all(|f| f.recipe_id != "node-modules"), "the outer folder wins");
}

#[test]
fn links_are_never_findings() {
    let mut v = view(&[(r"C:\Users\dev\AppData\Local\npm-cache\_cacache", 500 * MB, 1)]);
    v.items.values_mut().for_each(|r| r.is_link = true);
    assert!(find(&built_in(), &v, &env, NOW).is_empty());
}

#[test]
fn explains_which_recipe_covers_a_path() {
    let (all, v) = (built_in(), view(&[(r"C:\work\app\node_modules", 1, 1), (r"C:\work\app\package.json", 1, 1)]));
    let id = |p: &str| recipe_for(p, &all, &v, &env).map(|r| r.id.clone());
    assert_eq!(id(r"c:\users\DEV\appdata\local\npm-cache\_cacache\index-v5").as_deref(), Some("npm-cache"));
    assert_eq!(id(r"C:\Users\dev\AppData\Local\npm-cache\_npx\1a").as_deref(), Some("npx-cache"));
    assert_eq!(id(r"C:\work\app\node_modules\react").as_deref(), Some("node-modules"));
    assert_eq!(id(r"C:\Users\dev\AppData\Local\npm-cache-backup"), None);
}
