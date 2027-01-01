//! Decides what may never be removed.

use crate::paths::{self, fold};
use contracts::{AppError, AppResult, FileIdentity, Refusal};
use std::fs;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_INFO, FILE_NAME_NORMALIZED, FILE_READ_ATTRIBUTES,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileAttributeTagInfo, FileIdInfo,
    GetFileInformationByHandleEx, GetFinalPathNameByHandleW, GetLogicalDrives, OPEN_EXISTING,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_LocalAppData, FOLDERID_Music, FOLDERID_Pictures,
    FOLDERID_Profile, FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86, FOLDERID_RoamingAppData, FOLDERID_Videos,
    FOLDERID_Windows, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
};
use windows::core::{GUID, PCWSTR};

/// Folder and file names that are protected wherever they appear.
const PROTECTED_NAMES: &[&str] = &[
    ".git", ".ssh", ".gnupg", ".aws", ".azure", ".kube", ".docker", ".git-credentials", ".netrc", "$recycle.bin",
    "system volume information", "pagefile.sys", "hiberfil.sys", "swapfile.sys",
];
const PROTECTED_PREFIXES: &[&str] = &["ntuser.dat", "usrclass.dat"];
/// Dependency and build folders the downward search does not enter.
const NOT_SEARCHED: &[&str] = &["node_modules", "target", ".venv", "venv"];

/// Protected, with everything inside, at the top of every drive.
const DRIVE_TREES: &[&str] = &[
    "Windows", "Program Files", "Program Files (x86)", "ProgramData", "Recovery", "Boot", "EFI", "bootmgr",
    "$WinREAgent",
];
/// Protected as folders themselves; what is inside them is not.
const MAIN_FOLDERS: &[&str] = &[
    "Desktop", "Documents", "Downloads", "Pictures", "Videos", "Music", "Favorites", "Contacts", "Links",
    "Saved Games", "Searches", "3D Objects", "OneDrive", r"OneDrive\Desktop", r"OneDrive\Documents",
    r"OneDrive\Pictures", "AppData", r"AppData\Local", r"AppData\LocalLow", r"AppData\Roaming",
];
const PRIVATE_TREES: &[&str] = &[
    r"AppData\Local\Google\Chrome",
    r"AppData\Local\Google\Chrome Beta",
    r"AppData\Local\Google\Chrome Dev",
    r"AppData\Local\Google\Chrome SxS",
    r"AppData\Local\Microsoft\Edge",
    r"AppData\Local\Microsoft\Edge Beta",
    r"AppData\Local\Microsoft\Edge Dev",
    r"AppData\Local\Microsoft\Edge SxS",
    r"AppData\Local\BraveSoftware",
    r"AppData\Local\Vivaldi",
    r"AppData\Local\Chromium",
    r"AppData\Local\Opera Software",
    r"AppData\Roaming\Opera Software",
    r"AppData\Local\Mozilla\Firefox",
    r"AppData\Roaming\Mozilla",
    r"AppData\Roaming\Thunderbird",
    r"AppData\Roaming\gnupg",
    r"AppData\Local\Microsoft\Credentials",
    r"AppData\Local\Microsoft\Vault",
    r"AppData\Roaming\Microsoft\Credentials",
    r"AppData\Roaming\Microsoft\Vault",
    r"AppData\Roaming\Microsoft\Protect",
    r"AppData\Roaming\Microsoft\Crypto",
    r"AppData\Roaming\Microsoft\SystemCertificates",
    r"AppData\Local\space-saver",
    r"AppData\Local\SpaceSaver",
    r"AppData\Roaming\space-saver",
    r"AppData\Roaming\SpaceSaver",
];

pub struct GuardConfig {
    pub drive_roots: Vec<PathBuf>,
    pub windows: PathBuf,
    pub program_files: Vec<PathBuf>,
    pub profile: PathBuf,
    pub app_data: PathBuf,
}

impl GuardConfig {
    pub fn from_system() -> AppResult<Self> {
        let need = |id: &GUID, what: &str| {
            known_folder(id).ok_or_else(|| AppError::Other(format!("Windows did not say where {what} is.")))
        };
        // SAFETY: takes no arguments.
        let mask = unsafe { GetLogicalDrives() };
        let drive_roots: Vec<PathBuf> = (0..26u8)
            .filter(|i| mask & (1 << i) != 0)
            .map(|i| PathBuf::from(format!("{}:\\", char::from(b'A' + i))))
            .collect();
        if drive_roots.is_empty() {
            return Err(AppError::Other("Windows did not list any drives.".into()));
        }
        let mut program_files = vec![need(&FOLDERID_ProgramFiles, "Program Files")?];
        program_files.extend(known_folder(&FOLDERID_ProgramFilesX86));
        program_files.extend(std::env::var_os("ProgramW6432").map(PathBuf::from));
        Ok(Self {
            drive_roots,
            windows: need(&FOLDERID_Windows, "Windows")?,
            program_files,
            profile: need(&FOLDERID_Profile, "the user profile")?,
            app_data: need(&FOLDERID_LocalAppData, "the app data folder")?.join("space-saver"),
        })
    }
}

