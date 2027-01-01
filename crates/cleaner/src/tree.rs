//! Permanent removal of one file or folder, with several threads.
//!
//! `fs::remove_dir_all` cannot be led through a link, so each unit of work is handed to it.
//! Splitting a tree means a worker walks `target\a` again to reach its unit, so that path has to
//! stay what it was when we read it. Every split folder is held open without delete sharing,
//! which stops it being renamed or replaced, and something inside it is held too: a folder that
//! is not empty cannot be turned into a junction. Both are released only after the work below.

use crate::paths;
use contracts::{AppError, AppResult};
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, sync_channel};
use std::sync::{Condvar, Mutex, PoisonError};
use windows::Win32::Foundation::{ERROR_NO_MORE_FILES, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_BOTH_DIR_INFO, FILE_LIST_DIRECTORY,
    FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, FileAttributeTagInfo, FileIdBothDirectoryInfo,
    GetFileInformationByHandleEx, OPEN_EXISTING,
};
use windows::core::PCWSTR;

/// Folders handed out or split before the rest are left whole.
const ENOUGH_FOLDERS: usize = 64;
/// Units waiting for a worker. This, not the size of the tree, bounds memory.
const WAITING: usize = 256;

struct Unit {
    path: PathBuf,
    is_dir: bool,
}

/// Something kept open until all work below it is done.
struct Held {
    path: PathBuf,
    is_dir: bool,
    handle: Option<OwnedHandle>,
    /// A real folder whose contents are shared out.
    split: bool,
}

#[derive(Default)]
struct Failure(Mutex<Option<String>>);

impl Failure {
    fn note(&self, path: &Path, error: impl std::fmt::Display) {
        let shown = path.to_string_lossy();
        let shown = shown.strip_prefix(r"\\?\").unwrap_or(&shown);
        self.0.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_with(|| format!("{shown}: {error}"));
    }

    fn remove(&self, path: &Path, is_dir: bool) {
        // Held for one unit at a time, so removals running together share the limit.
        let _turn = Turn::take();
        if let Err(e) = remove_unit(path, is_dir) {
            self.note(path, e);
        }
    }
}

/// One of the process-wide places for a thread that is deleting.
struct Turn;

static BUSY: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());

impl Turn {
    fn take() -> Self {
        let limit = crate::workers();
        let busy = BUSY.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut busy = BUSY.1.wait_while(busy, |n| *n >= limit).unwrap_or_else(PoisonError::into_inner);
        *busy += 1;
        Turn
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        *BUSY.0.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        BUSY.1.notify_one();
    }
}

/// `target` must be a verbatim path to something that is not a link.
pub(crate) fn remove(target: &Path, is_dir: bool) -> AppResult<()> {
    let failure = Failure::default();
    let root = if is_dir { hold(target) } else { None };
    match root {
        Some((handle, attributes)) if attributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 => {
            drop(handle);
            return Err(AppError::Refused("It is now a link.".into()));
        }
        Some((handle, _)) => {
            split(Held { path: target.to_path_buf(), is_dir, handle: Some(handle), split: true }, &failure);
        }
        // A file, or a folder that cannot be held: one unit.
        None => failure.remove(target, is_dir),
    }
    match failure.0.into_inner().unwrap_or_else(PoisonError::into_inner) {
        None => Ok(()),
        Some(first) => Err(AppError::Other(format!("Could not remove it completely: {first}"))),
    }
}

fn split(root: Held, failure: &Failure) {
    let mut held = vec![root];
    let (send, receive) = sync_channel::<Unit>(WAITING);
    let receive = Mutex::new(receive);
    std::thread::scope(|scope| {
        let started = (0..crate::workers())
            .filter(|_| std::thread::Builder::new().spawn_scoped(scope, || work(&receive, failure)).is_ok())
            .count();
        share_out(&mut held, |unit| {
            if started == 0 {
                failure.remove(&unit.path, unit.is_dir);
            } else if let Err(unsent) = send.send(unit) {
                failure.remove(&unsent.0.path, unsent.0.is_dir);
            }
        });
        drop(send);
    });
    // Newest first, so everything below a folder is gone before it is released.
    while let Some(Held { path, is_dir, handle, .. }) = held.pop() {
        drop(handle);
        if !(is_dir && fs::remove_dir(&path).is_ok()) {
            failure.remove(&path, is_dir);
        }
    }
}

fn work(receive: &Mutex<Receiver<Unit>>, failure: &Failure) {
    loop {
        let next = receive.lock().unwrap_or_else(PoisonError::into_inner).recv();
        let Ok(unit) = next else { return };
        failure.remove(&unit.path, unit.is_dir);
    }
}

