//! Overlapped named pipes, so one thread can read while others write.

use std::ffi::{OsStr, c_void};
use std::io::{self, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    ERROR_BROKEN_PIPE, ERROR_FILE_NOT_FOUND, ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_PIPE_BUSY,
    ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED, GENERIC_READ, GENERIC_WRITE, HANDLE, HLOCAL,
    LocalFree, WAIT_OBJECT_0,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_ELEVATION,
    TOKEN_INFORMATION_CLASS, TOKEN_QUERY, TOKEN_USER, TokenElevation, TokenUser,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_SHARE_MODE,
    OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
    WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, INFINITE, OpenProcess, OpenProcessToken, PROCESS_SYNCHRONIZE,
    SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::core::{Owned, PCWSTR, PWSTR};

/// A kernel handle that is closed on drop.
pub(crate) struct Handle(Owned<HANDLE>);

// SAFETY: pipe, event and process handles may be used from any thread, and
// every overlapped operation here has its own OVERLAPPED and event.
unsafe impl Send for Handle {}
// SAFETY: as above.
unsafe impl Sync for Handle {}

impl Handle {
    /// # Safety
    /// `handle` must be open and owned by the caller.
    pub unsafe fn own(handle: HANDLE) -> Handle {
        // SAFETY: guaranteed by the caller.
        Handle(unsafe { Owned::new(handle) })
    }

    pub fn raw(&self) -> HANDLE {
        *self.0
    }

    /// A manual-reset event, initially unset.
    pub fn event() -> io::Result<Handle> {
        // SAFETY: no pointers are passed; the new handle is ours.
        unsafe { Ok(Handle::own(CreateEventW(None, true, false, None).map_err(os_error)?)) }
    }

    pub fn set(&self) {
        // SAFETY: an open event handle. Setting one we created cannot fail.
        let _ = unsafe { SetEvent(self.raw()) };
    }

    /// True once signalled, waiting at most `timeout`.
    pub fn wait(&self, timeout: Duration) -> bool {
        let ms = u32::try_from(timeout.as_millis()).unwrap_or(INFINITE - 1);
        // SAFETY: an open handle.
        unsafe { WaitForSingleObject(self.raw(), ms) == WAIT_OBJECT_0 }
    }
}

fn os_error(e: windows::core::Error) -> io::Error {
    let code = e.code().0;
    // HRESULT_FROM_WIN32 keeps the Win32 code in the low 16 bits.
    if code as u32 & 0xFFFF_0000 == 0x8007_0000 {
        io::Error::from_raw_os_error(code & 0xFFFF)
    } else {
        io::Error::other(e)
    }
}

pub(crate) fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain([0]).collect()
}

fn pipe_path(name: &str) -> Vec<u16> {
    wide(format!(r"\\.\pipe\{name}").as_ref())
}

/// Runs one overlapped operation. A signalled handle in `wake` aborts it.
fn overlapped(
    file: HANDLE,
    wake: &[Arc<Handle>],
    start: impl FnOnce(*mut OVERLAPPED) -> windows::core::Result<()>,
) -> io::Result<u32> {
    let event = Handle::event()?;
    let mut state = OVERLAPPED { hEvent: event.raw(), ..Default::default() };
    let pending = match start(&mut state) {
        Ok(()) => false,
        Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => true,
        Err(e) => return Err(os_error(e)),
    };
    let mut aborted = false;
    if pending {
        let handles: Vec<HANDLE> =
            std::iter::once(event.raw()).chain(wake.iter().map(|h| h.raw())).collect();
        // SAFETY: all handles are open for the duration of the wait.
        if unsafe { WaitForMultipleObjects(&handles, false, INFINITE) } != WAIT_OBJECT_0 {
            aborted = true;
            // SAFETY: cancels only this operation. The wait below still runs,
            // so `state` and the buffer outlive the kernel's use of them.
            let _ = unsafe { CancelIoEx(file, Some(&state)) };
        }
    }
    let mut done = 0;
    // SAFETY: `state` belongs to the operation started above.
    let result = unsafe { GetOverlappedResult(file, &state, &mut done, true) };
    if aborted {
        return Err(io::ErrorKind::ConnectionAborted.into());
    }
    result.map_err(os_error)?;
    Ok(done)
}

/// One direction's view of a connected pipe.
pub(crate) struct PipeEnd {
    pub pipe: Arc<Handle>,
    pub wake: Vec<Arc<Handle>>,
}

impl Read for PipeEnd {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let file = self.pipe.raw();
        let len = buf.len().min(1 << 20);
        let result = overlapped(file, &self.wake, |state| {
            // SAFETY: the buffer and `state` live until the operation completes.
            unsafe { ReadFile(file, Some(&mut buf[..len]), None, Some(state)) }
        });
        match result {
            Ok(n) => Ok(n as usize),
            Err(e)
                if e.raw_os_error().is_some_and(|c| {
                    c == ERROR_BROKEN_PIPE.0 as i32 || c == ERROR_PIPE_NOT_CONNECTED.0 as i32
                }) =>
            {
                Ok(0)
            }
            Err(e) => Err(e),
        }
    }
}

