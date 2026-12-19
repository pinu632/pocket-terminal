//! Native fallback paint for client areas temporarily exposed during resizing.
use anyhow::{Context, Result};
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
};
use windows_sys::Win32::{
    Foundation::{GetLastError, SetLastError},
    Graphics::Gdi::CreateSolidBrush,
    UI::WindowsAndMessaging::{GCLP_HBRBACKGROUND, SetClassLongPtrW},
};
use winit::{
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};

// This brush belongs to the window class, which can outlive individual windows.
// Windows frees class resources on process exit; never delete it while the class
// is registered. One brush is cached per built-in theme color.
static BACKGROUND_BRUSH: OnceLock<Mutex<HashMap<[u8; 3], isize>>> = OnceLock::new();

pub fn set_opacity(window: &Window, percent: u8) -> Result<()> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongPtrW, LWA_ALPHA, SetLayeredWindowAttributes, SetWindowLongPtrW,
        WS_EX_LAYERED,
    };
    let RawWindowHandle::Win32(handle) = window.window_handle()?.as_raw() else {
        anyhow::bail!("Expected a native Windows window")
    };
    let hwnd = handle.hwnd.get() as _;
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetLastError(0);
        let updated = if percent == 100 {
            style & !(WS_EX_LAYERED as isize)
        } else {
            style | WS_EX_LAYERED as isize
        };
        if SetWindowLongPtrW(hwnd, GWL_EXSTYLE, updated) == 0 && GetLastError() != 0 {
            return Err(std::io::Error::last_os_error()).context("Setting window opacity");
        }
        if percent < 100 {
            anyhow::ensure!(
                SetLayeredWindowAttributes(
                    hwnd,
                    0,
                    (u16::from(percent) * 255 / 100) as u8,
                    LWA_ALPHA
                ) != 0,
                "Could not apply window opacity"
            );
        }
    }
    Ok(())
}

pub fn set_dark_background(window: &Window, [r, g, b]: [u8; 3]) -> Result<()> {
    let RawWindowHandle::Win32(handle) = window.window_handle()?.as_raw() else {
        anyhow::bail!("Expected a native Windows window");
    };
    let color = u32::from(r) | (u32::from(g) << 8) | (u32::from(b) << 16);
    let mut brushes = BACKGROUND_BRUSH
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap();
    let brush = *brushes
        .entry([r, g, b])
        .or_insert_with(|| unsafe { CreateSolidBrush(color) as isize });
    anyhow::ensure!(brush != 0, "Could not allocate native window background");
    // SAFETY: winit's HWND belongs to this process and this UI thread. Only the
    // class background brush changes; winit retains its original window procedure.
    // A zero return can mean success (the previous brush was null), so clear and
    // inspect last-error as required by SetClassLongPtrW's contract.
    unsafe {
        SetLastError(0);
        let previous = SetClassLongPtrW(handle.hwnd.get() as _, GCLP_HBRBACKGROUND, brush);
        if previous == 0 && GetLastError() != 0 {
            return Err(std::io::Error::last_os_error())
                .context("Could not set dark window background");
        }
    }
    Ok(())
}
