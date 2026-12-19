//! All filesystem and SQLite work belongs to one bounded background worker.
mod database;
mod journal;
mod rows;
mod settings;
mod snapshot;
#[cfg(test)]
mod tests;
mod usage;
mod worker;

use crate::{
    session::{Profile, SessionId},
    workspace::Workspace,
};
use anyhow::{Context, Result};
pub use journal::Record;
use serde::{Deserialize, Serialize};
pub use settings::SessionOverrides;
pub use settings::Settings;
pub use snapshot::Snapshot;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedSession {
    pub profile: Profile,
    pub directory: Option<String>,
    pub fallback_from: Option<String>,
    pub scroll: usize,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedWorkspace {
    pub workspace: Workspace,
    pub sessions: HashMap<SessionId, SavedSession>,
    #[serde(default)]
    pub window: Option<WindowState>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WindowState {
    pub width: u32,
    pub height: u32,
    pub x: i32,
    pub y: i32,
    pub maximized: bool,
}
impl SavedWorkspace {
    pub fn exclude_private(&mut self) {
        self.sessions.retain(|_, s| !s.profile.private);
        for named in &mut self.workspace.named {
            named
                .tabs
                .retain(|t| self.sessions.contains_key(&t.session));
            if !named.tabs.iter().any(|t| t.id == named.active) {
                named.active = named
                    .tabs
                    .first()
                    .map_or(crate::workspace::TabId::NONE, |t| t.id);
            }
        }
        self.workspace
            .recently_closed
            .retain(|t| self.sessions.contains_key(&t.session));
        self.workspace
            .detached
            .retain(|t| self.sessions.contains_key(&t.session));
        self.workspace
            .tabs
            .retain(|t| self.sessions.contains_key(&t.session));
        if self.workspace.tabs.is_empty() {
            self.workspace.active = crate::workspace::TabId::NONE;
        }
        if !self
            .workspace
            .tabs
            .iter()
            .any(|t| t.id == self.workspace.active)
            && let Some(tab) = self.workspace.tabs.first()
        {
            self.workspace.active = tab.id;
        }
    }
}
pub enum StorageEvent {
    Restored(SessionId, Result<Recovery, String>),
    Error(String),
    Finished(Result<(), String>),
}
pub struct Recovery {
    pub snapshot: Snapshot,
    pub history: Vec<String>,
    pub history_file: Option<PathBuf>,
}
enum Message {
    Maintenance(
        pocket_terminal_protocol::Request,
        mpsc::Sender<Result<pocket_terminal_protocol::Response, String>>,
    ),
    Register(SessionId, crate::terminal::Size, bool),
    Record(SessionId, Record, Option<crate::session::flow::Permit>),
    Workspace(SavedWorkspace),
    Command(SessionId, String, Option<String>, i64),
    Finish(mpsc::Sender<Result<(), String>>),
    Flush(mpsc::Sender<Result<(), String>>),
    Settings(Settings, mpsc::Sender<Result<(), String>>),
    Usage(mpsc::Sender<Result<pocket_terminal_protocol::StorageUsage, String>>),
    Cleanup(mpsc::Sender<Result<pocket_terminal_protocol::StorageUsage, String>>),
}
pub struct Storage {
    sender: mpsc::SyncSender<Message>,
    failed: Arc<AtomicBool>,
    pub settings: Settings,
}
impl Storage {
    pub fn is_failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }
    /// Called before the event loop; only metadata is loaded here. Histories load on the worker.
    pub fn open(
        root: PathBuf,
        notify: impl Fn(StorageEvent) + Send + 'static,
    ) -> Result<(Self, Option<SavedWorkspace>)> {
        let (sender, receiver) = mpsc::sync_channel(2048); // Output also holds a shared byte/message permit.
        let (ready_tx, ready_rx) = mpsc::channel();
        let failed = Arc::new(AtomicBool::new(false));
        let worker_failed = failed.clone();
        std::thread::Builder::new()
            .name("pocket-storage".into())
            .spawn(move || {
                let result = worker::Worker::open(root);
                match result {
                    Ok(worker) => {
                        let initial = worker
                            .database
                            .load()
                            .map(|image| (worker.settings.clone(), image));
                        match initial {
                            Ok(initial) => {
                                let _ = ready_tx.send(Ok(initial));
                                worker.run(receiver, notify, worker_failed);
                            }
                            Err(error) => {
                                let _ = ready_tx.send(Err(format!("{error:#}")));
                            }
                        }
                    }
                    Err(error) => {
                        let _ = ready_tx.send(Err(format!("{error:#}")));
                    }
                }
            })?;
        let (settings, image) = ready_rx.recv()?.map_err(anyhow::Error::msg)?;
        Ok((
            Self {
                sender,
                failed,
                settings,
            },
            image,
        ))
    }
    fn send(&self, message: Message) -> Result<()> {
        anyhow::ensure!(
            !self.failed.load(Ordering::Relaxed),
            "Persistence is paused after a storage failure; previous recovery files are retained"
        );
        if self.sender.try_send(message).is_err() {
            self.failed.store(true, Ordering::Relaxed);
            anyhow::bail!(
                "Persistence queue is full or unavailable; restart after checking storage. Existing checkpoints are retained"
            );
        }
        Ok(())
    }
    pub fn register(
        &self,
        id: SessionId,
        size: crate::terminal::Size,
        restore: bool,
        private: bool,
    ) -> Result<()> {
        if private {
            return Ok(());
        }
        self.send(Message::Register(id, size, restore))
    }
    pub fn record(&self, id: SessionId, record: Record, private: bool) -> Result<()> {
        if private || !self.settings.for_session(id).persist_output {
            return Ok(());
        }
        self.send(Message::Record(id, record, None))
    }
    pub fn record_output(
        &self,
        id: SessionId,
        bytes: Vec<u8>,
        private: bool,
        permit: Option<crate::session::flow::Permit>,
    ) -> Result<()> {
        if private || !self.settings.for_session(id).persist_output {
            return Ok(());
        }
        self.send(Message::Record(id, Record::Output(bytes), permit))
    }
    pub fn save(&self, mut image: SavedWorkspace) -> Result<()> {
        image.exclude_private();
        self.send(Message::Workspace(image))
    }
    pub fn command(
        &self,
        id: SessionId,
        command: String,
        directory: Option<String>,
        private: bool,
    ) -> Result<()> {
        if private || !self.settings.for_session(id).persist_commands {
            return Ok(());
        }
        self.send(Message::Command(id, command, directory, now()))
    }
    pub fn update_settings(&mut self, settings: Settings) -> Result<()> {
        settings.validate()?;
        let (tx, rx) = mpsc::channel();
        self.sender
            .try_send(Message::Settings(settings.clone(), tx))
            .context("Storage settings queue unavailable")?;
        rx.recv()?.map_err(anyhow::Error::msg)?;
        self.settings = settings;
        Ok(())
    }
    pub fn maintenance(
        &self,
        request: pocket_terminal_protocol::Request,
    ) -> Result<pocket_terminal_protocol::Response> {
        let (tx, rx) = mpsc::channel();
        self.sender
            .try_send(Message::Maintenance(request, tx))
            .context("Storage maintenance queue unavailable")?;
        rx.recv()?.map_err(anyhow::Error::msg)
    }
    pub fn usage(&self, cleanup: bool) -> Result<pocket_terminal_protocol::StorageUsage> {
        let (tx, rx) = mpsc::channel();
        let message = if cleanup {
            Message::Cleanup(tx)
        } else {
            Message::Usage(tx)
        };
        self.sender
            .try_send(message)
            .context("Storage maintenance queue unavailable")?;
        rx.recv()?.map_err(anyhow::Error::msg)
    }
    pub fn flush(&self) -> Result<()> {
        let (tx, rx) = mpsc::channel();
        self.send(Message::Flush(tx))?;
        rx.recv()?.map_err(anyhow::Error::msg)
    }
    pub fn finish(&self) -> Result<()> {
        anyhow::ensure!(
            !self.failed.load(Ordering::Relaxed),
            "Workspace could not be fully saved; existing recovery data was retained"
        );
        let (tx, rx) = mpsc::channel();
        self.sender
            .send(Message::Finish(tx))
            .context("Storage worker stopped")?;
        rx.recv()?.map_err(anyhow::Error::msg)
    }
    pub fn finish_async(&self, notify: impl FnOnce(StorageEvent) + Send + 'static) -> Result<()> {
        let (tx, rx) = mpsc::channel();
        self.send(Message::Finish(tx))?;
        std::thread::spawn(move || {
            notify(StorageEvent::Finished(
                rx.recv().unwrap_or_else(|e| Err(e.to_string())),
            ))
        });
        Ok(())
    }
    pub fn default_root() -> Result<PathBuf> {
        Ok(PathBuf::from(
            std::env::var_os("LOCALAPPDATA")
                .context("LOCALAPPDATA is not set; use --data-dir PATH")?,
        )
        .join("PocketTerminal"))
    }
}
pub(super) fn key(id: SessionId) -> String {
    serde_json::to_string(&id)
        .unwrap()
        .trim_matches('"')
        .to_owned()
}
pub(super) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
