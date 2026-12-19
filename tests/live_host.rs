#![cfg(windows)]
#[allow(dead_code)]
#[path = "../src/host/pipe.rs"]
mod pipe;
use pocket_terminal_protocol::{self as wire, Envelope, Request, Response, SessionId};
use serde_json::{Value, json};
use std::{
    fs::File,
    path::PathBuf,
    process::{Child, Command},
    time::{Duration, Instant},
};
use uuid::Uuid;

struct Fixture {
    root: PathBuf,
    child: Child,
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::current_dir()
            .unwrap()
            .join("target")
            .join(format!("live-host-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let child = Self::spawn(&root);
        Self { root, child }
    }
    fn spawn(root: &PathBuf) -> Child {
        use std::os::windows::process::CommandExt;
        Command::new(env!("CARGO_BIN_EXE_pocket-terminal-host"))
            .args(["--data-dir"])
            .arg(root)
            .creation_flags(0x08000000)
            .spawn()
            .unwrap()
    }
    fn connect(&self) -> (File, Uuid) {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if let Ok(mut file) = pipe::connect(&pipe::name(&self.root).unwrap())
                && let Response::Hello { host, .. } = rpc(
                    &mut file,
                    Request::Hello {
                        version: wire::VERSION,
                    },
                )
            {
                return (file, host);
            }
            assert!(Instant::now() < deadline, "Host did not become available");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
fn rpc(file: &mut File, request: Request) -> Response {
    let response = raw_rpc(file, request);
    assert!(!matches!(response, Response::Error(_)), "{response:?}");
    response
}
fn raw_rpc(file: &mut File, request: Request) -> Response {
    wire::write_frame(
        file,
        &Envelope {
            id: Uuid::new_v4(),
            request,
        },
    )
    .unwrap();
    let mut reader = file.try_clone().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(wire::read_frame(&mut reader));
    });

    rx.recv_timeout(Duration::from_secs(15))
        .expect("Host request timed out")
        .unwrap()
}

#[test]
fn broadcast_checks_target_directory_at_the_host_before_sending() {
    let fixture = Fixture::new();
    let (mut file, _) = fixture.connect();
    let id = SessionId::new();
    let directory = fixture.root.to_string_lossy().into_owned();
    rpc(
        &mut file,
        Request::Create {
            id,
            profile: json!({"name":"CMD","executable":"cmd.exe","args":["/Q","/D"],"directory":directory}),
            cols: 80,
            rows: 24,
        },
    );
    rpc(
        &mut file,
        Request::Input {
            id,
            bytes: b"echo BROADCAST_READY\r".to_vec(),
        },
    );
    wait_screen(&mut file, id, "BROADCAST_READY");
    let response = raw_rpc(
        &mut file,
        Request::BroadcastInput {
            id,
            directory: "C:\\unrelated".into(),
            bytes: b"echo MUST_NOT_SEND\r".to_vec(),
        },
    );
    assert!(matches!(response,Response::Error(e) if e.contains("directory changed")));
    rpc(
        &mut file,
        Request::BroadcastInput {
            id,
            directory,
            bytes: b"echo BROADCAST_ACCEPTED\r".to_vec(),
        },
    );
    wait_screen(&mut file, id, "BROADCAST_ACCEPTED");
    rpc(&mut file, Request::Terminate { id, force: true });
}

#[test]
fn deleting_inactive_named_workspace_keeps_live_sessions_recording_and_recoverable() {
    use pocket_terminal_core::{persistence::SavedWorkspace, workspace::Workspace};
    let fixture = Fixture::new();
    let (mut file, _) = fixture.connect();
    let first = SessionId::new();
    create(&mut file, first);
    let Response::Workspace(Some(value)) = rpc(&mut file, Request::Workspace) else {
        panic!("Missing workspace");
    };
    let mut saved: SavedWorkspace = serde_json::from_value(value).unwrap();
    let named = saved.workspace.save_named("Background project").unwrap();
    rpc(
        &mut file,
        Request::SaveWorkspace(serde_json::to_value(&saved).unwrap()),
    );
    let second = SessionId::new();
    create(&mut file, second);
    let Response::Workspace(Some(value)) = rpc(&mut file, Request::Workspace) else {
        panic!("Missing workspace");
    };
    let mut saved: SavedWorkspace = serde_json::from_value(value).unwrap();
    let mut visible = Workspace::new(second);
    visible.named = saved.workspace.named.clone();
    saved.workspace = visible;
    rpc(
        &mut file,
        Request::SaveWorkspace(serde_json::to_value(&saved).unwrap()),
    );
    saved.workspace.delete_named(named);
    rpc(
        &mut file,
        Request::SaveWorkspace(serde_json::to_value(&saved).unwrap()),
    );
    let Response::Workspace(Some(value)) = rpc(&mut file, Request::Workspace) else {
        panic!("Missing workspace");
    };
    let restored: SavedWorkspace = serde_json::from_value(value).unwrap();
    assert!(
        restored
            .workspace
            .detached
            .iter()
            .any(|t| t.session == first)
    );
    assert!(restored.sessions.contains_key(&first));
    rpc(
        &mut file,
        Request::Input {
            id: first,
            bytes: b"echo NAMED_DELETE_STILL_RECORDING\r".to_vec(),
        },
    );
    wait_screen(&mut file, first, "NAMED_DELETE_STILL_RECORDING");
    rpc(
        &mut file,
        Request::Terminate {
            id: first,
            force: true,
        },
    );
    rpc(
        &mut file,
        Request::Terminate {
            id: second,
            force: true,
        },
    );
}
fn create(file: &mut File, id: SessionId) {
    rpc(
        file,
        Request::Create {
            id,
            profile: json!({"name":"CMD", "executable":"cmd.exe", "args":["/Q", "/D"], "environment":{}, "directory":null,"wsl":false,"private":false}),
            cols: 80,
            rows: 24,
        },
    );
}
fn wait_screen(file: &mut File, id: SessionId, needle: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Response::Updates { updates, warning } = rpc(
            file,
            Request::Poll {
                known: vec![(id, 0)],
            },
        ) {
            assert!(warning.is_none(), "{warning:?}");
            for update in updates {
                // Snapshot rows use run-length encoded cells. Decoding through the public core
                // verifies cursor, modes and the exact screen used by the desktop.
                let snapshot: pocket_terminal_core::persistence::Snapshot =
                    serde_json::from_value(update.screen.clone()).unwrap();
                let text: String = snapshot
                    .lines
                    .iter()
                    .flat_map(|r| r.iter().map(|c| c.c).chain(Some('\n')))
                    .collect();
                if text.lines().any(|line| line.trim() == needle) {
                    return update.screen;
                }
            }
        }
        assert!(Instant::now() < deadline, "Screen did not contain {needle}");
        std::thread::sleep(Duration::from_millis(40));
    }
}
#[test]
fn host_owns_shell_across_detach_disconnect_and_reconnect() {
    let fixture = Fixture::new();
    let (mut file, host_id) = fixture.connect();
    let id = SessionId::new();
    create(&mut file, id);
    // Duplicate create IDs cannot start another process.
    create(&mut file, id);
    rpc(
        &mut file,
        Request::Input {
            id,
            bytes: b"set POCKET_LIVE=retained_83941\recho FIRST_READY\r".to_vec(),
        },
    );
    wait_screen(&mut file, id, "FIRST_READY");
    rpc(&mut file, Request::Detach(id));
    rpc(
        &mut file,
        Request::Input {
            id,
            bytes: b"echo BACKGROUND_OUTPUT\r".to_vec(),
        },
    );
    drop(file);
    std::thread::sleep(Duration::from_millis(200));
    let (mut file, identity) = fixture.connect();
    assert_eq!(identity, host_id);
    rpc(&mut file, Request::Attach(id));
    wait_screen(&mut file, id, "BACKGROUND_OUTPUT");
    rpc(
        &mut file,
        Request::Input {
            id,
            bytes: b"echo %POCKET_LIVE%\r".to_vec(),
        },
    );
    wait_screen(&mut file, id, "retained_83941");
    if let Response::Sessions(sessions) = rpc(&mut file, Request::List) {
        assert_eq!(sessions.len(), 1);
        assert!(!sessions[0].detached);
    } else {
        panic!("Missing session list");
    }
    // A repeated lifecycle envelope has the same result and does not affect other sessions.
    let second = SessionId::new();
    create(&mut file, second);
    let request = Envelope {
        id: Uuid::new_v4(),
        request: Request::Terminate { id, force: true },
    };
    for _ in 0..2 {
        wire::write_frame(&mut file, &request).unwrap();
        assert!(matches!(
            wire::read_frame::<Response>(&mut file).unwrap(),
            Response::Ok
        ));
    }
    rpc(
        &mut file,
        Request::Input {
            id: second,
            bytes: b"echo OTHER_SESSION_ALIVE\r".to_vec(),
        },
    );
    wait_screen(&mut file, second, "OTHER_SESSION_ALIVE");
    rpc(
        &mut file,
        Request::Terminate {
            id: second,
            force: true,
        },
    );
    rpc(&mut file, Request::Close { preserve: vec![] });
}
#[test]
fn host_failure_restores_durable_history_into_a_fresh_shell() {
    let mut fixture = Fixture::new();
    let (mut file, original_host) = fixture.connect();
    let id = SessionId::new();
    create(&mut file, id);
    rpc(
        &mut file,
        Request::Input {
            id,
            bytes: b"set POCKET_PREVIOUS=must_not_survive\recho DURABLE_HOST_HISTORY\r".to_vec(),
        },
    );
    wait_screen(&mut file, id, "DURABLE_HOST_HISTORY");
    rpc(&mut file, Request::Close { preserve: vec![id] });
    drop(file);
    fixture.child.kill().unwrap();
    fixture.child.wait().unwrap();
    fixture.child = Fixture::spawn(&fixture.root);
    let (mut file, new_host) = fixture.connect();
    assert_ne!(original_host, new_host);
    wait_screen(
        &mut file,
        id,
        "Previous session restored - New shell started",
    );
    wait_screen(&mut file, id, "DURABLE_HOST_HISTORY");
    rpc(&mut file,Request::Input { id, bytes:b"if defined POCKET_PREVIOUS (echo BAD_REPLAY) else (echo FRESH_PROCESS_CONFIRMED)\r".to_vec() });
    wait_screen(&mut file, id, "FRESH_PROCESS_CONFIRMED");
    rpc(&mut file, Request::Terminate { id, force: true });
}
#[test]
fn pipe_is_local_user_only_and_rejects_duplicate_hosts_and_versions() {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, LocalFree},
        Security::{Authorization::*, *},
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };
    let fixture = Fixture::new();
    let (mut file, _) = fixture.connect();
    // Keep a real session alive while testing reconnects. An empty host now
    // exits as soon as its last desktop disconnects.
    let id = SessionId::new();
    create(&mut file, id);
    // Read the actual pipe DACL, not merely the descriptor constructor.
    unsafe {
        let mut descriptor = std::ptr::null_mut();
        assert_eq!(
            GetSecurityInfo(
                file.as_raw_handle(),
                SE_KERNEL_OBJECT,
                DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut descriptor
            ),
            0
        );
        let mut text = std::ptr::null_mut();
        assert_ne!(
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                descriptor,
                1,
                DACL_SECURITY_INFORMATION,
                &mut text,
                std::ptr::null_mut()
            ),
            0
        );
        let mut length = 0;
        while *text.add(length) != 0 {
            length += 1;
        }
        let sddl = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
        assert!(sddl.contains(&pipe::user_sid().unwrap()), "{sddl}");
        assert_eq!(sddl.matches("(A;").count(), 1, "{sddl}");
        LocalFree(text.cast());
        LocalFree(descriptor);
    }
    // A restricted external identity must fail the kernel ACL check, even though
    // its underlying user SID is the same as this test account.
    let name = pipe::name(&fixture.root).unwrap();
    unsafe {
        let mut original = std::ptr::null_mut();
        assert_ne!(
            OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut original),
            0
        );
        let sid_text: Vec<u16> = "S-1-1-0\0".to_owned().encode_utf16().collect();
        let mut sid = std::ptr::null_mut();
        assert_ne!(ConvertStringSidToSidW(sid_text.as_ptr(), &mut sid), 0);
        let restriction = SID_AND_ATTRIBUTES {
            Sid: sid,
            Attributes: 0,
        };
        let mut restricted = std::ptr::null_mut();
        assert_ne!(
            CreateRestrictedToken(
                original,
                DISABLE_MAX_PRIVILEGE,
                0,
                std::ptr::null(),
                0,
                std::ptr::null(),
                1,
                &restriction,
                &mut restricted
            ),
            0,
            "{}",
            std::io::Error::last_os_error()
        );
        let impersonated = ImpersonateLoggedOnUser(restricted);
        let rejected = if impersonated != 0 {
            pipe::connect(&name).is_err()
        } else {
            false
        };
        let reverted = RevertToSelf();
        CloseHandle(original);
        CloseHandle(restricted);
        LocalFree(sid);
        assert_ne!(impersonated, 0);
        assert_ne!(reverted, 0);
        assert!(
            rejected,
            "Restricted external client unexpectedly opened the pipe"
        );
    }
    let mut untrusted = pipe::connect(&name).unwrap();
    wire::write_frame(
        &mut untrusted,
        &Envelope {
            id: Uuid::new_v4(),
            request: Request::Workspace,
        },
    )
    .unwrap();
    assert!(
        matches!(wire::read_frame::<Response>(&mut untrusted).unwrap(),Response::Error(message) if message.contains("Handshake"))
    );
    drop(untrusted);
    let mut duplicate = Fixture::spawn(&fixture.root);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = duplicate.try_wait().unwrap() {
            assert!(!status.success());
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(50));
    }
    rpc(&mut file, Request::Close { preserve: vec![id] });
    drop(file);
    std::thread::sleep(Duration::from_millis(100));
    let mut invalid = pipe::connect(&pipe::name(&fixture.root).unwrap()).unwrap();
    wire::write_frame(
        &mut invalid,
        &Envelope {
            id: Uuid::new_v4(),
            request: Request::Hello {
                version: wire::VERSION + 1,
            },
        },
    )
    .unwrap();
    let Response::Error(message) = wire::read_frame::<Response>(&mut invalid).unwrap() else {
        panic!("Expected an explicit version rejection");
    };
    assert!(message.contains(&format!("desktop {}", wire::VERSION + 1)));
    assert!(message.contains(&format!("host {}", wire::VERSION)));
    drop(invalid);
    // Rejected handshakes must not acquire the desktop lease or stop the listener.
    let (mut file, _) = fixture.connect();
    assert!(matches!(
        rpc(&mut file, Request::Workspace),
        Response::Workspace(_)
    ));
    rpc(&mut file, Request::Terminate { id, force: true });
}

