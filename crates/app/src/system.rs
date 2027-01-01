//! The real computer behind [`real`].

use crate::{AppCore, AppEvent, AppResult, Deps};
use cleaner::{Cleaner, Guard, GuardConfig, Parts, WindowsRemover, WindowsSystem};
use contracts::{AppError, DriveInfo};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use store::Store;
use windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};
use windows::core::PCWSTR;

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;

/// The drives in this computer. A drive that cannot be read, such as an empty card
/// reader, is left out.
fn drives() -> Vec<DriveInfo> {
    // SAFETY: takes no arguments.
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .filter_map(|i| drive(char::from(b'A' + i)))
        .collect()
}

fn drive(letter: char) -> Option<DriveInfo> {
    let root: Vec<u16> = format!("{letter}:\\").encode_utf16().chain([0]).collect();
    let root = PCWSTR(root.as_ptr());
    // SAFETY: `root` is NUL-terminated and outlives every call; the out-pointers and
    // the name buffer are valid for the lengths given.
    unsafe {
        if !matches!(GetDriveTypeW(root), DRIVE_REMOVABLE | DRIVE_FIXED) {
            return None;
        }
        let (mut total, mut free) = (0u64, 0u64);
        GetDiskFreeSpaceExW(root, None, Some(&mut total), Some(&mut free)).ok()?;
        let mut name = [0u16; 64];
        GetVolumeInformationW(root, None, None, None, None, Some(&mut name)).ok()?;
        let length = name.iter().position(|&c| c == 0).unwrap_or(name.len());
        Some(DriveInfo {
            drive: format!("{letter}:"),
            file_system: String::from_utf16_lossy(&name[..length]),
            total,
            free,
        })
    }
}

fn variable(name: &str) -> AppResult<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .ok_or_else(|| AppError::Other(format!("Windows did not set %{name}%.")))
}

/// Every folder beside this user's profile except `Public`.
fn other_profiles(profile: &Path) -> Vec<String> {
    let Some(users) = profile.parent().filter(|p| p.parent().is_some()) else { return Vec::new() };
    let Ok(entries) = std::fs::read_dir(users) else { return Vec::new() };
    let own = profile.file_name().map(|n| n.to_string_lossy().to_lowercase());
    entries
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| !t.is_file()))
        .filter(|e| {
            let name = e.file_name().to_string_lossy().to_lowercase();
            Some(&name) != own.as_ref() && name != "public"
        })
        .map(|e| e.path().to_string_lossy().into_owned())
        .collect()
}

pub fn real(emit: impl Fn(AppEvent) + Send + Sync + 'static) -> AppResult<Arc<AppCore>> {
    let data = variable("LOCALAPPDATA")?.join("space-saver");
    let store = Arc::new(Store::open(&data.join("space-saver.db"))?);
    let cleaner = Cleaner::new(Parts {
        guard: Guard::new(GuardConfig::from_system()?),
        remover: Arc::new(WindowsRemover::default()),
        system: Arc::new(WindowsSystem),
        history: store.clone(),
    });
    let mut recipes = recipes::built_in();
    let (local, problems) = recipes::load_local(&data.join("recipes"));
    recipes.extend(local);
    for problem in problems {
        eprintln!("local recipe skipped: {problem}");
    }
    Ok(AppCore::new(Deps {
        store,
        cleaner,
        recipes,
        env: Box::new(|name| std::env::var(name).ok()),
        drives: Box::new(drives),
        hidden_profiles: other_profiles(&variable("USERPROFILE")?),
        emit: Box::new(emit),
    }))
}
