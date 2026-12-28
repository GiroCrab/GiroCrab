//! All Win32 calls for the local pipe. Neither endpoint accepts a path from the caller.
#![allow(unsafe_code)]

use std::ffi::CStr;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null_mut;
use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};
use windows_sys::Win32::Foundation::{ERROR_PIPE_BUSY, HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidA, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, PSID, SECURITY_ATTRIBUTES, SECURITY_MAX_SID_SIZE, TOKEN_QUERY, TOKEN_USER,
    TokenUser,
};
use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// The caller keeps a valid SID alive until the conversion returns.
unsafe fn sid_string(sid: PSID) -> io::Result<String> {
    let mut ptr = null_mut();
    // SAFETY: Win32 allocates a NUL-terminated ASCII SID. Copy before freeing it.
    unsafe {
        if ConvertSidToStringSidA(sid, &mut ptr) == 0 {
            return Err(io::Error::last_os_error());
        }
        let text = CStr::from_ptr(ptr.cast()).to_string_lossy().into_owned();
        LocalFree(ptr.cast());
        Ok(text)
    }
}

fn sid(process: HANDLE) -> io::Result<String> {
    #[repr(C)]
    struct User {
        token: TOKEN_USER,
        sid: [u8; SECURITY_MAX_SID_SIZE as usize],
    }
    let mut token = null_mut();
    let mut user = std::mem::MaybeUninit::<User>::uninit();
    // SAFETY: the process is live, the token is owned on success and the aligned
    // buffer holds both TOKEN_USER and the SID to which its User.Sid points.
    unsafe {
        if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = OwnedHandle::from_raw_handle(token);
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            user.as_mut_ptr().cast(),
            size_of::<User>() as u32,
            &mut 0,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        sid_string((*user.as_ptr()).token.User.Sid)
    }
}

fn current_user() -> io::Result<String> {
    // SAFETY: GetCurrentProcess returns a borrowed pseudo-handle.
    sid(unsafe { GetCurrentProcess() })
}

fn endpoint(user: &str) -> String {
    format!(r"\\.\pipe\girocrab-{user}")
}

pub fn name() -> io::Result<String> {
    Ok(endpoint(&current_user()?))
}

/// Set the protected DACL at creation, never after clients can connect.
pub fn listen(first: bool) -> io::Result<NamedPipeServer> {
    let user = current_user()?;
    let acl: Vec<_> = format!("D:P(A;;GRGW;;;{user})\0").encode_utf16().collect();
    let mut descriptor = null_mut();
    // SAFETY: the NUL-terminated SDDL contains only a system-generated SID.
    // CreateNamedPipe copies the descriptor while both it and attrs are live.
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            acl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let mut attrs = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        let pipe = ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(endpoint(&user), (&raw mut attrs).cast());
        LocalFree(descriptor);
        pipe
    }
}

/// Do not expose a writable client until the server process has been checked.
pub fn connect() -> io::Result<NamedPipeClient> {
    let user = current_user()?;
    let pipe = ClientOptions::new().open(endpoint(&user)).map_err(|e| {
        if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) {
            io::ErrorKind::WouldBlock.into()
        } else {
            e
        }
    })?;
    verify_server(&pipe, &user)?;
    Ok(pipe)
}

fn verify_server(pipe: &NamedPipeClient, user: &str) -> io::Result<()> {
    // SAFETY: the connected pipe stays open throughout. OpenProcess gives us
    // an owned, query-only handle. Any failure to identify the peer fails closed.
    unsafe {
        let mut pid = 0;
        if GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) == 0 {
            return Err(io::Error::last_os_error());
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return Err(io::Error::last_os_error());
        }
        let process = OwnedHandle::from_raw_handle(process);
        if sid(process.as_raw_handle())? != user {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
