//! Runs the helper's server without admin rights, in this process, on temporary folders.
use contracts::*;
use scanner::helper::{Client, ServeOptions, serve};
use std::{fs, thread, time::{Duration, Instant}};

fn start() -> (String, thread::JoinHandle<std::io::Result<()>>) {
    let pipe = scanner::helper::new_pipe_name();
    let p = pipe.clone();
    let h = thread::spawn(move || serve(ServeOptions { pipe: p, client_sid: None, parent_pid: None }));
    (pipe, h)
}
const WAIT: Duration = Duration::from_secs(5);

#[test]
fn pipe_names_are_unpredictable() {
    let (a, b) = (scanner::helper::new_pipe_name(), scanner::helper::new_pipe_name());
    assert_ne!(a, b);
    assert!(a.len() >= 32);
}

#[test]
fn answers_ping_scans_and_stops() {
    let t = tempfile::tempdir().unwrap();
    fs::write(t.path().join("x.bin"), [0u8; 5000]).unwrap();
    let (pipe, server) = start();
    let mut c = Client::connect(&pipe, WAIT).unwrap();
    c.send(&HelperRequest::Ping).unwrap();
    assert!(matches!(c.next().unwrap(), HelperReply::Pong { .. }));
    c.send(&HelperRequest::Scan { root: t.path().to_string_lossy().into() }).unwrap();
    let mut saw_file = false;
    loop {
        match c.next().unwrap() {
            HelperReply::Event(ScanEvent::Batch(b)) => saw_file |= b.entries.iter().any(|e| b.name(e) == Some("x.bin")),
            HelperReply::Event(ScanEvent::Finished { .. }) => break,
            HelperReply::Event(ScanEvent::Failed { message }) => panic!("{message}"),
            _ => {}
        }
    }
    assert!(saw_file);
    c.send(&HelperRequest::Stop).unwrap();
    server.join().unwrap().unwrap();
}

#[test]
fn exits_when_the_app_disconnects() {
    let (pipe, server) = start();
    drop(Client::connect(&pipe, WAIT).unwrap());
    let begin = Instant::now();
    while !server.is_finished() {
        assert!(begin.elapsed() < WAIT, "helper kept running after the app closed");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn garbage_ends_the_connection_without_a_panic() {
    use std::io::Write;
    let (pipe, server) = start();
    let begin = Instant::now();
    let mut f = loop {
        match fs::OpenOptions::new().read(true).write(true).open(format!(r"\\.\pipe\{pipe}")) {
            Ok(f) => break f,
            Err(e) => { assert!(begin.elapsed() < WAIT, "{e}"); thread::sleep(Duration::from_millis(20)); }
        }
    };
    f.write_all(&[0xff; 64]).unwrap();
    drop(f);
    let _ = server.join().expect("no panic");
}

#[test]
fn connecting_to_nothing_times_out() {
    assert!(Client::connect("space-saver-nobody-here", Duration::from_millis(200)).is_err());
}

/// Needs an admin terminal: cargo test -p scanner -- --ignored
#[test]
#[ignore]
fn admin_scan_uses_mft_and_watch_reports_a_new_file() {
    let (pipe, _server) = start();
    let mut c = Client::connect(&pipe, WAIT).unwrap();
    c.send(&HelperRequest::Watch { drive: "C:".into() }).unwrap();
    thread::sleep(Duration::from_millis(500));
    let t = tempfile::tempdir().unwrap();
    let folder = fs::canonicalize(t.path()).unwrap().to_string_lossy().replace(r"\\?\", "").to_lowercase();
    fs::write(t.path().join("new.bin"), [1u8; 100]).unwrap();
    let begin = Instant::now();
    loop {
        assert!(begin.elapsed() < WAIT);
        if let HelperReply::Event(ScanEvent::FoldersChanged { paths }) = c.next().unwrap()
            && paths.iter().any(|p| p.to_lowercase() == folder)
        {
            break;
        }
    }
}
