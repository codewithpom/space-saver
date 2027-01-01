use contracts::*;
use std::{fs, path::Path, sync::atomic::{AtomicBool, Ordering}};

fn run(root: &Path) -> Vec<ScanEvent> {
    let mut out = vec![];
    scanner::scan(root, &AtomicBool::new(false), &mut |e| out.push(e));
    out
}
fn rows(events: &[ScanEvent]) -> Vec<(String, WireEntry)> {
    events.iter().filter_map(|e| if let ScanEvent::Batch(b) = e { Some(b) } else { None })
        .flat_map(|b| b.entries.iter().map(|e| (b.name(e).unwrap().to_string(), *e))).collect()
}
fn tree() -> tempfile::TempDir {
    let t = tempfile::tempdir().unwrap();
    fs::create_dir_all(t.path().join("a/b")).unwrap();
    fs::write(t.path().join("a/one.bin"), vec![1u8; 10_000]).unwrap();
    fs::write(t.path().join("a/b/два 文件.bin"), vec![1u8; 70_000]).unwrap();
    t
}

#[test]
fn starts_sends_parents_first_and_finishes_last() {
    let t = tree();
    let ev = run(t.path());
    let Some(ScanEvent::Started { method, .. }) = ev.first() else { panic!("no start: {:?}", ev.first()) };
    let Some(ScanEvent::Finished { files, errors, at }) = ev.last() else { panic!("no finish: {:?}", ev.last()) };
    assert_eq!(*files, 2);
    // With admin rights the file table is read, and its damaged records are counted for the whole drive.
    if *method == ScanMethod::FolderWalk {
        assert_eq!(*errors, 0);
    }
    assert!(*at > 1_700_000_000);
    let mut seen = std::collections::HashSet::new();
    for (_, e) in rows(&ev) {
        assert!(e.id == 0 || seen.contains(&e.parent), "child before parent");
        assert!(seen.insert(e.id), "duplicate id");
    }
}

#[test]
fn reports_names_sizes_and_times() {
    let t = tree();
    let r = rows(&run(t.path()));
    let f = &r.iter().find(|(n, _)| n == "два 文件.bin").expect("unicode name").1;
    assert_eq!(f.logical, 70_000);
    assert!(f.allocated >= 70_000 && f.allocated % 512 == 0);
    assert!(f.modified > 1_700_000_000);
    let b = &r.iter().find(|(n, _)| n == "b").unwrap().1;
    assert_ne!(b.flags & flags::DIR, 0);
}

#[test]
fn junctions_are_listed_but_never_followed() {
    let t = tree();
    let link = t.path().join("loop");
    let ok = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&link).arg(t.path()).output().unwrap();
    assert!(ok.status.success());
    let r = rows(&run(t.path()));
    assert_eq!(r.iter().filter(|(n, _)| n == "one.bin").count(), 1);
    let l = &r.iter().find(|(n, _)| n == "loop").unwrap().1;
    assert_ne!(l.flags & flags::LINK, 0);
}

#[test]
fn missing_root_fails_clearly() {
    let ev = run(Path::new(r"C:\definitely-not-here-7261"));
    assert!(matches!(ev.last(), Some(ScanEvent::Failed { message }) if !message.is_empty()));
}

#[test]
fn cancel_stops_without_claiming_to_finish() {
    let t = tree();
    let cancel = AtomicBool::new(false);
    cancel.store(true, Ordering::Relaxed);
    let mut out = vec![];
    scanner::scan(t.path(), &cancel, &mut |e| out.push(e));
    assert!(matches!(out.last(), Some(ScanEvent::Failed { message }) if message.to_lowercase().contains("cancel")));
}

#[test]
fn list_folder_returns_direct_contents_only() {
    let t = tree();
    let b = scanner::list_folder(&t.path().join("a")).unwrap();
    let mut names: Vec<_> = b.entries.iter().map(|e| b.name(e).unwrap()).collect();
    names.sort();
    assert_eq!(names, ["b", "one.bin"]);
    assert!(b.entries.iter().all(|e| e.parent == 0 && e.id != 0));
}
