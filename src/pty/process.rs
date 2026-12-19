use super::resize::ResizeQueue;
#[cfg(test)]
use super::shell::{Shell, shell_command};
use crate::terminal::Size;
use anyhow::{Context, Result};
use portable_pty::{ChildKiller, CommandBuilder, PtySize, native_pty_system};
use std::{
    io::{Read, Write},
    sync::{Arc, Mutex, mpsc},
    thread,
};

// Creating a pseudoconsole changes a process-wide, inheritable Ctrl+C flag.
// Serialize creation and spawning so concurrent sessions inherit the corrected flag.
#[cfg(windows)]
static CONPTY_STARTUP: Mutex<()> = Mutex::new(());

#[derive(Debug)]
pub enum PtyEvent {
    Output(Vec<u8>),
    Closed,
    Error(String),
    Warning(String),
}

pub struct Pty {
    resize: ResizeQueue,
    process_id: Option<u32>,
    input: Option<mpsc::SyncSender<Vec<u8>>>,
    killer: Box<dyn ChildKiller + Send + Sync>,
    notify: Arc<dyn Fn(PtyEvent) + Send + Sync>,
}
impl Pty {
    #[cfg(test)]
    pub fn spawn(
        shell: Shell,
        size: Size,
        notify: impl Fn(PtyEvent) + Send + Sync + 'static,
    ) -> Result<Self> {
        Self::spawn_command(shell_command(shell), size, notify)
    }

    pub fn spawn_command(
        mut command: CommandBuilder,
        size: Size,
        notify: impl Fn(PtyEvent) + Send + Sync + 'static,
    ) -> Result<Self> {
        #[cfg(windows)]
        let startup = CONPTY_STARTUP.lock().unwrap();
        let pair = native_pty_system()
            .openpty(pty_size(size))
            .context("Could not open ConPTY")?;
        #[cfg(windows)]
        crate::platform::windows::console::restore_ctrl_c()?;
        command.env("TERM", "xterm-256color");
        let mut reader = pair.master.try_clone_reader()?;
        let mut writer = pair.master.take_writer()?;
        let mut child = pair
            .slave
            .spawn_command(command)
            .context("Could not start the shell")?;
        drop(pair.slave);
        #[cfg(windows)]
        drop(startup);
        let process_id = child.process_id();
        let killer = child.clone_killer();
        let notify = Arc::new(notify);
        let resize_notify = notify.clone();
        let output_notify = notify.clone();
        thread::spawn(move || {
            let mut buffer = [0u8; 16 * 1024];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(count) => output_notify(PtyEvent::Output(buffer[..count].to_vec())),
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(error) => {
                        output_notify(PtyEvent::Error(format!("Reading shell output: {error}")));
                        break;
                    }
                }
            }
            output_notify(PtyEvent::Closed);
        });
        let (input, receiver) = mpsc::sync_channel::<Vec<u8>>(128);
        let input_notify = notify.clone();
        thread::spawn(move || {
            while let Ok(bytes) = receiver.recv() {
                if let Err(error) = writer.write_all(&bytes).and_then(|()| writer.flush()) {
                    input_notify(PtyEvent::Error(format!("Writing to the shell: {error}")));
                    break;
                }
            }
        });
        let resize = ResizeQueue::default();
        let resize_worker = resize.clone();
        thread::spawn(move || {
            // This worker exclusively owns the master. ResizePseudoConsole and
            // ClosePseudoConsole can block; neither is called on the UI thread.
            let master = pair.master;
            while let Some(size) = resize_worker.receive() {
                if let Err(error) = master.resize(pty_size(size)) {
                    resize_notify(PtyEvent::Error(format!("Resizing shell: {error}")));
                }
            }
            drop(master);
        });
        let exit_resize = resize.clone();
        // ConPTY can keep its output pipe open after the shell exits. Close the
        // pseudoconsole here while the reader continues draining its final output.
        thread::spawn(move || {
            let _ = child.wait();
            exit_resize.close();
        });
        Ok(Self {
            resize,
            process_id,
            input: Some(input),
            killer,
            notify,
        })
    }
    pub fn process_id(&self) -> Option<u32> {
        self.process_id
    }
    pub fn write(&self, bytes: Vec<u8>) {
        if let Some(input) = &self.input
            && input.try_send(bytes).is_err()
        {
            (self.notify)(PtyEvent::Warning(
                "Shell input queue is full or disconnected; input was not sent".into(),
            ));
        }
    }
    pub fn resize(&self, size: Size) {
        self.resize.send(size);
    }
}
impl Drop for Pty {
    fn drop(&mut self) {
        self.input.take();
        let _ = self.killer.kill();
        self.resize.close();
    }
}

fn pty_size(size: Size) -> PtySize {
    PtySize {
        rows: size.rows,
        cols: size.cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

#[cfg(all(test, windows))]
#[path = "tests/process.rs"]
mod tests;