#[test]
fn host_shutdown_handles_window_closed_during_startup() {
    for _ in 0..3 {
        let mut fixture = Fixture::new();
        let (file, _) = fixture.connect();
        drop(file);
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if let Some(status) = fixture.child.try_wait().unwrap() {
                assert!(status.success());
                break;
            }
            assert!(
                Instant::now() < deadline,
                "Host or tray lingered after an immediate window close"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

#[test]
fn host_shutdown_tracks_last_session_and_desktop_disconnect() {
    let mut fixture = Fixture::new();
    let (mut file, _) = fixture.connect();
    let id = SessionId::new();
    create(&mut file, id);
    rpc(&mut file, Request::Terminate { id, force: true });
    let Response::Diagnostics(info) = rpc(&mut file, Request::Diagnostics) else {
        panic!("No diagnostics");
    };
    assert_eq!(info.live_sessions, 0);
    assert_eq!(info.clients, 1);
    assert!(fixture.child.try_wait().unwrap().is_none());
    drop(file);
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if let Some(status) = fixture.child.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Host lingered after its last session and window closed"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn host_shutdown_after_storage_failure_retains_checkpoint_without_lingering() {
    let mut fixture = Fixture::new();
    let (mut file, _) = fixture.connect();
    let id = SessionId::new();
    create(&mut file, id);
    rpc(
        &mut file,
        Request::Input {
            id,
            bytes: b"echo CHECKPOINT_BEFORE_FAILURE\r".to_vec(),
        },
    );
    wait_screen(&mut file, id, "CHECKPOINT_BEFORE_FAILURE");
    let Response::Settings(mut settings) = rpc(&mut file, Request::Settings) else {
        panic!("No settings");
    };
    settings["checkpoint_seconds"] = json!(1);
    rpc(&mut file, Request::SetSettings(settings));
    rpc(&mut file, Request::Close { preserve: vec![id] });
    let session_key = serde_json::to_string(&id)
        .unwrap()
        .trim_matches('"')
        .to_owned();
    let directory = fixture.root.join("sessions").join(session_key);
    let checkpoint = std::fs::read(directory.join("snapshot.bin")).unwrap();
    // Block the next checkpoint without damaging any existing recovery files.
    std::fs::create_dir(directory.join("snapshot.pending")).unwrap();
    rpc(
        &mut file,
        Request::Input {
            id,
            bytes: b"echo UNSAVED_AFTER_FAILURE\r".to_vec(),
        },
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Response::Diagnostics(info) = rpc(&mut file, Request::Diagnostics)
            && info.persistence_failed
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Checkpoint failure was not observed"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    rpc(&mut file, Request::Terminate { id, force: true });
    drop(file);
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if let Some(status) = fixture.child.try_wait().unwrap() {
            assert!(
                !status.success(),
                "Storage failure must not report a successful save"
            );
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Failed persistence kept an empty host alive"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(
        std::fs::read(directory.join("snapshot.bin")).unwrap(),
        checkpoint
    );
}

#[test]
fn graceful_exit_preferences_recent_recovery_and_idle_host_shutdown() {
    let mut fixture = Fixture::new();
    let (mut file, _) = fixture.connect();
    let id = SessionId::new();
    create(&mut file, id);
    rpc(
        &mut file,
        Request::Input {
            id,
            bytes: b"echo GRACEFUL_READY\r".to_vec(),
        },
    );
    wait_screen(&mut file, id, "GRACEFUL_READY");
    let preferences = wire::ClosePreferences {
        window: wire::ClosePolicy::Keep,
        tabs: wire::ClosePolicy::Ask,
        pinned_tabs: wire::ClosePolicy::Ask,
    };
    rpc(&mut file, Request::SetClosePreferences(preferences));
    if let Response::ClosePreferences(p) = rpc(&mut file, Request::ClosePreferences) {
        assert_eq!(p.window, wire::ClosePolicy::Keep);
    } else {
        panic!("No preferences");
    }
    rpc(&mut file, Request::Terminate { id, force: false });
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Response::Sessions(sessions) = rpc(&mut file, Request::List)
            && sessions.iter().any(|s| s.id == id && s.status == "Exited")
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Graceful CMD exit did not finish"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let mut image = match rpc(&mut file, Request::Workspace) {
        Response::Workspace(Some(value)) => value,
        _ => panic!("No workspace"),
    };
    let tab = image["workspace"]["tabs"][0].clone();
    image["workspace"]["tabs"] = json!([]);
    image["workspace"]["active"] = json!(Uuid::nil());
    rpc(&mut file, Request::SaveWorkspace(image));
    if let Response::Workspace(Some(image)) = rpc(&mut file, Request::Workspace) {
        assert_eq!(image["workspace"]["recently_closed"][0], tab);
        assert!(image["workspace"]["tabs"].as_array().unwrap().is_empty());
    }
    rpc(&mut file, Request::Close { preserve: vec![] });
    drop(file);
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        if let Some(status) = fixture.child.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        assert!(Instant::now() < deadline, "Empty host did not stop");
        std::thread::sleep(Duration::from_millis(100));
    }
    fixture.child = Fixture::spawn(&fixture.root);
    let (mut file, _) = fixture.connect();
    rpc(&mut file, Request::Attach(id));
    wait_screen(
        &mut file,
        id,
        "Previous session restored - New shell started",
    );
    wait_screen(&mut file, id, "GRACEFUL_READY");
    if let Response::Workspace(Some(image)) = rpc(&mut file, Request::Workspace) {
        assert_eq!(image["workspace"]["tabs"][0], tab);
        assert!(
            image["workspace"]["recently_closed"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }
    rpc(&mut file, Request::Terminate { id, force: true });
}

#[test]
fn detached_records_survive_host_failure_without_unattended_shell_restart() {
    let mut fixture = Fixture::new();
    let (mut file, _) = fixture.connect();
    let id = SessionId::new();
    create(&mut file, id);
    rpc(
        &mut file,
        Request::Input {
            id,
            bytes: b"echo DETACHED_DURABLE\r".to_vec(),
        },
    );
    wait_screen(&mut file, id, "DETACHED_DURABLE");
    rpc(&mut file, Request::Detach(id));
    rpc(&mut file, Request::Close { preserve: vec![] });
    drop(file);
    fixture.child.kill().unwrap();
    fixture.child.wait().unwrap();
    fixture.child = Fixture::spawn(&fixture.root);
    let (mut file, _) = fixture.connect();
    if let Response::Sessions(sessions) = rpc(&mut file, Request::List) {
        assert_eq!(sessions.len(), 1);
        assert!(sessions[0].detached);
        assert_eq!(sessions[0].status, "Restorable (fresh shell)");
        assert_eq!(sessions[0].process_id, None);
    }
    rpc(&mut file, Request::Attach(id));
    wait_screen(
        &mut file,
        id,
        "Previous session restored - New shell started",
    );
    wait_screen(&mut file, id, "DETACHED_DURABLE");
    rpc(&mut file, Request::Terminate { id, force: true });
}

#[test]
fn terminal_event_bursts_do_not_deadlock_the_bounded_host_queue() {
    let fixture = Fixture::new();
    let (mut file, _) = fixture.connect();
    let id = SessionId::new();
    create(&mut file, id);
    rpc(
        &mut file,
        Request::Input {
            id,
            bytes: b"echo BURST_READY\r".to_vec(),
        },
    );
    wait_screen(&mut file, id, "BURST_READY");
    rpc(&mut file, Request::Input { id, bytes: b"powershell.exe -NoProfile -Command \"[Console]::Write(([string][char]7)*1000); [Console]::Write(([string][char]27+'[6n')*100); [Console]::WriteLine('EVENT_STORM_DONE')\"\r".to_vec() });
    wait_screen(&mut file, id, "EVENT_STORM_DONE");
    rpc(&mut file, Request::Terminate { id, force: true });
}

#[test]
fn live_settings_privacy_usage_and_diagnostics_reach_the_storage_worker() {
    let mut fixture = Fixture::new();
    let (mut file, _) = fixture.connect();
    let id = SessionId::new();
    create(&mut file, id);
    rpc(
        &mut file,
        Request::Input {
            id,
            bytes: b"echo SETTINGS_PUBLIC_BEFORE\r".to_vec(),
        },
    );
    wait_screen(&mut file, id, "SETTINGS_PUBLIC_BEFORE");
    let mut settings = match rpc(&mut file, Request::Settings) {
        Response::Settings(value) => value,
        _ => panic!("No settings"),
    };
    settings["font_size"] = json!(20);
    settings["command_color_scheme"] = json!("aurora");
    settings["memory_lines"] = json!(8);
    settings["persist_output"] = json!(false);
    settings["persist_commands"] = json!(false);
    match rpc(&mut file, Request::SetSettings(settings.clone())) {
        Response::Settings(saved) => assert_eq!(saved["command_color_scheme"], "aurora"),
        response => panic!("Settings were not saved: {response:?}"),
    }
    rpc(
        &mut file,
        Request::Input {
            id,
            bytes: b"echo SETTINGS_PRIVATE_GAP\r".to_vec(),
        },
    );
    wait_screen(&mut file, id, "SETTINGS_PRIVATE_GAP");
    rpc(&mut file, Request::Close { preserve: vec![id] });
    drop(file);
    fixture.child.kill().unwrap();
    fixture.child.wait().unwrap();
    fixture.child = Fixture::spawn(&fixture.root);
    let (mut file, _) = fixture.connect();
    wait_screen(&mut file, id, "SETTINGS_PUBLIC_BEFORE");
    settings["persist_output"] = json!(true);
    settings["persist_commands"] = json!(true);
    rpc(&mut file, Request::SetSettings(settings));
    rpc(
        &mut file,
        Request::Input {
            id,
            bytes: b"echo SETTINGS_PUBLIC_AFTER\r".to_vec(),
        },
    );
    wait_screen(&mut file, id, "SETTINGS_PUBLIC_AFTER");
    if let Response::Diagnostics(info) = rpc(&mut file, Request::Diagnostics) {
        assert_eq!(info.protocol, wire::VERSION);
        assert_eq!(info.live_sessions, 1);
        assert_eq!(info.clients, 1);
        assert!(!info.persistence_failed);
    } else {
        panic!("No diagnostics");
    }
    if let Response::StorageUsage(usage) = rpc(&mut file, Request::CleanupStorage) {
        assert!(usage.total_bytes > 0);
        assert_eq!(
            usage.total_bytes,
            usage.sessions_bytes + usage.archives_bytes + usage.database_bytes + usage.other_bytes
        );
    } else {
        panic!("No usage");
    }
    rpc(&mut file, Request::Close { preserve: vec![id] });
    drop(file);
    fixture.child.kill().unwrap();
    fixture.child.wait().unwrap();
    fixture.child = Fixture::spawn(&fixture.root);
    let (mut file, _) = fixture.connect();
    let screen = wait_screen(
        &mut file,
        id,
        "Previous session restored - New shell started",
    );
    let snapshot: pocket_terminal_core::persistence::Snapshot =
        serde_json::from_value(screen).unwrap();
    let text: String = snapshot
        .lines
        .iter()
        .flat_map(|row| row.iter().map(|cell| cell.c).chain(Some('\n')))
        .collect();
    assert!(text.contains("SETTINGS_PUBLIC_AFTER"));
    assert!(!text.contains("SETTINGS_PRIVATE_GAP"));
    if let Response::Settings(value) = rpc(&mut file, Request::Settings) {
        assert_eq!(value["font_size"], 20);
    }
    rpc(&mut file, Request::Terminate { id, force: true });
}

#[test]
fn history_maintenance_diagnostics_and_idle_cleanup_preserve_live_processes() {
    use wire::HistoryOperation;
    let fixture = Fixture::new();
    let (mut file, _) = fixture.connect();
    let live = SessionId::new();
    let exited = SessionId::new();
    for id in [live, exited] {
        create(&mut file, id);
    }
    rpc(
        &mut file,
        Request::Input {
            id: live,
            bytes: b"echo MAINTENANCE_SECRET_OUTPUT\r".to_vec(),
        },
    );
    wait_screen(&mut file, live, "MAINTENANCE_SECRET_OUTPUT");
    let Response::Sessions(before) = rpc(&mut file, Request::List) else {
        panic!()
    };
    let pid = before.iter().find(|s| s.id == live).unwrap().process_id;
    let Response::Maintenance(message) = rpc(&mut file, Request::ExportDiagnostics(Value::Null))
    else {
        panic!()
    };
    assert!(message.contains("Exported diagnostics"));
    let export = std::fs::read_dir(fixture.root.join("exports"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let diagnostics = std::fs::read_to_string(export).unwrap();
    assert!(!diagnostics.contains("MAINTENANCE_SECRET_OUTPUT"));
    assert!(diagnostics.contains("protocol"));
    rpc(
        &mut file,
        Request::History {
            session: Some(live),
            operation: HistoryOperation::DeleteAll,
        },
    );
    rpc(
        &mut file,
        Request::Input {
            id: live,
            bytes: b"echo AFTER_MAINTENANCE\r".to_vec(),
        },
    );
    wait_screen(&mut file, live, "AFTER_MAINTENANCE");
    let Response::Settings(mut settings) = rpc(&mut file, Request::Settings) else {
        panic!()
    };
    settings["idle_detached_seconds"] = json!(1);
    settings["recent_limit"] = json!(1);
    rpc(&mut file, Request::SetSettings(settings));
    for id in [live, exited] {
        rpc(&mut file, Request::Detach(id));
    }
    rpc(
        &mut file,
        Request::Terminate {
            id: exited,
            force: true,
        },
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let Response::Workspace(Some(value)) = rpc(&mut file, Request::Workspace) else {
            panic!()
        };
        let image: pocket_terminal_core::persistence::SavedWorkspace =
            serde_json::from_value(value).unwrap();
        if image
            .workspace
            .recently_closed
            .iter()
            .any(|t| t.session == exited)
        {
            assert!(image.workspace.detached.iter().any(|t| t.session == live));
            assert!(!image.workspace.detached.iter().any(|t| t.session == exited));
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Exited detached session was not cleaned up"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    let Response::Sessions(after) = rpc(&mut file, Request::List) else {
        panic!()
    };
    assert_eq!(after.iter().find(|s| s.id == live).unwrap().process_id, pid);
    assert_eq!(
        after.iter().find(|s| s.id == live).unwrap().status,
        "Running"
    );
}

#[test]
fn disabling_workspace_restore_keeps_saved_sessions_dormant_and_discoverable() {
    let mut fixture = Fixture::new();
    let (mut file, _) = fixture.connect();
    let id = SessionId::new();
    create(&mut file, id);
    let Response::Settings(mut settings) = rpc(&mut file, Request::Settings) else {
        panic!()
    };
    settings["restore_workspace"] = json!(false);
    rpc(&mut file, Request::SetSettings(settings));
    rpc(
        &mut file,
        Request::Close {
            preserve: Vec::new(),
        },
    );
    drop(file);
    fixture.child.kill().unwrap();
    fixture.child.wait().unwrap();
    fixture.child = Fixture::spawn(&fixture.root);
    let (mut file, _) = fixture.connect();
    let Response::Workspace(Some(value)) = rpc(&mut file, Request::Workspace) else {
        panic!()
    };
    let image: pocket_terminal_core::persistence::SavedWorkspace =
        serde_json::from_value(value).unwrap();
    assert!(image.workspace.tabs.is_empty());
    assert!(image.workspace.detached.iter().any(|t| t.session == id));
    let Response::Sessions(sessions) = rpc(&mut file, Request::List) else {
        panic!()
    };
    let saved = sessions.iter().find(|s| s.id == id).unwrap();
    assert!(saved.process_id.is_none());
    assert!(saved.status.contains("Restorable"));
}
