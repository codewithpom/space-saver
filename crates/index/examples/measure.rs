//! Times the index on a generated 1.1 million file disk and prints peak memory use.
//! cargo run --release -p index --example measure
use contracts::{fake::NOW, *};
use index::{DiskIndex, IndexOptions};
use std::time::Instant;

/// `PROCESS_MEMORY_COUNTERS_EX`, declared here so the example needs no dependency.
#[repr(C)]
#[derive(Default)]
struct Counters {
    size: u32,
    page_faults: u32,
    peak_working_set: usize,
    working_set: usize,
    quotas: [usize; 4],
    pagefile: usize,
    peak_pagefile: usize,
    private: usize,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> isize;
    fn K32GetProcessMemoryInfo(process: isize, counters: *mut Counters, size: u32) -> i32;
}

fn memory() -> Counters {
    let mut c = Counters::default();
    let size = size_of::<Counters>() as u32;
    c.size = size;
    // SAFETY: the struct matches the layout Windows fills and `size` is its size.
    if unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, size) } == 0 {
        return Counters::default();
    }
    c
}

fn main() -> AppResult<()> {
    const FOLDERS: u32 = 200_000;
    const FILES: u32 = 1_100_000;
    let e = |id, parent, flags, allocated| WireEntry { id, parent, name_off: 0, name_len: 0, flags, logical: allocated, allocated, modified: NOW - (id as i64 % 700) * DAY };
    let start = Instant::now();
    let mut i = DiskIndex::new(IndexOptions::default());
    i.apply(&ScanEvent::Started { root: r"C:\".into(), method: ScanMethod::Mft })?;
    let mut b = ScanBatch::default();
    b.push(r"C:\", e(0, 0, flags::DIR, 0));
    for f in 1..=FOLDERS {
        b.push(&format!("folder-{f}"), e(f, (f - 1) / 8, flags::DIR, 0));
    }
    i.apply(&ScanEvent::Batch(b))?;
    for start in (0..FILES).step_by(4096) {
        let mut b = ScanBatch::default();
        for k in start..(start + 4096).min(FILES) {
            b.push(&format!("some-file-name-{k}.dat"), e(FOLDERS + 1 + k, k.wrapping_mul(2_654_435_761) % FOLDERS + 1, 0, 4096 * (k as u64 % 90 + 1)));
        }
        i.apply(&ScanEvent::Batch(b))?;
    }
    i.apply(&ScanEvent::Finished { files: FILES as u64, errors: 0, at: NOW })?;
    println!("build    {:?}", start.elapsed());
    let (m, items) = (memory(), (1 + FOLDERS + FILES) as usize);
    let mb = |bytes: usize| bytes / (1 << 20);
    println!("kept     {} MB private, {} MB working set", mb(m.private), mb(m.working_set));
    println!("peak     {} MB private, {} MB working set", mb(m.peak_pagefile), mb(m.peak_working_set));
    println!("per item {} bytes kept ({items} items)", m.private / items);
    let timed = |what: &str, f: &dyn Fn() -> AppResult<usize>| -> AppResult<()> {
        let t = Instant::now();
        let n = f()?;
        println!("{what:<8} {:?} ({n} rows)", t.elapsed());
        Ok(())
    };
    timed("largest", &|| Ok(i.query(&ItemQuery::default(), NOW)?.rows.len()))?;
    timed("search", &|| Ok(i.query(&ItemQuery { name_contains: Some("name-77".into()), ..Default::default() }, NOW)?.rows.len()))?;
    timed("treemap", &|| Ok(i.treemap(r"C:\", 1920.0, 1080.0, NOW)?.len()))?;
    timed("named", &|| Ok(i.view_folders_named(&["node_modules".into(), "target".into()]).len()))?;
    timed("totals", &|| Ok(i.folder_totals(1 << 20).len()))?;
    if std::env::args().any(|a| a == "--wait") {
        std::thread::sleep(std::time::Duration::from_secs(4));
    }
    Ok(())
}
