use super::*;
use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Line},
    term::cell::Flags,
    vte::ansi::{Color, NamedColor},
};
use std::{fs, path::PathBuf};

struct TestRoot(PathBuf);
impl TestRoot {
    fn new() -> Self {
        let root = std::env::current_dir()
            .unwrap()
            .join("target")
            .join("persistence-tests")
            .join(uuid::Uuid::new_v4().to_string());
        fs::create_dir_all(&root).unwrap();
        Self(root)
    }
}
impl Drop for TestRoot {
    fn drop(&mut self) {
        let intended = std::env::current_dir()
            .unwrap()
            .join("target")
            .canonicalize()
            .unwrap();
        let actual = self.0.canonicalize().unwrap();
        assert!(actual.starts_with(intended));
        let _ = fs::remove_dir_all(actual);
    }
}
fn image() -> SavedWorkspace {
    let id = SessionId::new();
    SavedWorkspace {
        window: None,
        workspace: Workspace::new(id),
        sessions: HashMap::from([(
            id,
            SavedSession {
                profile: crate::session::Profiles::default().selected(),
                directory: Some("C:\\saved".into()),
                fallback_from: None,
                scroll: 4,
            },
        )]),
    }
}

#[test]
fn resource_modes_override_session_limits_without_losing_preferences() {
    let id = SessionId::new();
    let legacy: Settings = serde_json::from_str("{}").unwrap();
    assert!(!legacy.low_memory_mode && legacy.save_logs);
    let mut settings = legacy;
    settings.low_memory_mode = true;
    settings.save_logs = false;
    settings.sessions.insert(
        id,
        SessionOverrides {
            memory_lines: Some(50_000),
            persistent_lines: Some(500_000),
            command_entries: Some(20_000),
            unlimited_history: Some(true),
            persist_output: Some(true),
            persist_commands: Some(true),
            ..Default::default()
        },
    );
    let settings: Settings =
        serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
    let effective = settings.for_session(id);
    assert_eq!(effective.memory_lines, 1_000);
    assert_eq!(effective.history_lines(), 2_000);
    assert_eq!(effective.command_entries, 1_000);
    assert!(!effective.unlimited_history);
    assert!(!effective.persist_output && !effective.persist_commands);
    let mut settings = settings;
    settings.low_memory_mode = false;
    settings.save_logs = true;
    let effective = settings.for_session(id);
    assert_eq!(effective.memory_lines, 50_000);
    assert_eq!(effective.command_entries, 20_000);
    assert!(effective.unlimited_history && effective.persist_output && effective.persist_commands);
    settings.low_memory_mode = true;
    settings.sessions.get_mut(&id).unwrap().memory_lines = Some(3);
    assert_eq!(settings.for_session(id).memory_lines, 3);
}

#[test]
fn logs_disabled_still_saves_updated_workspace_paths_and_blocks_worker_recording() {
    let root = TestRoot::new();
    let mut saved = image();
    let id = saved.workspace.active().session;
    let (mut storage, _) = Storage::open(root.0.clone(), |_| {}).unwrap();
    storage.save(saved.clone()).unwrap();
    storage
        .register(
            id,
            crate::terminal::Size { cols: 40, rows: 4 },
            false,
            false,
        )
        .unwrap();
    let mut settings = storage.settings.clone();
    settings.save_logs = false;
    settings.sessions.insert(
        id,
        SessionOverrides {
            persist_output: Some(true),
            persist_commands: Some(true),
            ..Default::default()
        },
    );
    storage.update_settings(settings).unwrap();
    storage
        .record(id, Record::Output(b"PUBLIC_LOG_SENTINEL".to_vec()), false)
        .unwrap();
    storage
        .command(id, "public command".into(), None, false)
        .unwrap();
    // Bypass the front-end guards to verify the worker also enforces the switch.
    storage
        .send(Message::Record(
            id,
            Record::Output(b"WORKER_LOG_SENTINEL".to_vec()),
            None,
        ))
        .unwrap();
    storage
        .send(Message::Command(id, "worker command".into(), None, now()))
        .unwrap();
    saved.sessions.get_mut(&id).unwrap().directory = Some("C:\\projects\\latest".into());
    storage.save(saved).unwrap();
    storage.finish().unwrap();
    drop(storage);
    let mut worker = worker::Worker::open(root.0.clone()).unwrap();
    assert!(!worker.settings.save_logs);
    let restored = worker.database.load().unwrap().unwrap();
    assert_eq!(
        restored.sessions[&id].directory.as_deref(),
        Some("C:\\projects\\latest")
    );
    assert_eq!(restored.workspace.tabs.len(), 1);
    let screen = text(
        &worker
            .register(id, crate::terminal::Size { cols: 40, rows: 4 }, true)
            .unwrap()
            .0,
    );
    assert!(!screen.contains("LOG_SENTINEL"));
    assert!(worker.database.history(id, 100).unwrap().is_empty());
}

#[test]
fn enabling_low_memory_mode_trims_live_worker_and_recovery_scrollback() {
    let root = TestRoot::new();
    let saved = image();
    let id = saved.workspace.active().session;
    let (mut storage, _) = Storage::open(root.0.clone(), |_| {}).unwrap();
    storage.save(saved).unwrap();
    storage
        .register(
            id,
            crate::terminal::Size { cols: 40, rows: 4 },
            false,
            false,
        )
        .unwrap();
    let output = (0..2_200)
        .map(|n| format!("LINE_{n:04}\r\n"))
        .collect::<String>();
    storage
        .record(id, Record::Output(output.into_bytes()), false)
        .unwrap();
    let mut settings = storage.settings.clone();
    settings.unlimited_history = true;
    settings.low_memory_mode = true;
    storage.update_settings(settings).unwrap();
    storage.finish().unwrap();
    drop(storage);
    let snapshot =
        worker::read_snapshot(&root.0.join("sessions").join(key(id)).join("snapshot.bin")).unwrap();
    assert!(snapshot.lines.len() <= 2_004);
    assert!(!text(&snapshot).contains("LINE_0000"));
    assert!(text(&snapshot).contains("LINE_2199"));
    let mut worker = worker::Worker::open(root.0.clone()).unwrap();
    let (snapshot, _) = worker
        .register(id, crate::terminal::Size { cols: 40, rows: 4 }, true)
        .unwrap();
    assert!(snapshot.lines.len() <= 1_004);
    assert!(text(&snapshot).contains("LINE_2199"));
}

