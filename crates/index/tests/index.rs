use contracts::{fake::*, *};
use index::{DiskIndex, IndexOptions};

fn full() -> DiskIndex {
    load(IndexOptions::default())
}
fn load(o: IndexOptions) -> DiskIndex {
    let mut i = DiskIndex::new(o);
    for e in fake_scan() {
        i.apply(&e).unwrap();
    }
    i
}
fn paths(p: &Page) -> Vec<&str> {
    p.rows.iter().map(|r| r.path.as_str()).collect()
}
fn under(p: &str) -> ItemQuery {
    ItemQuery { under: Some(p.into()), ..Default::default() }
}

#[test]
fn before_a_scan_says_so() {
    let i = DiskIndex::new(IndexOptions::default());
    assert_eq!(i.query(&ItemQuery::default(), NOW), Err(AppError::NotScanned));
    assert!(!i.is_ready());
}

#[test]
fn folder_sizes_include_everything_inside() {
    let i = full();
    assert!(i.is_ready());
    assert_eq!(i.item(r"C:\Users\dev").unwrap().allocated, 1300 * MB + 1);
    assert_eq!(i.item(r"C:\").unwrap().allocated, 1550 * MB + 1);
}

#[test]
fn lookup_ignores_case_and_trailing_slash_and_uses_stored_spelling() {
    let i = full();
    for p in [r"c:\users\DEV", r"C:\Users\dev\", "C:/Users/dev"] {
        assert_eq!(i.item(p).unwrap().path, r"C:\Users\dev", "{p}");
    }
    assert!(matches!(i.item(r"C:\nope"), Err(AppError::NotFound(_))));
}

#[test]
fn a_folder_is_as_recent_as_its_newest_file() {
    let i = full();
    assert_eq!(i.item(r"C:\Users\dev\old-app").unwrap().last_changed, Some(NOW - 400 * DAY));
    assert_eq!(i.item(r"C:\Users\dev").unwrap().last_changed, Some(NOW - 2 * DAY));
}

#[test]
fn flags_are_reported() {
    let i = full();
    assert!(i.item(r"C:\Users\dev\link-to-d").unwrap().is_link);
    let cloud = i.item(r"C:\Users\dev\cloud.zip").unwrap();
    assert!(cloud.is_cloud_only && cloud.allocated == 0 && cloud.logical == 700 * MB);
    assert!(i.item(r"C:\Windows\system.dll").unwrap().is_hard_linked);
}

#[test]
fn queries_filter_and_sort() {
    let i = full();
    let p = i.query(&ItemQuery { kind: ItemKind::File, limit: 2, ..under(r"C:\Users\dev") }, NOW).unwrap();
    assert_eq!(paths(&p), [r"C:\Users\dev\video.mp4", r"C:\Users\dev\old-app\node_modules\react.js"]);
    assert_eq!(p.total_matches, 5);
    assert_eq!(p.scanned_at, Some(NOW));
    let p = i.query(&ItemQuery { extension: Some("JS".into()), min_allocated: 200 * MB, ..Default::default() }, NOW).unwrap();
    assert_eq!(paths(&p), [r"C:\Users\dev\old-app\node_modules\react.js"]);
    let p = i.query(&ItemQuery { name_contains: Some("NODE_".into()), ..Default::default() }, NOW).unwrap();
    assert_eq!(paths(&p), [r"C:\Users\dev\old-app\node_modules"]);
    let p = i.query(&ItemQuery { unchanged_for_days: Some(365), kind: ItemKind::Folder, ..under(r"C:\Users") }, NOW).unwrap();
    assert_eq!(paths(&p), [r"C:\Users\dev\old-app", r"C:\Users\dev\old-app\node_modules"]);
}

#[test]
fn under_does_not_match_a_similar_name() {
    let i = full();
    assert!(matches!(i.query(&under(r"C:\Users\de"), NOW), Err(AppError::NotFound(_))));
}

#[test]
fn paging_covers_everything_once() {
    let i = full();
    let mut q = ItemQuery { limit: 4, ..Default::default() };
    let mut all = vec![];
    loop {
        let p = i.query(&q, NOW).unwrap();
        assert!(p.rows.len() <= 4);
        all.extend(p.rows.into_iter().map(|r| r.path));
        match p.next_cursor { Some(c) => q.cursor = Some(c), None => break }
    }
    assert_eq!(all.len(), 14, "everything except the root");
    let unique: std::collections::HashSet<_> = all.iter().collect();
    assert_eq!(unique.len(), all.len());
    q.cursor = Some("garbage".into());
    assert!(matches!(i.query(&q, NOW), Err(AppError::Invalid(_))));
}

#[test]
fn hidden_folders_count_in_totals_but_are_never_named() {
    let i = load(IndexOptions { hidden: vec![r"c:\users\OTHER".into()] });
    assert_eq!(i.item(r"C:\Users").unwrap().allocated, 1350 * MB + 1);
    assert!(matches!(i.item(r"C:\Users\other"), Err(AppError::NotFound(_))));
    assert!(matches!(i.item(r"C:\Users\other\secret-plan.docx"), Err(AppError::NotFound(_))));
    assert!(matches!(i.query(&under(r"C:\Users\other"), NOW), Err(AppError::NotFound(_))));
    let text = format!("{:?}{:?}{:?}{:?}",
        i.query(&ItemQuery { limit: 500, ..Default::default() }, NOW), i.treemap(r"C:\", 1000.0, 800.0, NOW), i.folder_totals(0), i.view_children(r"C:\Users"));
    assert!(!text.contains("other") && !text.contains("secret"));
}

#[test]
fn treemap_fits_orders_and_colors() {
    let i = full();
    let t = i.treemap(r"C:\", 1000.0, 800.0, NOW).unwrap();
    for x in &t {
        assert!(x.x >= -0.01 && x.y >= -0.01 && x.x + x.w <= 1000.1 && x.y + x.h <= 800.1, "{x:?}");
    }
    let at = |p: &str| t.iter().position(|x| x.path == p).unwrap_or_else(|| panic!("no tile for {p}"));
    assert!(at(r"C:\Users") < at(r"C:\Users\dev") && at(r"C:\Users\dev") < at(r"C:\Users\dev\video.mp4"), "parents first");
    assert_eq!(t[at(r"C:\Users\dev\old-app\node_modules")].age, AgeBucket::Year);
    assert_eq!(t[at(r"C:\Users\dev\video.mp4")].age, AgeBucket::Recent);
    let area = |p: &str| { let x = &t[at(p)]; x.w * x.h };
    assert!(area(r"C:\Users\dev\video.mp4") > area(r"C:\Users\dev\old-app\node_modules\react.js"));
    assert!(i.treemap(r"C:\", 0.0, 0.0, NOW).unwrap().is_empty());
}

#[test]
fn big_open_folders_leave_room_for_their_name() {
    let i = full();
    let t = i.treemap(r"C:\", 1000.0, 800.0, NOW).unwrap();
    let mut named = 0;
    for folder in t.iter().filter(|x| x.expanded && x.depth >= 1) {
        let inside = format!("{}\\", folder.path);
        let top = t.iter().filter(|x| x.path.starts_with(&inside)).map(|x| x.y).fold(f32::INFINITY, f32::min);
        let room = top - folder.y;
        if folder.depth <= 3 && folder.w >= 90.0 && folder.h >= 60.0 {
            assert!((17.0..=24.0).contains(&room), "{}: {room}", folder.path);
            named += 1;
        } else {
            assert!(room < 4.0, "{}: {room}", folder.path);
        }
    }
    assert!(named > 0);
    let root = &t[0];
    assert!(t[1].y - root.y < 4.0, "the top bar already names the root");
    for (n, a) in t.iter().enumerate() {
        for b in t[n + 1..].iter().filter(|b| b.depth == a.depth) {
            let apart = a.x + a.w <= b.x + 0.1 || b.x + b.w <= a.x + 0.1 || a.y + a.h <= b.y + 0.1 || b.y + b.h <= a.y + 0.1;
            assert!(apart, "{} overlaps {}", a.path, b.path);
        }
    }
}

#[test]
fn finds_outermost_named_folders_and_children() {
    let i = full();
    let f = i.view_folders_named(&["NODE_MODULES".into()]);
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].path, r"C:\Users\dev\old-app\node_modules");
    let mut names: Vec<_> = i.view_children(r"C:\Users\dev\old-app").into_iter().map(|r| r.path).collect();
    names.sort();
    assert_eq!(names, [r"C:\Users\dev\old-app\node_modules", r"C:\Users\dev\old-app\package.json"]);
}

#[test]
fn folder_totals_respect_the_minimum() {
    let t = full().folder_totals(1000 * MB);
    let mut p: Vec<_> = t.iter().map(|f| f.path.as_str()).collect();
    p.sort();
    assert_eq!(p, [r"C:\", r"C:\Users", r"C:\Users\dev"]);
}

#[test]
fn removing_updates_every_parent() {
    let mut i = full();
    i.remove(r"C:\Users\dev\old-app\node_modules").unwrap();
    assert!(matches!(i.item(r"C:\Users\dev\old-app\node_modules\react.js"), Err(AppError::NotFound(_))));
    assert_eq!(i.item(r"C:\").unwrap().allocated, 1150 * MB + 1);
}

#[test]
fn sync_folder_applies_changes_and_reports_new_folders() {
    let mut i = full();
    let e = |id, flags, allocated| WireEntry { id, parent: 0, name_off: 0, name_len: 0, flags, logical: allocated, allocated, modified: NOW };
    let mut b = ScanBatch::default();
    b.push("old-app", e(1, flags::DIR, 0));
    b.push("video.mp4", e(2, 0, 100 * MB)); // shrank
    b.push("fresh", e(3, flags::DIR, 0)); // new; link-to-d and cloud.zip are gone
    let new = i.sync_folder(r"C:\Users\dev", &b).unwrap();
    assert_eq!(new, [r"C:\Users\dev\fresh"]);
    assert_eq!(i.item(r"C:\Users\dev").unwrap().allocated, 500 * MB + 1, "old-app keeps its contents");
    assert!(i.item(r"C:\Users\dev\cloud.zip").is_err());

    let mut inside = ScanBatch::default();
    inside.push("fresh", WireEntry { id: 0, ..e(0, flags::DIR, 0) });
    inside.push("data.bin", e(1, 0, 7 * MB));
    let events = [
        ScanEvent::Started { root: r"C:\Users\dev\fresh".into(), method: ScanMethod::FolderWalk },
        ScanEvent::Batch(inside),
        ScanEvent::Finished { files: 1, errors: 0, at: NOW },
    ];
    i.attach_folder(r"C:\Users\dev\fresh", &events).unwrap();
    assert_eq!(i.item(r"C:\Users\dev\fresh\data.bin").unwrap().allocated, 7 * MB);
    assert_eq!(i.item(r"C:\Users\dev").unwrap().allocated, 507 * MB + 1);
}

#[test]
fn bad_batches_are_errors_not_panics() {
    let mut i = DiskIndex::new(IndexOptions::default());
    i.apply(&ScanEvent::Started { root: r"C:\".into(), method: ScanMethod::Mft }).unwrap();
    let bad = |id, parent, name_off, name_len| ScanEvent::Batch(ScanBatch { names: "x".into(), entries: vec![WireEntry {
        id, parent, name_off, name_len, flags: 0, logical: 0, allocated: 0, modified: 0 }] });
    assert!(i.apply(&bad(5, 4, 0, 1)).is_err(), "unknown parent");
    assert!(i.apply(&bad(0, 0, 50, 9)).is_err(), "name outside the buffer");
    assert!(i.apply(&bad(u32::MAX - 1, 0, 0, 1)).is_err(), "huge id must not allocate");
}

#[test]
fn a_million_files_stay_quick() {
    let mut i = DiskIndex::new(IndexOptions::default());
    i.apply(&ScanEvent::Started { root: r"C:\".into(), method: ScanMethod::Mft }).unwrap();
    let mut b = ScanBatch::default();
    let e = |id, parent, flags, allocated| WireEntry { id, parent, name_off: 0, name_len: 0, flags, logical: allocated, allocated, modified: NOW };
    b.push(r"C:\", e(0, 0, flags::DIR, 0));
    for f in 0..1000u32 { b.push(&format!("folder{f}"), e(f + 1, 0, flags::DIR, 0)); }
    i.apply(&ScanEvent::Batch(b)).unwrap();
    for c in 0..100u32 {
        let mut b = ScanBatch::default();
        for n in 0..10_000u32 { let k = c * 10_000 + n; b.push(&format!("file{k}.dat"), e(1001 + k, k % 1000 + 1, 0, 4096 * (k as u64 % 50 + 1))); }
        i.apply(&ScanEvent::Batch(b)).unwrap();
    }
    i.apply(&ScanEvent::Finished { files: 1_000_000, errors: 0, at: NOW }).unwrap();
    let limit = if cfg!(debug_assertions) { 1500 } else { 200 };
    let timed = |what: &str, f: &dyn Fn()| { let t = std::time::Instant::now(); f(); let ms = t.elapsed().as_millis(); assert!(ms < limit, "{what} took {ms} ms"); };
    timed("query", &|| { i.query(&ItemQuery { extension: Some("dat".into()), ..Default::default() }, NOW).unwrap(); });
    timed("lookup", &|| { i.item(r"C:\folder6\file6.dat").unwrap(); });
    timed("treemap", &|| { i.treemap(r"C:\", 1600.0, 900.0, NOW).unwrap(); });
}
