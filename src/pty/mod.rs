mod process;
mod resize;
#[cfg(test)]
mod shell;

pub use process::{Pty, PtyEvent};
#[cfg(test)]
pub use shell::Shell;

#[cfg(all(test, windows))]
#[path = "tests/shell.rs"]
mod shell_tests;
