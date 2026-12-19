//! Native corner preference, with region clipping for older Windows versions.
use anyhow::{Context, Result, ensure};
use windows_sys::Win32::{
    Foundation::RECT,
    Graphics::{
        Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute},
        Gdi::{CreateRoundRectRgn, DeleteObject, SetWindowRgn},
    },
    UI::WindowsAndMessaging::GetWindowRect,
};
use winit::{
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};

pub(crate) struct WindowCorners {
    native: bool,
    applied: Option<(i32, i32, i32, bool)>,
}

impl WindowCorners {
    pub fn new(window: &Window) -> Result<Self> {
        let RawWindowHandle::Win32(handle) = window.window_handle()?.as_raw() else {
            anyhow::bail!("Expected a Windows window");
        };
        let preference = DWMWCP_ROUND;
        // SAFETY: HWND belongs to this UI thread; the pointer and its exact size
        // refer to a live DWM_WINDOW_CORNER_PREFERENCE for the duration of the call.
        let result = unsafe {
            DwmSetWindowAttribute(
                handle.hwnd.get() as _,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                (&preference as *const i32).cast(),
                size_of::<i32>() as u32,
            )
        };
        let mut corners = Self {
            native: result >= 0,
            applied: None,
        };
        corners.update(window)?;
        Ok(corners)
    }

    pub fn update(&mut self, window: &Window) -> Result<()> {
        // DWM handles maximize/restore and DPI itself. Windows 10 does not
        // support this preference, so use a window region there instead.
        if self.native || window.is_minimized() == Some(true) {
            return Ok(());
        }
        let RawWindowHandle::Win32(handle) = window.window_handle()?.as_raw() else {
            anyhow::bail!("Expected a Windows window");
        };
        let hwnd = handle.hwnd.get() as _;
        let mut bounds = RECT::default();
        // SAFETY: valid owned HWND and writable RECT on the current thread.
        ensure!(
            unsafe { GetWindowRect(hwnd, &mut bounds) } != 0,
            "Could not read window bounds"
        );
        let width = bounds.right - bounds.left;
        let height = bounds.bottom - bounds.top;
        let diameter = (16.0 * window.scale_factor()).round() as i32;
        let signature = (width, height, diameter, window.is_maximized());
        if self.applied == Some(signature) || width <= 0 || height <= 0 {
            return Ok(());
        }
        if signature.3 {
            // SAFETY: a null region restores the full rectangular window.
            ensure!(
                unsafe { SetWindowRgn(hwnd, std::ptr::null_mut(), 1) } != 0,
                "Could not reset window corners"
            );
        } else {
            // SAFETY: dimensions are finite physical pixels in window coordinates.
            let region =
                unsafe { CreateRoundRectRgn(0, 0, width + 1, height + 1, diameter, diameter) };
            ensure!(!region.is_null(), "Could not create rounded window region");
            // SAFETY: Windows takes ownership of region only on success. On
            // failure it remains ours and must be deleted to avoid a GDI leak.
            if unsafe { SetWindowRgn(hwnd, region, 1) } == 0 {
                let error = std::io::Error::last_os_error();
                unsafe {
                    DeleteObject(region);
                }
                return Err(error).context("Could not apply rounded window corners");
            }
        }
        self.applied = Some(signature);
        Ok(())
    }
}
