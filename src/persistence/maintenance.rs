//! Explicit user maintenance, serialized with recording on the storage worker.
use super::*;
use alacritty_terminal::grid::Dimensions;
use pocket_terminal_protocol::{ArchiveInfo, HistoryOperation, Request, Response};

impl Worker {
    pub(super) fn maintenance(&mut self, request: Request) -> Result<Response> {
        match request {
            Request::ExportDiagnostics(value) => {
                let directory = self.root.join("exports");
                fs::create_dir_all(&directory)?;
                super::super::usage::ensure_tree(&directory)?;
                let path = directory.join(format!("diagnostics-{}.json", uuid::Uuid::new_v4()));
                let mut file = File::create(&path)?;
                file.write_all(&serde_json::to_vec_pretty(&value)?)?;
                file.sync_all()?;
                Ok(Response::Maintenance(format!(
                    "Exported diagnostics to {}. Includes settings, paths and host warnings; excludes output, commands and profile environment variables.",
                    path.display()
                )))
            }
            Request::History {
                session,
                operation: HistoryOperation::DeleteAll,
            } => {
                self.maintenance(Request::History {
                    session,
                    operation: HistoryOperation::DeleteOutput,
                })?;
                self.maintenance(Request::History {
                    session,
                    operation: HistoryOperation::DeleteCommands,
                })
            }

            Request::Archives => {
                let mut statement = self.database.0.prepare("SELECT id,metadata,closed_at FROM sessions WHERE closed_at IS NOT NULL ORDER BY closed_at DESC")?;
                let rows = statement
                    .query_map([], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, i64>(2)?,
                        ))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                let mut archives = Vec::new();
                for (key, metadata, closed_at) in rows {
                    let id = serde_json::from_value(serde_json::Value::String(key))?;
                    let metadata: super::super::SavedSession = serde_json::from_str(&metadata)?;
                    let path = self.root.join("archives").join(super::super::key(id));
                    let bytes = if path.exists() {
                        directory_bytes(&path)?
                    } else {
                        0
                    };
                    archives.push(ArchiveInfo {
                        id,
                        name: metadata.profile.name,
                        closed_at,
                        bytes,
                    });
                }
                Ok(Response::Archives(archives))
            }
            Request::DeleteArchive(id) => {
                let closed: bool = self.database.0.query_row(
                    "SELECT closed_at IS NOT NULL FROM sessions WHERE id=?1",
                    [super::super::key(id)],
                    |r| r.get(0),
                )?;
                ensure!(
                    closed && !self.tracks.contains_key(&id),
                    "Only closed archives can be deleted"
                );
                for path in [
                    self.directory(id),
                    self.root.join("archives").join(super::super::key(id)),
                ] {
                    if path.exists() {
                        super::super::usage::ensure_tree(&path)?;
                        fs::remove_dir_all(path)?;
                    }
                }
                self.database.0.execute(
                    "DELETE FROM commands WHERE session_id=?1",
                    [super::super::key(id)],
                )?;
                self.database.0.execute(
                    "DELETE FROM tabs WHERE session_id=?1",
                    [super::super::key(id)],
                )?;
                self.database
                    .0
                    .execute("DELETE FROM sessions WHERE id=?1", [super::super::key(id)])?;
                self.compact_database()?;
                Ok(Response::Maintenance(
                    "Archive deleted. External backups are unaffected.".into(),
                ))
            }
            Request::History { session, operation } => {
                self.checkpoint()?;
                let mut statement = self
                    .database
                    .0
                    .prepare("SELECT id FROM sessions WHERE (?1 IS NULL OR id=?1) ORDER BY id")?;
                let ids = statement
                    .query_map([session.map(super::super::key)], |r| r.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                drop(statement);
                ensure!(!ids.is_empty(), "No saved sessions match this operation");
                let export = if operation == HistoryOperation::Export {
                    let path = self
                        .root
                        .join("exports")
                        .join(format!("{}.pending", uuid::Uuid::new_v4()));
                    let exports = self.root.join("exports");
                    fs::create_dir_all(&exports)?;
                    super::super::usage::ensure_tree(&exports)?;
                    fs::create_dir(&path)?;
                    Some(path)
                } else {
                    None
                };
                for key in ids {
                    let id: SessionId =
                        serde_json::from_value(serde_json::Value::String(key.clone()))?;
                    let directory = if self.directory(id).exists() {
                        self.directory(id)
                    } else {
                        self.root.join("archives").join(&key)
                    };
                    if directory.exists() {
                        super::super::usage::ensure_tree(&directory)?;
                    }
                    match &operation {
                        HistoryOperation::DeleteAll => unreachable!(),
                        HistoryOperation::Export => {
                            let destination = export.as_ref().unwrap();
                            let snapshot = self.export_snapshot(id, &directory)?;
                            let text = snapshot
                                .lines
                                .iter()
                                .map(|row| {
                                    row.iter()
                                        .map(|c| c.c)
                                        .collect::<String>()
                                        .trim_end()
                                        .to_owned()
                                        + "\n"
                                })
                                .collect::<String>();
                            fs::write(destination.join(format!("{key}.txt")), text)?;
                            fs::write(
                                destination.join(format!("{key}.screen.json")),
                                serde_json::to_vec_pretty(&snapshot)?,
                            )?;
                            let mut statement = self.database.0.prepare("SELECT id,command,directory,observed_at,executed_at,completed_at,exit_code,duration_ms FROM commands WHERE session_id=?1 ORDER BY id")?;
                            let commands = statement.query_map([&key], |r| Ok(serde_json::json!({
                                "id": r.get::<_,i64>(0)?, "command": r.get::<_,String>(1)?, "directory":r.get::<_,Option<String>>(2)?,
                                "observed_at":r.get::<_,i64>(3)?, "executed_at":r.get::<_,Option<i64>>(4)?, "completed_at":r.get::<_,Option<i64>>(5)?,
                                "exit_code":r.get::<_,Option<i64>>(6)?, "duration_ms":r.get::<_,Option<i64>>(7)?
                            })))?.collect::<rusqlite::Result<Vec<_>>>()?;
                            fs::write(
                                destination.join(format!("{key}.commands.json")),
                                serde_json::to_vec_pretty(&commands)?,
                            )?;
                        }
                        HistoryOperation::DeleteOutput => {
                            let size = self
                                .tracks
                                .get(&id)
                                .map(|t| Size {
                                    cols: t.terminal.term.columns() as u16,
                                    rows: t.terminal.term.screen_lines() as u16,
                                })
                                .unwrap_or(Size { cols: 80, rows: 24 });
                            let active = self.tracks.remove(&id).is_some();
                            if directory.exists() {
                                for entry in fs::read_dir(&directory)? {
                                    let path = entry?.path();
                                    if path.is_file() {
                                        fs::remove_file(path)?;
                                    }
                                }
                            }
                            self.database
                                .0
                                .execute("DELETE FROM checkpoints WHERE session_id=?1", [&key])?;
                            if active {
                                self.register(id, size, false)?;
                            }
                        }
                        HistoryOperation::DeleteCommands | HistoryOperation::DeleteCommand(_) => {
                            self.database.0.execute_batch("PRAGMA secure_delete=ON;")?;
                            if let HistoryOperation::DeleteCommand(command) = &operation {
                                self.database.0.execute(
                                    "DELETE FROM commands WHERE session_id=?1 AND command=?2",
                                    rusqlite::params![key, command],
                                )?;
                            } else {
                                self.database
                                    .0
                                    .execute("DELETE FROM commands WHERE session_id=?1", [&key])?;
                            }
                            let recall = directory.join("history");
                            if recall.exists() {
                                super::super::usage::ensure_tree(&recall)?;
                                fs::remove_dir_all(recall)?;
                            }
                        }
                    }
                }
                if let Some(path) = export {
                    fs::write(
                        path.join("manifest.json"),
                        b"{\"complete\":true,\"version\":1}",
                    )?;
                    let ready = path.with_extension("");
                    fs::rename(&path, &ready)?;
                    Ok(Response::Maintenance(format!(
                        "Exported text, styled snapshots and structured commands to {}",
                        ready.display()
                    )))
                } else {
                    self.compact_database()?;
                    Ok(Response::Maintenance("Application history deleted. Live screens, shell-native history, prior exports and external backups are unaffected. Deleted output will not be copied back from live screens.".into()))
                }
            }
            _ => anyhow::bail!("Unsupported maintenance request"),
        }
    }
    fn compact_database(&self) -> Result<()> {
        self.database.0.execute_batch(
            "PRAGMA wal_checkpoint(TRUNCATE); VACUUM; PRAGMA wal_checkpoint(TRUNCATE);",
        )?;
        Ok(())
    }
    fn export_snapshot(&mut self, id: SessionId, directory: &Path) -> Result<Snapshot> {
        if let Some(track) = self.tracks.get_mut(&id) {
            return Ok(Snapshot::capture_complete(
                &mut track.terminal,
                track.sequence,
                self.settings.for_session(id).history_lines(),
                track.truncated,
            ));
        }
        let mut terminal = Terminal::new(Size { cols: 80, rows: 24 }, |_| {});
        let mut sequence = 0;
        let mut loaded = false;
        for name in ["snapshot.bin", "snapshot.previous.bin"] {
            if let Ok(snapshot) = read_snapshot(&directory.join(name)) {
                snapshot.install(&mut terminal, self.settings.for_session(id).history_lines())?;
                sequence = snapshot.sequence;
                loaded = true;
                break;
            }
        }
        ensure!(
            loaded || !directory.join("snapshot.bin").exists(),
            "No valid checkpoint available for export"
        );
        let mut last = sequence;
        let incomplete = journal::read(
            &directory.join("output.journal"),
            sequence,
            |seq, record| {
                ensure!(seq == last + 1, "Journal sequence gap");
                apply(&mut terminal, &record);
                last = seq;
                Ok(())
            },
        )?;
        ensure!(
            !incomplete,
            "Export stopped: damaged journal; recovery files retained"
        );
        Ok(Snapshot::capture_complete(
            &mut terminal,
            last,
            self.settings.for_session(id).history_lines(),
            false,
        ))
    }
}
