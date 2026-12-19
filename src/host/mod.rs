#[cfg(windows)]
pub mod pipe;
#[cfg(windows)]
mod server;
#[cfg(windows)]
mod tray;

#[cfg(windows)]
pub fn run() -> anyhow::Result<()> {
    server::run()
}
#[cfg(not(windows))]
pub fn run() -> anyhow::Result<()> {
    anyhow::bail!("The live session host requires Windows")
}
