//! A host-owned tray icon keeps background sessions visible after the UI closes.
use std::{
    path::PathBuf,
    sync::{
        OnceLock,
        atomic::{AtomicIsize, Ordering},
    },
};
use windows_sys::Win32::{
    Foundation::*,
    UI::{Shell::*, WindowsAndMessaging::*},
};
static ROOT: OnceLock<PathBuf> = OnceLock::new();
static WINDOW: AtomicIsize = AtomicIsize::new(0);
const CALLBACK: u32 = WM_APP + 1;
unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == CALLBACK && matches!(lparam as u32, WM_LBUTTONDBLCLK | WM_RBUTTONUP) {
        if let (Some(root), Ok(executable)) = (ROOT.get(), std::env::current_exe()) {
            if let Ok(pipe) = super::pipe::name(root) {
                let class: Vec<u16> = format!(
                    "PocketTerminal.Window.{:08x}\0",
                    crc32fast::hash(pipe.as_bytes())
                )
                .encode_utf16()
                .collect();
                // SAFETY: the class string is nul-terminated and FindWindow returns an OS handle.
                unsafe {
                    let window = FindWindowW(class.as_ptr(), std::ptr::null());
                    if !window.is_null() {
                        ShowWindow(
                            window,
                            if IsIconic(window) != 0 {
                                SW_RESTORE
                            } else {
                                SW_SHOW
                            },
                        );
                        SetForegroundWindow(window);
                        return 0;
                    }
                }
            }
            use std::os::windows::process::CommandExt;
            let _ = std::process::Command::new(executable.with_file_name("pocket-terminal.exe"))
                .arg("--data-dir")
                .arg(root)
                .creation_flags(0x08000000)
                .spawn();
        }
        return 0;
    }
    if message == WM_DESTROY {
        // SAFETY: Called on the owning tray thread during normal host shutdown.
        unsafe {
            PostQuitMessage(0);
        }
        return 0;
    }
    // SAFETY: Forward messages not handled by our hidden window to the OS.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}
pub fn start(root: PathBuf) -> std::thread::JoinHandle<()> {
    let _ = ROOT.set(root);
    let (ready, waiting) = std::sync::mpsc::sync_channel(1);
    let thread = std::thread::spawn(move || {
        // SAFETY: Class, window and icon data live for the host lifetime on this thread.
        unsafe {
            let name: Vec<u16> = "PocketTerminal.Host.Tray\0".encode_utf16().collect();
            let class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                lpszClassName: name.as_ptr(),
                ..std::mem::zeroed()
            };
            if RegisterClassW(&class) == 0 {
                return;
            }
            let hwnd = CreateWindowExW(
                0,
                name.as_ptr(),
                name.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            if hwnd.is_null() {
                return;
            }
            WINDOW.store(hwnd as isize, Ordering::Release);
            let mut data: NOTIFYICONDATAW = std::mem::zeroed();
            data.cbSize = std::mem::size_of_val(&data) as u32;
            data.hWnd = hwnd;
            data.uID = 1;
            data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
            data.uCallbackMessage = CALLBACK;
            data.hIcon = LoadIconW(std::ptr::null_mut(), IDI_APPLICATION);
            for (i, c) in "PocketTerminal background host - open to manage sessions"
                .encode_utf16()
                .enumerate()
            {
                data.szTip[i] = c;
            }
            Shell_NotifyIconW(NIM_ADD, &data);
            let _ = ready.send(());
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            Shell_NotifyIconW(NIM_DELETE, &data);
            WINDOW.store(0, Ordering::Release);
        }
    });
    // An immediately closed desktop can stop the host before tray creation ends.
    // Wait until WM_CLOSE has a window to target (or tray setup has failed).
    let _ = waiting.recv();
    thread
}
pub fn stop(thread: std::thread::JoinHandle<()>) {
    let window = WINDOW.load(Ordering::Acquire);
    if window != 0 {
        // SAFETY: This posts to the host-owned tray window; destruction runs on its thread.
        unsafe {
            PostMessageW(window as HWND, WM_CLOSE, 0, 0);
        }
    }
    let _ = thread.join();
}
