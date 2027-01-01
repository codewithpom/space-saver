//! Strict reading of Windows paths. Anything Windows might reinterpret is rejected.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows::Win32::Storage::FileSystem::GetDriveTypeW;
use windows::core::PCWSTR;

const DRIVE_REMOVABLE: u32 = 2;
pub(crate) const DRIVE_FIXED: u32 = 3;
const DRIVE_RAMDISK: u32 = 6;

/// Splits a full drive path into `["C:", "Users", ...]`.
pub(crate) fn parts(path: &Path) -> Result<Vec<String>, &'static str> {
    let text = path.to_str().ok_or("The path contains characters that cannot be read safely.")?;
    let text = text.strip_prefix(r"\\?\").unwrap_or(text).replace('/', "\\");
    let bytes = text.as_bytes();
    if !(bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\') {
        return Err("Only full paths on a local drive are accepted, such as C:\\folder.");
    }
    let mut parts = vec![text[..2].to_ascii_uppercase()];
    let rest = &text[3..];
    if rest.is_empty() {
        return Ok(parts);
    }
    for part in rest.strip_suffix('\\').unwrap_or(rest).split('\\') {
        if part.is_empty() || part == "." || part == ".." {
            return Err("The path has empty, '.' or '..' steps, which are not accepted.");
        }
        if part.ends_with(['.', ' ']) {
            return Err("Names ending in a dot or a space can point somewhere else.");
        }
        if part.chars().any(|c| c.is_control() || "<>:\"|?*".contains(c)) {
            return Err("The path names a data stream, device, or wildcard.");
        }
        parts.push(part.to_string());
    }
    Ok(parts)
}

/// The everyday form, without `\\?\`.
pub(crate) fn plain(parts: &[String]) -> PathBuf {
    match parts {
        [drive] => PathBuf::from(format!("{drive}\\")),
        _ => PathBuf::from(parts.join("\\")),
    }
}

/// The form Windows takes literally, with no length limit or name rewriting.
pub(crate) fn verbatim(parts: &[String]) -> PathBuf {
    let mut text = std::ffi::OsString::from(r"\\?\");
    text.push(plain(parts));
    PathBuf::from(text)
}

/// Case-folded parts, for comparing whole names.
pub(crate) fn key(parts: &[String]) -> Vec<String> {
    parts.iter().map(|p| fold(p)).collect()
}

pub(crate) fn fold(name: &str) -> String {
    name.chars().flat_map(char::to_uppercase).collect()
}

pub(crate) fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

pub(crate) fn drive_type(drive: &str) -> u32 {
    let root = wide(format!("{drive}\\"));
    // SAFETY: `root` is a terminated string that outlives the call.
    unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) }
}

/// Network, optical, and unknown drives are left alone.
pub(crate) fn is_local_drive(drive: &str) -> bool {
    matches!(drive_type(drive), DRIVE_REMOVABLE | DRIVE_FIXED | DRIVE_RAMDISK)
}