impl Write for PipeEnd {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let file = self.pipe.raw();
        let len = buf.len().min(1 << 20);
        overlapped(file, &self.wake, |state| {
            // SAFETY: the buffer and `state` live until the operation completes.
            unsafe { WriteFile(file, Some(&buf[..len]), None, Some(state)) }
        })
        .map(|n| n as usize)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Creates the only instance of a local pipe that admits `sid` alone.
pub(crate) fn create_server(name: &str, sid: &str) -> io::Result<Handle> {
    // The medium label lets the normal-rights app write to an elevated helper's pipe.
    let sddl = wide(format!("D:P(A;;GRGW;;;{sid})S:(ML;;NW;;;ME)").as_ref());
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: NUL-terminated input and a valid out-pointer.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl.as_ptr()),
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        )
    }
    .map_err(os_error)?;
    let security = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: false.into(),
    };
    let path = pipe_path(name);
    // SAFETY: the path and security attributes are valid for the call.
    let handle = unsafe {
        CreateNamedPipeW(
            PCWSTR(path.as_ptr()),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            1 << 16,
            1 << 12,
            0,
            Some(&security),
        )
    };
    let created = if handle.is_invalid() {
        Err(io::Error::last_os_error())
    } else {
        // SAFETY: a new handle that nothing else owns.
        Ok(unsafe { Handle::own(handle) })
    };
    // SAFETY: the descriptor was allocated by the conversion above and is no longer used.
    unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
    created
}

/// Waits for the one client. False if it left already or `wake` fired first.
pub(crate) fn accept(server: &Handle, wake: &[Arc<Handle>]) -> io::Result<bool> {
    let file = server.raw();
    let result = overlapped(file, wake, |state| {
        // SAFETY: `state` lives until the operation completes.
        unsafe { ConnectNamedPipe(file, Some(state)) }
    });
    match result {
        Ok(_) => Ok(true),
        Err(e) if e.raw_os_error() == Some(ERROR_PIPE_CONNECTED.0 as i32) => Ok(true),
        Err(e) if e.raw_os_error() == Some(ERROR_NO_DATA.0 as i32) => Ok(false),
        Err(e) if e.kind() == io::ErrorKind::ConnectionAborted => Ok(false),
        Err(e) => Err(e),
    }
}

/// Opens the client side, retrying until the server exists or `timeout` passes.
pub(crate) fn open_client(name: &str, timeout: Duration) -> io::Result<Handle> {
    let path = pipe_path(name);
    let deadline = Instant::now() + timeout;
    loop {
        // SAFETY: NUL-terminated path. The SQOS flags stop a server impersonating us.
        let opened = unsafe {
            CreateFileW(
                PCWSTR(path.as_ptr()),
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_MODE(0),
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                None,
            )
        };
        match opened {
            // SAFETY: a new handle that nothing else owns.
            Ok(handle) => return Ok(unsafe { Handle::own(handle) }),
            Err(e)
                if e.code() == ERROR_FILE_NOT_FOUND.to_hresult()
                    || e.code() == ERROR_PIPE_BUSY.to_hresult() =>
            {
                if Instant::now() >= deadline {
                    return Err(io::Error::new(io::ErrorKind::TimedOut, "no pipe server"));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(os_error(e)),
        }
    }
}

/// A handle that is signalled when the process exits.
pub(crate) fn watch_process(pid: u32) -> io::Result<Handle> {
    // SAFETY: no pointers; the new handle is ours.
    unsafe { Ok(Handle::own(OpenProcess(PROCESS_SYNCHRONIZE, false, pid).map_err(os_error)?)) }
}

/// Reads one fixed or variable-size item of this process's token, 8-byte aligned.
fn token_information(class: TOKEN_INFORMATION_CLASS) -> io::Result<Vec<u64>> {
    let mut token = HANDLE::default();
    // SAFETY: the pseudo-handle is always valid and `token` is a valid out-pointer.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.map_err(os_error)?;
    // SAFETY: a new handle that nothing else owns.
    let token = unsafe { Handle::own(token) };
    // Far larger than a token user (header plus a SID of at most 68 bytes).
    let mut buffer = vec![0u64; 64];
    let mut needed = 0;
    // SAFETY: the buffer is writable for the length passed.
    unsafe {
        GetTokenInformation(
            token.raw(),
            class,
            Some(buffer.as_mut_ptr().cast::<c_void>()),
            (buffer.len() * size_of::<u64>()) as u32,
            &mut needed,
        )
    }
    .map_err(os_error)?;
    Ok(buffer)
}

pub(crate) fn current_user_sid() -> io::Result<String> {
    let buffer = token_information(TokenUser)?;
    // SAFETY: the buffer is aligned and holds a TOKEN_USER whose SID points into it.
    let sid = unsafe { (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    let mut text = PWSTR::null();
    // SAFETY: `sid` is valid while `buffer` lives.
    unsafe { ConvertSidToStringSidW(sid, &mut text) }.map_err(os_error)?;
    // SAFETY: on success `text` is a NUL-terminated string.
    let result = unsafe { text.to_string() }.map_err(io::Error::other);
    // SAFETY: allocated by the conversion and no longer used.
    unsafe { LocalFree(Some(HLOCAL(text.0.cast()))) };
    result
}

pub(crate) fn is_elevated() -> bool {
    token_information(TokenElevation).is_ok_and(|buffer| {
        // SAFETY: the buffer is aligned and holds a TOKEN_ELEVATION.
        unsafe { (*buffer.as_ptr().cast::<TOKEN_ELEVATION>()).TokenIsElevated != 0 }
    })
}
