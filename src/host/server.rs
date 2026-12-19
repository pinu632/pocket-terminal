#[path = "requests.rs"]
mod requests;
use crate::{
    persistence::{Record, SavedSession, SavedWorkspace, Snapshot, Storage, StorageEvent},
    session::{Profile, Session, SessionEvent, SessionId, Status},
    terminal::Size,
};
use anyhow::{Context, Result, ensure};
use pocket_terminal_protocol::{self as wire, Envelope, Request, Response, SessionInfo, Update};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};
use uuid::Uuid;

enum Event {
    Session(
        SessionId,
        SessionEvent,
        Option<crate::session::flow::Permit>,
    ),
    Storage(StorageEvent),
    Rpc(Uuid, Envelope, mpsc::SyncSender<Response>),
    Disconnected(Uuid),
}
struct Hosted {
    session: Session,
    sequence: u64,
    detached: bool,
    created: u64,
    activity: u64,
    detached_at: Option<u64>,
    output_bytes: u64,
    engine_events: Arc<Mutex<Vec<SessionEvent>>>,
}
impl Hosted {
    fn info(&self, id: SessionId) -> SessionInfo {
        SessionInfo {
            id,
            profile: serde_json::to_value(&self.session.profile).unwrap(),
            title: self.session.title.clone(),
            directory: self.session.directory.clone(),
            status: match &self.session.status {
                Status::Starting => "Starting".into(),
                Status::Running => "Running".into(),
                Status::Terminating => "Terminating".into(),
                Status::Exited => "Exited".into(),
                Status::Failed(e) => format!("Failed: {e}"),
            },
            process_id: self.session.process_id(),
            output_bytes: self.output_bytes,
            detached: self.detached,
            created_at: self.created,
            last_activity_at: self.activity,
            detached_at: self.detached_at,
        }
    }
    fn live(&self) -> bool {
        matches!(
            self.session.status,
            Status::Starting | Status::Running | Status::Terminating
        )
    }
}
struct Host {
    id: Uuid,
    root: PathBuf,
    storage: Storage,
    image: Option<SavedWorkspace>,
    sessions: HashMap<SessionId, Hosted>,
    clients: HashSet<Uuid>,
    screens: HashMap<Uuid, HashMap<SessionId, (u64, Value)>>,
    // Bounded cache for idempotent lifecycle retries. Create also deduplicates by session ID.
    completed: VecDeque<(Uuid, Response)>,
    sender: mpsc::SyncSender<Event>,
    warning: Option<String>,
    saved_metadata: Vec<u8>,
}
fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn size(cols: u16, rows: u16) -> Result<Size> {
    ensure!(
        cols > 0 && cols <= 1000 && rows > 0 && rows <= 1000,
        "Invalid terminal size"
    );
    Ok(Size { cols, rows })
}

