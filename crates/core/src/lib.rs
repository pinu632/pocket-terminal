//! Session, PTY, terminal and durable storage code. No window or GPU dependency.
#[cfg(windows)]
#[path = "../../../src/platform/windows/console.rs"]
pub mod console;
#[path = "../../../src/persistence/mod.rs"]
pub mod persistence;
#[path = "../../../src/pty/mod.rs"]
pub mod pty;
#[path = "../../../src/session/mod.rs"]
pub mod session;
#[path = "../../../src/terminal/mod.rs"]
pub mod terminal;
#[path = "../../../src/workspace/mod.rs"]
pub mod workspace;
pub mod platform {
    #[cfg(windows)]
    pub mod windows {
        pub use crate::console;
    }
}
#[cfg(test)]
#[path = "../../../src/input/keyboard.rs"]
pub(crate) mod test_keyboard;
#[cfg(test)]
mod input {
    pub(crate) use crate::test_keyboard as keyboard;
}
