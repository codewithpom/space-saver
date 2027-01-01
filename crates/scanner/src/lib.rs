//! Read-only disk scanning: the vendored scanners, plus the admin helper that
//! streams scans and change notifications over a named pipe.

pub mod helper;
mod pipe;
mod watch;

use contracts::{AppError, AppResult, ScanBatch, ScanEvent, ScanMethod, WireEntry, flags};
use mathom_scanner::{GenericScanner, ScanEvent as Raw, ScanOptions, Scanner};
use mathom_scanner_ntfs::MftScanner;
use std::fs;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{ERROR_CANCELLED, GetLastError, NO_ERROR, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::{GetCompressedFileSizeW, GetDiskFreeSpaceW, INVALID_FILE_SIZE};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Threading::{GetProcessId, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{PCWSTR, w};

const CANCEL_POLL: Duration = Duration::from_millis(50);

/// Scans `root`, ending with exactly one `Finished` or `Failed` event.
pub fn scan(root: &Path, cancel: &AtomicBool, sink: &mut dyn FnMut(ScanEvent)) {
    let root = with_drive_root(root);
    let (scanner, method): (Box<dyn Scanner>, ScanMethod) = match MftScanner::probe(&root) {
        Some(mft) => (Box::new(mft), ScanMethod::Mft),
        None => (Box::new(GenericScanner), ScanMethod::FolderWalk),
    };
    sink(ScanEvent::Started { root: root.to_string_lossy().into_owned(), method });

    let cancelled = || ScanEvent::Failed { message: "Scan cancelled".into() };
    if cancel.load(Ordering::Relaxed) {
        sink(cancelled());
        return;
    }
    // Dropping the handle on any return cancels the backend.
    let handle = scanner.scan(ScanOptions::new(root));
    let mut root_error = None;
    let end = loop {
        if cancel.load(Ordering::Relaxed) {
            break cancelled();
        }
        match handle.events().recv_timeout(CANCEL_POLL) {
            Ok(Raw::Batch(batch)) => {
                let mut wire = ScanBatch::default();
                for e in &batch.entries {
                    wire.push(
                        batch.name_of(e),
                        WireEntry {
                            id: e.path_id,
                            parent: e.parent_id,
                            name_off: 0,
                            name_len: 0,
                            flags: e.flags.0,
                            logical: e.size,
                            allocated: e.allocated_size,
                            modified: e.mtime,
                        },
                    );
                }
                sink(ScanEvent::Batch(wire));
            }
            Ok(Raw::DirError { id: 0, message }) => root_error = Some(message),
            // Unreadable subfolders are counted in the final statistics.
            Ok(Raw::DirError { .. }) => {}
            Ok(Raw::Progress(p)) => sink(ScanEvent::Progress { files: p.files, bytes: p.bytes }),
            Ok(Raw::Done(stats)) => {
                break match root_error.take() {
                    Some(message) => ScanEvent::Failed { message },
                    None if stats.cancelled => cancelled(),
                    None => ScanEvent::Finished {
                        files: stats.files,
                        errors: stats.errors,
                        at: unix_seconds(SystemTime::now()),
                    },
                };
            }
            Err(e) if e.is_timeout() => {}
            Err(_) => {
                break ScanEvent::Failed { message: "Scan stopped unexpectedly".into() };
            }
        }
    };
    sink(end);
}

/// Direct contents of a folder. Ids start at 1 and every parent is 0.
pub fn list_folder(path: &Path) -> io::Result<ScanBatch> {
    let path = with_drive_root(path);
    let cluster = cluster_size(&path);
    let mut batch = ScanBatch::default();
    let mut id = 0;
    for item in fs::read_dir(&path)? {
        // Something that vanished or cannot be queried is left out.
        let Ok(item) = item else { continue };
        let Ok(meta) = item.metadata() else { continue };
        let attributes = meta.file_attributes();
        let mut bits = 0;
        let (mut logical, mut allocated) = (0, 0);
        if meta.file_type().is_symlink() {
            bits |= flags::LINK;
        } else if meta.is_dir() {
            bits |= flags::DIR;
        } else {
            logical = meta.len();
            if attributes & 0x200 != 0 {
                bits |= flags::SPARSE;
            }
            if attributes & 0x800 != 0 {
                bits |= flags::COMPRESSED;
            }
            // Offline, recall-on-open, recall-on-data-access.
            if attributes & (0x1000 | 0x4_0000 | 0x40_0000) != 0 {
                bits |= flags::CLOUD;
            }
            let rounded = match cluster {
                0 => logical,
                c => logical.div_ceil(c).saturating_mul(c),
            };
            allocated = if bits == 0 {
                rounded
            } else {
                size_on_disk(&item.path()).unwrap_or(rounded)
            };
        }
        if attributes & 0x4 != 0 {
            bits |= flags::SYSTEM;
        }
        id += 1;
        let name = item.file_name();
        batch.push(
            &name.to_string_lossy(),
            WireEntry {
                id,
                parent: 0,
                name_off: 0,
                name_len: 0,
                flags: bits,
                logical,
                allocated,
                modified: meta.modified().map(unix_seconds).unwrap_or(0),
            },
        );
    }
    Ok(batch)
}

/// Starts the helper as administrator (one UAC prompt) and connects to it.
pub fn launch_elevated(helper_exe: &Path, timeout: Duration) -> AppResult<helper::Client> {
    let other = |what: &str, e: io::Error| AppError::Other(format!("{what}: {e}"));
    let exe = std::path::absolute(helper_exe).map_err(|e| other("Invalid helper path", e))?;
    if !exe.is_file() {
        return Err(AppError::NotFound(exe.display().to_string()));
    }
    let sid = pipe::current_user_sid().map_err(|e| other("Could not identify the current user", e))?;
    let name = helper::new_pipe_name();
    let exe = pipe::wide(exe.as_os_str());
    let args = pipe::wide(
        format!("--pipe {name} --sid {sid} --parent {}", std::process::id()).as_ref(),
    );
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: `info` and the NUL-terminated strings it points to outlive the call,
    // and COM is uninitialized only if this call initialized it.
    let started = unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let started = ShellExecuteExW(&mut info);
        if com.is_ok() {
            CoUninitialize();
        }
        started
    };
    started.map_err(|e| {
        if e.code() == ERROR_CANCELLED.to_hresult() {
            AppError::Other(
                "Administrator permission was declined, so the fast scan cannot start.".into(),
            )
        } else {
            AppError::Other(format!("Could not start the scan helper: {e}"))
        }
    })?;
    if info.hProcess.is_invalid() {
        return Err(AppError::Other("The scan helper did not start".into()));
    }
    // SAFETY: SEE_MASK_NOCLOSEPROCESS hands this process handle to us to close.
    let process = unsafe { pipe::Handle::own(info.hProcess) };

    let deadline = Instant::now() + timeout;
    let client = loop {
        match helper::Client::connect(&name, Duration::from_millis(100)) {
            Ok(client) => break client,
            Err(e) => {
                // SAFETY: `process` is an open process handle.
                if unsafe { WaitForSingleObject(process.raw(), 0) } != WAIT_TIMEOUT {
                    return Err(AppError::Other("The scan helper exited at startup".into()));
                }
                if Instant::now() >= deadline {
                    return Err(other("Could not connect to the scan helper", e));
                }
            }
        }
    };
    let server = client.server_pid().map_err(|e| other("Could not verify the scan helper", e))?;
    // SAFETY: `process` is an open process handle.
    if server != unsafe { GetProcessId(process.raw()) } {
        return Err(AppError::Refused("another program is posing as the scan helper".into()));
    }
    Ok(client)
}

/// `C:` alone means the current folder on that drive, which is never intended here.
fn with_drive_root(path: &Path) -> PathBuf {
    match path.to_str() {
        Some(s) if s.len() == 2 && s.ends_with(':') => PathBuf::from(format!(r"{s}\")),
        _ => path.to_path_buf(),
    }
}

fn unix_seconds(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64),
    }
}

/// 0 when unknown.
fn cluster_size(path: &Path) -> u64 {
    let Some(std::path::Component::Prefix(prefix)) = path.components().next() else {
        return 0;
    };
    let mut root = prefix.as_os_str().to_os_string();
    root.push(r"\");
    let root = pipe::wide(&root);
    let (mut sectors, mut bytes) = (0u32, 0u32);
    // SAFETY: NUL-terminated path and valid out-pointers.
    let ok = unsafe {
        GetDiskFreeSpaceW(PCWSTR(root.as_ptr()), Some(&mut sectors), Some(&mut bytes), None, None)
    };
    if ok.is_ok() { u64::from(sectors) * u64::from(bytes) } else { 0 }
}

/// Asks by path, without opening the file, so cloud files are not downloaded.
fn size_on_disk(path: &Path) -> Option<u64> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut high = 0u32;
    // SAFETY: NUL-terminated path and a valid out-pointer.
    let low = unsafe { GetCompressedFileSizeW(PCWSTR(wide.as_ptr()), Some(&mut high)) };
    // SAFETY: reads this thread's last error.
    if low == INVALID_FILE_SIZE && unsafe { GetLastError() } != NO_ERROR {
        return None;
    }
    Some(u64::from(high) << 32 | u64::from(low))
}
