pub mod command_colors;
pub mod flow;
pub mod integration;
mod profile;
#[cfg(windows)]
pub mod projection;
#[cfg(all(test, windows))]
mod tests;

#[allow(unused_imports)]
pub use profile::{Profile, Profiles};
#[cfg(test)]
use uuid::Uuid;

use crate::{
    pty::{Pty, PtyEvent},
    terminal::{Size, Terminal},
};
use alacritty_terminal::event::Event;
use alacritty_terminal::grid::Dimensions;
use anyhow::Result;

use std::sync::{Arc, Mutex};

pub use pocket_terminal_protocol::SessionId;

/// Transport operations used by a desktop projection; a host session has no transport.
pub trait SessionTransport: Send {
    fn input(&self, bytes: Vec<u8>);
    fn resize(&self, size: Size);
}

pub enum SessionEvent {
    Started(Result<Pty, String>),
    Pty(PtyEvent),
    Terminal(Event),
    #[cfg(windows)]
    Remote(Box<projection::Projection>, flow::Permit),
    Warning(String),
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Status {
    Starting,
    Running,
    Terminating,
    Exited,
    Failed(String),
}

/// Host/local session or a silent desktop projection. No window or GPU dependencies.
pub struct Session {
    pub terminal: Terminal,
    pub profile: Profile,
    pub status: Status,
    pub title: String,
    pty: Option<Pty>,
    pending_input: Mutex<Vec<Vec<u8>>>,
    notify: Arc<dyn Fn(SessionEvent) + Send + Sync>,
    integration: integration::Integration,
    pub directory: Option<String>,
    pub fallback_from: Option<String>,
    pub output: Option<Vec<u8>>,
    pub reports: Vec<integration::Report>,
    pub awaiting_restore: bool,
    pub restore_scroll: usize,
    pub history: Vec<String>,
    #[cfg(windows)]
    pub remote: Option<Box<dyn SessionTransport>>,
    terminating: bool,
    forced: bool,
}

impl Session {
    pub fn spawn(
        profile: Profile,
        size: Size,
        notify: impl Fn(SessionEvent) + Send + Sync + 'static,
    ) -> Result<Self> {
        let mut session = Self::waiting(profile, size, notify);
        session.awaiting_restore = false;
        session.launch(None)?;
        Ok(session)
    }

    pub fn waiting(
        profile: Profile,
        size: Size,
        notify: impl Fn(SessionEvent) + Send + Sync + 'static,
    ) -> Self {
        let notify = Arc::new(notify);
        let engine_notify = notify.clone();
        let terminal = Terminal::new(size, move |event| {
            engine_notify(SessionEvent::Terminal(event))
        });
        Self {
            integration: integration::Integration::new(profile.wsl),
            directory: profile.directory.clone(),
            fallback_from: None,
            output: None,
            reports: Vec::new(),
            awaiting_restore: true,
            restore_scroll: 0,
            history: Vec::new(),
            #[cfg(windows)]
            remote: None,
            terminating: false,
            forced: false,
            title: profile.name.clone(),
            profile,
            status: Status::Starting,
            terminal,
            pty: None,
            pending_input: Mutex::new(Vec::new()),
            notify,
        }
    }

    fn launch(&mut self, history_file: Option<&std::path::Path>) -> Result<()> {
        let command = self.integration.command(&self.profile, history_file)?;
        let size = Size {
            cols: self.terminal.term.columns() as u16,
            rows: self.terminal.term.screen_lines() as u16,
        };
        let notify = self.notify.clone();
        std::thread::spawn(move || {
            let output_notify = notify.clone();
            let pty = Pty::spawn_command(command, size, move |event| {
                output_notify(SessionEvent::Pty(event))
            });
            notify(SessionEvent::Started(
                pty.map_err(|error| format!("{error:#}")),
            ));
        });
        Ok(())
    }

    pub fn restore(
        &mut self,
        recovery: crate::persistence::Recovery,
        size: Size,
        scroll: usize,
        memory_lines: usize,
    ) -> Result<Vec<u8>> {
        let crate::persistence::Recovery {
            snapshot,
            history,
            history_file,
        } = recovery;
        snapshot.install(&mut self.terminal, memory_lines)?;
        self.terminal.fresh_shell();
        self.terminal.resize(size);
        let mut separator =
            b"\r\n\x1b[0mPrevious session restored - New shell started\r\n".to_vec();
        if snapshot.truncated {
            separator.extend_from_slice(b"[Older history truncated by retention policy]\r\n");
        }
        if let Some(lost) = &self.fallback_from {
            separator.extend_from_slice(
                format!(
                    "[Directory unavailable: {lost}; using {}]\r\n",
                    self.profile.directory.as_deref().unwrap_or("shell default")
                )
                .as_bytes(),
            );
        }
        self.terminal.feed(&separator);
        self.terminal
            .term
            .scroll_display(alacritty_terminal::grid::Scroll::Delta(
                scroll.min(i32::MAX as usize) as i32,
            ));
        self.awaiting_restore = false;
        self.history = history.clone();
        self.launch(history_file.as_deref())?;
        Ok(separator)
    }

    pub fn process_id(&self) -> Option<u32> {
        if self.status == Status::Exited {
            None
        } else {
            self.pty.as_ref().and_then(Pty::process_id)
        }
    }