/// Breadth first: lists split folders, holding what it must and giving away the rest.
/// Anything passed over is taken by the final removal of its folder.
fn share_out(held: &mut Vec<Held>, mut give: impl FnMut(Unit)) {
    let mut folders = 0;
    let mut next = 0;
    while next < held.len() {
        let index = next;
        next += 1;
        if !held[index].split {
            continue;
        }
        let Some(handle) = held[index].handle.take() else { continue };
        let folder = held[index].path.clone();
        // Nothing is given away from a folder until something inside it is held.
        let mut anchored = false;
        // If listing fails, the final removal of the folder takes what was not given away.
        let _ = list(&handle, |name, attributes| {
            let path = folder.join(name);
            let is_dir = attributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
            let real_folder = is_dir && attributes & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0;
            let wanted = real_folder && folders < ENOUGH_FOLDERS;
            if (wanted || !anchored)
                && let Some((handle, now)) = hold(&path)
            {
                let split = wanted && now & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0;
                folders += usize::from(split);
                anchored = true;
                held.push(Held { path, is_dir, handle: Some(handle), split });
            } else if anchored {
                folders += usize::from(is_dir);
                give(Unit { path, is_dir });
            }
        });
        held[index].handle = Some(handle);
    }
}

/// Opens the item itself, not what a link points to, so that nobody can delete or rename it.
fn hold(path: &Path) -> Option<(OwnedHandle, u32)> {
    let name = paths::wide(path);
    // SAFETY: `name` is terminated and outlives the call; the returned handle is owned here only.
    // Listing access is what makes the missing delete sharing count.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(name.as_ptr()),
            FILE_LIST_DIRECTORY.0 | FILE_READ_ATTRIBUTES.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            None,
        )
        .map(|handle| OwnedHandle::from_raw_handle(handle.0))
    }
    .ok()?;
    let mut info = FILE_ATTRIBUTE_TAG_INFO::default();
    // SAFETY: `info` matches the requested class and its exact size is passed.
    unsafe {
        GetFileInformationByHandleEx(
            HANDLE(handle.as_raw_handle()),
            FileAttributeTagInfo,
            (&raw mut info).cast(),
            size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
        )
    }
    .ok()?;
    Some((handle, info.FileAttributes))
}

/// Reads a folder through its handle, a buffer at a time, so the path is not walked again.
fn list(handle: &OwnedHandle, mut each: impl FnMut(OsString, u32)) -> windows::core::Result<()> {
    // `u64` keeps the records aligned.
    let mut buffer = vec![0u64; 8192];
    loop {
        // SAFETY: the buffer is writable for the length passed.
        let read = unsafe {
            GetFileInformationByHandleEx(
                HANDLE(handle.as_raw_handle()),
                FileIdBothDirectoryInfo,
                buffer.as_mut_ptr().cast(),
                size_of_val(buffer.as_slice()) as u32,
            )
        };
        match read {
            Err(e) if e.code() == ERROR_NO_MORE_FILES.to_hresult() => return Ok(()),
            other => other?,
        }
        let mut record = buffer.as_ptr().cast::<u8>();
        loop {
            let info = record.cast::<FILE_ID_BOTH_DIR_INFO>();
            // SAFETY: Windows filled the buffer with aligned records, each saying where the next
            // starts and how many bytes of name follow it.
            let (step, attributes, name) = unsafe {
                let length = (*info).FileNameLength as usize / 2;
                let name = std::slice::from_raw_parts((&raw const (*info).FileName).cast::<u16>(), length);
                ((*info).NextEntryOffset as usize, (*info).FileAttributes, OsString::from_wide(name))
            };
            if name != "." && name != ".." {
                each(name, attributes);
            }
            if step == 0 {
                break;
            }
            // SAFETY: the offset stays inside the filled buffer.
            record = unsafe { record.add(step) };
        }
    }
}

/// Removes one file, link, or folder tree, trying once more if something is read only.
fn remove_unit(path: &Path, is_dir: bool) -> io::Result<()> {
    let once = || if is_dir { fs::remove_dir_all(path) } else { fs::remove_file(path) };
    match once() {
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            clear_read_only(path);
            once()
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Never follows links. Failures show up when removal is tried again.
fn clear_read_only(path: &Path) {
    let Ok(info) = fs::symlink_metadata(path) else { return };
    if info.file_type().is_symlink() {
        return;
    }
    let mut permissions = info.permissions();
    if permissions.readonly() {
        #[allow(clippy::permissions_set_readonly_false)] // Windows only: clears one attribute.
        permissions.set_readonly(false);
        let _ = fs::set_permissions(path, permissions);
    }
    if info.is_dir()
        && let Some((handle, attributes)) = hold(path)
        && attributes & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0
    {
        let _ = list(&handle, |name, _| clear_read_only(&path.join(name)));
    }
}
