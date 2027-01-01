//! Questions about the running computer.

use crate::paths::{self, wide};
use contracts::{AppError, AppResult, SystemProbe, Timestamp};
use std::collections::BTreeSet;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{CloseHandle, ERROR_MORE_DATA, ERROR_SUCCESS};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::RestartManager::{
    CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmEndSession, RmGetList, RmRegisterResources, RmStartSession,
};
use windows::core::{PCWSTR, PWSTR};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const COMMAND_LIMIT: Duration = Duration::from_secs(5 * 60);
/// How many files of a folder are asked about.
const FILES_CHECKED: usize = 2000;
/// Characters `cmd` could act on inside a batch file.
const SHELL_CHARACTERS: &str = "&|<>^%!\"()\r\n\0";

#[derive(Default)]
pub struct WindowsSystem;

impl SystemProbe for WindowsSystem {
    fn free_space(&self, path: &Path) -> AppResult<u64> {
        let folder = path.ancestors().find(|p| p.is_dir()).unwrap_or(path);
        let name = wide(folder);
        let mut free = 0u64;
        // SAFETY: `name` is terminated and `free` is a valid place to write.
        unsafe { GetDiskFreeSpaceExW(PCWSTR(name.as_ptr()), None, None, Some(&raw mut free)) }
            .map_err(|e| AppError::Other(format!("Could not measure free space: {}", e.message())))?;
        Ok(free)
    }

    fn used_by(&self, path: &Path) -> Vec<String> {
        let files = files_under(path);
        if files.is_empty() { Vec::new() } else { holders(&files) }
    }

    fn is_running(&self, executable: &str) -> bool {
        // If the process list cannot be read, assume it is running.
        running(executable).unwrap_or(true)
    }

    fn run(&self, program: &str, args: &[String]) -> Option<AppResult<()>> {
        let full = find_program(program)?;
        Some(run_program(&full, args))
    }

    fn now(&self) -> Timestamp {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as Timestamp)
    }
}

fn files_under(path: &Path) -> Vec<PathBuf> {
    let Ok(info) = fs::symlink_metadata(path) else { return Vec::new() };
    if info.is_file() {
        return vec![path.to_path_buf()];
    }
    let mut files = Vec::new();
    let mut pending = if info.is_dir() { vec![path.to_path_buf()] } else { Vec::new() };
    while let Some(folder) = pending.pop() {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            match entry.file_type() {
                Ok(kind) if kind.is_file() => files.push(entry.path()),
                Ok(kind) if kind.is_dir() => pending.push(entry.path()),
                _ => {}
            }
            if files.len() >= FILES_CHECKED {
                return files;
            }
        }
    }
    files
}

/// Asks the Restart Manager which apps hold any of these files.
fn holders(files: &[PathBuf]) -> Vec<String> {
    let names: Vec<Vec<u16>> = files.iter().map(wide).collect();
    let pointers: Vec<PCWSTR> = names.iter().map(|n| PCWSTR(n.as_ptr())).collect();
    let mut session = 0u32;
    let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
    // SAFETY: `key` has the documented size and `session` is closed below.
    if unsafe { RmStartSession(&mut session, None, PWSTR(key.as_mut_ptr())) } != ERROR_SUCCESS {
        return Vec::new();
    }
    let mut apps = BTreeSet::new();
    // SAFETY: the strings outlive the call, and RmGetList is told the exact room available.
    unsafe {
        if RmRegisterResources(session, Some(&pointers), None, None) == ERROR_SUCCESS {
            let mut found: Vec<RM_PROCESS_INFO> = Vec::new();
            // The list can grow between asking for its size and reading it.
            for _ in 0..4 {
                let (mut needed, mut count, mut reasons) = (0u32, found.len() as u32, 0u32);
                let buffer = (!found.is_empty()).then_some(found.as_mut_ptr());
                let status = RmGetList(session, &mut needed, &mut count, buffer, &mut reasons);
                if status == ERROR_SUCCESS {
                    for app in found.iter().take(count as usize) {
                        let end = app.strAppName.iter().position(|&c| c == 0).unwrap_or(app.strAppName.len());
                        apps.insert(String::from_utf16_lossy(&app.strAppName[..end]));
                    }
                    break;
                }
                if status != ERROR_MORE_DATA {
                    break;
                }
                found = vec![RM_PROCESS_INFO::default(); needed as usize + 4];
            }
        }
        let _ = RmEndSession(session);
    }
    apps.into_iter().collect()
}

fn running(executable: &str) -> windows::core::Result<bool> {
    let wanted = paths::fold(executable);
    // SAFETY: the entry carries its size, and the snapshot is closed once.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?;
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = false;
        let mut next = Process32FirstW(snapshot, &mut entry);
        let read = next.is_ok();
        while next.is_ok() && !found {
            let end = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            found = paths::fold(&String::from_utf16_lossy(&entry.szExeFile[..end])) == wanted;
            next = Process32NextW(snapshot, &mut entry);
        }
        let _ = CloseHandle(snapshot);
        Ok(found || !read)
    }
}

/// Looks on PATH only. Relative entries would reach into the current folder, so they are ignored.
fn find_program(program: &str) -> Option<PathBuf> {
    if program.is_empty() || program.contains(['\\', '/', ':', '\0']) {
        return None;
    }
    const KINDS: [&str; 4] = ["exe", "com", "cmd", "bat"];
    let has_kind = Path::new(program)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| KINDS.iter().any(|k| k.eq_ignore_ascii_case(e)));
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).filter(|folder| folder.is_absolute()).find_map(|folder| {
        if has_kind {
            Some(folder.join(program)).filter(|p| p.is_file())
        } else {
            KINDS.iter().map(|kind| folder.join(format!("{program}.{kind}"))).find(|p| p.is_file())
        }
    })
}

fn run_program(program: &Path, args: &[String]) -> AppResult<()> {
    let batch = program
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
    if batch && args.iter().any(|a| a.contains(|c| SHELL_CHARACTERS.contains(c))) {
        return Err(AppError::Refused("An argument has characters a command script could misread.".into()));
    }
    let mut command = Command::new(program);
    // The standard library escapes arguments for batch files.
    command
        .args(args)
        .env("NoDefaultCurrentDirectoryInExePath", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);
    if let Some(folder) = program.parent() {
        command.current_dir(folder);
    }
    let mut child = command.spawn().map_err(|e| AppError::Other(format!("Could not start the command: {e}")))?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => return Err(AppError::Other(format!("The command failed ({status})."))),
            Ok(None) if started.elapsed() < COMMAND_LIMIT => std::thread::sleep(Duration::from_millis(100)),
            outcome => {
                stop_tree(child.id());
                let _ = child.kill();
                let _ = child.wait();
                return Err(AppError::Other(match outcome {
                    Err(e) => format!("Lost track of the command: {e}"),
                    _ => "The command took more than 5 minutes and was stopped.".into(),
                }));
            }
        }
    }
}

/// A script's own child processes would otherwise keep running.
fn stop_tree(id: u32) {
    let Some(root) = std::env::var_os("SystemRoot") else { return };
    let _ = Command::new(Path::new(&root).join("System32").join("taskkill.exe"))
        .args(["/T", "/F", "/PID", &id.to_string()])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
}