    pub fn terminate(&mut self, force: bool) {
        self.terminating = true;
        if force {
            self.forced = true;
            self.pty.take();
            self.status = Status::Exited;
        } else if self.status == Status::Running {
            // Ask the selected shell to exit; never escalate silently.
            self.write(b"\x03exit\r".to_vec());
            self.status = Status::Terminating;
        }
    }

    pub fn write(&self, bytes: Vec<u8>) {
        #[cfg(windows)]
        if let Some(remote) = &self.remote {
            remote.input(bytes);
            return;
        }

        // Preserve early keystrokes and terminal query replies during async startup.
        if self.status == Status::Starting {
            let mut pending = self.pending_input.lock().unwrap();
            if pending.iter().map(Vec::len).sum::<usize>() + bytes.len() <= 64 * 1024 {
                pending.push(bytes);
            } else {
                (self.notify)(SessionEvent::Warning(
                    "Startup input queue is full; input was not sent".into(),
                ));
            }
            return;
        }
        if matches!(self.status, Status::Running | Status::Terminating)
            && let Some(pty) = &self.pty
        {
            pty.write(bytes);
        }
    }

    pub fn resize(&mut self, size: Size) {
        #[cfg(windows)]
        if let Some(remote) = &self.remote {
            remote.resize(size);
            return;
        }
        self.terminal.resize(size);
        if let Some(pty) = &self.pty {
            pty.resize(size);
        }
    }

    pub fn receive(&mut self, event: SessionEvent) {
        match event {
            #[cfg(windows)]
            SessionEvent::Remote(update, _permit) => {
                let projection::Projection {
                    mut terminal,
                    info,
                    history,
                } = *update;
                let mut selection = self.terminal.term.selection.take();
                let mut offset = self.terminal.term.grid().display_offset();
                let previous_history = self.terminal.term.history_size();
                let same_screen = self.terminal.term.columns() == terminal.term.columns()
                    && self.terminal.term.screen_lines() == terminal.term.screen_lines()
                    && self
                        .terminal
                        .term
                        .mode()
                        .contains(alacritty_terminal::term::TermMode::ALT_SCREEN)
                        == terminal
                            .term
                            .mode()
                            .contains(alacritty_terminal::term::TermMode::ALT_SCREEN);
                if same_screen {
                    let scrolled = terminal
                        .term
                        .history_size()
                        .saturating_sub(previous_history);
                    if offset > 0 {
                        offset = offset.saturating_add(scrolled);
                    }
                    selection = selection.and_then(|s| {
                        s.rotate(
                            &terminal.term,
                            &(alacritty_terminal::index::Line(0)
                                ..alacritty_terminal::index::Line(
                                    terminal.term.screen_lines() as i32
                                )),
                            scrolled.min(i32::MAX as usize) as i32,
                        )
                    });
                } else {
                    selection = None;
                    offset = 0;
                }
                terminal.term.selection = selection;
                terminal
                    .term
                    .scroll_display(alacritty_terminal::grid::Scroll::Delta(
                        offset.min(i32::MAX as usize) as i32,
                    ));
                self.terminal = terminal;
                self.title = info.title;
                self.directory = info.directory;
                self.history = history;
                self.status = match info.status.as_str() {
                    "Starting" => Status::Starting,
                    "Running" => Status::Running,
                    "Terminating" => Status::Terminating,
                    "Exited" => Status::Exited,
                    status => Status::Failed(status.into()),
                };
            }
            SessionEvent::Started(Ok(pty)) => {
                if self.forced {
                    drop(pty);
                    self.status = Status::Exited;
                    return;
                }
                use alacritty_terminal::grid::Dimensions;
                pty.resize(Size {
                    cols: self.terminal.term.columns() as u16,
                    rows: self.terminal.term.screen_lines() as u16,
                });
                self.pty = Some(pty);
                if self.status == Status::Starting {
                    self.status = Status::Running;
                }
                if self.terminating {
                    self.write(b"\x03exit\r".to_vec());
                    self.status = Status::Terminating;
                }
                for bytes in self.pending_input.lock().unwrap().drain(..) {
                    self.write(bytes);
                }
            }
            SessionEvent::Started(Err(error)) => self.status = Status::Failed(error),
            SessionEvent::Pty(PtyEvent::Output(bytes)) => {
                let (clean, reports) = self.integration.feed(&bytes);
                for report in &reports {
                    match report {
                        integration::Report::Directory(directory) => {
                            self.directory = Some(directory.clone())
                        }
                        integration::Report::Command(command) => {
                            self.history.push(command.clone());
                            if self.history.len() > 10_000 {
                                self.history.remove(0);
                            }
                        }
                    }
                }
                self.terminal.feed(&clean);
                self.output = Some(clean);
                self.reports.extend(reports);
            }
            SessionEvent::Pty(PtyEvent::Closed) => {
                if matches!(
                    self.status,
                    Status::Running | Status::Starting | Status::Terminating
                ) {
                    self.status = Status::Exited;
                }
            }
            SessionEvent::Pty(PtyEvent::Error(error)) => self.status = Status::Failed(error),
            SessionEvent::Terminal(Event::PtyWrite(text)) => self.write(text.into_bytes()),
            SessionEvent::Terminal(Event::Title(title)) => self.title = title,
            SessionEvent::Terminal(Event::ResetTitle) => self.title = self.profile.name.clone(),
            _ => {}
        }
    }
}
