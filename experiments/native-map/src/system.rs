//! The few Windows calls the figures need.

use std::time::{Duration, SystemTime};
use windows::Win32::Foundation::{FILETIME, HWND};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, QueryWorkingSet};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos};
use windows::core::PCWSTR;

#[derive(Default)]
pub struct Memory {
    pub private_working_set: usize,
    pub working_set: usize,
    pub peak_working_set: usize,
    pub commit: usize,
}

pub fn memory() -> Memory {
    let mut counters = PROCESS_MEMORY_COUNTERS::default();
    let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    // SAFETY: the pointer and size describe `counters`.
    if unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) }.is_err() {
        return Memory::default();
    }
    // One word per page after a leading count; bit 8 marks a shared page.
    let mut pages = vec![0usize; counters.WorkingSetSize / 4096 + 16_384];
    // SAFETY: the pointer and size describe `pages`.
    let listed = unsafe { QueryWorkingSet(GetCurrentProcess(), pages.as_mut_ptr().cast(), size_of_val(pages.as_slice()) as u32) };
    let private = match listed {
        Ok(()) => {
            let count = pages[0].min(pages.len() - 1);
            pages[1..=count].iter().filter(|&&p| p & 0x100 == 0).count() * 4096
        }
        Err(_) => 0,
    };
    Memory {
        // The list above is itself private memory, so leave it out.
        private_working_set: private.saturating_sub(size_of_val(pages.as_slice())),
        working_set: counters.WorkingSetSize,
        peak_working_set: counters.PeakWorkingSetSize,
        commit: counters.PagefileUsage,
    }
}

fn ticks(time: FILETIME) -> u64 {
    u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime)
}

/// Creation time and processor time used so far.
fn process_times() -> Option<(u64, Duration)> {
    let (mut created, mut exited, mut kernel, mut user) = Default::default();
    // SAFETY: all four pointers are valid FILETIMEs.
    unsafe { GetProcessTimes(GetCurrentProcess(), &mut created, &mut exited, &mut kernel, &mut user) }.ok()?;
    Some((ticks(created), Duration::from_nanos((ticks(kernel) + ticks(user)) * 100)))
}

pub fn cpu_time() -> Duration {
    process_times().map_or(Duration::ZERO, |t| t.1)
}

/// Time since Windows created this process, so that loading DLLs counts too.
pub fn since_start() -> Duration {
    const UNIX_EPOCH_IN_FILETIME: u64 = 116_444_736_000_000_000;
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    let created = process_times().map_or(0, |t| t.0.saturating_sub(UNIX_EPOCH_IN_FILETIME));
    now.saturating_sub(Duration::from_nanos(created * 100))
}

/// Free and total bytes of the drive holding `path`.
pub fn drive_space(path: &str) -> Option<(u64, u64)> {
    let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let (mut free, mut total) = (0u64, 0u64);
    // SAFETY: `wide` is nul-terminated and both outputs are valid.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&mut free), Some(&mut total), None) }.ok()?;
    Some((free, total))
}

/// Moves this program's own window in a circle and returns how long each move
/// took. A move from another thread returns only once the window has handled it.
pub fn move_window(window: isize, time: Duration) -> Vec<Duration> {
    let window = HWND(window as *mut _);
    let mut start = Default::default();
    // SAFETY: `start` is a valid RECT; a stale handle only makes the call fail.
    if unsafe { GetWindowRect(window, &mut start) }.is_err() {
        return Vec::new();
    }
    let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
    let begun = std::time::Instant::now();
    let mut moves = Vec::new();
    while begun.elapsed() < time {
        let angle = begun.elapsed().as_secs_f32() * 4.0;
        let (x, y) = (start.left + (angle.cos() * 60.0) as i32, start.top + (angle.sin() * 40.0) as i32);
        let at = std::time::Instant::now();
        // SAFETY: as above.
        if unsafe { SetWindowPos(window, None, x, y, 0, 0, flags) }.is_err() {
            break;
        }
        moves.push(at.elapsed());
        std::thread::sleep(Duration::from_millis(8));
    }
    // SAFETY: as above.
    let _ = unsafe { SetWindowPos(window, None, start.left, start.top, 0, 0, flags) };
    moves
}
