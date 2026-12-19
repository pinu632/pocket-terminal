//! Bounded desktop transport. Screens are host projections, never a second live parser.
use crate::{
    persistence::SavedWorkspace,
    session::{Profile, SessionEvent, SessionId},
    terminal::Size,
};
use anyhow::{Context, Result, ensure};
use pocket_terminal_protocol::{self as wire, Envelope, Request, Response};
use std::{
    collections::HashMap,
    fs::File,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};
use uuid::Uuid;

type Notify = Arc<dyn Fn(SessionEvent) + Send + Sync>;
type Decoder = Arc<Mutex<crate::session::projection::Decoder>>;

struct ProjectionJob {
    update: wire::Update,
    decoder: Decoder,
    notify: Notify,
    permit: crate::session::flow::Permit,
}

fn projection_worker() -> Result<mpsc::SyncSender<ProjectionJob>> {
    // Stay bounded and retain ordered deltas. A full queue leaves `known`
    // unchanged, so the host resends a valid full screen on the next poll.
    let (sender, receiver) = mpsc::sync_channel::<ProjectionJob>(2);
    std::thread::Builder::new()
        .name("pocket-screen-decoder".into())
        .spawn(move || {
            while let Ok(job) = receiver.recv() {
                let prepared = job.decoder.lock().unwrap().prepare(job.update);
                match prepared {
                    Ok(Some(screen)) => {
                        (job.notify)(SessionEvent::Remote(Box::new(screen), job.permit))
                    }
                    Ok(None) => {}
                    Err(error) => (job.notify)(SessionEvent::Pty(crate::pty::PtyEvent::Error(
                        format!("Invalid host screen: {error:#}"),
                    ))),
                }
            }
        })?;
    Ok(sender)
}

fn poll_interval(now: Instant, input: Option<Instant>, output: Option<Instant>) -> Duration {
    if input.is_some_and(|at| now.saturating_duration_since(at) < Duration::from_millis(250)) {
        Duration::from_millis(8)
    } else if output
        .is_some_and(|at| now.saturating_duration_since(at) < Duration::from_millis(100))
    {
        Duration::from_millis(16)
    } else {
        Duration::from_millis(40)
    }
}

