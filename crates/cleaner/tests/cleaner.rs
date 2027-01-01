use cleaner::{Approval, Cleaner, Guard, GuardConfig, Parts, SafeJob};
use contracts::{fake::*, *};
use std::{fs, path::{Path, PathBuf}, sync::Arc};

struct Kit { _t: tempfile::TempDir, root: PathBuf, c: Cleaner, remover: Arc<FakeRemover>, system: Arc<FakeSystem>, history: Arc<FakeHistory> }

fn kit_with(system: FakeSystem) -> Kit {
    let t = tempfile::tempdir().unwrap();
    let root = PathBuf::from(fs::canonicalize(t.path()).unwrap().to_string_lossy().trim_start_matches(r"\\?\"));
    for d in ["Windows", "Users/dev/junk", "Users/dev/big", "Users/dev/cache/sub"] { fs::create_dir_all(root.join(d)).unwrap(); }
    fs::write(root.join("Users/dev/junk/a.bin"), [0; 100]).unwrap();
    let guard = Guard::new(GuardConfig { drive_roots: vec![root.clone()], windows: root.join("Windows"), program_files: vec![], profile: root.join("Users/dev"), app_data: root.join("app") });
    let (remover, system, history) = (Arc::new(FakeRemover::default()), Arc::new(system), Arc::new(FakeHistory::default()));
    let c = Cleaner::new(Parts { guard, remover: remover.clone(), system: system.clone(), history: history.clone() });
    Kit { _t: t, root, c, remover, system, history }
}
fn kit() -> Kit { kit_with(FakeSystem::default()) }
impl Kit {
    fn p(&self, s: &str) -> PathBuf { PathBuf::from(self.root.join(s).to_string_lossy().replace('/', "\\")) }
    fn add(&self, s: &str) -> String {
        let r = self.c.propose(vec![(ProposedItem { path: self.p(s).to_string_lossy().into(), reason: "old".into() }, 5 * MB)], Actor::Claude);
        assert!(r.refused.is_empty(), "{r:?}");
        r.added[0].id.clone()
    }
    fn state(&self, id: &str) -> CartState { self.c.cart().into_iter().find(|i| i.id == id).unwrap().state }
    fn nothing_removed(&self) -> bool { self.remover.recycled.lock().unwrap().is_empty() && self.remover.removed.lock().unwrap().is_empty() && self.system.commands.lock().unwrap().is_empty() }
}
fn yes(id: &str) -> Approval { Approval { item_id: id.into(), permanent: false } }
fn recipe(id: &str, origin: RecipeOrigin) -> Recipe {
    Recipe { id: id.into(), name: id.into(), summary: "s".into(), tier: Tier::Safe, paths: vec![], folder_names: vec![], sibling_files: vec![], contents_only: false, min_age_days: 0, command: vec![], restore: "r".into(), skip_if_running: vec![], origin }
}

#[test]
fn proposing_removes_nothing_and_keeps_who_and_why() {
    let k = kit();
    k.add("Users/dev/junk");
    let i = &k.c.cart()[0];
    assert_eq!((i.added_by, i.reason.as_str(), i.state, i.allocated, i.is_dir), (Actor::Claude, "old", CartState::Waiting, 5 * MB, true));
    assert!(k.nothing_removed());
}

#[test]
fn protected_proposals_are_refused_with_a_reason() {
    let k = kit();
    let r = k.c.propose(vec![(ProposedItem { path: k.p("Windows").to_string_lossy().into(), reason: "big".into() }, 1)], Actor::Claude);
    assert!(r.added.is_empty() && r.refused.len() == 1 && !r.refused[0].reason.is_empty());
    assert!(k.c.cart().is_empty());
}

#[test]
fn the_same_or_nested_path_is_not_counted_twice() {
    let k = kit();
    let a = k.add("Users/dev/junk");
    assert_eq!(k.add("Users/dev/JUNK"), a, "returns the existing item");
    let r = k.c.propose(vec![(ProposedItem { path: k.p("Users/dev/junk/a.bin").to_string_lossy().into(), reason: "x".into() }, 1)], Actor::Person);
    assert_eq!(r.refused.len(), 1);
    assert_eq!(k.c.cart().len(), 1);
}

#[test]
fn approval_recycles_only_what_was_approved() {
    let k = kit();
    let (a, b) = (k.add("Users/dev/junk"), k.add("Users/dev/big"));
    let r = k.c.approve_and_remove(&[yes(&a)], &|_| {}).unwrap();
    assert_eq!(*k.remover.recycled.lock().unwrap(), [k.p("Users/dev/junk")]);
    assert!(k.remover.removed.lock().unwrap().is_empty());
    assert_eq!((k.state(&a), k.state(&b)), (CartState::Removed, CartState::Waiting));
    assert_eq!((r.waiting_in_bin, r.freed()), (5 * MB, 10 * MB));
}

#[test]
fn permanent_is_only_used_when_asked() {
    let k = kit();
    let a = k.add("Users/dev/junk");
    let r = k.c.approve_and_remove(&[Approval { item_id: a, permanent: true }], &|_| {}).unwrap();
    assert_eq!(k.remover.removed.lock().unwrap().len(), 1);
    assert!(k.remover.recycled.lock().unwrap().is_empty());
    assert_eq!(r.waiting_in_bin, 0);
}

#[test]
fn unknown_ids_stop_before_anything_is_removed() {
    let k = kit();
    let a = k.add("Users/dev/junk");
    assert!(matches!(k.c.approve_and_remove(&[yes(&a), yes("nope")], &|_| {}), Err(AppError::NotFound(_))));
    assert!(k.nothing_removed());
}

#[test]
fn declined_and_finished_items_cannot_be_approved() {
    let k = kit();
    let (a, b) = (k.add("Users/dev/junk"), k.add("Users/dev/big"));
    k.c.decline(&a).unwrap();
    assert!(k.c.approve_and_remove(&[yes(&a)], &|_| {}).is_err());
    k.c.approve_and_remove(&[yes(&b)], &|_| {}).unwrap();
    assert!(k.c.approve_and_remove(&[yes(&b)], &|_| {}).is_err());
    assert_eq!(k.remover.recycled.lock().unwrap().len(), 1);
}

#[test]
fn a_swapped_folder_is_not_removed() {
    let k = kit();
    let a = k.add("Users/dev/junk");
    fs::rename(k.p("Users/dev/junk"), k.p("Users/dev/kept")).unwrap();
    fs::create_dir(k.p("Users/dev/junk")).unwrap();
    let r = k.c.approve_and_remove(&[yes(&a)], &|_| {}).unwrap();
    assert_eq!(r.outcomes[0].status, OutcomeStatus::Changed);
    assert_eq!(k.state(&a), CartState::Changed);
    assert!(k.nothing_removed());
}

#[test]
fn becoming_protected_after_approval_still_refuses() {
    let k = kit();
    let a = k.add("Users/dev/junk");
    fs::create_dir(k.p("Users/dev/junk/.git")).unwrap();
    let r = k.c.approve_and_remove(&[yes(&a)], &|_| {}).unwrap();
    assert_eq!(r.outcomes[0].status, OutcomeStatus::Skipped);
    assert!(k.nothing_removed());
}

#[test]
fn items_in_use_are_skipped_and_name_the_app() {
    let mut k = kit();
    // Same disk, new cleaner with a system that reports the folder as busy.
    k.system = Arc::new(FakeSystem { in_use: vec![k.p("Users/dev/junk")], ..Default::default() });
    let guard = Guard::new(GuardConfig { drive_roots: vec![k.root.clone()], windows: k.root.join("Windows"), program_files: vec![], profile: k.root.join("Users/dev"), app_data: k.root.join("app") });
    k.c = Cleaner::new(Parts { guard, remover: k.remover.clone(), system: k.system.clone(), history: k.history.clone() });
    let (a, b) = (k.add("Users/dev/junk"), k.add("Users/dev/big"));
    let r = k.c.approve_and_remove(&[yes(&a), yes(&b)], &|_| {}).unwrap();
    assert_eq!(r.outcomes[0].status, OutcomeStatus::Skipped);
    assert!(r.outcomes[0].note.as_ref().unwrap().contains("Fake Editor"));
    assert_eq!(r.outcomes[1].status, OutcomeStatus::Removed, "one skipped item never stops the rest");
}

#[test]
fn a_failure_is_reported_and_the_rest_continues() {
    let k = kit();
    k.remover.fail_on.lock().unwrap().push(k.p("Users/dev/junk"));
    let (a, b) = (k.add("Users/dev/junk"), k.add("Users/dev/big"));
    let r = k.c.approve_and_remove(&[yes(&a), yes(&b)], &|_| {}).unwrap();
    assert_eq!(r.outcomes.iter().map(|o| o.status).collect::<Vec<_>>(), [OutcomeStatus::Failed, OutcomeStatus::Removed]);
    assert_eq!(r.waiting_in_bin, 5 * MB, "failed items do not count");
    assert_eq!(k.state(&a), CartState::Failed);
}

#[test]
fn history_is_written_before_and_after() {
    let k = kit();
    let a = k.add("Users/dev/junk");
    k.c.approve_and_remove(&[yes(&a)], &|_| {}).unwrap();
    let h = k.history.0.lock().unwrap();
    assert_eq!(h.iter().map(|e| e.status).collect::<Vec<_>>(), [OutcomeStatus::Started, OutcomeStatus::Removed]);
    assert_eq!(h[0].id, h[1].id);
    assert_eq!((h[0].asked_by, h[0].method, h[0].at), (Actor::Claude, RemovalMethod::RecycleBin, NOW));
}

#[test]
fn nothing_is_removed_if_history_cannot_be_written() {
    struct Broken;
    impl HistorySink for Broken { fn record(&self, _: &HistoryEntry) -> AppResult<()> { Err(AppError::Other("disk full".into())) } }
    let mut k = kit();
    let guard = Guard::new(GuardConfig { drive_roots: vec![k.root.clone()], windows: k.root.join("Windows"), program_files: vec![], profile: k.root.join("Users/dev"), app_data: k.root.join("app") });
    k.c = Cleaner::new(Parts { guard, remover: k.remover.clone(), system: k.system.clone(), history: Arc::new(Broken) });
    let a = k.add("Users/dev/junk");
    let r = k.c.approve_and_remove(&[yes(&a)], &|_| {}).unwrap();
    assert_eq!(r.outcomes[0].status, OutcomeStatus::Failed);
    assert!(k.nothing_removed());
}

#[test]
fn free_waiting_space_removes_only_our_recycled_items() {
    let k = kit();
    let (a, b) = (k.add("Users/dev/junk"), k.add("Users/dev/big"));
    k.c.approve_and_remove(&[yes(&a)], &|_| {}).unwrap();
    assert_eq!(k.c.waiting_in_bin().len(), 1);
    k.c.free_waiting_space(&|_| {}).unwrap();
    assert_eq!(*k.remover.purged.lock().unwrap(), [k.p("Users/dev/junk")]);
    assert!(k.c.waiting_in_bin().is_empty());
    assert_eq!(k.state(&b), CartState::Waiting);
}

#[test]
fn safe_recipe_uses_the_tools_own_command() {
    let k = kit_with(FakeSystem { installed: vec!["npm".into()], ..Default::default() });
    let mut r = recipe("npm-cache", RecipeOrigin::BuiltIn);
    r.command = ["npm", "cache", "clean", "--force"].map(String::from).to_vec();
    let rep = k.c.run_safe(&[SafeJob { recipe: r, paths: vec![(k.p("Users/dev/cache"), MB)] }], Actor::Claude, &|_| {}).unwrap();
    assert_eq!(*k.system.commands.lock().unwrap(), [["npm", "cache", "clean", "--force"]]);
    assert!(k.remover.removed.lock().unwrap().is_empty());
    assert_eq!(rep.outcomes[0].status, OutcomeStatus::Removed);
    let h = k.history.0.lock().unwrap();
    assert_eq!((h[0].method, h[0].recipe_id.as_deref()), (RemovalMethod::Command, Some("npm-cache")));
}

#[test]
fn safe_command_missing_falls_back_to_review_not_removal() {
    let k = kit();
    let mut r = recipe("npm-cache", RecipeOrigin::BuiltIn);
    r.command = vec!["npm".into()];
    let rep = k.c.run_safe(&[SafeJob { recipe: r, paths: vec![(k.p("Users/dev/cache"), MB)] }], Actor::Claude, &|_| {}).unwrap();
    assert_eq!(rep.outcomes[0].status, OutcomeStatus::Skipped);
    assert!(k.nothing_removed());
}

#[test]
fn local_or_review_recipes_cannot_run_as_safe() {
    let k = kit();
    let mut review = recipe("r", RecipeOrigin::BuiltIn);
    review.tier = Tier::Review;
    for r in [recipe("mine", RecipeOrigin::Local), review] {
        assert!(matches!(k.c.run_safe(&[SafeJob { recipe: r, paths: vec![(k.p("Users/dev/cache"), MB)] }], Actor::Claude, &|_| {}), Err(AppError::Refused(_))));
    }
    assert!(k.nothing_removed());
}

#[test]
fn safe_recipes_still_respect_protected_places_and_running_apps() {
    let k = kit_with(FakeSystem { running: vec!["node.exe".into()], ..Default::default() });
    let rep = k.c.run_safe(&[SafeJob { recipe: recipe("bad", RecipeOrigin::BuiltIn), paths: vec![(k.p("Windows"), MB)] }], Actor::Claude, &|_| {}).unwrap();
    assert_eq!(rep.outcomes[0].status, OutcomeStatus::Skipped);
    let mut r = recipe("busy", RecipeOrigin::BuiltIn);
    r.skip_if_running = vec!["Node.exe".into()];
    let rep = k.c.run_safe(&[SafeJob { recipe: r, paths: vec![(k.p("Users/dev/cache"), MB)] }], Actor::Claude, &|_| {}).unwrap();
    assert!(rep.outcomes[0].note.as_ref().unwrap().to_lowercase().contains("node.exe"));
    assert!(k.nothing_removed());
}

fn approve_all(k: &Kit, permanent: bool) -> (CleanupReport, Vec<CleanupProgress>) {
    let seen = std::sync::Mutex::new(vec![]);
    let all: Vec<Approval> = ["junk", "big", "cache"].iter().map(|n| Approval { item_id: k.add(&format!("Users/dev/{n}")), permanent }).collect();
    let r = k.c.approve_and_remove(&all, &|p| seen.lock().unwrap().push(p)).unwrap();
    (r, seen.into_inner().unwrap())
}

#[test]
fn progress_starts_at_zero_only_grows_and_ends_complete() {
    let k = kit();
    k.remover.fail_on.lock().unwrap().push(k.p("Users/dev/big"));
    let (_, seen) = approve_all(&k, true);
    let (first, last) = (&seen[0], seen.last().unwrap());
    assert_eq!((first.done, first.total, first.expected), (0, 3, 15 * MB));
    assert_eq!((last.done, last.active.len()), (3, 0), "a failed item is finished too");
    assert!(seen.windows(2).all(|w| w[0].done <= w[1].done && w[0].freed <= w[1].freed), "{seen:?}");
    assert!(seen.iter().any(|p| p.active.iter().any(|a| a.ends_with("junk"))), "names what it is working on");
}

#[test]
fn recycling_expects_no_space_back() {
    let (_, seen) = approve_all(&kit(), false);
    assert!(seen.iter().all(|p| p.expected == 0));
}

/// Two removals must be in progress together before either may finish.
#[test]
fn items_are_removed_side_by_side_and_reported_in_order() {
    struct Together(std::sync::Mutex<u32>, std::sync::Condvar);
    impl Together {
        fn meet(&self) -> AppResult<()> {
            let mut n = self.0.lock().unwrap();
            *n += 1;
            self.1.notify_all();
            let (_n, late) = self.1.wait_timeout_while(n, std::time::Duration::from_secs(5), |n| *n < 2).unwrap();
            if late.timed_out() { Err(AppError::Other("ran alone".into())) } else { Ok(()) }
        }
    }
    impl Remover for Together {
        fn recycle(&self, _: &Path) -> AppResult<()> { self.meet() }
        fn remove_for_good(&self, _: &Path) -> AppResult<()> { self.meet() }
        fn purge_recycled(&self, _: &Path) -> AppResult<()> { Ok(()) }
    }
    for permanent in [true, false] {
        let mut k = kit();
        let guard = Guard::new(GuardConfig { drive_roots: vec![k.root.clone()], windows: k.root.join("Windows"), program_files: vec![], profile: k.root.join("Users/dev"), app_data: k.root.join("app") });
        k.c = Cleaner::new(Parts { guard, remover: Arc::new(Together(Default::default(), Default::default())), system: k.system.clone(), history: k.history.clone() });
        let (r, _) = approve_all(&k, permanent);
        assert!(r.outcomes.iter().all(|o| o.status == OutcomeStatus::Removed), "{r:?}");
        assert!(["junk", "big", "cache"].iter().zip(&r.outcomes).all(|(n, o)| o.path.ends_with(n)), "{r:?}");
    }
}

#[test]
fn safe_jobs_report_progress_even_when_a_tool_does_the_work() {
    let k = kit_with(FakeSystem { installed: vec!["uv".into()], ..Default::default() });
    let mut uv = recipe("uv-cache", RecipeOrigin::BuiltIn);
    uv.command = vec!["uv".into()];
    let jobs = [SafeJob { recipe: uv, paths: vec![(k.p("Users/dev/cache"), MB)] }, SafeJob { recipe: recipe("npm-cache", RecipeOrigin::BuiltIn), paths: vec![(k.p("Users/dev/junk"), 2 * MB)] }];
    let seen = std::sync::Mutex::new(vec![]);
    let r = k.c.run_safe(&jobs, Actor::Person, &|p| seen.lock().unwrap().push(p)).unwrap();
    let seen = seen.into_inner().unwrap();
    assert_eq!((seen[0].done, seen[0].total, seen[0].expected), (0, 2, 3 * MB));
    assert_eq!(seen.last().unwrap().done, 2);
    assert!(r.outcomes[0].path.ends_with("cache") && r.outcomes[1].path.ends_with("junk"), "same order as the jobs");
}

/// Wide and deep, with links at several levels, on temporary files only.
#[test]
fn real_parallel_removal_clears_everything_and_spares_link_targets() {
    let t = tempfile::tempdir().unwrap();
    let (junk, keep) = (t.path().join("junk"), t.path().join("keep"));
    fs::create_dir(&keep).unwrap();
    fs::write(keep.join("precious.txt"), "x").unwrap();
    for a in 0..12 {
        for b in 0..6 {
            let d = junk.join(format!("{a}/{b}/deep"));
            fs::create_dir_all(&d).unwrap();
            for f in 0..5 { fs::write(d.join(format!("{f}.txt")), "x").unwrap(); }
        }
    }
    fs::write(junk.join("loose.txt"), "x").unwrap();
    for at in ["link", "3/link", "5/2/deep/link"] {
        let at = junk.join(at.replace('/', "\\"));
        assert!(std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(at).arg(&keep).output().unwrap().status.success());
    }
    cleaner::WindowsRemover::default().remove_for_good(&junk).unwrap();
    assert!(!junk.exists());
    assert!(keep.join("precious.txt").exists());
}

#[test]
fn real_removal_reports_a_file_it_could_not_remove() {
    use std::os::windows::fs::OpenOptionsExt;
    let t = tempfile::tempdir().unwrap();
    let junk = t.path().join("junk");
    for d in 0..20 { fs::create_dir_all(junk.join(format!("{d}"))).unwrap(); fs::write(junk.join(format!("{d}/f.txt")), "x").unwrap(); }
    let held = fs::OpenOptions::new().read(true).share_mode(0).open(junk.join("7/f.txt")).unwrap();
    assert!(cleaner::WindowsRemover::default().remove_for_good(&junk).is_err());
    assert!(junk.join("7/f.txt").exists() && !junk.join("19").exists(), "the rest still goes");
    drop(held);
    cleaner::WindowsRemover::default().remove_for_good(&junk).unwrap();
    assert!(!junk.exists());
}

/// The real implementation, on temporary files only.
#[test]
fn real_permanent_removal_does_not_follow_junctions() {
    let t = tempfile::tempdir().unwrap();
    let (junk, keep) = (t.path().join("junk"), t.path().join("keep"));
    fs::create_dir_all(junk.join("deep")).unwrap();
    fs::create_dir(&keep).unwrap();
    fs::write(keep.join("precious.txt"), "x").unwrap();
    let mut ro = { fs::write(junk.join("deep/readonly.txt"), "x").unwrap(); fs::metadata(junk.join("deep/readonly.txt")).unwrap().permissions() };
    ro.set_readonly(true);
    fs::set_permissions(junk.join("deep/readonly.txt"), ro).unwrap();
    assert!(std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(junk.join("link")).arg(&keep).output().unwrap().status.success());
    cleaner::WindowsRemover::default().remove_for_good(&junk).unwrap();
    assert!(!junk.exists());
    assert!(keep.join("precious.txt").exists());
}

#[test]
fn real_system_answers() {
    let s = cleaner::WindowsSystem;
    assert!(s.free_space(Path::new(r"C:\")).unwrap() > 0);
    assert!(s.now() > 1_700_000_000);
    assert!(!s.is_running("definitely-not-running-7261.exe"));
    assert!(s.run("definitely-not-a-program-7261", &[]).is_none());
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("open.txt");
    let _open = fs::File::create(&p).unwrap();
    assert!(!s.used_by(&p).is_empty(), "this test process holds the file open");
}

/// Puts one small file in the real Recycle Bin, then purges that same file. Run by hand:
/// cargo test -p cleaner -- --ignored
#[test]
#[ignore]
fn real_recycle_and_purge() {
    let t = tempfile::tempdir().unwrap();
    let p = PathBuf::from(fs::canonicalize(t.path()).unwrap().to_string_lossy().trim_start_matches(r"\\?\")).join("space-saver-test.txt");
    fs::write(&p, "x").unwrap();
    let r = cleaner::WindowsRemover::default();
    r.recycle(&p).unwrap();
    assert!(!p.exists());
    r.purge_recycled(&p).unwrap();
    assert!(r.purge_recycled(&p).is_err(), "already gone from the bin");
}