#[test]
fn named_workspace_database_roundtrip_retains_inactive_session_metadata() {
    let root = TestRoot::new();
    let mut saved = image();
    let inactive = saved.workspace.active().session;
    let named = saved.workspace.save_named("Saved project").unwrap();
    saved.workspace.current = None;
    let active = SessionId::new();
    saved.workspace = {
        let mut next = Workspace::new(active);
        next.named = saved.workspace.named.clone();
        next
    };
    saved
        .sessions
        .insert(active, saved.sessions[&inactive].clone());
    let mut db = database::Database::open(&root.0).unwrap();
    db.save(&saved).unwrap();
    let restored = db.load().unwrap().unwrap();
    assert_eq!(restored.workspace.named[0].id, named);
    assert!(restored.sessions.contains_key(&inactive));
    assert_eq!(restored.sessions[&inactive].scroll, 4);
    saved.sessions.get_mut(&inactive).unwrap().profile.private = true;
    saved.exclude_private();
    assert!(saved.workspace.named[0].tabs.is_empty());
    assert!(!saved.sessions.contains_key(&inactive));
}
fn text(snapshot: &Snapshot) -> String {
    snapshot
        .lines
        .iter()
        .flat_map(|row| row.iter().map(|cell| cell.c).chain(std::iter::once('\n')))
        .collect()
}

#[test]
fn session_overrides_apply_at_both_write_boundaries_and_survive_restart() {
    let root = TestRoot::new();
    let mut saved = image();
    let first = saved.workspace.active().session;
    let second = SessionId::new();
    saved.workspace.add(second);
    saved
        .sessions
        .insert(second, saved.sessions[&first].clone());
    let (mut storage, _) = Storage::open(root.0.clone(), |_| {}).unwrap();
    storage.save(saved).unwrap();
    for id in [first, second] {
        storage
            .register(
                id,
                crate::terminal::Size { cols: 40, rows: 4 },
                false,
                false,
            )
            .unwrap();
    }
    let mut settings = storage.settings.clone();
    settings.sessions.insert(
        first,
        SessionOverrides {
            persist_output: Some(false),
            persist_commands: Some(false),
            memory_lines: Some(3),
            ..Default::default()
        },
    );
    storage.update_settings(settings).unwrap();
    for id in [first, second] {
        storage
            .record(id, Record::Output(b"OVERRIDE_SENTINEL".to_vec()), false)
            .unwrap();
        storage
            .command(id, "override command".into(), None, false)
            .unwrap();
        storage
            .send(Message::Record(
                id,
                Record::Output(b"WORKER_SENTINEL".to_vec()),
                None,
            ))
            .unwrap();
        storage
            .send(Message::Command(id, "worker command".into(), None, now()))
            .unwrap();
    }
    storage.finish().unwrap();
    drop(storage);
    let mut worker = worker::Worker::open(root.0.clone()).unwrap();
    assert_eq!(worker.settings.for_session(first).memory_lines, 3);
    for id in [first, second] {
        let screen = text(
            &worker
                .register(id, crate::terminal::Size { cols: 40, rows: 4 }, true)
                .unwrap()
                .0,
        );
        assert_eq!(screen.contains("OVERRIDE_SENTINEL"), id == second);
        assert_eq!(screen.contains("WORKER_SENTINEL"), id == second);
        assert_eq!(
            !worker.database.history(id, 100).unwrap().is_empty(),
            id == second
        );
    }
}

#[test]
fn unlimited_history_and_uncompressed_checkpoints_restore_without_line_trimming() {
    let root = TestRoot::new();
    let mut worker = worker::Worker::open(root.0.clone()).unwrap();
    worker.settings.unlimited_history = true;
    worker.settings.compress_output = false;
    worker.settings.persistent_lines = 2;
    let id = SessionId::new();
    let size = crate::terminal::Size { cols: 20, rows: 3 };
    worker.register(id, size, false).unwrap();
    for index in 0..40 {
        worker
            .record(
                id,
                Record::Output(format!("LINE_{index:02}\r\n").into_bytes()),
            )
            .unwrap();
    }
    worker.checkpoint().unwrap();
    let bytes = fs::read(root.0.join("sessions").join(key(id)).join("snapshot.bin")).unwrap();
    assert_eq!(&bytes[..4], b"PKT0");
    drop(worker);
    let mut worker = worker::Worker::open(root.0.clone()).unwrap();
    worker.settings.unlimited_history = true;
    let screen = text(&worker.register(id, size, true).unwrap().0);
    assert!(screen.contains("LINE_00") && screen.contains("LINE_39"));
}