#[derive(Debug)]
struct HandshakeFailed;
impl std::fmt::Display for HandshakeFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Could not negotiate desktop protocol {} with the running session host. \
             An older host may still be running, or another window owns this workspace. \
             Use the existing desktop to finish its sessions before upgrading, then run \
             `cargo build --bins`. To keep those sessions running, use a separate --data-dir PATH",
            wire::VERSION
        )
    }
}
impl std::error::Error for HandshakeFailed {}
enum Command {
    Resize(SessionId, Arc<Mutex<PendingResize>>),
    Updates(bool),
    Active(SessionId),
    Request(Request, Option<mpsc::SyncSender<Result<Response, String>>>),
    Watch(SessionId, Notify),
    Unwatch(SessionId),
}
#[derive(Clone)]
pub(crate) struct Client {
    life: Arc<()>,
    pub window_class: String,
    sender: mpsc::SyncSender<Command>,
    warning: Arc<Mutex<Option<String>>>,
}
#[derive(Clone)]
pub(crate) struct RemoteSession {
    pub client: Client,
    pub id: SessionId,
    desired_size: Arc<Mutex<PendingResize>>,
}
// A drag can produce sizes faster than a host can reflow its scrollback.
// Keep one queued wake-up per session and replace its pending dimensions.
struct PendingResize {
    sent: Size,
    pending: Option<Size>,
}
impl PendingResize {
    fn new(sent: Size) -> Self {
        Self {
            sent,
            pending: None,
        }
    }
    fn queue(&mut self, size: Size) -> bool {
        if let Some(pending) = &mut self.pending {
            *pending = size;
            false
        } else if size != self.sent {
            self.pending = Some(size);
            true
        } else {
            false
        }
    }
    fn take(&mut self) -> Option<Size> {
        let size = self.pending.take()?;
        if size == self.sent {
            return None;
        }
        self.sent = size;
        Some(size)
    }
}
impl crate::session::SessionTransport for RemoteSession {
    fn input(&self, bytes: Vec<u8>) {
        for chunk in bytes.chunks(wire::MAX_INPUT) {
            self.client.send(Request::Input {
                id: self.id,
                bytes: chunk.to_vec(),
            });
        }
    }
    fn resize(&self, size: Size) {
        let mut desired = self.desired_size.lock().unwrap();
        if desired.queue(size)
            && let Err(error) = self
                .client
                .sender
                .try_send(Command::Resize(self.id, self.desired_size.clone()))
        {
            // Leave it retryable on the next redraw if the queue was full.
            desired.pending = None;
            *self.client.warning.lock().unwrap() =
                Some(format!("Host resize queue unavailable: {error}"));
        }
    }
}
fn exchange(file: &mut File, request: Request) -> Result<Response> {
    wire::write_frame(
        file,
        &Envelope {
            id: Uuid::new_v4(),
            request,
        },
    )?;
    match wire::read_frame(file)? {
        Response::Error(e) => anyhow::bail!(e),
        response => Ok(response),
    }
}
fn open(root: &Path) -> Result<(File, Uuid)> {
    let name = crate::host_pipe::name(root)?;
    let mut file = crate::host_pipe::connect(&name)?;
    let response = exchange(
        &mut file,
        Request::Hello {
            version: wire::VERSION,
        },
    )
    .context(HandshakeFailed)?;
    match response {
        Response::Hello {
            version: wire::VERSION,
            host,
        } => Ok((file, host)),
        Response::Hello { version, .. } => Err(anyhow::anyhow!(
            "Host protocol {version}; desktop protocol {}",
            wire::VERSION
        )
        .context(HandshakeFailed)),
        _ => Err(anyhow::anyhow!("Invalid host handshake response").context(HandshakeFailed)),
    }
}
fn launch(root: &Path) -> Result<std::process::Child> {
    use std::os::windows::process::CommandExt;
    let executable = std::env::current_exe()?.with_file_name("pocket-terminal-host.exe");
    ensure!(
        executable.is_file(),
        "Build the session host first with cargo build --bins"
    );
    std::process::Command::new(executable)
        .arg("--data-dir")
        .arg(root)
        .creation_flags(0x08000000)
        .spawn()
        .context("Starting session host")
}
impl Client {
    #[cfg(test)]
    pub fn paused_requests_for_test() -> (Self, impl FnOnce()) {
        let (sender, receiver) = mpsc::sync_channel(16);
        let client = Self {
            life: Arc::new(()),
            window_class: String::new(),
            sender,
            warning: Arc::new(Mutex::new(None)),
        };
        (client, move || {
            while let Ok(command) = receiver.try_recv() {
                if let Command::Request(Request::SaveWorkspace(_), Some(reply)) = command {
                    let _ = reply.send(Ok(Response::Ok));
                } else {
                    panic!("Only workspace saves expected on the paused test transport");
                }
            }
        })
    }
    pub fn start(root: PathBuf) -> Result<(Self, Option<SavedWorkspace>)> {
        std::fs::create_dir_all(&root)?;
        let mut existing = open(&root);
        // Allow a just-closing desktop or a concurrent host launch to release its lease.
        for _ in 0..10 {
            if existing.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
            existing = open(&root);
        }
        let (mut file, host_id) = match existing {
            Ok(connection) => connection,
            Err(initial_error) => {
                // A host already answered: starting another cannot replace its lease.
                if initial_error.downcast_ref::<HandshakeFailed>().is_some() {
                    return Err(initial_error);
                }
                let mut child = launch(&root)
                    .with_context(|| format!("Connecting to existing host: {initial_error:#}"))?;
                let mut result = None;
                let mut last_error = initial_error;
                for _ in 0..100 {
                    std::thread::sleep(Duration::from_millis(50));
                    match open(&root) {
                        Ok(connection) => {
                            result = Some(connection);
                            break;
                        }
                        Err(error) => last_error = error,
                    }
                    if last_error.downcast_ref::<HandshakeFailed>().is_some() {
                        return Err(last_error);
                    }
                    if let Some(status) = child.try_wait()? {
                        return Err(last_error).with_context(|| {
                            format!("Session host exited during startup ({status}). The data directory may already be owned by another host")
                        });
                    }
                }
                match result {
                    Some(connection) => connection,
                    None => return Err(last_error).context("Timed out connecting to session host"),
                }
            }
        };
        let image = match exchange(&mut file, Request::Workspace)? {
            Response::Workspace(image) => image.map(serde_json::from_value).transpose()?,
            _ => anyhow::bail!("Invalid workspace response"),
        };
        let (sender, receiver) = mpsc::sync_channel::<Command>(256);
        let warning = Arc::new(Mutex::new(None));
        let client = Self {
            life: Arc::new(()),
            window_class: format!(
                "PocketTerminal.Window.{:08x}",
                crc32fast::hash(crate::host_pipe::name(&root)?.as_bytes())
            ),
            sender,
            warning: warning.clone(),
        };
        let lifetime = Arc::downgrade(&client.life);
        let projections = projection_worker()?;
        std::thread::Builder::new()
            .name("pocket-host-client".into())
            .spawn(move || {
                let mut updates_enabled = true;
                let mut active = None;
                let mut callbacks: HashMap<SessionId, Notify> = HashMap::new();
                let mut decoders: HashMap<SessionId, Decoder> = HashMap::new();
                let mut known: HashMap<SessionId, u64> = HashMap::new();
                let mut host_id = host_id;
                let mut last_warning = None;
                let mut last_input = None;
                let mut last_output = None;
                'worker: loop {
                    if lifetime.strong_count() == 0 {
                        break;
                    }
                    match receiver.recv_timeout(poll_interval(
                        Instant::now(),
                        last_input,
                        last_output,
                    )) {
                        Ok(Command::Updates(enabled)) => updates_enabled = enabled,
                        Ok(Command::Active(id)) => active = Some(id),
                        Ok(Command::Watch(id, notify)) => {
                            callbacks.insert(id, notify);
                            decoders.insert(id, Arc::new(Mutex::new(Default::default())));
                            known.insert(id, 0);
                        }
                        Ok(Command::Unwatch(id)) => {
                            callbacks.remove(&id);
                            decoders.remove(&id);
                            known.remove(&id);
                        }
                        Ok(Command::Resize(id, pending)) => {
                            let size = pending.lock().unwrap().take();
                            if let Some(size) = size
                                && let Err(error) = exchange(
                                    &mut file,
                                    Request::Resize {
                                        id,
                                        cols: size.cols,
                                        rows: size.rows,
                                    },
                                )
                                && let Some(notify) = callbacks.get(&id)
                            {
                                notify(SessionEvent::Warning(format!("{error:#}")));
                            }
                        }
                        Ok(Command::Request(request, reply)) => {
                            if matches!(&request, Request::Input { .. }) {
                                last_input = Some(Instant::now());
                            }
                            let result = exchange(&mut file, request).map_err(|e| format!("{e:#}"));
                            if let Some(reply) = reply {
                                let _ = reply.send(result);
                            } else if let Err(error) = result {
                                for notify in callbacks.values() {
                                    notify(SessionEvent::Warning(error.clone()));
                                }
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                    if let Some(error) = warning.lock().unwrap().take() {
                        for notify in callbacks.values() {
                            notify(SessionEvent::Warning(error.clone()));
                        }
                    }
                    if callbacks.is_empty() || !updates_enabled {
                        continue;
                    }
                    let mut ordered: Vec<_> = known.iter().map(|(id, s)| (*id, *s)).collect();
                    ordered.sort_by_key(|(id, _)| Some(*id) != active);
                    match exchange(&mut file, Request::Poll { known: ordered }) {
                        Ok(Response::Updates { updates, warning }) => {
                            if updates.iter().any(|update| Some(update.info.id) == active) {
                                last_output = Some(Instant::now());
                            }
                            for update in updates {
                                if let Some(notify) = callbacks.get(&update.info.id) {
                                    let bytes = serde_json::to_vec(&update)
                                        .map_or(0, |b| b.len())
                                        .min(8 * 1024 * 1024);
                                    if let Some(permit) =
                                        crate::session::flow::Budget::global().try_acquire(bytes)
                                    {
                                        let id = update.info.id;
                                        let sequence = update.sequence;
                                        if projections
                                            .try_send(ProjectionJob {
                                                update,
                                                decoder: decoders[&id].clone(),
                                                notify: notify.clone(),
                                                permit,
                                            })
                                            .is_ok()
                                        {
                                            known.insert(id, sequence);
                                        }
                                    }
                                }
                            }
                            if warning != last_warning {
                                if let Some(error) = &warning {
                                    for notify in callbacks.values() {
                                        notify(SessionEvent::Warning(error.clone()));
                                    }
                                }
                                last_warning = warning;
                            }
                        }
                        Ok(_) => {}
                        Err(error) => {
                            for notify in callbacks.values() {
                                notify(SessionEvent::Pty(crate::pty::PtyEvent::Error(format!(
                                    "Host disconnected: {error:#}. Reconnecting..."
                                ))));
                            }
                            let mut connection = None;
                            // Reconnect to a surviving host first; never replay input.
                            for attempt in 0..100 {
                                if lifetime.strong_count() == 0 {
                                    break 'worker;
                                }
                                std::thread::sleep(Duration::from_millis(100));
                                if let Ok(value) = open(&root) {
                                    connection = Some(value);
                                    break;
                                }
                                if attempt == 20 {
                                    let _ = launch(&root);
                                }
                            }
                            if let Some((next, identity)) = connection {
                                file = next;
                                for id in callbacks.keys() {
                                    let _ = exchange(&mut file, Request::Attach(*id));
                                }
                                if identity != host_id {
                                    host_id = identity;
                                }
                                for value in known.values_mut() {
                                    *value = 0;
                                }
                                // A new host may restart sequence numbers. Jobs
                                // already queued retain their own old decoder.
                                for decoder in decoders.values_mut() {
                                    *decoder = Arc::new(Mutex::new(Default::default()));
                                }
                            } else {
                                break;
                            }
                        }
                    }
                }
            })?;
        Ok((client, image))
    }
    pub fn set_updates_enabled(&self, enabled: bool) -> Result<()> {
        self.sender
            .try_send(Command::Updates(enabled))
            .context("Host queue unavailable")?;
        Ok(())
    }
    pub fn prioritize(&self, id: SessionId) {
        let _ = self.sender.try_send(Command::Active(id));
    }
    pub fn request_async(
        &self,
        request: Request,
        notify: impl FnOnce(Result<Response, String>) + Send + 'static,
    ) -> Result<()> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.sender
            .try_send(Command::Request(request, Some(tx)))
            .context("Host request queue is full or disconnected")?;
        std::thread::spawn(move || notify(rx.recv().unwrap_or_else(|e| Err(e.to_string()))));
        Ok(())
    }
    pub fn request(&self, request: Request) -> Result<Response> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.sender
            .try_send(Command::Request(request, Some(tx)))
            .context("Host request queue is full or disconnected")?;
        rx.recv_timeout(Duration::from_secs(15))?
            .map_err(anyhow::Error::msg)
    }
    fn send(&self, request: Request) {
        // Never grow an unbounded input queue or block the UI behind a stalled pipe.
        if let Err(error) = self.sender.try_send(Command::Request(request, None)) {
            *self.warning.lock().unwrap() = Some(format!(
                "Host input queue unavailable; input was not sent: {error}"
            ));
        }
    }
    pub fn watch(
        &self,
        id: SessionId,
        profile: &Profile,
        size: Size,
        notify: impl Fn(SessionEvent) + Send + Sync + 'static,
    ) -> Result<RemoteSession> {
        self.request(Request::Watch {
            id,
            profile: serde_json::to_value(profile)?,
            cols: size.cols,
            rows: size.rows,
        })?;
        self.sender.try_send(Command::Watch(id, Arc::new(notify)))?;
        Ok(RemoteSession {
            client: self.clone(),
            id,
            desired_size: Arc::new(Mutex::new(PendingResize::new(size))),
        })
    }
    pub fn unwatch(&self, id: SessionId) {
        let _ = self.sender.try_send(Command::Unwatch(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::SessionTransport;

    #[test]
    fn resize_bursts_queue_only_the_latest_grid_and_leave_input_space() {
        let (sender, receiver) = mpsc::sync_channel(2);
        let initial = Size {
            cols: 120,
            rows: 40,
        };
        let remote = RemoteSession {
            client: Client {
                life: Arc::new(()),
                window_class: String::new(),
                sender,
                warning: Arc::new(Mutex::new(None)),
            },
            id: SessionId::new(),
            desired_size: Arc::new(Mutex::new(PendingResize::new(initial))),
        };
        for cols in 20..1000 {
            remote.resize(Size { cols, rows: 40 });
        }
        remote.input(b"still responsive".to_vec());
        let Command::Resize(id, pending) = receiver.try_recv().unwrap() else {
            panic!("Expected one resize wake-up");
        };
        assert_eq!(id, remote.id);
        assert_eq!(
            pending.lock().unwrap().take(),
            Some(Size {
                cols: 999,
                rows: 40
            })
        );
        assert!(matches!(
            receiver.try_recv().unwrap(),
            Command::Request(Request::Input { .. }, None)
        ));
        assert!(receiver.try_recv().is_err());
        // A change during the in-flight request queues one successor.
        remote.resize(initial);
        remote.resize(Size { cols: 80, rows: 30 });
        let Command::Resize(_, pending) = receiver.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(
            pending.lock().unwrap().take(),
            Some(Size { cols: 80, rows: 30 })
        );
        remote.resize(Size { cols: 80, rows: 30 });
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn resize_queue_retries_after_backpressure_and_skips_cancelled_changes() {
        let (sender, receiver) = mpsc::sync_channel(1);
        sender.try_send(Command::Updates(true)).unwrap();
        let initial = Size {
            cols: 120,
            rows: 40,
        };
        let remote = RemoteSession {
            client: Client {
                life: Arc::new(()),
                window_class: String::new(),
                sender,
                warning: Arc::new(Mutex::new(None)),
            },
            id: SessionId::new(),
            desired_size: Arc::new(Mutex::new(PendingResize::new(initial))),
        };
        let narrow = Size { cols: 40, rows: 40 };
        remote.resize(narrow);
        assert!(remote.desired_size.lock().unwrap().pending.is_none());
        receiver.try_recv().unwrap();
        remote.resize(narrow);
        remote.resize(initial);
        let Command::Resize(_, pending) = receiver.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(pending.lock().unwrap().take(), None);
        remote.resize(narrow);
        assert!(matches!(receiver.try_recv().unwrap(), Command::Resize(..)));
    }

    #[test]
    fn polling_accelerates_for_typing_and_returns_to_idle() {
        let now = Instant::now();
        assert_eq!(poll_interval(now, None, None), Duration::from_millis(40));
        for elapsed in [0, 8, 100, 249] {
            assert_eq!(
                poll_interval(now + Duration::from_millis(elapsed), Some(now), None),
                Duration::from_millis(8)
            );
        }
        let output = now + Duration::from_millis(300);
        assert_eq!(
            poll_interval(output, Some(now), Some(output)),
            Duration::from_millis(16)
        );
        assert_eq!(
            poll_interval(output + Duration::from_millis(100), Some(now), Some(output)),
            Duration::from_millis(40)
        );
        assert_eq!(
            poll_interval(now + Duration::from_millis(250), Some(now), None),
            Duration::from_millis(40)
        );
    }

    #[test]
    fn handshake_failures_preserve_host_rejections_and_identify_legacy_hosts() {
        for response in [
            Some(Response::Error(
                "This workspace is attached to another window".into(),
            )),
            Some(Response::Hello {
                version: wire::VERSION - 1,
                host: Uuid::new_v4(),
            }),
            None, // Older hosts silently close on a protocol mismatch.
        ] {
            let root = std::env::current_dir()
                .unwrap()
                .join("target")
                .join(format!("handshake-test-{}", Uuid::new_v4()));
            std::fs::create_dir_all(&root).unwrap();
            let mut pipe =
                crate::host_pipe::create(&crate::host_pipe::name(&root).unwrap(), true).unwrap();
            let expected = match &response {
                Some(Response::Error(message)) => Some(message.clone()),
                Some(Response::Hello { version, .. }) => Some(format!("Host protocol {version}")),
                _ => None,
            };
            let server = std::thread::spawn(move || {
                crate::host_pipe::accept(&pipe).unwrap();
                let envelope: Envelope = wire::read_frame(&mut pipe).unwrap();
                assert!(matches!(envelope.request, Request::Hello { .. }));
                if let Some(response) = response {
                    wire::write_frame(&mut pipe, &response).unwrap();
                    // Closing a named pipe immediately can discard unread response bytes.
                    pipe.sync_all().unwrap();
                }
            });
            let error = open(&root).unwrap_err();
            assert!(error.downcast_ref::<HandshakeFailed>().is_some());
            let message = format!("{error:#}");
            assert!(message.contains("separate --data-dir"));
            if let Some(expected) = expected {
                assert!(message.contains(&expected), "{message}");
            }
            server.join().unwrap();
            std::fs::remove_dir(&root).unwrap();
        }
    }
}
