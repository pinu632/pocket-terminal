#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod api_client;
mod app;
mod curl;
#[cfg(windows)]
#[allow(dead_code)]
#[path = "host/pipe.rs"]
mod host_pipe;
mod input;
#[cfg(windows)]
mod remote;
mod web_preview;
use pocket_terminal_core::persistence;
mod platform;
use pocket_terminal_core::pty;
mod rendering;
use pocket_terminal_core::session;
use pocket_terminal_core::terminal;
mod ui;
use pocket_terminal_core::workspace;

fn main() -> anyhow::Result<()> {
    app::run()
}
