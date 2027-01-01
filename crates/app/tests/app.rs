//! Everything joined, on a real temporary folder, with a remover that only pretends.
use app::{AppCore, AppEvent, Deps};
use cleaner::{Cleaner, Guard, GuardConfig, Parts};
use contracts::{fake::*, *};
use std::{fs, path::PathBuf, sync::{Arc, Mutex}};

struct Kit { _t: tempfile::TempDir, root: PathBuf, core: Arc<AppCore>, remover: Arc<FakeRemover>, events: Arc<Mutex<Vec<AppEvent>>>, store: Arc<store::Store> }

fn kit() -> Kit {
    let t = tempfile::tempdir().unwrap();
    let root = PathBuf::from(fs::canonicalize(t.path()).unwrap().to_string_lossy().trim_start_matches(r"\\?\"));
    for d in [r"Windows", r"Users\dev\web\node_modules\react", r"Users\dev\AppData\Local\npm-cache\_cacache", r"Users\dev\secret", r"Users\other"] { fs::create_dir_all(root.join(d)).unwrap(); }
    fs::write(root.join(r"Users\dev\web\package.json"), "{}").unwrap();
    for (f, n) in [(r"Users\dev\web\node_modules\react\index.js", 90_000), (r"Users\dev\AppData\Local\npm-cache\_cacache\x.tgz", 50_000), (r"Users\dev\secret\diary.txt", 20_000), (r"Users\other\theirs.bin", 30_000)] {
        fs::write(root.join(f), vec![1u8; n]).unwrap();
    }
    let store = Arc::new(store::Store::in_memory().unwrap());
    let remover = Arc::new(FakeRemover::default());
    let guard = Guard::new(GuardConfig { drive_roots: vec![root.clone()], windows: root.join("Windows"), program_files: vec![], profile: root.join(r"Users\dev"), app_data: root.join("app") });
    let system = Arc::new(FakeSystem { installed: vec!["npm".into()], ..Default::default() });
    let cleaner = Cleaner::new(Parts { guard, remover: remover.clone(), system, history: store.clone() });
    let events = Arc::new(Mutex::new(vec![]));
    let (sink, local) = (events.clone(), root.join(r"Users\dev\AppData\Local").to_string_lossy().to_string());
    let core = AppCore::new(Deps {
        store: store.clone(), cleaner, recipes: recipes::built_in(),
        env: Box::new(move |k| (k == "LOCALAPPDATA").then(|| local.clone())),
        drives: Box::new(|| vec![DriveInfo { drive: "C:".into(), file_system: "NTFS".into(), total: 1000, free: 400 }]),
        hidden_profiles: vec![root.join(r"Users\other").to_string_lossy().into()],
        emit: Box::new(move |e| sink.lock().unwrap().push(e)),
    });
    Kit { _t: t, root, core, remover, events, store }
}
impl Kit {
    fn p(&self, s: &str) -> String { self.root.join(s).to_string_lossy().into() }
    fn scan(&self) { self.core.scan_here(&self.p("")).unwrap(); }
    fn propose(&self, s: &str) -> ProposalResult { self.core.propose_cleanup(vec![ProposedItem { path: self.p(s), reason: "why".into() }]).unwrap() }
}
const MODULES: &str = r"Users\dev\web\node_modules";

#[test]
fn before_a_scan_every_question_has_a_clear_answer() {
    let k = kit();
    assert_eq!(k.core.disk_overview().unwrap().scanned_at, None);
    assert_eq!(k.core.top_items(ItemQuery::default()), Err(AppError::NotScanned));
    assert_eq!(k.core.find_junk(), Err(AppError::NotScanned));
}

#[test]
fn a_scan_fills_everything_and_reports_progress() {
    let k = kit();
    k.scan();
    let o = k.core.disk_overview().unwrap();
    assert!(o.scanned_at.is_some() && o.reclaimable >= 140_000);
    let ids: Vec<_> = k.core.find_junk().unwrap().into_iter().map(|f| f.recipe_id).collect();
    assert_eq!(ids, ["node-modules", "npm-cache"]);
    let ev = k.events.lock().unwrap();
    assert!(matches!(ev.first(), Some(AppEvent::ScanStarted { .. })) && ev.iter().any(|e| matches!(e, AppEvent::ScanFinished { .. })));
}

#[test]
fn a_scan_saves_one_snapshot() {
    let k = kit();
    k.scan();
    k.scan();
    let drive = k.p("")[..2].to_string();
    assert_eq!(k.store.snapshots(&drive).unwrap().len(), 1);
}

#[test]
fn a_failed_rescan_keeps_the_old_map() {
    let k = kit();
    k.scan();
    assert!(k.core.scan_here(&k.p("missing")).is_err());
    assert!(k.core.top_items(ItemQuery::default()).is_ok());
    assert!(k.events.lock().unwrap().iter().any(|e| matches!(e, AppEvent::ScanFailed { .. })));
}

#[test]
fn explains_tiers() {
    let k = kit();
    k.scan();
    let tier = |p: &str| { let e = k.core.explain_path(&k.p(p)).unwrap(); assert!(!e.reason.is_empty()); (e.tier, e.recipe_id) };
    assert_eq!(tier(r"Users\dev\AppData\Local\npm-cache\_cacache"), (Tier::Safe, Some("npm-cache".into())));
    assert_eq!(tier(MODULES), (Tier::Review, Some("node-modules".into())));
    assert_eq!(tier("Windows"), (Tier::Protected, None));
    assert_eq!(tier(r"Users\dev\web\package.json"), (Tier::Review, None));
}

#[test]
fn claude_proposes_a_person_approves() {
    let k = kit();
    k.scan();
    let r = k.propose(MODULES);
    assert_eq!((r.added.len(), r.added[0].added_by), (1, Actor::Claude));
    assert!(r.added[0].allocated >= 90_000, "size comes from the scan");
    assert!(k.remover.recycled.lock().unwrap().is_empty());
    assert!(k.events.lock().unwrap().contains(&AppEvent::CartChanged));

    k.core.approve(&[app::ApprovalInput { item_id: r.added[0].id.clone(), permanent: false }]).unwrap();
    assert_eq!(k.remover.recycled.lock().unwrap().len(), 1);
    assert!(k.events.lock().unwrap().contains(&AppEvent::ItemRemoved { path: k.p(MODULES) }));
    assert!(matches!(k.core.explain_path(&k.p(MODULES)), Err(AppError::NotFound(_))), "gone from the map");
    assert_eq!(k.core.cleanup_status().unwrap()[0].state, CartState::Removed);
    assert_eq!(k.store.history(5).unwrap()[0].asked_by, Actor::Claude);
}

#[test]
fn protected_proposals_are_refused() {
    let k = kit();
    k.scan();
    let r = k.propose("Windows");
    assert!(r.added.is_empty() && r.refused.len() == 1);
}

#[test]
fn clean_safe_takes_only_safe_recipe_ids() {
    let k = kit();
    k.scan();
    assert!(matches!(k.core.clean_safe(vec!["node-modules".into()]), Err(AppError::Refused(_))));
    assert!(matches!(k.core.clean_safe(vec!["npm-cache".into(), "nope".into()]), Err(AppError::NotFound(_))));
    assert!(matches!(k.core.clean_safe(vec![]), Err(AppError::Invalid(_))));
    assert_eq!(k.store.history(5).unwrap(), []);
    let r = k.core.clean_safe(vec!["npm-cache".into()]).unwrap();
    assert_eq!(r.outcomes[0].status, OutcomeStatus::Removed);
    assert_eq!(k.store.history(5).unwrap()[0].recipe_id.as_deref(), Some("npm-cache"));
}

#[test]
fn switched_off_safe_recipes_do_not_run() {
    let k = kit();
    k.scan();
    k.core.set_disabled_recipes(vec!["npm-cache".into()]).unwrap();
    assert!(matches!(k.core.clean_safe(vec!["npm-cache".into()]), Err(AppError::Refused(_))));
    assert!(k.core.find_junk().unwrap().iter().all(|f| f.recipe_id != "npm-cache"));
}

#[test]
fn folders_hidden_from_claude_stay_visible_to_the_person() {
    let k = kit();
    k.core.set_hidden_from_ai(vec![k.p(r"Users\dev\SECRET")]).unwrap();
    k.scan();
    let all = ItemQuery { limit: 500, ..Default::default() };
    let to_ai = format!("{:?}{:?}{:?}", k.core.top_items(all.clone()), k.core.search(ItemQuery { name_contains: Some("diary".into()), ..all.clone() }), k.core.find_junk());
    assert!(!to_ai.contains("secret") && !to_ai.contains("diary"));
    assert!(matches!(k.core.explain_path(&k.p(r"Users\dev\secret")), Err(AppError::NotFound(_))));
    assert!(matches!(k.core.top_items(ItemQuery { under: Some(k.p(r"Users\dev\secret")), ..all }), Err(AppError::NotFound(_))));
    let r = k.propose(r"Users\dev\secret\diary.txt");
    assert!(r.added.is_empty() && !format!("{:?}", r.refused[0].reason).contains("hidden"), "do not reveal that it exists");
    assert!(k.core.children(&k.p(r"Users\dev")).unwrap().iter().any(|i| i.path.ends_with("secret")), "the person still sees it");
    assert!(!format!("{:?}", k.core.treemap(&k.p(""), 900.0, 600.0)).contains("other"), "other people's folders are hidden from everyone");
}

#[test]
fn ai_activity_is_announced() {
    let k = kit();
    k.scan();
    k.core.top_items(ItemQuery { under: Some(k.p(r"Users\dev")), ..Default::default() }).unwrap();
    assert!(k.events.lock().unwrap().iter().any(|e| matches!(e, AppEvent::ClaudeActive { what: Some(w) } if w.contains("dev"))));
}

#[test]
fn live_changes_update_the_map() {
    let k = kit();
    k.scan();
    let web = k.p(r"Users\dev\web");
    fs::create_dir(k.root.join(r"Users\dev\web\dist")).unwrap();
    fs::write(k.root.join(r"Users\dev\web\dist\bundle.js"), vec![1u8; 40_000]).unwrap();
    fs::remove_file(k.root.join(r"Users\dev\web\package.json")).unwrap();
    k.core.folders_changed(&[web.clone(), k.p("not-there")]);
    let kids: Vec<_> = k.core.children(&web).unwrap().into_iter().map(|r| r.path.rsplit('\\').next().unwrap().to_string()).collect();
    assert!(kids.contains(&"dist".into()) && !kids.contains(&"package.json".into()), "{kids:?}");
    assert!(k.core.explain_path(&k.p(r"Users\dev\web\dist")).unwrap().item.allocated >= 40_000);
    assert!(k.events.lock().unwrap().contains(&AppEvent::DiskChanged));
}

#[test]
fn changes_during_a_scan_are_not_lost() {
    let k = kit();
    let web = k.p(r"Users\dev\web");
    k.core.scan_with(|sink| {
        scanner::scan(&k.root, &std::sync::atomic::AtomicBool::new(false), &mut |e| {
            if matches!(e, ScanEvent::Finished { .. }) {
                fs::create_dir(k.root.join(r"Users\dev\web\late")).unwrap();
                k.core.folders_changed(std::slice::from_ref(&web));
            }
            sink(e);
        });
    }).unwrap();
    assert!(k.core.children(&web).unwrap().iter().any(|r| r.path.ends_with("late")));
}

#[test]
fn explaining_leaves_the_cart_alone() {
    let k = kit();
    k.scan();
    let id = k.propose(MODULES).added[0].id.clone();
    fs::rename(k.root.join(MODULES), k.root.join(r"Users\dev\web\moved")).unwrap();
    fs::create_dir(k.root.join(MODULES)).unwrap();
    k.core.explain_path(&k.p(MODULES)).unwrap();
    let cart = k.core.cleanup_status().unwrap();
    assert_eq!((cart.len(), &cart[0].id, cart[0].state), (1, &id, CartState::Waiting));
}

#[test]
fn settings_list_safe_recipes_and_keep_choices() {
    let k = kit();
    k.core.set_disabled_recipes(vec!["npm-cache".into()]).unwrap();
    k.core.set_hidden_from_ai(vec![r"D:\taxes".into()]).unwrap();
    let s = k.core.settings().unwrap();
    assert_eq!((s.disabled_recipes, s.hidden_from_ai), (vec!["npm-cache".to_string()], vec![r"D:\taxes".to_string()]));
    assert!(s.safe_recipes.iter().any(|r| r.id == "npm-cache") && s.safe_recipes.iter().all(|r| r.id != "node-modules"));
    for bad in ["", "taxes", r"..\taxes", "D:"] {
        assert!(matches!(k.core.set_hidden_from_ai(vec![bad.into()]), Err(AppError::Invalid(_))), "{bad}");
    }
    assert_eq!(k.core.settings().unwrap().hidden_from_ai.len(), 1, "a bad list changes nothing");
}

#[test]
fn finds_a_pnpm_store_at_the_top_of_the_scanned_drive() {
    let pnpm = recipes::built_in().into_iter().find(|r| r.id == "pnpm-store").unwrap();
    assert!(pnpm.paths.contains(&"%SCAN_DRIVE%/.pnpm-store".to_string()));
    assert_eq!(app::scan_env(r"D:\", &|_| None)("SCAN_DRIVE").as_deref(), Some("D:"));
    assert_eq!(app::scan_env(r"D:\", &|k| Some(k.to_lowercase()))("TEMP").as_deref(), Some("temp"));
}

/// The last event of a run says it is over, and nothing reports progress after it.
#[test]
fn every_kind_of_cleanup_reports_progress_and_then_its_end() {
    let k = kit();
    k.scan();
    let steps = |k: &Kit| {
        let all: Vec<_> = k.events.lock().unwrap().drain(..).filter_map(|e| match e { AppEvent::CleanupProgress { progress } => Some(progress), _ => None }).collect();
        assert!(all.len() >= 2 && all[0].as_ref().is_some_and(|p| p.done == 0 && p.total == 1), "{all:?}");
        assert!(all.iter().filter(|p| p.is_none()).count() == 1 && all.last().unwrap().is_none(), "{all:?}");
    };
    k.events.lock().unwrap().clear();
    k.core.clean_safe(vec!["npm-cache".into()]).unwrap();
    steps(&k);
    let id = k.propose(MODULES).added[0].id.clone();
    k.core.approve(&[app::ApprovalInput { item_id: id, permanent: false }]).unwrap();
    steps(&k);
    k.core.free_waiting_space().unwrap();
    steps(&k);
    assert!(k.core.approve(&[app::ApprovalInput { item_id: "nope".into(), permanent: false }]).is_err());
    let left: Vec<_> = k.events.lock().unwrap().drain(..).filter(|e| matches!(e, AppEvent::CleanupProgress { progress: Some(_) })).collect();
    assert!(left.is_empty(), "a refused run never looks busy: {left:?}");
}

#[test]
fn events_match_the_interface() {
    let j = |e: AppEvent| serde_json::to_value(e).unwrap();
    assert_eq!(j(AppEvent::CartChanged), serde_json::json!({"type":"cart_changed"}));
    assert_eq!(j(AppEvent::ScanStarted { root: "C:\\".into(), method: app::Method::FolderWalk }), serde_json::json!({"type":"scan_started","root":"C:\\","method":"folder_walk"}));
    let p = CleanupProgress { done: 1, total: 2, freed: 3, expected: 4, active: vec!["C:\\a".into()] };
    assert_eq!(j(AppEvent::CleanupProgress { progress: Some(p) }), serde_json::json!({"type":"cleanup_progress","progress":{"done":1,"total":2,"freed":3,"expected":4,"active":["C:\\a"]}}));
    assert_eq!(j(AppEvent::ClaudeActive { what: None }), serde_json::json!({"type":"claude_active","what":null}));
}
