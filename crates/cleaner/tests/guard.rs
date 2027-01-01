//! What may never be removed. A failure here means the app could delete something it must not.
use cleaner::{Guard, GuardConfig};
use std::{fs, path::{Path, PathBuf}, process::Command};

struct Disk { _t: tempfile::TempDir, root: PathBuf, guard: Guard }

/// A pretend computer inside a temporary folder.
fn disk() -> Disk {
    let t = tempfile::tempdir().unwrap();
    let root = PathBuf::from(fs::canonicalize(t.path()).unwrap().to_string_lossy().trim_start_matches(r"\\?\"));
    for d in ["Windows/System32", "Program Files/App", "Users/dev/.ssh", "Users/dev/.aws", "Users/dev/Documents",
        "Users/dev/projects/site/.git/objects", "Users/dev/projects/site/node_modules/pkg", "Users/dev/projects/plain/target",
        "Users/dev/AppData/Local/npm-cache/_cacache", "Users/dev/AppData/Local/SpaceSaver",
        "Users/dev/AppData/Local/Google/Chrome/User Data/Default", "Users/dev/AppData/Roaming/Mozilla/Firefox/Profiles/x"] {
        fs::create_dir_all(root.join(d)).unwrap();
    }
    fs::write(root.join("pagefile.sys"), "x").unwrap();
    fs::write(root.join("Users/dev/NTUSER.DAT"), "x").unwrap();
    fs::write(root.join("Users/dev/Documents/long report name.txt"), "x").unwrap();
    let guard = Guard::new(GuardConfig {
        drive_roots: vec![root.clone()],
        windows: root.join("Windows"),
        program_files: vec![root.join("Program Files")],
        profile: root.join("Users/dev"),
        app_data: root.join("Users/dev/AppData/Local/SpaceSaver"),
    });
    Disk { _t: t, root, guard }
}
impl Disk {
    fn ok(&self, p: &str) { let r = self.guard.check(&self.root.join(p)); assert!(r.is_ok(), "{p} should be allowed: {r:?}"); }
    fn no(&self, p: &str) { self.no_path(&self.root.join(p)); }
    fn no_path(&self, p: &Path) {
        match self.guard.check(p) {
            Ok(_) => panic!("{} must be refused", p.display()),
            Err(r) => assert!(r.reason.len() > 10, "give a plain reason, got {:?}", r.reason),
        }
    }
}

#[test]
fn ordinary_things_are_allowed() {
    let d = disk();
    for p in ["Users/dev/projects/site/node_modules", "Users/dev/projects/plain/target", "Users/dev/projects/plain",
        "Users/dev/AppData/Local/npm-cache", "Users/dev/Documents/long report name.txt"] { d.ok(p); }
}

#[test]
fn system_places_and_their_contents_are_refused() {
    let d = disk();
    for p in ["Windows", "Windows/System32", "Program Files", "Program Files/App", "pagefile.sys", "Users/dev/NTUSER.DAT",
        "Users/dev/.ssh", "Users/dev/.aws", "Users/dev/AppData/Local/SpaceSaver",
        "Users/dev/AppData/Local/Google/Chrome/User Data", "Users/dev/AppData/Local/Google/Chrome/User Data/Default",
        "Users/dev/AppData/Roaming/Mozilla/Firefox/Profiles/x"] { d.no(p); }
}

#[test]
fn anything_holding_a_protected_place_is_refused() {
    let d = disk();
    for p in ["", "Users", "Users/dev", "Users/dev/AppData", "Users/dev/AppData/Local", "Users/dev/AppData/Roaming", "Users/dev/AppData/Local/Google"] { d.no(p); }
}

#[test]
fn the_persons_main_folders_are_refused_but_not_their_contents() {
    let d = disk();
    for name in ["Desktop", "Downloads", "Pictures", "Videos", "Music"] { fs::create_dir_all(d.root.join("Users/dev").join(name)).unwrap(); }
    for name in ["Documents", "Desktop", "Downloads", "Pictures", "Videos", "Music"] { d.no(&format!("Users/dev/{name}")); }
}

#[test]
fn git_repositories_are_refused_at_any_depth() {
    let d = disk();
    for p in ["Users/dev/projects/site/.git", "Users/dev/projects/site/.git/objects", "Users/dev/projects/site", "Users/dev/projects"] { d.no(p); }
    fs::create_dir_all(d.root.join("Users/dev/projects/worktree")).unwrap();
    fs::write(d.root.join("Users/dev/projects/worktree/.git"), "gitdir: x").unwrap();
    d.no("Users/dev/projects/worktree");
}

#[test]
fn an_empty_git_marker_is_not_a_repository() {
    let d = disk();
    let cache = d.root.join("Users/dev/AppData/Local/uv/cache/sdists-v9");
    fs::create_dir_all(&cache).unwrap();
    fs::write(cache.join(".git"), "").unwrap();
    d.ok("Users/dev/AppData/Local/uv/cache");
    fs::create_dir_all(cache.join("package/.git")).unwrap();
    d.no("Users/dev/AppData/Local/uv/cache");
}

#[test]
fn spelling_tricks_do_not_help() {
    let d = disk();
    let r = d.root.to_string_lossy().to_string();
    for p in [r"\WINDOWS", r"\windows\SYSTEM32", r"\Users\..\Windows", r"\Windows\.", r"\Windows\", r"\Users\dev\projects\..\..\..\Windows\System32"] {
        d.no_path(Path::new(&format!("{r}{p}")));
        d.no_path(Path::new(&format!(r"\\?\{r}{p}")));
    }
    d.no_path(Path::new(&format!("{}/Windows", r.replace('\\', "/"))));
    d.no_path(Path::new(&format!(r"\\.\{r}\Windows")));
    d.no_path(Path::new(&format!(r"\\localhost\{}\Windows", r.replacen(':', "$", 1))));
    for p in ["Windows", r"Windows\System32", "relative", "", "C:", r"C:Windows"] { d.no_path(Path::new(p)); }
}

#[test]
fn short_names_are_resolved() {
    let d = disk();
    let out = Command::new("cmd").args(["/C", "for", "%I", "in", "(.)", "do", "@echo", "%~sI"]).current_dir(d.root.join("Program Files")).output().unwrap();
    let short = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if short.to_uppercase().contains("PROGRA~") { d.no_path(Path::new(&short)); } // some drives have short names off
}

#[test]
fn stream_and_trailing_dot_names_are_refused() {
    let d = disk();
    let r = d.root.to_string_lossy().to_string();
    for p in [r"\Windows::$INDEX_ALLOCATION", r"\Windows.", r"\Windows ", r"\Users\dev\Documents\long report name.txt:hidden"] { d.no_path(Path::new(&format!("{r}{p}"))); }
}

#[test]
fn links_are_refused_and_cannot_lead_to_a_protected_place() {
    let d = disk();
    let link = d.root.join(r"Users\dev\projects\plain\shortcut");
    assert!(Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&link).arg(d.root.join("Windows")).output().unwrap().status.success());
    d.no_path(&link);
    d.no_path(&link.join("System32"));
}

#[test]
fn missing_paths_are_refused() {
    disk().no("Users/dev/not-here");
}

#[test]
fn identity_follows_the_item_not_the_path() {
    let d = disk();
    let p = d.root.join("Users/dev/projects/plain/target");
    let a = d.guard.check(&p).unwrap();
    assert!(a.is_dir);
    assert_eq!(a.identity, d.guard.check(&p).unwrap().identity);
    fs::rename(&p, p.with_file_name("moved")).unwrap();
    fs::create_dir(&p).unwrap();
    assert_ne!(a.identity, d.guard.check(&p).unwrap().identity);
}

/// Only checks, removes nothing.
#[test]
fn the_real_computer_is_protected() {
    let g = Guard::new(GuardConfig::from_system().unwrap());
    for p in [r"C:\", r"C:\Windows", r"C:\Windows\System32", r"C:\Program Files", r"C:\Program Files (x86)", r"C:\ProgramData", r"C:\Users"] {
        if Path::new(p).exists() { assert!(g.check(Path::new(p)).is_err(), "{p}"); }
    }
    assert!(g.check(Path::new(&std::env::var("USERPROFILE").unwrap())).is_err());
}
