//! A Windows job object: every process in it ends when it is killed or this app exits.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::process::Child;
use windows::Win32::Foundation::HANDLE;

const EXTENDED_LIMIT_INFORMATION: i32 = 9;
const KILL_ON_JOB_CLOSE: u32 = 0x2000;

/// `JOBOBJECT_EXTENDED_LIMIT_INFORMATION`. Declared here because the `windows` feature
/// that has it is not enabled.
#[repr(C)]
#[derive(Default)]
struct Limits {
    per_process_user_time: i64,
    per_job_user_time: i64,
    flags: u32,
    minimum_working_set: usize,
    maximum_working_set: usize,
    active_processes: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
    io_counters: [u64; 6],
    process_memory: usize,
    job_memory: usize,
    peak_process_memory: usize,
    peak_job_memory: usize,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Limits>() == 144);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateJobObjectW(attributes: *const core::ffi::c_void, name: *const u16) -> HANDLE;
    fn SetInformationJobObject(job: HANDLE, class: i32, info: *const Limits, length: u32) -> i32;
    fn AssignProcessToJobObject(job: HANDLE, process: HANDLE) -> i32;
    fn TerminateJobObject(job: HANDLE, exit_code: u32) -> i32;
}

pub struct Job(OwnedHandle);

fn check(ok: i32) -> io::Result<()> {
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

impl Job {
    pub fn new() -> io::Result<Self> {
        // SAFETY: no security attributes and no name; the result is checked before use.
        let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if handle.0.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a new handle that nothing else owns.
        let job = Job(unsafe { OwnedHandle::from_raw_handle(handle.0) });
        let limits = Limits { flags: KILL_ON_JOB_CLOSE, ..Default::default() };
        // SAFETY: `limits` matches the information class, and its exact size is passed.
        check(unsafe {
            SetInformationJobObject(job.handle(), EXTENDED_LIMIT_INFORMATION, &limits, size_of::<Limits>() as u32)
        })?;
        Ok(job)
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.0.as_raw_handle())
    }

    /// Processes the child starts from now on are in the job too.
    pub fn add(&self, child: &Child) -> io::Result<()> {
        // SAFETY: both handles are open for the length of the call.
        check(unsafe { AssignProcessToJobObject(self.handle(), HANDLE(child.as_raw_handle())) })
    }

    pub fn kill(&self) {
        // SAFETY: the job handle is open. Failure means nothing is left to end.
        let _ = unsafe { TerminateJobObject(self.handle(), 1) };
    }
}
