//! The few Windows calls needed to keep the pipe private to the current user.

use std::ffi::c_void;
use std::io;
use std::ptr::{null, null_mut};

type Handle = *mut c_void;

#[link(name = "advapi32")]
unsafe extern "system" {
    fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
    fn GetTokenInformation(token: Handle, class: i32, info: *mut c_void, len: u32, needed: *mut u32) -> i32;
    fn ConvertSidToStringSidW(sid: *const c_void, text: *mut *mut u16) -> i32;
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        text: *const u16,
        revision: u32,
        descriptor: *mut *mut c_void,
        size: *mut u32,
    ) -> i32;
    fn GetSecurityInfo(
        handle: Handle,
        object_type: i32,
        info: u32,
        owner: *mut *mut c_void,
        group: *mut *mut c_void,
        dacl: *mut *mut c_void,
        sacl: *mut *mut c_void,
        descriptor: *mut *mut c_void,
    ) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> Handle;
    fn CloseHandle(handle: Handle) -> i32;
    fn LocalFree(memory: *mut c_void) -> *mut c_void;
    fn GetStdHandle(id: u32) -> Handle;
    fn SetHandleInformation(handle: Handle, mask: u32, flags: u32) -> i32;
}

const TOKEN_QUERY: u32 = 0x0008;
const TOKEN_USER: i32 = 1;
const SE_KERNEL_OBJECT: i32 = 6;
const OWNER_SECURITY_INFORMATION: u32 = 1;
const HANDLE_FLAG_INHERIT: u32 = 1;

/// # Safety
/// `sid` must point to a valid SID.
unsafe fn sid_to_string(sid: *const c_void) -> io::Result<String> {
    let mut text: *mut u16 = null_mut();
    // SAFETY: on success `text` is a NUL-terminated string that we free with LocalFree.
    unsafe {
        if ConvertSidToStringSidW(sid, &mut text) == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut len = 0;
        while *text.add(len) != 0 {
            len += 1;
        }
        let out = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
        LocalFree(text.cast());
        Ok(out)
    }
}

pub fn current_user_sid() -> io::Result<String> {
    let mut token: Handle = null_mut();
    // SAFETY: plain calls with valid out pointers; the token is closed below.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        // u64 elements keep the TOKEN_USER structure aligned.
        let mut buffer = [0u64; 32];
        let mut needed = 0;
        let ok = GetTokenInformation(
            token,
            TOKEN_USER,
            buffer.as_mut_ptr().cast(),
            size_of_val(&buffer) as u32,
            &mut needed,
        );
        let result = if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            // TOKEN_USER starts with the SID pointer.
            sid_to_string(*buffer.as_ptr().cast::<*const c_void>())
        };
        CloseHandle(token);
        result
    }
}

/// Owner of the object behind an open handle.
pub fn owner_sid(handle: Handle) -> io::Result<String> {
    let mut owner = null_mut();
    let mut descriptor = null_mut();
    // SAFETY: `owner` points into `descriptor`, which is freed after it is read.
    unsafe {
        let status = GetSecurityInfo(
            handle,
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor,
        );
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        let result = sid_to_string(owner);
        LocalFree(descriptor);
        result
    }
}

#[repr(C)]
pub struct SecurityAttributes {
    length: u32,
    descriptor: *mut c_void,
    inherit: i32,
}

/// Security that admits only the current user.
pub struct OwnerOnly(*mut c_void);

// SAFETY: the descriptor is an immutable heap block owned by this value.
unsafe impl Send for OwnerOnly {}

impl OwnerOnly {
    pub fn new() -> io::Result<Self> {
        let sid = current_user_sid()?;
        let text: Vec<u16> = format!("O:{sid}D:P(A;;GA;;;{sid})").encode_utf16().chain([0]).collect();
        let mut descriptor = null_mut();
        // SAFETY: `text` is NUL-terminated and the out pointer is valid.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(text.as_ptr(), 1, &mut descriptor, null::<u32>().cast_mut())
        };
        if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(Self(descriptor)) }
    }

    /// Valid while `self` is alive.
    pub fn attributes(&self) -> SecurityAttributes {
        SecurityAttributes { length: size_of::<SecurityAttributes>() as u32, descriptor: self.0, inherit: 0 }
    }
}

impl Drop for OwnerOnly {
    fn drop(&mut self) {
        // SAFETY: allocated by the conversion function, freed once.
        unsafe { LocalFree(self.0) };
    }
}

pub fn keep_std_handles_private() {
    // STD_INPUT_HANDLE, STD_OUTPUT_HANDLE and STD_ERROR_HANDLE.
    for id in [-10i32, -11, -12] {
        // SAFETY: an absent or invalid handle only makes the call fail, which is harmless.
        unsafe { SetHandleInformation(GetStdHandle(id as u32), HANDLE_FLAG_INHERIT, 0) };
    }
}