fn known_folder(id: &GUID) -> Option<PathBuf> {
    // SAFETY: on success the result is a terminated string that we free exactly once.
    unsafe {
        let raw = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let text = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0 as *const _));
        text.map(PathBuf::from)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Scope {
    /// The folder, everything inside it, and every folder around it.
    Tree,
    /// The folder and every folder around it, but not its contents.
    Itself,
}

#[derive(Debug)]
pub struct Checked {
    /// Real, long-name path without a `\\?\` prefix.
    pub path: PathBuf,
    pub identity: FileIdentity,
    pub is_dir: bool,
}

pub struct Guard {
    protected: Vec<(Vec<String>, Scope)>,
    profiles: Vec<Vec<String>>,
    /// A configured protected place could not be understood, so nothing is safe to allow.
    broken: bool,
}

impl Guard {
    pub fn new(config: GuardConfig) -> Self {
        let mut guard = Guard { protected: Vec::new(), profiles: Vec::new(), broken: false };
        for root in &config.drive_roots {
            for key in spellings(root) {
                for name in DRIVE_TREES {
                    guard.protected.push((join(&key, name), Scope::Tree));
                }
                guard.protected.push((key, Scope::Itself));
            }
        }
        for path in [&config.windows, &config.app_data].into_iter().chain(&config.program_files) {
            guard.add(path, Scope::Tree);
        }
        let profiles = spellings(&config.profile);
        guard.broken |= profiles.is_empty();
        for profile in &profiles {
            guard.protected.push((profile.clone(), Scope::Itself));
            for name in MAIN_FOLDERS {
                guard.protected.push((join(profile, name), Scope::Itself));
            }
            for name in PRIVATE_TREES {
                guard.protected.push((join(profile, name), Scope::Tree));
            }
        }
        guard.profiles = profiles;
        guard.add_redirected_folders(&config.profile);
        guard
    }

    /// Documents and the like may have been moved elsewhere. Only Windows knows where.
    fn add_redirected_folders(&mut self, profile: &Path) {
        let real = known_folder(&FOLDERID_Profile);
        if real.is_none_or(|real| spellings(&real).first() != spellings(profile).first()) {
            return;
        }
        for id in [
            FOLDERID_Desktop,
            FOLDERID_Documents,
            FOLDERID_Downloads,
            FOLDERID_Pictures,
            FOLDERID_Videos,
            FOLDERID_Music,
            FOLDERID_LocalAppData,
            FOLDERID_RoamingAppData,
        ] {
            if let Some(folder) = known_folder(&id) {
                self.add(&folder, Scope::Itself);
            }
        }
        if let Some(folder) = std::env::var_os("OneDrive") {
            self.add(Path::new(&folder), Scope::Itself);
        }
    }

    fn add(&mut self, path: &Path, scope: Scope) {
        let keys = spellings(path);
        self.broken |= keys.is_empty();
        self.protected.extend(keys.into_iter().map(|key| (key, scope)));
    }

    pub fn check(&self, path: &Path) -> Result<Checked, Refusal> {
        self.inspect(path).map_err(|reason| Refusal { path: path.to_string_lossy().into_owned(), reason })
    }

    fn inspect(&self, path: &Path) -> Result<Checked, String> {
        let asked = paths::parts(path)?;
        self.check_place(&paths::key(&asked))?;

        // Every step must be a real folder or file, not a link to one.
        let mut last = None;
        for end in 2..=asked.len() {
            let handle = open(&paths::verbatim(&asked[..end]))?;
            let attributes = attributes(&handle)?;
            if attributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
                return Err("It is a link, or is reached through one.".into());
            }
            last = Some((handle, attributes));
        }
        let (handle, attributes) = last.ok_or("A whole drive is never removed.")?;

        let real = paths::parts(&final_path(&handle)?)?;
        self.check_place(&paths::key(&real))?;
        if !paths::is_local_drive(&real[0]) {
            return Err("Only files on drives in this computer can be removed.".into());
        }
        let is_dir = attributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
        let identity = identity(&handle)?;
        if is_dir {
            search(&paths::verbatim(&real))?;
        }
        Ok(Checked { path: paths::plain(&real), identity, is_dir })
    }

    fn check_place(&self, key: &[String]) -> Result<(), String> {
        if self.broken {
            return Err("The list of protected places is incomplete, so nothing can be removed.".into());
        }
        if key.len() < 2 {
            return Err("A whole drive is never removed.".into());
        }
        if let Some(name) = key.iter().find(|name| is_protected_name(name)) {
            return Err(format!("{} is protected and is never removed.", name.to_lowercase()));
        }
        for (place, scope) in &self.protected {
            if place.starts_with(key) {
                return Err("It is a protected place, or holds one.".into());
            }
            if *scope == Scope::Tree && key.starts_with(place) {
                return Err("It is inside a protected system or private folder.".into());
            }
        }
        for profile in &self.profiles {
            // A profile directly on a drive root has no shared users folder.
            if profile.len() > 2 && key.starts_with(&profile[..profile.len() - 1]) && !key.starts_with(profile) {
                return Err("It belongs to another user of this computer.".into());
            }
        }
        Ok(())
    }
}

