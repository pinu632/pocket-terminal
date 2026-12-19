use super::*;
use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Line},
};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

#[test]
fn powershell_reports_directory_and_restores_history_without_executing_it() {
    let root = std::env::current_dir()
        .unwrap()
        .join("target")
        .join(format!("shell-integration-{}", Uuid::new_v4()));
    let directory = root.join("space é");
    std::fs::create_dir_all(&directory).unwrap();
    let mut profile = Profiles::default().selected();
    profile.directory = Some(root.to_string_lossy().into_owned());
    let size = Size {
        cols: 140,
        rows: 20,
    };
    let empty = Terminal::new(size, |_| {});
    let history_file = root.join("history.json");
    // Long histories must not exceed Windows' command-line length limit.
    let mut history: Vec<_> = (0..1000)
        .map(|n| format!("Write-Output 'OLD_{n}'"))
        .collect();
    history.push("Write-Output ('RECALL_'+'ONLY')".into());
    std::fs::write(&history_file, serde_json::to_vec(&history).unwrap()).unwrap();
    let (sender, receiver) = mpsc::channel();
    let mut session = Session::waiting(profile, size, move |event| {
        let _ = sender.send(event);
    });
    session
        .restore(
            crate::persistence::Recovery {
                snapshot: crate::persistence::Snapshot::capture(&empty, 0, 100, false),
                history,
                history_file: Some(history_file),
            },
            size,
            0,
            10_000,
        )
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut sent = false;
    let mut recalled = false;
    loop {
        if Instant::now() >= deadline {
            std::fs::write(root.join("timeout-screen.txt"), screen(&session)).unwrap();
            panic!(
                "PowerShell integration timed out: sent={sent}, recalled={recalled}, directory={:?}, report={}",
                session.directory,
                root.display()
            );
        }
        let event = receiver
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("PowerShell integration timed out");
        session.receive(event);
        let output = screen(&session);
        if !sent && output.contains("PS ") && output.ends_with("\n") {
            assert!(
                !output.contains("RECALL_ONLY"),
                "history executed during restoration"
            );
            session.write(b"\x1b[A\r".to_vec());
            sent = true;
        }
        if sent && !recalled && output.contains("RECALL_ONLY") {
            session.write(
                format!(
                    "Set-Location -LiteralPath '{}'\r",
                    directory.to_string_lossy().replace('\'', "''")
                )
                .into_bytes(),
            );
            recalled = true;
        }
        if recalled && session.directory.as_deref() == Some(directory.to_string_lossy().as_ref()) {
            assert!(
                session
                    .history
                    .iter()
                    .any(|line| line.starts_with("Set-Location"))
            );
            break;
        }
    }
    session.write(b"exit\r".to_vec());
    while session.status != Status::Exited {
        session.receive(
            receiver
                .recv_timeout(Duration::from_secs(10))
                .expect("restored shell did not exit"),
        );
    }
    drop(session);
    let resolved = root.canonicalize().unwrap();
    assert!(
        resolved.starts_with(
            std::env::current_dir()
                .unwrap()
                .join("target")
                .canonicalize()
                .unwrap()
        )
    );
    for attempt in 0..30 {
        match std::fs::remove_dir_all(&resolved) {
            Ok(()) => break,
            Err(_) if attempt < 29 => std::thread::sleep(Duration::from_millis(100)),
            Err(error) => panic!("Removing integration fixture: {error}"),
        }
    }
}

fn screen(session: &Session) -> String {
    let term = &session.terminal.term;
    let mut text = String::new();
    for line in -(term.history_size() as i32)..term.screen_lines() as i32 {
        for column in 0..term.columns() {
            text.push(term.grid()[Line(line)][Column(column)].c);
        }
        text.push('\n');
    }
    text
}

#[test]
fn cmd_reports_directory_changes_with_spaces_and_unicode() {
    let root = std::env::current_dir()
        .unwrap()
        .join("target")
        .join(format!("cmd-integration-{}", Uuid::new_v4()));
    let directory = root.join("space é");
    std::fs::create_dir_all(&directory).unwrap();
    let mut profile = Profiles::default()
        .profiles
        .into_iter()
        .find(|p| p.name == "CMD")
        .unwrap();
    profile.directory = Some(root.to_string_lossy().into_owned());
    let (sender, receiver) = mpsc::channel();
    let mut session = Session::spawn(
        profile,
        Size {
            cols: 120,
            rows: 20,
        },
        move |event| {
            let _ = sender.send(event);
        },
    )
    .unwrap();
    session.write(format!("cd /d \"{}\"\r", directory.to_string_lossy()).into_bytes());
    let deadline = Instant::now() + Duration::from_secs(20);
    while session.directory.as_deref() != Some(directory.to_string_lossy().as_ref()) {
        assert!(
            Instant::now() < deadline,
            "CMD did not report its directory"
        );
        session.receive(
            receiver
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .expect("CMD directory report timed out"),
        );
    }
    session.write(b"exit\r".to_vec());
    while session.status != Status::Exited {
        session.receive(receiver.recv_timeout(Duration::from_secs(10)).unwrap());
    }
    drop(session);
    let resolved = root.canonicalize().unwrap();
    assert!(
        resolved.starts_with(
            std::env::current_dir()
                .unwrap()
                .join("target")
                .canonicalize()
                .unwrap()
        )
    );
    for attempt in 0..30 {
        match std::fs::remove_dir_all(&resolved) {
            Ok(()) => break,
            Err(_) if attempt < 29 => std::thread::sleep(Duration::from_millis(100)),
            Err(error) => panic!("Removing CMD fixture: {error}"),
        }
    }
}