pub fn run() -> Result<()> {
    let mut args = std::env::args().skip(1);
    ensure!(
        args.next().as_deref() == Some("--data-dir"),
        "Host requires --data-dir PATH"
    );
    let root = PathBuf::from(args.next().context("Missing host data directory")?);
    std::fs::create_dir_all(&root)?;
    // Lock remains held through storage flush; simultaneous launches cannot own this workspace.
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join("host.lock"))?;
    lock.try_lock()
        .context("A host already owns this data directory")?;
    let name = super::pipe::name(&root)?;
    let first = super::pipe::create(&name, true)?;
    let (sender, receiver) = mpsc::sync_channel(256);
    let storage_sender = sender.clone();
    let (storage, image) = Storage::open(root.clone(), move |event| {
        let _ = storage_sender.send(Event::Storage(event));
    })?;
    let mut host = Host {
        id: Uuid::new_v4(),
        root: root.clone(),
        storage,
        image,
        sessions: HashMap::new(),
        clients: HashSet::new(),
        screens: HashMap::new(),
        completed: VecDeque::new(),
        sender: sender.clone(),
        warning: None,
        saved_metadata: Vec::new(),
    };
    host.restore()?;
    std::thread::spawn(move || {
        let mut pipe = first;
        loop {
            if super::pipe::accept(&pipe).is_err() {
                // A client can close before ConnectNamedPipe observes its connection.
                // Replace that instance instead of taking down the listener.
                match super::pipe::create(&name, false) {
                    Ok(next) => {
                        pipe = next;
                        continue;
                    }
                    Err(_) => break,
                }
            }
            let connection = Uuid::new_v4();
            let client_sender = sender.clone();
            std::thread::spawn(move || {
                let mut pipe = pipe;
                let result = (|| -> Result<()> {
                    let hello: Envelope = wire::read_frame(&mut pipe)?;
                    match hello.request {
                        Request::Hello { version } if version == wire::VERSION => {}
                        Request::Hello { version } => {
                            wire::write_frame(
                                &mut pipe,
                                &Response::Error(format!(
                                    "Incompatible host protocol: desktop {version}, host {}. Finish existing sessions before upgrading both executables, or use a separate --data-dir PATH",
                                    wire::VERSION
                                )),
                            )?;
                            // Wait for the client to read the rejection before closing.
                            pipe.sync_all()?;
                            return Ok(());
                        }
                        _ => {
                            wire::write_frame(
                                &mut pipe,
                                &Response::Error("Handshake required".into()),
                            )?;
                            pipe.sync_all()?;
                            return Ok(());
                        }
                    }
                    let mut envelope = hello;
                    loop {
                        let (tx, rx) = mpsc::sync_channel(1);
                        client_sender.send(Event::Rpc(connection, envelope, tx))?;
                        wire::write_frame(&mut pipe, &rx.recv()?)?;
                        envelope = wire::read_frame(&mut pipe)?;
                    }
                })();
                let _ = result;
                let _ = client_sender.send(Event::Disconnected(connection));
            });
            match super::pipe::create(&name, false) {
                Ok(next) => pipe = next,
                Err(_) => break,
            }
        }
    });
    let tray = super::tray::start(root);
    let started = Instant::now();
    let mut had_client = false;
    let mut metadata_at = Instant::now();
    let shutdown = loop {
        match receiver.recv_timeout(Duration::from_millis(250)) {
            Ok(Event::Rpc(client, envelope, reply)) => {
                let cached = host
                    .completed
                    .iter()
                    .find(|(id, _)| *id == envelope.id)
                    .map(|(_, r)| r.clone());
                let lifecycle = matches!(
                    envelope.request,
                    Request::Create { .. }
                        | Request::Watch { .. }
                        | Request::Attach(_)
                        | Request::Detach(_)
                        | Request::Terminate { .. }
                        | Request::Close { .. }
                );
                let response = cached.unwrap_or_else(|| {
                    host.request(client, envelope.request)
                        .unwrap_or_else(|e| Response::Error(format!("{e:#}")))
                });
                if lifecycle {
                    host.completed.push_back((envelope.id, response.clone()));
                    if host.completed.len() > 512 {
                        host.completed.pop_front();
                    }
                }
                let _ = reply.send(response);
            }
            Ok(Event::Session(id, event, permit)) => {
                if let Err(error) = host.session_event(id, event, permit) {
                    host.warning = Some(format!("{error:#}"));
                }
            }
            Ok(Event::Storage(event)) => {
                if let Err(error) = host.storage_event(event) {
                    host.warning = Some(format!("{error:#}"));
                }
            }
            Ok(Event::Disconnected(id)) => {
                host.clients.remove(&id);
                host.screens.remove(&id);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break Ok(()),
        }
        had_client |= !host.clients.is_empty();
        if metadata_at.elapsed()
            >= Duration::from_millis(host.storage.settings.metadata_debounce_ms)
        {
            if let Err(error) = host.cleanup_idle_detached().and_then(|()| host.save()) {
                host.warning = Some(format!("{error:#}"));
            }
            metadata_at = Instant::now();
        }
        if (had_client || started.elapsed() > Duration::from_secs(5))
            && host.clients.is_empty()
            && !host.sessions.values().any(Hosted::live)
        {
            // The startup grace only protects a desktop that has not connected yet.
            // Once all desktops and live shells are gone, storage errors must not
            // leave an orphan host. Attempt both saves and retain recovery files;
            // report a failed save through the process exit status.
            let save = host.save();
            let finish = host.storage.finish();
            break save.and(finish);
        }
    };
    super::tray::stop(tray);
    drop(lock);
    shutdown
}
impl Host {
    fn create(
        &mut self,
        id: SessionId,
        mut profile: Profile,
        size: Size,
        saved: Option<SavedSession>,
    ) -> Result<()> {
        if self.sessions.contains_key(&id) {
            return Ok(());
        }
        self.storage.settings.configure_command_color(&mut profile);
        let fallback = crate::session::integration::restore_directory(
            &mut profile,
            saved.as_ref().and_then(|s| s.directory.as_deref()),
        );
        let sender = self.sender.clone();
        let engine_events = Arc::new(Mutex::new(Vec::new()));
        let pending_events = engine_events.clone();
        let notify = move |event| {
            // Engine callbacks run on this host thread. Sending them through its
            // bounded receiver would deadlock on a chunk containing many queries.
            if matches!(
                &event,
                SessionEvent::Terminal(_)
                    | SessionEvent::Warning(_)
                    | SessionEvent::Pty(crate::pty::PtyEvent::Warning(_))
            ) {
                pending_events.lock().unwrap().push(event);
                return;
            }
            let permit = if let SessionEvent::Pty(crate::pty::PtyEvent::Output(bytes)) = &event {
                Some(crate::session::flow::Budget::global().acquire(bytes.len()))
            } else {
                None
            };
            let _ = sender.send(Event::Session(id, event, permit));
        };
        let restore = saved.is_some();
        let mut session = if restore {
            Session::waiting(profile, size, notify)
        } else {
            Session::spawn(profile, size, notify)?
        };
        session.fallback_from = fallback;
        if let Some(saved) = saved {
            session.directory = saved.directory;
            session.restore_scroll = saved.scroll;
        }
        session
            .terminal
            .term
            .grid_mut()
            .update_history(self.storage.settings.for_session(id).memory_lines);
        self.storage
            .register(id, size, restore, session.profile.private)?;
        self.sessions.insert(
            id,
            Hosted {
                session,
                sequence: 1,
                detached: false,
                created: now(),
                activity: now(),
                detached_at: None,
                output_bytes: 0,
                engine_events,
            },
        );
        if let Some(image) = &mut self.image {
            if !image
                .workspace
                .tabs
                .iter()
                .chain(&image.workspace.detached)
                .chain(&image.workspace.recently_closed)
                .chain(image.workspace.named.iter().flat_map(|w| &w.tabs))
                .any(|t| t.session == id)
            {
                image.workspace.add(id);
            }
        } else {
            self.image = Some(SavedWorkspace {
                workspace: crate::workspace::Workspace::new(id),
                sessions: HashMap::new(),
                window: None,
            });
        }
        self.save()
    }
    fn restore(&mut self) -> Result<()> {
        if !self.storage.settings.restore_workspace {
            if let Some(image) = &mut self.image {
                image.workspace.detached.append(&mut image.workspace.tabs);
            }
            return Ok(());
        }

        if let Some(image) = self.image.clone() {
            for tab in image.workspace.tabs.iter().chain(&image.workspace.detached) {
                if let Some(saved) = image.sessions.get(&tab.session) {
                    // Explicitly detached work is recoverable after host failure, but is not restarted unattended.
                    if image
                        .workspace
                        .detached
                        .iter()
                        .any(|t| t.session == tab.session)
                    {
                        continue;
                    }
                    self.create(
                        tab.session,
                        saved.profile.clone(),
                        Size {
                            cols: 100,
                            rows: 30,
                        },
                        Some(saved.clone()),
                    )?;
                }
            }
        }
        Ok(())
    }
    fn cleanup_idle_detached(&mut self) -> Result<()> {
        let seconds = self.storage.settings.idle_detached_seconds;
        if seconds == 0 {
            return Ok(());
        }
        let now = now();
        let eligible: HashSet<_> = self
            .sessions
            .iter()
            .filter(|(_, s)| s.detached && !s.live() && now.saturating_sub(s.activity) >= seconds)
            .map(|(id, _)| *id)
            .collect();
        if eligible.is_empty() {
            return Ok(());
        }
        if let Some(image) = &mut self.image {
            let mut retained = Vec::new();
            for tab in image.workspace.detached.drain(..) {
                if eligible.contains(&tab.session) {
                    image.workspace.recently_closed.push(tab);
                } else {
                    retained.push(tab);
                }
            }
            image.workspace.detached = retained;
            let excess = image
                .workspace
                .recently_closed
                .len()
                .saturating_sub(self.storage.settings.recent_limit);
            image.workspace.recently_closed.drain(..excess);
        }
        for id in &eligible {
            self.sessions.remove(id);
        }
        self.save()
    }
    fn save(&mut self) -> Result<()> {
        if let Some(image) = &mut self.image {
            let referenced: HashSet<_> = image
                .workspace
                .tabs
                .iter()
                .chain(&image.workspace.detached)
                .chain(&image.workspace.recently_closed)
                .chain(image.workspace.named.iter().flat_map(|w| &w.tabs))
                .map(|t| t.session)
                .collect();
            self.sessions
                .retain(|id, s| referenced.contains(id) || s.live());
            image.sessions.retain(|id, _| referenced.contains(id));
            for (id, hosted) in &self.sessions {
                image.sessions.insert(
                    *id,
                    SavedSession {
                        profile: hosted.session.profile.clone(),
                        directory: hosted.session.directory.clone(),
                        fallback_from: hosted.session.fallback_from.clone(),
                        scroll: image.sessions.get(id).map_or(0, |s| s.scroll),
                    },
                );
            }
            let mut saved = image.clone();
            saved.exclude_private();
            let bytes = serde_json::to_vec(&serde_json::to_value(&saved)?)?;
            if bytes != self.saved_metadata {
                self.storage.save(saved)?;
                self.saved_metadata = bytes;
            }
        }
        Ok(())
    }
    fn session_event(
        &mut self,
        id: SessionId,
        event: SessionEvent,
        permit: Option<crate::session::flow::Permit>,
    ) -> Result<()> {
        let Some(hosted) = self.sessions.get_mut(&id) else {
            return Ok(());
        };
        if let SessionEvent::Warning(error)
        | SessionEvent::Pty(crate::pty::PtyEvent::Warning(error)) = event
        {
            self.warning = Some(error);
            return Ok(());
        }
        match event {
            SessionEvent::Terminal(event) => terminal_event(hosted, event, &self.storage.settings),
            event => hosted.session.receive(event),
        }
        loop {
            let pending = std::mem::take(&mut *hosted.engine_events.lock().unwrap());
            if pending.is_empty() {
                break;
            }
            for event in pending {
                match event {
                    SessionEvent::Terminal(event) => {
                        terminal_event(hosted, event, &self.storage.settings)
                    }
                    SessionEvent::Warning(error)
                    | SessionEvent::Pty(crate::pty::PtyEvent::Warning(error)) => {
                        self.warning = Some(error)
                    }
                    event => hosted.session.receive(event),
                }
            }
        }
        hosted.sequence += 1;
        hosted.activity = now();
        let private = hosted.session.profile.private;
        let limit = self.storage.settings.for_session(id).command_entries;
        let excess = hosted.session.history.len().saturating_sub(limit);
        hosted.session.history.drain(..excess);
        if let Some(bytes) = hosted.session.output.take() {
            hosted.output_bytes += bytes.len() as u64;
            self.storage.record_output(id, bytes, private, permit)?;
        }
        for report in std::mem::take(&mut hosted.session.reports) {
            if let crate::session::integration::Report::Command(command) = report {
                self.storage
                    .command(id, command, hosted.session.directory.clone(), private)?;
            }
        }
        Ok(())
    }
    fn storage_event(&mut self, event: StorageEvent) -> Result<()> {
        match event {
            StorageEvent::Restored(id, result) => {
                if let Some(hosted) = self.sessions.get_mut(&id) {
                    if hosted.session.status == Status::Exited {
                        return Ok(());
                    }
                    match result {
                        Ok(recovery) => {
                            let size = recovery.snapshot.size;
                            let bytes = hosted.session.restore(
                                recovery,
                                size,
                                0,
                                self.storage.settings.for_session(id).memory_lines,
                            )?;
                            self.storage.record(
                                id,
                                Record::FreshShell,
                                hosted.session.profile.private,
                            )?;
                            self.storage.record(
                                id,
                                Record::Output(bytes),
                                hosted.session.profile.private,
                            )?;
                            hosted.sequence += 1;
                        }
                        Err(error) => {
                            hosted.session.status = Status::Failed(error.clone());
                            hosted.sequence += 1;
                            self.warning = Some(error);
                        }
                    }
                }
            }
            StorageEvent::Error(error) => self.warning = Some(error),
            StorageEvent::Finished(_) => {}
        }
        Ok(())
    }
}

fn terminal_event(
    hosted: &mut Hosted,
    event: alacritty_terminal::event::Event,
    settings: &crate::persistence::Settings,
) {
    match event {
        alacritty_terminal::event::Event::ColorRequest(index, format) => {
            use alacritty_terminal::vte::ansi::Rgb;
            let [r, g, b] = settings.palette_color(index);
            let rgb = hosted.session.terminal.term.colors()[index].unwrap_or(Rgb { r, g, b });
            hosted.session.write(format(rgb).into_bytes());
        }
        alacritty_terminal::event::Event::TextAreaSizeRequest(format) => {
            use alacritty_terminal::grid::Dimensions;
            hosted.session.write(
                format(alacritty_terminal::event::WindowSize {
                    num_lines: hosted.session.terminal.term.screen_lines() as u16,
                    num_cols: hosted.session.terminal.term.columns() as u16,
                    cell_width: 0,
                    cell_height: 0,
                })
                .into_bytes(),
            );
        }
        event => hosted.session.receive(SessionEvent::Terminal(event)),
    }
}
