//! Local-only byte pipes protected by the current user's SID.
use anyhow::{Context, Result, ensure};
use std::{
    fs::File,
    os::windows::io::{AsRawHandle, FromRawHandle},
    path::Path,
};
use windows_sys::Win32::{
    Foundation::*,
    Security::{Authorization::*, *},
    Storage::FileSystem::*,
    System::{Pipes::*, Threading::*},
};

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

pub fn user_sid() -> Result<String> {
    // SAFETY: token and SID buffers remain alive through the calls; OS allocations are freed.
    unsafe {
        let mut token = std::ptr::null_mut();
        ensure!(
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) != 0,
            "OpenProcessToken: {}",
            std::io::Error::last_os_error()
        );
        let mut needed = 0;
        GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut needed);
        let mut buffer = vec![0usize; (needed as usize).div_ceil(std::mem::size_of::<usize>())];
        let ok = GetTokenInformation(
            token,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            needed,
            &mut needed,
        );
        CloseHandle(token);
        ensure!(ok != 0, "GetTokenInformation failed");
        let user = &*(buffer.as_ptr().cast::<TOKEN_USER>());
        let mut sid = std::ptr::null_mut();
        ensure!(
            ConvertSidToStringSidW(user.User.Sid, &mut sid) != 0,
            "ConvertSidToStringSid failed"
        );
        let mut length = 0;
        while *sid.add(length) != 0 {
            length += 1;
        }
        let result = String::from_utf16_lossy(std::slice::from_raw_parts(sid, length));
        LocalFree(sid.cast());
        Ok(result)
    }
}

pub fn name(root: &Path) -> Result<String> {
    let root = root
        .canonicalize()
        .context("Resolving host data directory")?;
    // Stable across host and desktop processes; do not depend on randomized hashers.
    let key = root.to_string_lossy().to_lowercase();
    let a = crc32fast::hash(key.as_bytes());
    Ok(format!(r"\\.\pipe\PocketTerminal-{}-{a:08x}", user_sid()?))
}

pub fn create(name: &str, first: bool) -> Result<File> {
    let descriptor = wide(&format!("D:P(A;;GA;;;{})", user_sid()?));
    // SAFETY: the security descriptor is valid until CreateNamedPipeW returns.
    unsafe {
        let mut security = std::ptr::null_mut();
        ensure!(
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                descriptor.as_ptr(),
                1,
                &mut security,
                std::ptr::null_mut()
            ) != 0,
            "Creating pipe DACL failed"
        );
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: security,
            bInheritHandle: 0,
        };
        let handle = CreateNamedPipeW(
            wide(name).as_ptr(),
            PIPE_ACCESS_DUPLEX
                | if first {
                    FILE_FLAG_FIRST_PIPE_INSTANCE
                } else {
                    0
                },
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            8,
            65536,
            65536,
            0,
            &attributes,
        );
        LocalFree(security);
        ensure!(
            handle != INVALID_HANDLE_VALUE,
            "Creating session pipe: {}",
            std::io::Error::last_os_error()
        );
        Ok(File::from_raw_handle(handle))
    }
}
pub fn accept(file: &File) -> Result<()> {
    // SAFETY: File owns a live pipe handle; this call runs on the listener thread.
    unsafe {
        if ConnectNamedPipe(file.as_raw_handle(), std::ptr::null_mut()) == 0 {
            ensure!(
                GetLastError() == ERROR_PIPE_CONNECTED,
                "Connecting session pipe: {}",
                std::io::Error::last_os_error()
            );
        }
    }
    Ok(())
}
#[allow(dead_code)]
pub fn connect(name: &str) -> Result<File> {
    // Prevent a pipe server from impersonating the desktop's token.
    use std::os::windows::fs::OpenOptionsExt;
    Ok(std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION)
        .open(name)?)
}