/// The configured spelling and, if different, the real location on disk.
fn spellings(path: &Path) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    if let Ok(parts) = paths::parts(path) {
        out.push(paths::key(&parts));
    }
    if let Some(parts) = fs::canonicalize(path).ok().and_then(|real| paths::parts(&real).ok()) {
        let key = paths::key(&parts);
        if !out.contains(&key) {
            out.push(key);
        }
    }
    out
}

fn join(base: &[String], name: &str) -> Vec<String> {
    base.iter().cloned().chain(name.split('\\').map(fold)).collect()
}

fn is_protected_name(name: &str) -> bool {
    let name = name.to_lowercase();
    PROTECTED_NAMES.contains(&name.as_str()) || PROTECTED_PREFIXES.iter().any(|p| name.starts_with(p))
}

/// Refuses a folder with anything protected inside, at any depth.
fn search(folder: &Path) -> Result<(), String> {
    let unreadable = |e: io::Error| format!("Could not look inside all of it ({e}), so it is left alone.");
    let mut pending = vec![folder.to_path_buf()];
    while let Some(folder) = pending.pop() {
        for entry in fs::read_dir(&folder).map_err(unreadable)? {
            let entry = entry.map_err(unreadable)?;
            let name = entry.file_name().to_string_lossy().to_lowercase();
            let kind = entry.file_type().map_err(unreadable)?;
            // uv and other tools leave an empty `.git` file in caches to stop Git searching upward.
            // A real one is a folder, or a file that names a folder.
            let empty_marker = name == ".git" && kind.is_file() && entry.metadata().map_err(unreadable)?.len() == 0;
            if is_protected_name(&name) && !empty_marker {
                return Err(format!("It contains {name}, which is protected."));
            }
            if kind.is_dir() && !NOT_SEARCHED.contains(&name.as_str()) {
                pending.push(entry.path());
            }
        }
    }
    Ok(())
}

/// Opens the item itself, even if it is a link, asking only to read its attributes.
fn open(path: &Path) -> Result<OwnedHandle, String> {
    let name = paths::wide(path);
    // SAFETY: `name` is terminated and outlives the call; the returned handle is owned here only.
    let opened = unsafe {
        CreateFileW(
            PCWSTR(name.as_ptr()),
            FILE_READ_ATTRIBUTES.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            None,
        )
        .map(|handle| OwnedHandle::from_raw_handle(handle.0))
    };
    opened.map_err(|e| format!("It does not exist or cannot be examined: {}", e.message()))
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

fn query<T: Default>(
    handle: &OwnedHandle,
    class: windows::Win32::Storage::FileSystem::FILE_INFO_BY_HANDLE_CLASS,
) -> Result<T, String> {
    let mut info = T::default();
    // SAFETY: `info` is a plain structure matching `class`, and its exact size is passed.
    unsafe {
        GetFileInformationByHandleEx(raw(handle), class, (&raw mut info).cast(), size_of::<T>() as u32)
    }
    .map_err(|e| format!("Windows could not identify it: {}", e.message()))?;
    Ok(info)
}

fn attributes(handle: &OwnedHandle) -> Result<u32, String> {
    Ok(query::<FILE_ATTRIBUTE_TAG_INFO>(handle, FileAttributeTagInfo)?.FileAttributes)
}

fn identity(handle: &OwnedHandle) -> Result<FileIdentity, String> {
    let info: FILE_ID_INFO = query(handle, FileIdInfo)?;
    Ok(FileIdentity { volume: info.VolumeSerialNumber, file: info.FileId.Identifier })
}

fn final_path(handle: &OwnedHandle) -> Result<PathBuf, String> {
    let mut buffer = vec![0u16; 32_768];
    // SAFETY: the handle is open and the buffer length is passed with it.
    let length = unsafe {
        GetFinalPathNameByHandleW(raw(handle), &mut buffer, FILE_NAME_NORMALIZED)
    } as usize;
    if length == 0 || length >= buffer.len() {
        return Err("Windows could not say where it really is.".into());
    }
    String::from_utf16(&buffer[..length])
        .map(PathBuf::from)
        .map_err(|_| "The real path contains characters that cannot be read safely.".into())
}
