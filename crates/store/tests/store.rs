use contracts::{fake::*, *};
use store::Store;

fn f(path: &str, allocated: u64) -> FolderTotal { FolderTotal { path: path.into(), allocated } }
fn entry(id: &str, at: Timestamp, status: OutcomeStatus) -> HistoryEntry {
    HistoryEntry { id: id.into(), at, path: r"C:\x".into(), allocated: 1, asked_by: Actor::Claude, method: RemovalMethod::RecycleBin, status, note: Some("n".into()), recipe_id: None }
}

#[test]
fn keeps_one_snapshot_per_drive_per_day() {
    let s = Store::in_memory().unwrap();
    let day = NOW - NOW.rem_euclid(DAY);
    assert!(s.save_snapshot("C:", day + 10, 100, &[f(r"C:\", 100)]).unwrap().is_some());
    assert!(s.save_snapshot("c:", day + 900, 200, &[f(r"C:\", 200)]).unwrap().is_none());
    assert!(s.save_snapshot("D:", day + 900, 5, &[]).unwrap().is_some());
    assert!(s.save_snapshot("C:", day + DAY, 300, &[f(r"C:\", 300)]).unwrap().is_some());
    let l = s.snapshots("C:").unwrap();
    assert_eq!(l.iter().map(|x| x.used).collect::<Vec<_>>(), [300, 100], "newest first");
}

#[test]
fn growth_points_at_the_folder_responsible() {
    let s = Store::in_memory().unwrap();
    let a = s.save_snapshot("C:", NOW - 5 * DAY, 1000, &[f(r"C:\", 1000), f(r"C:\Users", 900), f(r"C:\Users\dev", 800), f(r"C:\Users\dev\vm", 100), f(r"C:\Games", 90), f(r"C:\Gone", 50)]).unwrap().unwrap();
    let b = s.save_snapshot("C:", NOW, 4000, &[f(r"C:\", 4000), f(r"C:\Users", 3800), f(r"C:\Users\dev", 3700), f(r"C:\Users\dev\vm", 3000), f(r"C:\Games", 91), f(r"C:\New", 70)]).unwrap().unwrap();
    let r = s.compare(a.id, b.id, 10).unwrap();
    assert_eq!((r.from.id, r.to.id), (a.id, b.id));
    let p: Vec<_> = r.rows.iter().map(|g| (g.path.as_str(), g.delta())).collect();
    // A parent is left out when one listed child explains at least 90% of its growth.
    assert_eq!(p, [(r"C:\Users\dev\vm", 2900), (r"C:\New", 70), (r"C:\Games", 1)]);
    assert_eq!(s.compare(a.id, b.id, 1).unwrap().rows.len(), 1);
    assert!(matches!(s.compare(a.id, 999, 1), Err(AppError::NotFound(_))));
}

#[test]
fn a_parent_stays_when_growth_is_spread_out() {
    let s = Store::in_memory().unwrap();
    let a = s.save_snapshot("C:", NOW - DAY, 0, &[f(r"C:\p", 0), f(r"C:\p\a", 0), f(r"C:\p\b", 0), f(r"C:\pa", 0)]).unwrap().unwrap();
    let b = s.save_snapshot("C:", NOW, 0, &[f(r"C:\p", 100), f(r"C:\p\a", 50), f(r"C:\p\b", 50), f(r"C:\pa", 99)]).unwrap().unwrap();
    let p: Vec<_> = s.compare(a.id, b.id, 10).unwrap().rows.into_iter().map(|g| g.path).collect();
    assert_eq!(p, [r"C:\p", r"C:\pa", r"C:\p\a", r"C:\p\b"]);
}

#[test]
fn picks_snapshots_for_a_period() {
    let s = Store::in_memory().unwrap();
    assert!(matches!(s.pick_since("C:", 7, NOW), Err(AppError::NotFound(_))));
    for d in [20, 9, 3, 0] { s.save_snapshot("C:", NOW - d * DAY, d as u64, &[]).unwrap(); }
    let (a, b) = s.pick_since("C:", 7, NOW).unwrap();
    assert_eq!((a.used, b.used), (9, 0), "newest one at least 7 days old, to the latest");
    assert_eq!(s.pick_since("C:", 90, NOW).unwrap().0.used, 20, "oldest when none is old enough");
    let one = Store::in_memory().unwrap();
    one.save_snapshot("C:", NOW, 1, &[]).unwrap();
    assert!(matches!(one.pick_since("C:", 7, NOW), Err(AppError::NotFound(_))), "one snapshot can't be compared");
}

#[test]
fn history_replaces_by_id_and_finds_interrupted_work() {
    let s = Store::in_memory().unwrap();
    s.record(&entry("a", 1, OutcomeStatus::Started)).unwrap();
    s.record(&entry("b", 2, OutcomeStatus::Started)).unwrap();
    s.record(&entry("a", 1, OutcomeStatus::Removed)).unwrap();
    assert_eq!(s.history(10).unwrap(), [entry("b", 2, OutcomeStatus::Started), entry("a", 1, OutcomeStatus::Removed)]);
    assert_eq!(s.history(1).unwrap().len(), 1);
    assert_eq!(s.unfinished().unwrap(), [entry("b", 2, OutcomeStatus::Started)]);
}

#[test]
fn settings_and_data_survive_reopening() {
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("new folder/data.db");
    {
        let s = Store::open(&p).unwrap();
        s.set_setting("hidden", &vec![r"C:\secret"]).unwrap();
        s.set_setting("hidden", &vec![r"C:\other"]).unwrap();
        s.record(&entry("a", 1, OutcomeStatus::Removed)).unwrap();
    }
    let s = Store::open(&p).unwrap();
    assert_eq!(s.setting::<Vec<String>>("hidden").unwrap(), Some(vec![r"C:\other".to_string()]));
    assert_eq!(s.setting::<bool>("missing").unwrap(), None);
    assert_eq!(s.history(5).unwrap().len(), 1);
}

#[test]
fn text_is_never_treated_as_sql() {
    let s = Store::in_memory().unwrap();
    let e = HistoryEntry { path: r"C:\'; DROP TABLE history; --".into(), ..entry("'; --", 1, OutcomeStatus::Removed) };
    s.record(&e).unwrap();
    assert_eq!(s.history(5).unwrap(), [e]);
}

#[test]
fn works_from_several_threads() {
    let s = std::sync::Arc::new(Store::in_memory().unwrap());
    let h: Vec<_> = (0..8).map(|n| { let s = s.clone(); std::thread::spawn(move || s.record(&entry(&n.to_string(), n, OutcomeStatus::Removed)).unwrap()) }).collect();
    h.into_iter().for_each(|h| h.join().unwrap());
    assert_eq!(s.history(20).unwrap().len(), 8);
}
