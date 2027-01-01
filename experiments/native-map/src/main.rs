//! Throwaway experiment: what does a native window with our map cost?
//! Flags: --bench, --no-scan, --move, --shot <file.png>.
//! Pick the renderer with SLINT_BACKEND=winit-software or winit-femtovg.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod map;
mod png;
mod system;

use contracts::*;
use index::{DiskIndex, IndexOptions};
use slint::winit_030::{EventResult, WinitWindowAccessor, winit};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

slint::include_modules!();

const DRIVE: &str = "D:\\";

#[derive(Default)]
struct State {
    index: Option<DiskIndex>,
    /// Folders from the drive to the one shown.
    open: Vec<String>,
    tiles: Vec<Tile>,
    /// Logical size of the map area.
    size: (f32, f32),
}

#[derive(Default)]
struct Scanned {
    index: Option<DiskIndex>,
    items: u64,
    took: Duration,
}

fn bytes(n: u64) -> String {
    match n {
        n if n >= 1 << 30 => format!("{:.1} GB", n as f64 / f64::from(1 << 30)),
        n if n >= 1 << 20 => format!("{:.0} MB", n as f64 / f64::from(1 << 20)),
        n => format!("{:.0} KB", n as f64 / 1024.0),
    }
}

fn now() -> Timestamp {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// A made-up drive of about 4,000 files, so the window's own cost can be seen.
fn generated() -> AppResult<(DiskIndex, u64)> {
    let mut index = DiskIndex::new(IndexOptions::default());
    index.apply(&ScanEvent::Started { root: DRIVE.into(), method: ScanMethod::FolderWalk })?;
    let mut batch = ScanBatch::default();
    let entry = |id, parent, flags, size| WireEntry { id, parent, name_off: 0, name_len: 0, flags, logical: size, allocated: size, modified: 0 };
    batch.push(DRIVE, entry(0, 0, flags::DIR, 0));
    let kinds = ["mp4", "rs", "zip", "pdf", "dll", "dat"];
    let mut id = 0u32;
    let mut random = 12_345u64;
    let mut size = move |scale: u64| {
        random = random.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        ((random >> 33) % 1000 + 1).pow(2) * scale
    };
    for folder in 0..12u32 {
        id += 1;
        let parent = id;
        batch.push(&format!("folder {folder}"), entry(parent, 0, flags::DIR, 0));
        for inner in 0..8u32 {
            id += 1;
            let child = id;
            batch.push(&format!("inner {inner}"), entry(child, parent, flags::DIR, 0));
            for file in 0..40u32 {
                id += 1;
                let name = format!("file {file}.{}", kinds[(file + inner + folder) as usize % kinds.len()]);
                batch.push(&name, entry(id, child, 0, size(u64::from(13 - folder) * 20)));
            }
        }
    }
    index.apply(&ScanEvent::Batch(batch))?;
    index.apply(&ScanEvent::Finished { files: u64::from(id), errors: 0, at: now() })?;
    Ok((index, u64::from(id)))
}

fn scan() -> Scanned {
    let started = Instant::now();
    let mut index = DiskIndex::new(IndexOptions::default());
    let (mut items, mut failed) = (0, false);
    scanner::scan(std::path::Path::new(DRIVE), &std::sync::atomic::AtomicBool::new(false), &mut |event| {
        if let ScanEvent::Batch(batch) = &event {
            items += batch.entries.len() as u64;
        }
        if let Err(e) = index.apply(&event) {
            eprintln!("scan: {e}");
            failed = true;
        }
    });
    Scanned { index: (!failed && index.is_ready()).then_some(index), items, took: started.elapsed() }
}

/// Lays out and draws the open folder.
fn show(window: &MainWindow, state: &mut State) {
    let (width, height) = state.size;
    let scale = window.window().scale_factor();
    let (Some(index), Some(folder)) = (&state.index, state.open.last()) else { return };
    let (w, h) = ((width * scale).round(), (height * scale).round());
    if w < 1.0 || h < 1.0 {
        return;
    }
    state.tiles = index.treemap(folder, w, h, now()).unwrap_or_default();
    window.set_map(Image::from_rgba8_premultiplied(map::draw(&state.tiles, w as u32, h as u32, scale)));

    let labels: Vec<Label> = state
        .tiles
        .iter()
        .filter_map(|t| {
            let (w, h) = (t.w / scale, t.h / scale);
            let header = t.expanded && t.depth <= 3 && w >= 90.0 && h >= 60.0;
            let leaf = !t.expanded && w >= 70.0 && h >= 24.0;
            (t.depth > 0 && (header || leaf)).then(|| Label {
                x: t.x / scale,
                y: t.y / scale,
                w,
                h: if header { 20.0 } else { h },
                name: t.name.as_str().into(),
                size: if leaf && h >= 40.0 { bytes(t.allocated).into() } else { SharedString::new() },
            })
        })
        .collect();
    window.set_labels(ModelRc::new(VecModel::from(labels)));
    window.set_hover_w(0.0);
    window.set_status(format!("{folder}   ·   click a folder to open it, right-click to go back").into());
}

/// The tile under a point of the map area: a direct child of the shown folder.
fn child_at(state: &State, x: f32, y: f32, scale: f32) -> Option<&Tile> {
    let (x, y) = (x * scale, y * scale);
    state.tiles.iter().find(|t| t.depth == 1 && x >= t.x && x < t.x + t.w && y >= t.y && y < t.y + t.h)
}

struct Args {
    bench: bool,
    no_scan: bool,
    move_test: bool,
    shot: Option<String>,
}

fn args() -> Args {
    let all: Vec<String> = std::env::args().skip(1).collect();
    Args {
        bench: all.iter().any(|a| a == "--bench"),
        no_scan: all.iter().any(|a| a == "--no-scan"),
        move_test: all.iter().any(|a| a == "--move"),
        shot: all.iter().position(|a| a == "--shot").and_then(|i| all.get(i + 1).cloned()),
    }
}

/// Figures go to the file named in BENCH_OUT, as a windowed program has no console.
fn report(line: &str) {
    println!("{line}");
    if let Ok(path) = std::env::var("BENCH_OUT") {
        use std::io::Write;
        match std::fs::OpenOptions::new().create(true).append(true).open(path) {
            Ok(mut file) => {
                let _ = writeln!(file, "{line}");
            }
            Err(e) => eprintln!("can't write the figures: {e}"),
        }
    }
}

fn save_shot(window: &MainWindow, path: &str) {
    match window.window().take_snapshot() {
        Ok(picture) => {
            if let Err(e) = png::write(path, picture.width(), picture.height(), picture.as_bytes()) {
                eprintln!("can't save the screenshot: {e}");
            }
        }
        Err(e) => eprintln!("can't take the screenshot: {e}"),
    }
}

/// Runs once the first map is on screen.
fn after_first_map(window: slint::Weak<MainWindow>, args: Rc<Args>, handle: Rc<Cell<isize>>) {
    report(&format!("first map      {} ms after process start", system::since_start().as_millis()));
    if args.move_test {
        let hwnd = handle.get();
        slint::Timer::single_shot(Duration::from_secs(3), move || {
            std::thread::spawn(move || {
                let cpu = system::cpu_time();
                let mut moves = system::move_window(hwnd, Duration::from_secs(5));
                let used = system::cpu_time().saturating_sub(cpu);
                moves.sort();
                let middle = moves.get(moves.len() / 2).copied().unwrap_or_default();
                let worst = moves.last().copied().unwrap_or_default();
                report(&format!(
                    "moving         {} moves, median {:.2} ms, worst {:.2} ms, CPU {:.1}% of a core",
                    moves.len(),
                    middle.as_secs_f64() * 1000.0,
                    worst.as_secs_f64() * 1000.0,
                    used.as_secs_f64() / 5.0 * 100.0
                ));
                let _ = slint::quit_event_loop();
            });
        });
        return;
    }
    if args.bench {
        let cpu = Rc::new(Cell::new(Duration::ZERO));
        let at_ten = cpu.clone();
        slint::Timer::single_shot(Duration::from_secs(10), move || at_ten.set(system::cpu_time()));
        slint::Timer::single_shot(Duration::from_secs(20), move || {
            let used = system::cpu_time().saturating_sub(cpu.get());
            let memory = system::memory();
            let mb = |n: usize| n as f64 / f64::from(1 << 20);
            report(&format!("private WS     {:.1} MB", mb(memory.private_working_set)));
            report(&format!("working set    {:.1} MB", mb(memory.working_set)));
            report(&format!("peak WS        {:.1} MB", mb(memory.peak_working_set)));
            report(&format!("private commit {:.1} MB", mb(memory.commit)));
            report(&format!("CPU last 10 s  {:.2}% of a core", used.as_secs_f64() * 10.0));
            if let (Some(window), Some(path)) = (window.upgrade(), &args.shot) {
                save_shot(&window, path);
            }
            let _ = slint::quit_event_loop();
        });
    } else if let Some(path) = args.shot.clone() {
        slint::Timer::single_shot(Duration::from_secs(1), move || {
            if let Some(window) = window.upgrade() {
                save_shot(&window, &path);
            }
            let _ = slint::quit_event_loop();
        });
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Rc::new(args());
    let window = MainWindow::new()?;
    let state = Rc::new(RefCell::new(State { open: vec![DRIVE.to_string()], ..State::default() }));

    window.set_drive("D:".into());
    if let Some((free, total)) = system::drive_space(DRIVE) {
        window.set_free(format!("{} free of {}", bytes(free), bytes(total)).into());
    }
    window.set_status("Scanning…".into());
    let row = |title: &str, note: &str, size: &str, tint: u32| Row {
        title: title.into(),
        note: note.into(),
        size: size.into(),
        tint: slint::Color::from_argb_encoded(tint),
    };
    window.set_rows(ModelRc::new(VecModel::from(vec![
        row("node_modules", "14 folders, untouched 3 months", "2.4 GB", 0xff16a374),
        row("Rust target", "6 folders, rebuilt by cargo", "1.9 GB", 0xffea4886),
        row("Temporary files", "Safe to clean", "1.1 GB", 0xff7874aa),
        row("Python environments", "3 folders", "0.8 GB", 0xff3f70e8),
        row("Package caches", "Downloaded again when needed", "0.5 GB", 0xff8f5cf0),
        row("Recycle Bin", "Waiting to be emptied", "0.2 GB", 0xff0e9abe),
    ])));

    // Redraws the map when both it and a size are there, and notes that it did.
    let waiting = Rc::new(Cell::new(false));
    let refresh = {
        let (weak, state) = (window.as_weak(), state.clone());
        let waiting = waiting.clone();
        let mapped = Cell::new(false);
        Rc::new(move || {
            let Some(window) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            show(&window, &mut state);
            if !state.tiles.is_empty() && !mapped.replace(true) {
                report(&format!("tiles          {}", state.tiles.len()));
                waiting.set(true);
                window.window().request_redraw();
            }
        })
    };

    let handle = Rc::new(Cell::new(0isize));
    {
        let (weak, args, handle) = (window.as_weak(), args.clone(), handle.clone());
        window.window().on_winit_window_event(move |slint_window, event| {
            if matches!(event, winit::event::WindowEvent::RedrawRequested) && waiting.replace(false) {
                slint_window.with_winit_window(|w: &winit::window::Window| {
                    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
                    if let Ok(RawWindowHandle::Win32(h)) = w.window_handle().map(|h| h.as_raw()) {
                        handle.set(h.hwnd.get());
                    }
                });
                // The frame is drawn before the event loop gets to this timer.
                let (weak, args, handle) = (weak.clone(), args.clone(), handle.clone());
                slint::Timer::single_shot(Duration::ZERO, move || after_first_map(weak, args, handle));
            }
            EventResult::Propagate
        });
    }

    let scanned: Arc<Mutex<Scanned>> = Arc::default();
    {
        let (state, refresh) = (state.clone(), refresh.clone());
        window.on_map_sized(move |w, h| {
            state.borrow_mut().size = (w, h);
            let refresh = refresh.clone();
            // Lay out once per resize step, after the window has settled.
            slint::Timer::single_shot(Duration::ZERO, move || refresh());
        });
    }
    {
        let (state, refresh, weak) = (state.clone(), refresh.clone(), window.as_weak());
        window.on_map_clicked(move |x, y| {
            let Some(window) = weak.upgrade() else { return };
            let scale = window.window().scale_factor();
            let folder = child_at(&state.borrow(), x, y, scale).filter(|t| t.is_dir).map(|t| t.path.clone());
            if let Some(folder) = folder {
                state.borrow_mut().open.push(folder);
                refresh();
            }
        });
    }
    {
        let (state, refresh) = (state.clone(), refresh.clone());
        window.on_map_back(move || {
            let went = {
                let mut state = state.borrow_mut();
                state.open.len() > 1 && state.open.pop().is_some()
            };
            if went {
                refresh();
            }
        });
    }
    {
        let (state, weak) = (state.clone(), window.as_weak());
        window.on_map_hover(move |x, y| {
            let Some(window) = weak.upgrade() else { return };
            let scale = window.window().scale_factor();
            let state = state.borrow();
            match child_at(&state, x, y, scale) {
                Some(t) => {
                    window.set_hover_x(t.x / scale);
                    window.set_hover_y(t.y / scale);
                    window.set_hover_w(t.w / scale);
                    window.set_hover_h(t.h / scale);
                    window.set_status(format!("{}   ·   {}", t.path, bytes(t.allocated)).into());
                }
                None => window.set_hover_w(0.0),
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_minimize_window(move || {
            if let Some(w) = weak.upgrade() {
                w.window().set_minimized(true);
            }
        });
        let weak = window.as_weak();
        window.on_maximize_window(move || {
            if let Some(w) = weak.upgrade() {
                w.window().set_maximized(!w.window().is_maximized());
            }
        });
        window.on_close_window(|| {
            let _ = slint::quit_event_loop();
        });
    }

    // The index is built on a thread and handed over through `scanned`.
    let arrived = {
        let (scanned, state, refresh, weak) = (scanned.clone(), state.clone(), refresh.clone(), window.as_weak());
        Rc::new(move || {
            let Ok(mut done) = scanned.lock() else { return };
            let Some(index) = done.index.take() else {
                if let Some(window) = weak.upgrade() {
                    window.set_status("The scan failed.".into());
                }
                return;
            };
            report(&format!("scan           {} items in {} ms", done.items, done.took.as_millis()));
            state.borrow_mut().index = Some(index);
            refresh();
        })
    };
    // `arrived` is not Send, so the thread only raises a flag that a timer polls.
    let finished = Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let (scanned, finished, no_scan) = (scanned.clone(), finished.clone(), args.no_scan);
        std::thread::spawn(move || {
            let result = if no_scan {
                match generated() {
                    Ok((index, items)) => Scanned { index: Some(index), items, took: Duration::ZERO },
                    Err(e) => {
                        eprintln!("can't make the map: {e}");
                        Scanned::default()
                    }
                }
            } else {
                scan()
            };
            if let Ok(mut slot) = scanned.lock() {
                *slot = result;
            }
            finished.store(true, std::sync::atomic::Ordering::Release);
        });
    }
    let poll = Rc::new(slint::Timer::default());
    {
        let stop = Rc::downgrade(&poll);
        poll.start(slint::TimerMode::Repeated, Duration::from_millis(30), move || {
            if finished.load(std::sync::atomic::Ordering::Acquire) {
                if let Some(timer) = stop.upgrade() {
                    timer.stop();
                }
                arrived();
            }
        });
    }

    let renderer = std::env::var("SLINT_BACKEND").unwrap_or_else(|_| "default".into());
    report(&format!("renderer       {renderer}{}", if args.no_scan { " (generated map)" } else { "" }));
    window.run()?;
    Ok(())
}
