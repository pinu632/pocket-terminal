use anyhow::{Context, Result};

pub(crate) fn restore_ctrl_c() -> Result<()> {
    use windows_sys::Win32::{
        Foundation::ERROR_INVALID_HANDLE, System::Console::SetConsoleCtrlHandler,
    };
    // SAFETY: a null handler with FALSE restores this process's normal Ctrl+C
    // handling; it neither dereferences a pointer nor signals any process.
    // Match Microsoft's node-pty ConPTY startup before spawning the shell:
    // https://github.com/microsoft/node-pty/blob/main/src/win/conpty.cc
    if unsafe { SetConsoleCtrlHandler(None, 0) } == 0 {
        let error = std::io::Error::last_os_error();
        // A GUI-only process may have no attached parent console.
        if error.raw_os_error() != Some(ERROR_INVALID_HANDLE as i32) {
            return Err(error).context("Could not restore shell Ctrl+C handling");
        }
    }
    Ok(())
}
