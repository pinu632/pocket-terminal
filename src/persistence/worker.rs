#[path = "maintenance.rs"]
mod maintenance;
use super::{
    Message, Settings, Snapshot, StorageEvent,
    database::Database,
    journal::{self, Record},
};
use crate::{
    session::SessionId,
    terminal::{Size, Terminal},
};
use anyhow::{Context, Result, ensure};
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{BufWriter, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

pub(super) struct Worker {
    root: PathBuf,
    pub database: Database,
    pub settings: Settings,
    tracks: HashMap<SessionId, Track>,
    lock: File,
    budget_bytes: u64,
}
struct Track {
    terminal: Terminal,
    sequence: u64,
    file: BufWriter<File>,
    dirty: bool,
    truncated: bool,
    journal_bytes: u64,
    pending_gap: bool,
    disk_bytes: u64,
}
impl Worker {
    pub fn open(root: PathBuf) -> Result<Self> {
        for folder in ["", "sessions", "archives", "logs", "cache"] {
            fs::create_dir_all(root.join(folder))?;
        }
        super::usage::ensure_tree(&root.join("sessions"))?;
        super::usage::ensure_tree(&root.join("archives"))?;
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(root.join("storage.lock"))?;
        lock.try_lock().context("This data directory is already open in another PocketTerminal window; use a different --data-dir")?;
        let settings = Settings::load(&root)?;
        let database = Database::open(&root)?;
        let usage = super::usage::usage(&root)?;
        let budget_bytes = usage.sessions_bytes + usage.archives_bytes + usage.database_bytes;
        Ok(Self {
            budget_bytes,
            root,
            database,
            settings,
            tracks: HashMap::new(),
            lock,
        })
    }
    fn directory(&self, id: SessionId) -> PathBuf {
        self.root.join("sessions").join(super::key(id))
    }
    pub fn run(
        mut self,
        receiver: mpsc::Receiver<Message>,
        notify: impl Fn(StorageEvent),
        failed: Arc<AtomicBool>,
    ) {
        let mut checkpoint = Instant::now();
        let mut sync = Instant::now();
        loop {
            let received = receiver.recv_timeout(Duration::from_millis(100));
            if matches!(received, Err(mpsc::RecvTimeoutError::Disconnected)) {
                break;
            }
            let result = (|| -> Result<bool> {
                if let Ok(message) = received {
                    if let Message::Finish(reply) = message {
                        let result = (|| -> Result<()> {
                            self.checkpoint()?;
                            ensure!(
                                !failed.load(Ordering::Relaxed),
                                "Persistence stopped after a failed write or queue overflow"
                            );
                            Ok(())
                        })();
                        if result.is_err() {
                            failed.store(true, Ordering::Relaxed);
                        }
                        let _ = self.lock.unlock();
                        let _ = reply.send(result.map_err(|e| format!("{e:#}")));
                        return Ok(true);
                    }
                    let message = match message {
                        Message::Settings(settings, reply) => {
                            let result = if failed.load(Ordering::Relaxed) {
                                Err(anyhow::anyhow!(
                                    "Persistence is paused; restart after resolving the storage error"
                                ))
                            } else {
                                self.update_settings(settings)
                            };
                            let _ = reply.send(result.map_err(|e| format!("{e:#}")));
                            return Ok(false);
                        }
                        Message::Maintenance(request, reply) => {
                            let result = if failed.load(Ordering::Relaxed) {
                                Err(anyhow::anyhow!(
                                    "Maintenance is unavailable while persistence is paused"
                                ))
                            } else {
                                self.maintenance(request)
                            };
                            let _ = reply.send(result.map_err(|e| format!("{e:#}")));
                            return Ok(false);
                        }
                        Message::Usage(reply) => {
                            let _ = reply.send(
                                super::usage::usage(&self.root).map_err(|e| format!("{e:#}")),
                            );
                            return Ok(false);
                        }
                        Message::Cleanup(reply) => {
                            let result = if failed.load(Ordering::Relaxed) {
                                Err(anyhow::anyhow!(
                                    "Cleanup is unavailable while persistence is paused"
                                ))
                            } else {
                                self.cleanup()
                                    .and_then(|()| super::usage::usage(&self.root))
                            };
                            let _ = reply.send(result.map_err(|e| format!("{e:#}")));
                            return Ok(false);
                        }
                        message => message,
                    };
                    if failed.load(Ordering::Relaxed) {
                        return Ok(false);
                    }
                    match message {
                        Message::Register(id, size, restore) => {
                            let (snapshot, warning) = match self.register(id, size, restore) {
                                Ok(result) => result,
                                Err(error) => {
                                    if restore {
                                        notify(StorageEvent::Restored(
                                            id,
                                            Err(format!("{error:#}")),
                                        ));
                                        return Ok(false);
                                    }
                                    return Err(error);
                                }
                            };
                            if restore {
                                let history = if self.settings.for_session(id).persist_commands {
                                    self.database.history(
                                        id,
                                        self.settings.for_session(id).command_entries,
                                    )?
                                } else {
                                    Vec::new()
                                };
                                let history_file = if history.is_empty() {
                                    None
                                } else {
                                    let path = self.directory(id).join("history");
                                    fs::create_dir_all(&path)?;
                                    let pending = path.join("recall.pending");
                                    let ready = path.join("recall.json");
                                    let mut file = File::create(&pending)?;
                                    file.write_all(&serde_json::to_vec(&history)?)?;
                                    file.sync_all()?;
                                    drop(file);
                                    replace(&pending, &ready)?;
                                    Some(ready)
                                };
                                self.refresh_budget()?;
                                notify(StorageEvent::Restored(
                                    id,
                                    Ok(super::Recovery {
                                        snapshot,
                                        history,
                                        history_file,
                                    }),
                                ));
                            }
                            if let Some(warning) = warning {
                                notify(StorageEvent::Error(warning));
                            }
                        }
                        Message::Record(id, record, _permit) => self.record(id, record)?,
                        Message::Workspace(image) => {
                            self.save_image(&image)?;
                        }
                        Message::Command(id, command, directory, time) => {
                            if !self.settings.for_session(id).persist_commands {
                                return Ok(false);
                            }
                            self.database.command(
                                id,
                                &command,
                                directory.as_deref(),
                                time,
                                self.settings.for_session(id).command_entries,
                            )?;
                            self.refresh_budget()?;
                            self.cleanup()?;
                        }
                        Message::Flush(reply) => {
                            let result = self.checkpoint().map_err(|e| format!("{e:#}"));
                            let _ = reply.send(result);
                        }
                        Message::Finish(_)
                        | Message::Settings(..)
                        | Message::Usage(_)
                        | Message::Cleanup(_)
                        | Message::Maintenance(..) => unreachable!(),
                    }
                }
                if failed.load(Ordering::Relaxed) {
                    return Ok(false);
                }
                if sync.elapsed() >= Duration::from_secs(1) {
                    for track in self.tracks.values_mut() {
                        track.file.flush()?;
                        track.file.get_ref().sync_data()?;
                    }
                    sync = Instant::now();
                }
                if checkpoint.elapsed() >= Duration::from_secs(self.settings.checkpoint_seconds) {
                    self.checkpoint()?;
                    self.cleanup()?;
                    checkpoint = Instant::now();
                }
                Ok(false)
            })();
            match result {
                Ok(true) => break,
                Ok(false) => {}
                Err(error) => {
                    failed.store(true, Ordering::Relaxed);
                    notify(StorageEvent::Error(format!(
                        "Persistence paused: {error:#}. Existing recovery files have been retained."
                    )));
                }
            }
        }
    }
    fn update_settings(&mut self, settings: Settings) -> Result<()> {
        use alacritty_terminal::grid::Dimensions;
        settings.validate()?;
        // Flush eligible old data before disabling recording. A failed save leaves
        // the previous effective settings in both the host and worker.
        self.checkpoint()?;
        settings.save(&self.root)?;
        for (id, track) in &mut self.tracks {
            let old = self.settings.for_session(*id);
            let effective = settings.for_session(*id);
            if track.terminal.term.history_size() > effective.history_lines() {
                track.truncated = true;
            }
            track
                .terminal
                .term
                .grid_mut()
                .update_history(effective.history_lines());
            track.pending_gap |= !old.persist_output && effective.persist_output;
            track.dirty = true;
        }
        self.settings = settings;
        Ok(())
    }
    pub fn register(
        &mut self,
        id: SessionId,
        size: Size,
        restore: bool,
    ) -> Result<(Snapshot, Option<String>)> {
        let settings = self.settings.for_session(id);
        let directory = self.directory(id);
        super::usage::ensure_tree(&self.root.join("sessions"))?;
        fs::create_dir_all(&directory)?;
        super::usage::ensure_tree(&directory)?;
        let mut terminal = Terminal::new(size, |_| {});
        terminal
            .term
            .grid_mut()
            .update_history(settings.history_lines());
        let mut sequence = 0;
        let mut warning = None;
        let mut truncated = false;
        // Recording can be disabled while existing history is still readable.
        // Always restore its sequence and grid before a later recording resume.
        if restore {
            let mut loaded = false;
            for name in ["snapshot.bin", "snapshot.previous.bin"] {
                let path = directory.join(name);
                if !path.exists() {
                    continue;
                }
                match read_snapshot(&path).and_then(|snapshot| {
                    snapshot.install(&mut terminal, settings.history_lines())?;
                    Ok(snapshot)
                }) {
                    Ok(snapshot) => {
                        sequence = snapshot.sequence;
                        truncated = snapshot.truncated;
                        loaded = true;
                        break;
                    }
                    Err(error) => {
                        if error.downcast_ref::<UnsupportedSnapshot>().is_some() {
                            return Err(error);
                        }
                        warning = Some(format!(
                            "Recovery used an older valid checkpoint: {error:#}"
                        ));
                    }
                }
            }
            if !loaded && warning.is_some() {
                warning=Some("Checkpoints could not be read; recovering available journal output. Original files are retained.".into());
            }
            let after = sequence;
            let mut expected = sequence + 1;
            let incomplete =
                journal::read(&directory.join("output.journal"), after, |seq, record| {
                    ensure!(
                        seq == expected,
                        "Journal has a sequence gap; recovery stopped before missing output"
                    );
                    apply(&mut terminal, &record);
                    sequence = seq;
                    expected += 1;
                    Ok(())
                })?;
            if incomplete {
                warning=Some("An incomplete or corrupt output journal tail was ignored; the valid prefix was restored.".into());
            }
            // Preserve the original journal before creating a clean continuation.
            if incomplete {
                fs::rename(
                    directory.join("output.journal"),
                    directory.join(format!("output.damaged-{}.journal", super::now())),
                )?;
                write_snapshot(
                    &directory.join("snapshot.recovered.bin"),
                    &Snapshot::capture_complete(
                        &mut terminal,
                        sequence,
                        settings.history_lines(),
                        truncated,
                    ),
                )?;
                replace(
                    &directory.join("snapshot.recovered.bin"),
                    &directory.join("snapshot.bin"),
                )?;
            }
        }
        let snapshot =
            Snapshot::capture_complete(&mut terminal, sequence, settings.memory_lines, truncated);
        let file = journal::open(&directory.join("output.journal"))?;
        let journal_bytes = file.metadata()?.len();
        self.tracks.insert(
            id,
            Track {
                terminal,
                sequence,
                file: BufWriter::with_capacity(64 * 1024, file),
                dirty: true,
                truncated,
                journal_bytes,
                pending_gap: false,
                disk_bytes: directory_bytes(&directory)?,
            },
        );
        self.refresh_budget()?;
        Ok((snapshot, warning))
    }
    pub fn record(&mut self, id: SessionId, record: Record) -> Result<()> {
        let settings = self.settings.for_session(id);
        if !settings.persist_output {
            return Ok(());
        }
        if self.tracks.get(&id).is_some_and(|track| track.pending_gap) {
            self.tracks.get_mut(&id).unwrap().pending_gap = false;
            self.record(id, Record::FreshShell)?;
            self.record(id, Record::Output(b"\r\n\x1b[0m[Output recording resumed; output while disabled was not saved]\r\n".to_vec()))?;
        }
        let record_bytes = serde_json::to_vec(&record)?.len() as u64 + 16;
        self.ensure_record_budget(id, record_bytes)?;
        let track = self
            .tracks
            .get_mut(&id)
            .context("Output arrived before storage registration")?;
        self.budget_bytes = self.budget_bytes.saturating_add(record_bytes);
        track.disk_bytes = track.disk_bytes.saturating_add(record_bytes);
        track.sequence += 1;
        journal::append(&mut track.file, track.sequence, &record)?;
        apply(&mut track.terminal, &record);
        use alacritty_terminal::grid::Dimensions;
        if matches!(&record,Record::Output(bytes) if bytes.contains(&b'\n'))
            && track.terminal.term.history_size() >= settings.history_lines()
        {
            track.truncated = true;
        }
        track.dirty = true;
        track.journal_bytes = track.journal_bytes.saturating_add(record_bytes);
        ensure!(
            track.terminal.checkpoint_ready()
                || settings.unlimited_history
                || track.journal_bytes <= settings.session_bytes,
            "Output exceeded its storage budget without a safe checkpoint boundary"
        );
        if track.journal_bytes > settings.session_bytes / 4 && !settings.unlimited_history {
            self.checkpoint_one(id)?;
        }
        Ok(())
    }
    pub fn checkpoint(&mut self) -> Result<()> {
        for id in self.tracks.keys().copied().collect::<Vec<_>>() {
            self.checkpoint_one(id)?;
        }
        Ok(())
    }
    fn checkpoint_one(&mut self, id: SessionId) -> Result<()> {
        let settings = self.settings.for_session(id);
        if !settings.persist_output {
            return Ok(());
        }
        let directory = self.directory(id);
        let track = self.tracks.get_mut(&id).unwrap();
        if !track.dirty {
            return Ok(());
        }
        track.file.flush()?;
        track.file.get_ref().sync_all()?;
        // Keep journaling until VTE reaches a safe boundary. Never serialize partial side effects.
        if !track.terminal.checkpoint_ready() {
            return Ok(());
        }
        let mut snapshot = Snapshot::capture_complete(
            &mut track.terminal,
            track.sequence,
            settings.history_lines(),
            track.truncated,
        );
        loop {
            write_snapshot_mode(
                &directory.join("snapshot.pending"),
                &snapshot,
                settings.compress_output,
            )?;
            if fs::metadata(directory.join("snapshot.pending"))?.len() <= settings.session_bytes / 4
                || settings.unlimited_history
                || snapshot.lines.len() <= snapshot.size.rows as usize
            {
                break;
            }
            let history = snapshot.lines.len() - snapshot.size.rows as usize;
            snapshot.lines.drain(..history.div_ceil(2));
            snapshot.truncated = true;
            track.truncated = true;
            let grid = track.terminal.term.grid_mut();
            grid.update_history(snapshot.lines.len() - snapshot.size.rows as usize);
            grid.update_history(settings.history_lines());
        }
        let current = directory.join("snapshot.bin");
        let previous = directory.join("snapshot.previous.bin");
        // Never replace a valid backup with a known-corrupt checkpoint.
        if current.exists() && read_snapshot(&current).is_ok() {
            replace(&current, &previous)?;
        }
        replace(&directory.join("snapshot.pending"), &current)?;
        let mut header = [0; 8];
        File::open(&current)?.read_exact(&mut header)?;
        self.database.0.execute("INSERT INTO checkpoints(session_id,version,sequence,rows,columns,bytes,checksum,created_at)
            SELECT ?1,1,?2,?3,?4,?5,?6,?7 WHERE EXISTS(SELECT 1 FROM sessions WHERE id=?1)
            ON CONFLICT(session_id) DO UPDATE SET sequence=excluded.sequence,rows=excluded.rows,columns=excluded.columns,
                bytes=excluded.bytes,checksum=excluded.checksum,created_at=excluded.created_at",
            rusqlite::params![super::key(id),snapshot.sequence,snapshot.size.rows,snapshot.size.cols,fs::metadata(&current)?.len(),u32::from_le_bytes(header[4..].try_into()?),super::now()])?;
        // Keep the entire suffix required by the previous checkpoint.
        let after = if previous.exists() {
            read_snapshot(&previous)?.sequence
        } else {
            snapshot.sequence
        };
        let compact = directory.join("output.pending");
        let mut file = File::create(&compact)?;
        journal::read(&directory.join("output.journal"), after, |seq, record| {
            journal::append(&mut file, seq, &record)
        })?;
        file.sync_all()?;
        drop(file);
        // Close the Windows handle before replacing this file.
        let replacement = BufWriter::new(journal::open(&directory.join("output.spare"))?);
        drop(std::mem::replace(&mut track.file, replacement));
        replace(&compact, &directory.join("output.journal"))?;
        track.file =
            BufWriter::with_capacity(64 * 1024, journal::open(&directory.join("output.journal"))?);
        let _ = fs::remove_file(directory.join("output.spare"));
        track.journal_bytes = track.file.get_ref().metadata()?.len();
        track.disk_bytes = directory_bytes(&directory)?;
        track.dirty = false;
        self.refresh_budget()?;
        Ok(())
    }
    fn save_image(&mut self, image: &super::SavedWorkspace) -> Result<()> {
        self.database.save(image)?;
        let closed: Vec<_> = self
            .tracks
            .keys()
            .copied()
            .filter(|id| {
                !image
                    .workspace
                    .tabs
                    .iter()
                    .chain(&image.workspace.detached)
                    .chain(&image.workspace.recently_closed)
                    .chain(image.workspace.named.iter().flat_map(|w| &w.tabs))
                    .any(|tab| tab.session == *id)
            })
            .collect();
        for id in closed {
            self.checkpoint_one(id)?;
            self.tracks.remove(&id);
            let path = self.directory(id);
            let archive = self.root.join("archives").join(super::key(id));
            if path.exists() && !archive.exists() {
                super::usage::ensure_tree(&path)?;
                fs::rename(path, archive)?;
            }
        }
        self.refresh_budget()?;
        if !self.settings.archive_closed {
            self.cleanup()?;
        }
        Ok(())
    }
    pub(super) fn cleanup(&mut self) -> Result<()> {
        // Reclaim disposable WAL bytes before deciding to discard any history.
        self.database
            .0
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        let cutoff = super::now()
            - self
                .settings
                .archive_days
                .saturating_mul(86_400_000)
                .min(i64::MAX as u64) as i64;
        let mut statement = self.database.0.prepare(
            "SELECT id,closed_at FROM sessions WHERE closed_at IS NOT NULL ORDER BY closed_at",
        )?;
        let ids: Vec<(String, i64)> = statement
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        drop(statement);
        for (id, closed_at) in ids {
            // IDs originate from UUIDs, but validate again before filesystem operations.
            let parsed: SessionId = serde_json::from_str(&format!("\"{id}\""))?;
            self.tracks.remove(&parsed);
            let path = self.directory(parsed);
            let archive = self.root.join("archives").join(super::key(parsed));
            if path.exists() && !archive.exists() {
                super::usage::ensure_tree(&path)?;
                fs::rename(&path, &archive)?;
            }
            self.refresh_budget()?;
            let usage = self.budget_bytes;
            if closed_at >= cutoff
                && self.settings.archive_closed
                && (self.settings.unlimited_history || usage <= self.settings.global_bytes)
            {
                continue;
            }
            for directory in [&path, &archive] {
                if directory.exists() {
                    super::usage::ensure_tree(directory)?;
                    fs::remove_dir_all(directory)?;
                }
            }
            self.database
                .0
                .execute("DELETE FROM commands WHERE session_id=?1", [&id])?;
            self.database
                .0
                .execute("DELETE FROM tabs WHERE session_id=?1", [&id])?;
            self.database
                .0
                .execute("DELETE FROM sessions WHERE id=?1", [&id])?;
        }
        // WAL and deleted command pages are real history storage, not free space.
        self.database
            .0
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        self.refresh_budget()?;
        while !self.settings.unlimited_history && self.budget_bytes > self.settings.global_bytes {
            let count: u64 =
                self.database
                    .0
                    .query_row("SELECT count(*) FROM commands", [], |r| r.get(0))?;
            if count == 0 {
                break;
            }
            self.database.0.execute(
                "DELETE FROM commands WHERE id IN (SELECT id FROM commands ORDER BY id LIMIT ?1)",
                [count.div_ceil(2)],
            )?;
            self.database
                .0
                .execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")?;
            self.refresh_budget()?;
        }
        // If the global budget is exhausted, trim historical rows, never workspace rows/screens.
        self.refresh_budget()?;
        let mut usage = self.budget_bytes;
        if usage > self.settings.global_bytes && !self.settings.unlimited_history {
            let mut statement = self.database.0.prepare(
                "SELECT id FROM sessions WHERE closed_at IS NULL ORDER BY created_at,id",
            )?;
            let ids: Vec<String> = statement
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            drop(statement);
            for key in ids {
                use alacritty_terminal::grid::Dimensions;
                let id: SessionId = serde_json::from_str(&format!("\"{key}\""))?;
                while usage > self.settings.global_bytes
                    && self.settings.for_session(id).persist_output
                    && self
                        .tracks
                        .get(&id)
                        .is_some_and(|track| track.terminal.term.history_size() > 0)
                {
                    let track = self.tracks.get_mut(&id).unwrap();
                    let history = track.terminal.term.history_size();
                    track.terminal.term.grid_mut().update_history(history / 2);
                    track
                        .terminal
                        .term
                        .grid_mut()
                        .update_history(self.settings.for_session(id).history_lines());
                    track.truncated = true;
                    track.dirty = true;
                    self.checkpoint_one(id)?;
                    // A second generation makes the fallback comply with the same retention limit.
                    self.tracks.get_mut(&id).unwrap().dirty = true;
                    self.checkpoint_one(id)?;
                    self.refresh_budget()?;
                    usage = self.budget_bytes;
                }
                if usage <= self.settings.global_bytes {
                    break;
                }
            }
        }
        self.refresh_budget()?;
        ensure!(
            self.settings.unlimited_history || self.budget_bytes <= self.settings.global_bytes,
            "Storage budget exhausted by protected visible screens, metadata, paused recording or retained recovery files; increase the limit or delete history explicitly"
        );
        Ok(())
    }
    fn refresh_budget(&mut self) -> Result<()> {
        for (id, track) in &mut self.tracks {
            track.file.flush()?;
            track.disk_bytes = directory_bytes(&self.root.join("sessions").join(super::key(*id)))?;
        }
        let usage = super::usage::usage(&self.root)?;
        self.budget_bytes = usage
            .sessions_bytes
            .saturating_add(usage.archives_bytes)
            .saturating_add(usage.database_bytes);
        Ok(())
    }
    fn ensure_record_budget(&mut self, id: SessionId, bytes: u64) -> Result<()> {
        let settings = self.settings.for_session(id);
        let track = self
            .tracks
            .get(&id)
            .context("Output arrived before storage registration")?;
        let session_full = !settings.unlimited_history
            && track.disk_bytes.saturating_add(bytes) > settings.session_bytes;
        let global_full = !self.settings.unlimited_history
            && self.budget_bytes.saturating_add(bytes) > self.settings.global_bytes;
        if !session_full && !global_full {
            return Ok(());
        }
        self.checkpoint_one(id)?;
        // Rotate once more so the fallback and journal suffix reflect the same retention.
        if self
            .tracks
            .get(&id)
            .is_some_and(|t| t.terminal.checkpoint_ready())
        {
            self.tracks.get_mut(&id).unwrap().dirty = true;
            self.checkpoint_one(id)?;
        }
        let limit = self.settings.global_bytes;
        if global_full {
            self.settings.global_bytes = limit.saturating_sub(bytes);
        }
        let result = self.cleanup();
        self.settings.global_bytes = limit;
        result?;
        let actual = directory_bytes(&self.directory(id))?;
        self.tracks.get_mut(&id).unwrap().disk_bytes = actual;
        ensure!(
            settings.unlimited_history || actual.saturating_add(bytes) <= settings.session_bytes,
            "Session storage budget exhausted; existing recovery files retained"
        );
        ensure!(
            self.settings.unlimited_history || self.budget_bytes.saturating_add(bytes) <= limit,
            "Global storage budget exhausted; existing recovery files retained"
        );
        Ok(())
    }
}
fn apply(terminal: &mut Terminal, record: &Record) {
    match record {
        Record::Output(bytes) => terminal.feed(bytes),
        Record::Resize(size) => terminal.resize(*size),
        Record::FreshShell => terminal.fresh_shell(),
    }
}
pub(super) fn replace(from: &Path, to: &Path) -> Result<()> {
    fs::rename(from, to).with_context(|| format!("Replacing {}", to.display()))
}
pub(super) fn write_snapshot(path: &Path, snapshot: &Snapshot) -> Result<()> {
    write_snapshot_mode(path, snapshot, true)
}
fn write_snapshot_mode(path: &Path, snapshot: &Snapshot, compressed: bool) -> Result<()> {
    fn supported(snapshot: &Snapshot) -> bool {
        snapshot.lines.len() <= 1_002_000
            && snapshot.lines.iter().all(|row| row.len() <= 4000)
            && snapshot.lines.iter().map(Vec::len).sum::<usize>() <= 32_000_000
            && snapshot
                .primary
                .as_ref()
                .is_none_or(|primary| primary.primary.is_none() && supported(primary))
    }
    ensure!(
        supported(snapshot),
        "Checkpoint exceeds decoded row/cell safety bounds; previous recovery files retained. Use bounded retention or export and clear history"
    );
    let bytes = serde_json::to_vec(snapshot)?;
    ensure!(
        bytes.len() < 512 * 1024 * 1024,
        "Checkpoint exceeds decoded safety limit; previous recovery files retained"
    );
    let mut file = File::create(path)?;
    file.write_all(if compressed { b"PKT1" } else { b"PKT0" })?;
    file.write_all(&crc32fast::hash(&bytes).to_le_bytes())?;
    if !compressed {
        file.write_all(&bytes)?;
        file.sync_all()?;
        return Ok(());
    }
    let mut compressor = GzEncoder::new(file, Compression::fast());
    compressor.write_all(&bytes)?;
    compressor.finish()?.sync_all()?;
    Ok(())
}
pub(super) fn read_snapshot(path: &Path) -> Result<Snapshot> {
    let mut file = File::open(path)?;
    let mut header = [0; 8];
    file.read_exact(&mut header)?;
    if &header[..3] == b"PKT" && &header[..4] != b"PKT1" && &header[..4] != b"PKT0" {
        return Err(anyhow::anyhow!("Unknown checkpoint encoding").context(UnsupportedSnapshot));
    }
    ensure!(
        &header[..4] == b"PKT1" || &header[..4] == b"PKT0",
        "Unsupported checkpoint format"
    );
    let mut bytes = Vec::new();
    let reader: Box<dyn Read> = if &header[..4] == b"PKT1" {
        Box::new(GzDecoder::new(file))
    } else {
        Box::new(file)
    };
    reader.take(512 * 1024 * 1024).read_to_end(&mut bytes)?;
    ensure!(
        crc32fast::hash(&bytes) == u32::from_le_bytes(header[4..].try_into()?),
        "Checkpoint checksum mismatch"
    );
    let snapshot: Snapshot = serde_json::from_slice(&bytes)?;
    if snapshot.version != 1 {
        return Err(
            anyhow::anyhow!("Checkpoint version {}", snapshot.version).context(UnsupportedSnapshot)
        );
    }
    Ok(snapshot)
}
#[derive(Debug)]
struct UnsupportedSnapshot;
impl std::fmt::Display for UnsupportedSnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Unsupported checkpoint format; original recovery files retained. Use a compatible application version")
    }
}
impl std::error::Error for UnsupportedSnapshot {}
fn directory_bytes(path: &Path) -> Result<u64> {
    super::usage::directory_bytes(path)
}