#[test]
fn explicit_history_export_and_deletion_do_not_reintroduce_deleted_data() {
    use pocket_terminal_protocol::{HistoryOperation, Request, Response};
    let root = TestRoot::new();
    let saved = image();
    let id = saved.workspace.active().session;
    let (storage, _) = Storage::open(root.0.clone(), |_| {}).unwrap();
    storage.save(saved).unwrap();
    storage
        .register(
            id,
            crate::terminal::Size { cols: 40, rows: 4 },
            false,
            false,
        )
        .unwrap();
    storage
        .record(
            id,
            Record::Output(b"DELETE_OUTPUT_SENTINEL\r\n".to_vec()),
            false,
        )
        .unwrap();
    storage
        .command(id, "delete me".into(), None, false)
        .unwrap();
    storage.command(id, "keep me".into(), None, false).unwrap();
    assert!(matches!(
        storage
            .maintenance(Request::History {
                session: Some(id),
                operation: HistoryOperation::Export
            })
            .unwrap(),
        Response::Maintenance(_)
    ));
    let exports = fs::read_dir(root.0.join("exports"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert!(
        fs::read_to_string(exports.join(format!("{}.txt", key(id))))
            .unwrap()
            .contains("DELETE_OUTPUT_SENTINEL")
    );
    storage
        .maintenance(Request::History {
            session: Some(id),
            operation: HistoryOperation::DeleteCommand("delete me".into()),
        })
        .unwrap();
    storage
        .maintenance(Request::History {
            session: Some(id),
            operation: HistoryOperation::DeleteOutput,
        })
        .unwrap();
    storage
        .record(id, Record::Output(b"AFTER_DELETE\r\n".to_vec()), false)
        .unwrap();
    storage.finish().unwrap();
    drop(storage);
    let mut worker = worker::Worker::open(root.0.clone()).unwrap();
    assert_eq!(worker.database.history(id, 100).unwrap(), vec!["keep me"]);
    let screen = text(
        &worker
            .register(id, crate::terminal::Size { cols: 40, rows: 4 }, true)
            .unwrap()
            .0,
    );
    assert!(!screen.contains("DELETE_OUTPUT_SENTINEL") && screen.contains("AFTER_DELETE"));
    drop(worker);
    let (storage, _) = Storage::open(root.0.clone(), |_| {}).unwrap();
    storage
        .maintenance(Request::History {
            session: None,
            operation: HistoryOperation::DeleteCommands,
        })
        .unwrap();
    storage.finish().unwrap();
    drop(storage);
    assert!(
        database::Database::open(&root.0)
            .unwrap()
            .history(id, 100)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn archive_management_refuses_live_sessions_and_deletes_only_selected_closed_archive() {
    use pocket_terminal_protocol::{Request, Response};
    let root = TestRoot::new();
    let saved = image();
    let id = saved.workspace.active().session;
    let (storage, _) = Storage::open(root.0.clone(), |_| {}).unwrap();
    storage.save(saved.clone()).unwrap();
    storage
        .register(
            id,
            crate::terminal::Size { cols: 20, rows: 4 },
            false,
            false,
        )
        .unwrap();
    assert!(storage.maintenance(Request::DeleteArchive(id)).is_err());
    let mut closed = saved;
    closed.workspace.tabs.clear();
    storage.save(closed).unwrap();
    let Response::Archives(archives) = storage.maintenance(Request::Archives).unwrap() else {
        panic!()
    };
    assert_eq!(archives.len(), 1);
    storage.maintenance(Request::DeleteArchive(id)).unwrap();
    let Response::Archives(archives) = storage.maintenance(Request::Archives).unwrap() else {
        panic!()
    };
    assert!(archives.is_empty());
    assert!(!root.0.join("archives").join(key(id)).exists());
    storage.finish().unwrap();
}

#[test]
fn incompatible_and_corrupt_databases_are_preserved_and_rejected() {
    for incompatible in [true, false] {
        let root = TestRoot::new();
        if incompatible {
            let db = database::Database::open(&root.0).unwrap();
            db.0.execute_batch("PRAGMA user_version=999; PRAGMA wal_checkpoint(TRUNCATE);")
                .unwrap();
        } else {
            fs::write(root.0.join("pocket-terminal.db"), b"not a database").unwrap();
        }
        let before = fs::read(root.0.join("pocket-terminal.db")).unwrap();
        assert!(Storage::open(root.0.clone(), |_| {}).is_err());
        assert_eq!(before, fs::read(root.0.join("pocket-terminal.db")).unwrap());
    }
}

#[test]
fn quota_admission_counts_database_and_preserves_recovery_on_unsafe_escape_streams() {
    let root = TestRoot::new();
    let mut worker = worker::Worker::open(root.0.clone()).unwrap();
    let id = SessionId::new();
    worker.settings.session_bytes = 1024 * 1024;
    worker.settings.global_bytes = 1024 * 1024;
    worker
        .register(id, crate::terminal::Size { cols: 40, rows: 4 }, false)
        .unwrap();
    worker
        .record(id, Record::Output(b"QUOTA_KEEP\r\n".to_vec()))
        .unwrap();
    worker.checkpoint().unwrap();
    let path = root.0.join("sessions").join(key(id)).join("snapshot.bin");
    let before = fs::read(&path).unwrap();
    worker
        .record(id, Record::Output(b"\x1b]0;".to_vec()))
        .unwrap();
    let mut rejected = false;
    for _ in 0..100 {
        if worker
            .record(id, Record::Output(vec![b'x'; 16 * 1024]))
            .is_err()
        {
            rejected = true;
            break;
        }
    }
    assert!(
        rejected,
        "Unsafe streams must stop at the budget instead of growing indefinitely"
    );
    assert_eq!(before, fs::read(path).unwrap());
    let usage = usage::usage(&root.0).unwrap();
    assert!(usage.sessions_bytes + usage.archives_bytes + usage.database_bytes <= 1024 * 1024);
}

#[test]
fn newer_checkpoint_formats_fail_without_overwriting_recovery_files() {
    for encoding in [true, false] {
        let root = TestRoot::new();
        let mut worker = worker::Worker::open(root.0.clone()).unwrap();
        let id = SessionId::new();
        let size = crate::terminal::Size { cols: 20, rows: 4 };
        let (mut snapshot, _) = worker.register(id, size, false).unwrap();
        let path = root.0.join("sessions").join(key(id)).join("snapshot.bin");
        snapshot.version = 999;
        worker::write_snapshot(&path, &snapshot).unwrap();
        if encoding {
            let mut bytes = fs::read(&path).unwrap();
            bytes[..4].copy_from_slice(b"PKT9");
            fs::write(&path, bytes).unwrap();
        }
        let before = fs::read(&path).unwrap();
        drop(worker);
        let mut worker = worker::Worker::open(root.0.clone()).unwrap();
        assert!(worker.register(id, size, true).is_err());
        worker.checkpoint().unwrap();
        assert_eq!(before, fs::read(path).unwrap());
    }
}

#[test]
fn global_budget_reclaims_wal_and_trims_old_commands_before_protected_metadata() {
    let root = TestRoot::new();
    let mut worker = worker::Worker::open(root.0.clone()).unwrap();
    let saved = image();
    let id = saved.workspace.active().session;
    worker.database.save(&saved).unwrap();
    worker.settings.session_bytes = 1024 * 1024;
    worker.settings.global_bytes = 1024 * 1024;
    for index in 0..150 {
        worker
            .database
            .command(
                id,
                &format!("COMMAND_{index:03}_{}", "x".repeat(16_384)),
                None,
                index,
                10_000,
            )
            .unwrap();
    }
    worker.cleanup().unwrap();
    let usage = usage::usage(&root.0).unwrap();
    assert!(usage.database_bytes + usage.sessions_bytes + usage.archives_bytes <= 1024 * 1024);
    let history = worker.database.history(id, 10_000).unwrap();
    assert!(!history.is_empty() && history.len() < 150);
    assert!(history.last().unwrap().starts_with("COMMAND_149_"));
    assert!(
        worker
            .database
            .load()
            .unwrap()
            .unwrap()
            .sessions
            .contains_key(&id)
    );
}

#[test]
fn a_deleted_default_directory_does_not_prevent_loading_settings() {
    let root = TestRoot::new();
    let directory = root.0.join("default-directory");
    fs::create_dir(&directory).unwrap();
    let settings = Settings {
        default_directory: Some(directory.to_string_lossy().into_owned()),
        ..Default::default()
    };
    settings.save(&root.0).unwrap();
    fs::remove_dir(&directory).unwrap();
    let loaded = Settings::load(&root.0).unwrap();
    assert_eq!(loaded.default_directory, settings.default_directory);
    let mut profile = crate::session::Profiles::default().selected();
    profile.directory = loaded.default_directory;
    assert!(crate::session::integration::restore_directory(&mut profile, None).is_some());
    assert_eq!(PathBuf::from(profile.directory.unwrap()), root.0);
}

#[test]
fn disk_full_during_append_recovers_the_valid_prefix_and_ignores_interrupted_work() {
    use std::io::{self, Write};
    struct ExhaustedDisk {
        file: fs::File,
        remaining: usize,
    }
    impl Write for ExhaustedDisk {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if self.remaining == 0 {
                return Err(io::Error::from(io::ErrorKind::StorageFull));
            }
            let size = bytes.len().min(self.remaining);
            let count = self.file.write(&bytes[..size])?;
            self.remaining -= count;
            Ok(count)
        }
        fn flush(&mut self) -> io::Result<()> {
            self.file.flush()
        }
    }
    let root = TestRoot::new();
    let mut worker = worker::Worker::open(root.0.clone()).unwrap();
    let id = SessionId::new();
    let size = crate::terminal::Size { cols: 40, rows: 4 };
    worker.register(id, size, false).unwrap();
    worker
        .record(id, Record::Output(b"BEFORE_DISK_FULL\r\n".to_vec()))
        .unwrap();
    worker.checkpoint().unwrap();
    drop(worker);
    let directory = root.0.join("sessions").join(key(id));
    let mut disk = ExhaustedDisk {
        file: journal::open(&directory.join("output.journal")).unwrap(),
        remaining: 7,
    };
    let error =
        journal::append(&mut disk, 2, &Record::Output(b"INCOMPLETE_SECRET".to_vec())).unwrap_err();
    assert_eq!(
        error.downcast_ref::<io::Error>().unwrap().kind(),
        io::ErrorKind::StorageFull
    );
    drop(disk);
    fs::write(
        directory.join("snapshot.pending"),
        b"interrupted checkpoint",
    )
    .unwrap();
    fs::create_dir_all(root.0.join("exports").join("interrupted.pending")).unwrap();
    let mut worker = worker::Worker::open(root.0.clone()).unwrap();
    let (snapshot, warning) = worker.register(id, size, true).unwrap();
    assert!(warning.is_some());
    assert!(text(&snapshot).contains("BEFORE_DISK_FULL"));
    assert!(!text(&snapshot).contains("INCOMPLETE_SECRET"));
    assert!(root.0.join("exports").join("interrupted.pending").exists());
}

#[test]
fn workspace_transactions_keep_order_selection_and_explicit_closures() {
    let root = TestRoot::new();
    let mut db = database::Database::open(&root.0).unwrap();
    let mut saved = image();
    let first = saved.workspace.active;
    let id = SessionId::new();
    saved
        .sessions
        .insert(id, saved.sessions.values().next().unwrap().clone());
    saved.workspace.add(id);
    saved.workspace.tabs[0].name = Some("project".into());
    saved.workspace.toggle_pin(first);
    db.save(&saved).unwrap();
    let loaded = db.load().unwrap().unwrap();
    assert_eq!(loaded.workspace.active, saved.workspace.active);
    assert_eq!(loaded.workspace.tabs[0].name.as_deref(), Some("project"));
    assert!(loaded.workspace.tabs[0].pinned);
    saved.workspace.close(&[first]);
    db.save(&saved).unwrap();
    assert_eq!(db.load().unwrap().unwrap().workspace.tabs.len(), 1);
    assert_ne!(db.load().unwrap().unwrap().workspace.tabs[0].id, first);
}
#[test]
fn styled_checkpoint_previous_fallback_and_incomplete_journal_tail() {
    let root = TestRoot::new();
    let id = SessionId::new();
    let size = crate::terminal::Size { cols: 30, rows: 4 };
    let mut worker = worker::Worker::open(root.0.clone()).unwrap();
    worker.register(id, size, false).unwrap();
    worker
        .record(id, Record::Output(b"\x1b[1;31mFIRST\x1b[0m\r\n".to_vec()))
        .unwrap();
    worker.checkpoint().unwrap();
    worker
        .record(
            id,
            Record::Output("Unicode é 界\r\nSECOND\r\n".as_bytes().to_vec()),
        )
        .unwrap();
    worker.checkpoint().unwrap();
    worker
        .record(
            id,
            Record::Resize(crate::terminal::Size { cols: 40, rows: 5 }),
        )
        .unwrap();
    worker.record(id, Record::Output(b"TAIL".to_vec())).unwrap();
    drop(worker);
    let directory = root.0.join("sessions").join(key(id));
    fs::write(directory.join("snapshot.bin"), b"corrupted checkpoint").unwrap();
    use std::io::Write;
    let mut file = journal::open(&directory.join("output.journal")).unwrap();
    file.write_all(&[25, 0, 0]).unwrap();
    drop(file);
    let mut worker = worker::Worker::open(root.0.clone()).unwrap();
    let (snapshot, warning) = worker.register(id, size, true).unwrap();
    assert!(warning.is_some());
    assert!(text(&snapshot).contains("SECOND"));
    assert!(text(&snapshot).contains("TAIL"));
    assert!(text(&snapshot).contains("Unicode é 界"));
    assert_eq!(snapshot.size.cols, 40);
    assert_eq!(snapshot.lines[0][0].fg, Color::Named(NamedColor::Red));
    assert!(snapshot.lines[0][0].flags.contains(Flags::BOLD));
    worker.checkpoint().unwrap();
    drop(worker);
    let mut worker = worker::Worker::open(root.0.clone()).unwrap();
    assert!(text(&worker.register(id, size, true).unwrap().0).contains("TAIL"));
}
#[test]
fn private_sessions_never_reach_metadata_journals_or_commands() {
    let root = TestRoot::new();
    let (storage, _) = Storage::open(root.0.clone(), |_| {}).unwrap();
    let mut saved = image();
    let id = saved.workspace.active().session;
    let private_tab = serde_json::to_string(&saved.workspace.active).unwrap();
    saved.sessions.get_mut(&id).unwrap().profile.private = true;
    storage
        .register(
            id,
            crate::terminal::Size { cols: 80, rows: 24 },
            false,
            true,
        )
        .unwrap();
    storage
        .record(id, Record::Output(b"PRIVATE_SECRET".to_vec()), true)
        .unwrap();
    storage
        .command(id, "PRIVATE_COMMAND".into(), None, true)
        .unwrap();
    storage.save(saved).unwrap();
    storage.finish().unwrap();
    drop(storage);
    assert!(!root.0.join("sessions").join(key(id)).exists());
    let db = database::Database::open(&root.0).unwrap();
    let layout: String =
        db.0.query_row("SELECT layout FROM workspaces WHERE id=1", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert!(
        !layout.contains(&private_tab),
        "private tab identity leaked into the workspace"
    );
    assert!(db.load().unwrap().unwrap().workspace.tabs.is_empty());
    assert_eq!(
        db.0.query_row("SELECT count(*) FROM commands", [], |r| r
            .get::<_, usize>(0))
            .unwrap(),
        0
    );
}
#[test]
fn directory_fallback_is_recorded_without_overwriting_the_missing_path() {
    let root = TestRoot::new();
    let missing = root.0.join("missing").join("nested");
    let mut profile = crate::session::Profiles::default().selected();
    let lost = crate::session::integration::restore_directory(
        &mut profile,
        Some(&missing.to_string_lossy()),
    );
    assert_eq!(lost.as_deref(), Some(missing.to_string_lossy().as_ref()));
    assert_eq!(PathBuf::from(profile.directory.unwrap()), root.0);
}
#[test]
fn snapshot_restore_has_no_external_effects_and_preserves_wrapped_history() {
    let size = crate::terminal::Size { cols: 8, rows: 3 };
    let mut original = crate::terminal::Terminal::new(size, |_| {});
    original.feed("abcdefghijk\r\n1\r\n2\r\n3\r\n4".as_bytes());
    let snapshot = Snapshot::capture(&original, 8, 100, false);
    let mut restored = crate::terminal::Terminal::new(size, |_| {
        panic!("snapshot replay emitted an external event")
    });
    snapshot.install(&mut restored, 100).unwrap();
    assert_eq!(restored.term.history_size(), original.term.history_size());
    for line in -(original.term.history_size() as i32)..3 {
        for col in 0..8 {
            assert_eq!(
                restored.term.grid()[Line(line)][Column(col)],
                original.term.grid()[Line(line)][Column(col)]
            );
        }
    }
}
#[test]
fn history_retention_bounds_entries_without_duplicates() {
    let root = TestRoot::new();
    let mut db = database::Database::open(&root.0).unwrap();
    let saved = image();
    let id = saved.workspace.active().session;
    db.save(&saved).unwrap();
    for n in 0..8 {
        db.command(id, &format!("echo {n}"), None, n, 3).unwrap();
    }
    db.command(id, "echo 7", None, 7, 3).unwrap();
    assert_eq!(
        db.history(id, 10).unwrap(),
        vec!["echo 5", "echo 6", "echo 7"]
    );
}

#[test]
fn checkpoint_preserves_partial_utf8_and_escape_sequences() {
    let root = TestRoot::new();
    let id = SessionId::new();
    let size = crate::terminal::Size { cols: 20, rows: 4 };
    let mut worker = worker::Worker::open(root.0.clone()).unwrap();
    worker.register(id, size, false).unwrap();
    worker
        .record(id, Record::Output(b"\x1b[1;3".to_vec()))
        .unwrap();
    worker.checkpoint().unwrap();
    drop(worker);
    let mut worker = worker::Worker::open(root.0.clone()).unwrap();
    worker.register(id, size, true).unwrap();
    worker
        .record(id, Record::Output(b"1mRED\x1b[0m\r\n\xc3".to_vec()))
        .unwrap();
    worker.checkpoint().unwrap();
    drop(worker);
    let mut worker = worker::Worker::open(root.0.clone()).unwrap();
    worker.register(id, size, true).unwrap();
    worker.record(id, Record::Output(b"\xa9".to_vec())).unwrap();
    worker.checkpoint().unwrap();
    drop(worker);
    let mut worker = worker::Worker::open(root.0.clone()).unwrap();
    let (snapshot, _) = worker.register(id, size, true).unwrap();
    assert!(text(&snapshot).contains("é"));
    assert_eq!(snapshot.lines[0][0].fg, Color::Named(NamedColor::Red));
}

#[test]
fn failed_checkpoint_keeps_the_previous_valid_recovery_files() {
    let root = TestRoot::new();
    let id = SessionId::new();
    let size = crate::terminal::Size { cols: 20, rows: 4 };
    let mut worker = worker::Worker::open(root.0.clone()).unwrap();
    worker.register(id, size, false).unwrap();
    worker
        .record(id, Record::Output(b"DURABLE".to_vec()))
        .unwrap();
    worker.checkpoint().unwrap();
    let directory = root.0.join("sessions").join(key(id));
    let before = fs::read(directory.join("snapshot.bin")).unwrap();
    fs::create_dir(directory.join("snapshot.pending")).unwrap();
    worker
        .record(id, Record::Output(b" RECENT".to_vec()))
        .unwrap();
    assert!(worker.checkpoint().is_err());
    assert_eq!(before, fs::read(directory.join("snapshot.bin")).unwrap());
    drop(worker);
    let mut worker = worker::Worker::open(root.0.clone()).unwrap();
    assert!(text(&worker.register(id, size, true).unwrap().0).contains("DURABLE RECENT"));
}

#[test]
fn second_writer_cannot_open_the_same_data_directory() {
    let root = TestRoot::new();
    let first = worker::Worker::open(root.0.clone()).unwrap();
    assert!(worker::Worker::open(root.0.clone()).is_err());
    drop(first);
    assert!(worker::Worker::open(root.0.clone()).is_ok());
}

#[test]
fn crash_fixture_child() {
    let Some(path) = std::env::var_os("POCKET_CRASH_FIXTURE") else {
        return;
    };
    let path = PathBuf::from(path);
    let (storage, _) = Storage::open(path.clone(), |_| {}).unwrap();
    let saved = image();
    let id = saved.workspace.active().session;
    storage
        .register(
            id,
            crate::terminal::Size { cols: 40, rows: 5 },
            false,
            false,
        )
        .unwrap();
    storage.save(saved).unwrap();
    storage
        .record(
            id,
            Record::Output(b"\x1b[32mSURVIVED_FORCED_TERMINATION\x1b[0m".to_vec()),
            false,
        )
        .unwrap();
    std::thread::sleep(std::time::Duration::from_secs(2));
    fs::write(path.join("fixture.ready"), key(id)).unwrap();
    loop {
        std::thread::park();
    }
}

#[test]
fn recovers_durable_workspace_and_journal_after_forced_process_termination() {
    let root = TestRoot::new();
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "persistence::tests::crash_fixture_child",
            "--nocapture",
        ])
        .env("POCKET_CRASH_FIXTURE", &root.0)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command.spawn().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !root.0.join("fixture.ready").exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    let ready = root.0.join("fixture.ready").exists();
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(ready, "crash fixture did not reach its durable barrier");
    let mut worker = worker::Worker::open(root.0.clone()).unwrap();
    let saved = worker.database.load().unwrap().unwrap();
    assert_eq!(saved.workspace.tabs.len(), 1);
    let snapshot = worker
        .register(
            saved.workspace.active().session,
            crate::terminal::Size { cols: 40, rows: 5 },
            true,
        )
        .unwrap()
        .0;
    assert!(text(&snapshot).contains("SURVIVED_FORCED_TERMINATION"));
    assert_eq!(snapshot.lines[0][0].fg, Color::Named(NamedColor::Green));
}

#[test]
fn alternate_screen_checkpoint_restores_primary_history_and_safe_fresh_shell() {
    let root = TestRoot::new();
    let id = SessionId::new();
    let size = crate::terminal::Size { cols: 30, rows: 4 };
    let mut worker = worker::Worker::open(root.0.clone()).unwrap();
    worker.register(id, size, false).unwrap();
    worker
        .record(
            id,
            Record::Output(b"PRIMARY HISTORY\r\n\x1b[?1049h\x1b[2J\x1b[HALTERNATE SCREEN".to_vec()),
        )
        .unwrap();
    worker.checkpoint().unwrap();
    drop(worker);
    let mut worker = worker::Worker::open(root.0.clone()).unwrap();
    let (snapshot, _) = worker.register(id, size, true).unwrap();
    assert!(text(&snapshot).contains("ALTERNATE SCREEN"));
    assert!(text(snapshot.primary.as_ref().unwrap()).contains("PRIMARY HISTORY"));
    worker.record(id, Record::FreshShell).unwrap();
    worker
        .record(id, Record::Output(b"\r\nNEW SHELL".to_vec()))
        .unwrap();
    worker.checkpoint().unwrap();
    drop(worker);
    let mut worker = worker::Worker::open(root.0.clone()).unwrap();
    let snapshot = worker.register(id, size, true).unwrap().0;
    assert!(snapshot.primary.is_none());
    assert!(text(&snapshot).contains("PRIMARY HISTORY"));
    assert!(text(&snapshot).contains("ALTERNATE SCREEN"));
    assert!(text(&snapshot).contains("NEW SHELL"));
}

#[test]
fn retention_trims_old_history_preserves_visible_screen_and_expires_only_closed_sessions() {
    let root = TestRoot::new();
    let mut worker = worker::Worker::open(root.0.clone()).unwrap();
    worker.settings.persistent_lines = 3;
    worker.settings.memory_lines = 3;
    let mut saved = image();
    let id = saved.workspace.active().session;
    let size = crate::terminal::Size { cols: 30, rows: 4 };
    worker.database.save(&saved).unwrap();
    worker.register(id, size, false).unwrap();
    for index in 0..50 {
        worker
            .record(
                id,
                Record::Output(format!("LINE{index:03}\r\n").into_bytes()),
            )
            .unwrap();
    }
    worker.checkpoint().unwrap();
    drop(worker);
    let mut worker = worker::Worker::open(root.0.clone()).unwrap();
    worker.settings.persistent_lines = 3;
    worker.settings.memory_lines = 3;
    let snapshot = worker.register(id, size, true).unwrap().0;
    assert_eq!(snapshot.lines.len(), 7);
    assert!(snapshot.truncated);
    assert!(!text(&snapshot).contains("LINE000"));
    assert!(text(&snapshot).contains("LINE049"));
    worker.settings.archive_days = 0;
    worker.cleanup().unwrap();
    assert_eq!(
        worker
            .database
            .load()
            .unwrap()
            .unwrap()
            .workspace
            .tabs
            .len(),
        1
    );
    let tab = saved.workspace.active;
    saved.workspace.close(&[tab]);
    worker.database.save(&saved).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(2));
    worker.cleanup().unwrap();
    assert!(
        worker
            .database
            .load()
            .unwrap()
            .unwrap()
            .workspace
            .tabs
            .is_empty()
    );
    assert!(!root.0.join("sessions").join(key(id)).exists());
    assert!(!root.0.join("archives").join(key(id)).exists());
}

#[test]
fn disabling_output_persistence_does_not_replace_existing_history_with_an_empty_checkpoint() {
    let root = TestRoot::new();
    let id = SessionId::new();
    let size = crate::terminal::Size { cols: 30, rows: 4 };
    let mut worker = worker::Worker::open(root.0.clone()).unwrap();
    worker.register(id, size, false).unwrap();
    worker
        .record(id, Record::Output(b"KEEP_PREVIOUS_HISTORY".to_vec()))
        .unwrap();
    worker.checkpoint().unwrap();
    drop(worker);
    let checkpoint = root.0.join("sessions").join(key(id)).join("snapshot.bin");
    let original = fs::read(&checkpoint).unwrap();
    let mut worker = worker::Worker::open(root.0.clone()).unwrap();
    worker.settings.persist_output = false;
    worker.register(id, size, true).unwrap();
    worker.checkpoint().unwrap();
    drop(worker);
    assert_eq!(original, fs::read(checkpoint).unwrap());
    let mut worker = worker::Worker::open(root.0.clone()).unwrap();
    assert!(text(&worker.register(id, size, true).unwrap().0).contains("KEEP_PREVIOUS_HISTORY"));
}

#[test]
fn live_settings_apply_privacy_gates_and_restore_without_recording_the_gap() {
    let root = TestRoot::new();
    let saved = image();
    let id = saved.workspace.active().session;
    let (mut storage, _) = Storage::open(root.0.clone(), |_| {}).unwrap();
    storage.save(saved).unwrap();
    storage
        .register(
            id,
            crate::terminal::Size { cols: 80, rows: 8 },
            false,
            false,
        )
        .unwrap();
    storage
        .record(id, Record::Output(b"PUBLIC_BEFORE\r\n".to_vec()), false)
        .unwrap();
    storage
        .command(id, "public before".into(), None, false)
        .unwrap();
    let mut settings = storage.settings.clone();
    settings.persist_output = false;
    settings.persist_commands = false;
    settings.font_size = 20;
    settings.default_profile = Some("CMD".into());
    storage.update_settings(settings.clone()).unwrap();
    storage
        .record(
            id,
            Record::Output(b"PRIVATE_GAP_SENTINEL\r\n".to_vec()),
            false,
        )
        .unwrap();
    storage
        .command(id, "private gap command".into(), None, false)
        .unwrap();
    // Also exercise worker-side guards, independently of the host-side exclusion.
    storage
        .send(Message::Record(
            id,
            Record::Output(b"WORKER_PRIVATE_GAP\r\n".to_vec()),
            None,
        ))
        .unwrap();
    storage
        .send(Message::Command(
            id,
            "worker private command".into(),
            None,
            now(),
        ))
        .unwrap();
    settings.persist_output = true;
    settings.persist_commands = true;
    settings.persistent_lines = 2;
    storage.update_settings(settings).unwrap();
    storage
        .record(id, Record::Output(b"PUBLIC_AFTER\r\n".to_vec()), false)
        .unwrap();
    storage
        .command(id, "public after".into(), None, false)
        .unwrap();
    let usage = storage.usage(false).unwrap();
    assert_eq!(
        usage.total_bytes,
        usage.database_bytes + usage.sessions_bytes + usage.archives_bytes + usage.other_bytes
    );
    assert!(usage.database_bytes > 0 && usage.sessions_bytes > 0);
    storage.finish().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let (storage, _) = Storage::open(root.0.clone(), move |event| {
        let _ = tx.send(event);
    })
    .unwrap();
    assert_eq!(storage.settings.font_size, 20);
    assert_eq!(storage.settings.default_profile.as_deref(), Some("CMD"));
    storage
        .register(id, crate::terminal::Size { cols: 80, rows: 8 }, true, false)
        .unwrap();
    let recovery = loop {
        if let StorageEvent::Restored(_, result) =
            rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap()
        {
            break result.unwrap();
        }
    };
    let output = text(&recovery.snapshot);
    assert!(output.contains("PUBLIC_AFTER"));
    assert!(output.contains("recording resumed"));
    assert!(!output.contains("PRIVATE_GAP"));
    assert_eq!(recovery.history, vec!["public before", "public after"]);
    storage.finish().unwrap();
}

#[test]
fn rejected_or_failed_settings_save_preserves_effective_settings_and_recording() {
    let root = TestRoot::new();
    let saved = image();
    let id = saved.workspace.active().session;
    let (mut storage, _) = Storage::open(root.0.clone(), |_| {}).unwrap();
    storage.save(saved).unwrap();
    storage
        .register(
            id,
            crate::terminal::Size { cols: 40, rows: 4 },
            false,
            false,
        )
        .unwrap();
    let original = fs::read(root.0.join("settings.json")).unwrap();
    let mut invalid = storage.settings.clone();
    invalid.font_size = 2;
    assert!(storage.update_settings(invalid).is_err());
    assert_eq!(fs::read(root.0.join("settings.json")).unwrap(), original);
    fs::create_dir(root.0.join("settings.pending")).unwrap();
    let mut blocked = storage.settings.clone();
    blocked.persist_output = false;
    assert!(storage.update_settings(blocked).is_err());
    assert!(storage.settings.persist_output);
    assert!(!storage.is_failed());
    assert_eq!(fs::read(root.0.join("settings.json")).unwrap(), original);
    storage
        .record(
            id,
            Record::Output(b"RECORDING_STILL_WORKS\r\n".to_vec()),
            false,
        )
        .unwrap();
    storage.finish().unwrap();
    let mut reader = worker::Worker::open(root.0.clone()).unwrap();
    assert!(
        text(
            &reader
                .register(id, crate::terminal::Size { cols: 40, rows: 4 }, true)
                .unwrap()
                .0
        )
        .contains("RECORDING_STILL_WORKS")
    );
}

#[test]
fn storage_usage_reports_file_categories_and_cleanup_keeps_active_sessions() {
    let root = TestRoot::new();
    let saved = image();
    let id = saved.workspace.active().session;
    let (storage, _) = Storage::open(root.0.clone(), |_| {}).unwrap();
    storage.save(saved).unwrap();
    storage
        .register(
            id,
            crate::terminal::Size { cols: 40, rows: 4 },
            false,
            false,
        )
        .unwrap();
    storage
        .record(id, Record::Output(b"ACTIVE_DATA\r\n".to_vec()), false)
        .unwrap();
    fs::write(root.0.join("archives").join("fixture"), b"archive bytes").unwrap();
    let usage = storage.usage(true).unwrap();
    assert_eq!(usage.archives_bytes, 13);
    assert!(usage.other_bytes > 0);
    storage
        .record(id, Record::Output(b"STILL_ACTIVE\r\n".to_vec()), false)
        .unwrap();
    storage.finish().unwrap();
    let mut reader = worker::Worker::open(root.0.clone()).unwrap();
    let snapshot = reader
        .register(id, crate::terminal::Size { cols: 40, rows: 4 }, true)
        .unwrap()
        .0;
    assert!(text(&snapshot).contains("ACTIVE_DATA"));
    assert!(text(&snapshot).contains("STILL_ACTIVE"));
}

#[test]
fn restarting_while_recording_is_disabled_preserves_old_history_on_resume() {
    let root = TestRoot::new();
    let saved = image();
    let id = saved.workspace.active().session;
    let size = crate::terminal::Size { cols: 100, rows: 8 };
    let (mut storage, _) = Storage::open(root.0.clone(), |_| {}).unwrap();
    storage.save(saved).unwrap();
    storage.register(id, size, false, false).unwrap();
    storage
        .record(
            id,
            Record::Output(b"HISTORY_BEFORE_PAUSE\r\n".to_vec()),
            false,
        )
        .unwrap();
    let mut settings = storage.settings.clone();
    settings.persist_output = false;
    storage.update_settings(settings).unwrap();
    storage.finish().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let (mut storage, _) = Storage::open(root.0.clone(), move |e| {
        let _ = tx.send(e);
    })
    .unwrap();
    storage.register(id, size, true, false).unwrap();
    loop {
        if let StorageEvent::Restored(_, recovery) =
            rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap()
        {
            assert!(text(&recovery.unwrap().snapshot).contains("HISTORY_BEFORE_PAUSE"));
            break;
        }
    }
    storage
        .record(
            id,
            Record::Output(b"RESTARTED_PRIVATE_GAP\r\n".to_vec()),
            false,
        )
        .unwrap();
    let mut settings = storage.settings.clone();
    settings.persist_output = true;
    storage.update_settings(settings).unwrap();
    storage
        .record(
            id,
            Record::Output(b"HISTORY_AFTER_RESUME\r\n".to_vec()),
            false,
        )
        .unwrap();
    storage.finish().unwrap();
    let mut reader = worker::Worker::open(root.0.clone()).unwrap();
    let output = text(&reader.register(id, size, true).unwrap().0);
    assert!(output.contains("HISTORY_BEFORE_PAUSE"));
    assert!(output.contains("HISTORY_AFTER_RESUME"));
    assert!(!output.contains("RESTARTED_PRIVATE_GAP"));
}
