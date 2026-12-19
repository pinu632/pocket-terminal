#![cfg_attr(windows, windows_subsystem = "windows")]
mod host;
use pocket_terminal_core::{persistence, pty, session, terminal, workspace};
fn main() -> anyhow::Result<()> {
    host::run()
}