#[test]
fn independent_sessions_keep_output_and_state_after_neighbor_exits() {
    let profiles = Profiles::default();
    let profile = profiles
        .profiles
        .iter()
        .find(|p| p.name == "CMD")
        .unwrap()
        .clone();
    let (sender, receiver) = mpsc::channel();
    let mut sessions = Vec::new();
    for index in 0..2 {
        let sender = sender.clone();
        sessions.push(
            Session::spawn(
                profile.clone(),
                Size {
                    cols: 100,
                    rows: 20,
                },
                move |event| {
                    let _ = sender.send((index, event));
                },
            )
            .unwrap(),
        );
    }
    // Queue before startup completes, including a literal space. Input must not vanish.
    sessions[0].write(b"set POCKET_ONE=FIRST_\recho %POCKET_ONE%SESSION\r".to_vec());
    sessions[1].write(b"set POCKET_TWO=SECOND_\recho %POCKET_TWO%SESSION\r".to_vec());
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut first_exit_sent = false;
    let mut survivor_sent = false;
    let mut done = false;
    while !done {
        let (index, event) = receiver
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("independent shells timed out");
        sessions[index].receive(event);
        if !first_exit_sent
            && screen(&sessions[0]).contains("FIRST_SESSION")
            && screen(&sessions[1]).contains("SECOND_SESSION")
        {
            assert!(!screen(&sessions[0]).contains("SECOND_SESSION"));
            assert!(!screen(&sessions[1]).contains("FIRST_SESSION"));
            sessions[0].write(b"exit\r".to_vec());
            first_exit_sent = true;
        }
        if first_exit_sent && !survivor_sent && sessions[0].status == Status::Exited {
            assert!(screen(&sessions[0]).contains("FIRST_SESSION"));
            assert_eq!(sessions[1].status, Status::Running);
            sessions[1].resize(Size { cols: 80, rows: 16 });
            sessions[1].write(b"set POCKET_LAST=STILL_\recho %POCKET_LAST%ALIVE\rexit\r".to_vec());
            survivor_sent = true;
        }
        if survivor_sent && sessions[1].status == Status::Exited {
            assert!(screen(&sessions[1]).contains("STILL_ALIVE"));
            assert_eq!(sessions[1].terminal.term.columns(), 80);
            done = true;
        }
    }
}

#[test]
fn failed_launch_is_local_and_inspectable() {
    let mut profile = Profiles::default().selected();
    profile.executable = "C:\\pocket-terminal-missing\\shell.exe".into();
    let (sender, receiver) = mpsc::channel();
    let mut session = Session::spawn(profile, Size { cols: 80, rows: 24 }, move |event| {
        let _ = sender.send(event);
    })
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while session.status == Status::Starting {
        session.receive(
            receiver
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap(),
        );
    }
    assert!(matches!(session.status, Status::Failed(_)));
    assert_eq!(session.terminal.term.columns(), 80);
}

#[test]
fn live_projection_preserves_scrolled_selection_and_never_emits_query_replies() {
    use alacritty_terminal::{
        index::{Point, Side},
        selection::{Selection, SelectionType},
    };
    use pocket_terminal_protocol::{SessionInfo, Update};
    let size = Size { cols: 10, rows: 3 };
    let mut authoritative = Terminal::new(size, |_| {});
    authoritative.feed_silent(b"one\r\ntwo\r\nthree\r\n");
    let mut projection = Session::waiting(Profiles::default().selected(), size, |_| {
        panic!("A desktop projection emitted an external event")
    });
    fn update(terminal: &mut Terminal, sequence: u64) -> SessionEvent {
        let snapshot =
            crate::persistence::Snapshot::capture_complete(terminal, sequence, 100, false);
        let update = Update {
            info: SessionInfo {
                id: SessionId::new(),
                profile: serde_json::Value::Null,
                title: "test".into(),
                directory: None,
                status: "Running".into(),
                process_id: None,
                output_bytes: 0,
                detached: false,
                created_at: 0,
                detached_at: None,
                last_activity_at: 0,
            },
            sequence,
            base: None,
            screen: serde_json::to_value(snapshot).unwrap(),
            rows: vec![],
            history: vec![],
        };
        let prepared = projection::Decoder::default()
            .prepare(update)
            .unwrap()
            .unwrap();
        SessionEvent::Remote(Box::new(prepared), flow::Budget::global().acquire(0))
    }
    projection.receive(update(&mut authoritative, 1));
    projection
        .terminal
        .term
        .scroll_display(alacritty_terminal::grid::Scroll::Delta(1));
    let mut selection = Selection::new(
        SelectionType::Simple,
        Point::new(Line(-1), Column(0)),
        Side::Left,
    );
    selection.update(Point::new(Line(-1), Column(2)), Side::Right);
    projection.terminal.term.selection = Some(selection);
    assert_eq!(
        projection.terminal.term.selection_to_string().as_deref(),
        Some("one")
    );
    authoritative.feed_silent(b"four\r\n\x1b[6n");
    projection.receive(update(&mut authoritative, 2));
    assert_eq!(
        projection.terminal.term.selection_to_string().as_deref(),
        Some("one")
    );
    assert_eq!(projection.terminal.term.grid().display_offset(), 2);
}
