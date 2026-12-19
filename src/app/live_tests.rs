use super::*;
use crate::{session::Status, ui::tabs::Action};
use alacritty_terminal::grid::Dimensions;
use std::path::PathBuf;
use std::{process::Child, time::Duration};
use winit::platform::windows::EventLoopBuilderExtWindows;

fn screen(state: &Running) -> String {
    use alacritty_terminal::index::{Column, Line};
    let term = &state.active().session.terminal.term;
    (-(term.history_size() as i32)..term.screen_lines() as i32)
        .map(|line| {
            (0..term.columns())
                .map(|column| term.grid()[Line(line)][Column(column)].c)
                .collect::<String>()
                + "\n"
        })
        .collect()
}
struct HostGuard(Child);
impl Drop for HostGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
#[ignore = "requires a Windows desktop and GPU; run separately"]
fn native_host_api_dock_survives_asynchronous_resize_projections() {
    use crate::{curl::CurlAction as C, ui::tabs::Overlay};
    use std::os::windows::process::CommandExt;
    let root = std::env::current_dir()
        .unwrap()
        .join("target")
        .join(format!("host-dock-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let current = std::env::current_exe().unwrap();
    let executable = current
        .ancestors()
        .map(|p| p.join("pocket-terminal-host.exe"))
        .find(|p| p.is_file())
        .unwrap();
    let _guard = HostGuard(
        std::process::Command::new(executable)
            .arg("--data-dir")
            .arg(&root)
            .creation_flags(0x08000000)
            .spawn()
            .unwrap(),
    );
    let ready = Instant::now() + Duration::from_secs(10);
    while crate::host_pipe::connect(&crate::host_pipe::name(&root).unwrap()).is_err() {
        assert!(Instant::now() < ready);
        std::thread::sleep(Duration::from_millis(25));
    }
    struct Harness {
        root: PathBuf,
        proxy: EventLoopProxy<AppEvent>,
        state: Option<Running>,
        stage: usize,
        full: crate::terminal::Size,
        at: Instant,
        deadline: Instant,
        frames: Vec<Duration>,
        updates: Vec<Duration>,
    }
    impl ApplicationHandler<AppEvent> for Harness {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            let (host, image) = crate::remote::Client::start(self.root.clone()).unwrap();
            let window = Arc::new(
                event_loop
                    .create_window(
                        Window::default_attributes()
                            .with_visible(false)
                            .with_inner_size(LogicalSize::new(1200, 800)),
                    )
                    .unwrap(),
            );
            let renderer = pollster::block_on(Renderer::new(window)).unwrap();
            let profiles = Profiles {
                default: "CMD".into(),
                ..Default::default()
            };
            let mut state = Running::with_backend(
                renderer,
                profiles,
                self.proxy.clone(),
                None,
                Some(host),
                image,
            )
            .unwrap();
            state.render().unwrap();
            self.full = state.renderer.terminal_size();
            // Hold the save response indefinitely. Autosave must return to the
            // event loop, keep one request in flight, and leave the cache alone.
            let (paused, release) = crate::remote::Client::paused_requests_for_test();
            let real_host = state.host.replace(paused);
            state.settings.metadata_debounce_ms = 0;
            let started = Instant::now();
            state.save_workspace(false).unwrap();
            let pending = state.pending_workspace_save;
            assert!(pending.is_some());
            assert!(state.saved_metadata.is_empty());
            for _ in 0..20 {
                state.save_workspace(false).unwrap();
                assert_eq!(state.pending_workspace_save, pending);
            }
            assert!(started.elapsed() < Duration::from_millis(250));
            release();
            state.host = real_host;
            for _ in 0..7 {
                state.add(state.profiles.selected()).unwrap();
            }
            state.active().session.write(b"for /L %i in (1,1,2000) do @echo DOCK_HOST_READY_%i_abcdefghijklmnopqrstuvwxyz_abcdefghijklmnopqrstuvwxyz_abcdefghijklmnopqrstuvwxyz\r".to_vec());
            self.state = Some(state);
        }
        fn user_event(&mut self, _: &ActiveEventLoop, event: AppEvent) {
            let started = Instant::now();
            let projection = matches!(
                &event,
                AppEvent::Session(_, _, crate::session::SessionEvent::Remote(..))
            );
            let state = self.state.as_mut().unwrap();
            match event {
                AppEvent::WorkspaceSaved(token, bytes, result) => {
                    state.workspace_saved(token, bytes, result)
                }
                AppEvent::Session(id, generation, event) => {
                    state.receive_scoped(id, generation, event)
                }
                AppEvent::Output(id, generation, bytes, permit) => {
                    state.receive_output(id, generation, bytes, permit)
                }
                _ => {}
            }
            if projection && (1..=60).contains(&self.stage) {
                self.updates.push(started.elapsed());
            }
        }
        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
        fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
            assert!(
                Instant::now() < self.deadline,
                "Dock host test stalled at {}",
                self.stage
            );
            let state = self.state.as_mut().unwrap();
            let started = Instant::now();
            state.render().unwrap();
            if (1..=60).contains(&self.stage) {
                self.frames.push(started.elapsed());
            }
            state.save_workspace(false).unwrap();
            if self.stage == 0 && screen(state).contains("DOCK_HOST_READY_2000_") {
                state.action(Action::Curl(C::Open)).unwrap();
                for _ in 0..5 {
                    state.action(Action::Curl(C::NewRequest)).unwrap();
                }
                if let Some(Overlay::Dialog(d)) = &mut state.ui.overlay {
                    d.curl_ui.settled();
                }
                state.render().unwrap();
                // The other seven host projections keep their full-width grid.
                let active = state.workspace.active().session;
                for (id, view) in &state.sessions {
                    if *id != active {
                        assert_eq!(
                            view.session.terminal.term.columns(),
                            self.full.cols as usize
                        );
                    }
                }
                self.stage = 1;
                state.ui.api_divider_drag = true;
                self.at = Instant::now();
            } else if (1..=60).contains(&self.stage)
                && self.at.elapsed() > Duration::from_millis(16)
            {
                state.ui.api_width = if self.stage.is_multiple_of(2) {
                    420.0
                } else {
                    960.0
                };
                state.render().unwrap();
                self.stage += 1;
                self.at = Instant::now();
            } else if self.stage == 61 {
                state.ui.api_divider_drag = false;
                state.action(Action::Curl(C::Close)).unwrap();
                if let Some(Overlay::Dialog(d)) = &mut state.ui.overlay {
                    d.curl_ui.closing = Some(Instant::now() - Duration::from_secs(1));
                }
                state.advance_curl_sheet();
                state.render().unwrap();
                self.stage = 62;
            } else if self.stage == 62
                && state.active().session.terminal.term.columns() == self.full.cols as usize
            {
                assert!(state.active().session.terminal.term.history_size() > 0);
                state.save_workspace(true).unwrap();
                let saved = state.saved_metadata.clone();
                state.workspace_saved(uuid::Uuid::new_v4(), vec![1, 2, 3], Ok(()));
                assert_eq!(
                    state.saved_metadata, saved,
                    "Stale completions must be ignored"
                );
                for id in state.sessions.keys().copied() {
                    state
                        .host
                        .as_ref()
                        .unwrap()
                        .request(pocket_terminal_protocol::Request::Terminate { id, force: true })
                        .unwrap();
                }
                event_loop.exit();
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                Instant::now() + Duration::from_millis(8),
            ));
        }
    }
    let event_loop = EventLoop::<AppEvent>::with_user_event()
        .with_any_thread(true)
        .build()
        .unwrap();
    let proxy = event_loop.create_proxy();
    let mut harness = Harness {
        root,
        proxy,
        state: None,
        stage: 0,
        full: crate::terminal::Size { cols: 1, rows: 1 },
        at: Instant::now(),
        deadline: Instant::now() + Duration::from_secs(25),
        frames: Vec::new(),
        updates: Vec::new(),
    };
    event_loop.run_app(&mut harness).unwrap();
    assert_eq!(harness.stage, 62);
    for (label, mut samples) in [
        ("frame", harness.frames),
        ("projection on UI", harness.updates),
    ] {
        samples.sort();
        if !samples.is_empty() {
            eprintln!(
                "resize {label}: n={} p50={:.2}ms p95={:.2}ms max={:.2}ms",
                samples.len(),
                samples[samples.len() / 2].as_secs_f64() * 1000.0,
                samples[(samples.len() * 95 / 100).min(samples.len() - 1)].as_secs_f64() * 1000.0,
                samples.last().unwrap().as_secs_f64() * 1000.0
            );
        }
    }
}

#[test]
#[ignore = "requires a Windows desktop and GPU; run separately"]
fn native_host_views_release_gpu_and_reattach_the_original_shell() {
    use std::os::windows::process::CommandExt;
    let root = std::env::current_dir()
        .unwrap()
        .join("target")
        .join(format!("native-host-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let current = std::env::current_exe().unwrap();
    let executable = current
        .ancestors()
        .map(|p| p.join("pocket-terminal-host.exe"))
        .find(|p| p.is_file())
        .expect("Build the host with cargo build --bins");
    let _host = HostGuard(
        std::process::Command::new(executable)
            .arg("--data-dir")
            .arg(&root)
            .creation_flags(0x08000000)
            .spawn()
            .unwrap(),
    );
    let ready_deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(file) = crate::host_pipe::connect(&crate::host_pipe::name(&root).unwrap()) {
            drop(file);
            break;
        }
        assert!(Instant::now() < ready_deadline, "Host did not start");
        std::thread::sleep(Duration::from_millis(25));
    }
    struct Harness {
        root: PathBuf,
        proxy: EventLoopProxy<AppEvent>,
        state: Option<Running>,
        stage: u8,
        session: Option<crate::session::SessionId>,
        tab: Option<crate::workspace::TabId>,
        private: Option<crate::session::SessionId>,
        deadline: Instant,
    }
    impl Harness {
        fn launch(&mut self, event_loop: &ActiveEventLoop) {
            let (host, image) = crate::remote::Client::start(self.root.clone()).unwrap();
            let window = Arc::new(
                event_loop
                    .create_window(
                        Window::default_attributes()
                            .with_visible(false)
                            .with_inner_size(LogicalSize::new(900, 600)),
                    )
                    .unwrap(),
            );
            let renderer = pollster::block_on(Renderer::new(window)).unwrap();
            let profiles = Profiles {
                default: "CMD".into(),
                ..Profiles::default()
            };
            let mut state = Running::with_backend(
                renderer,
                profiles,
                self.proxy.clone(),
                None,
                Some(host),
                image,
            )
            .unwrap();
            if self.stage == 0 {
                let blink_deadline = Instant::now() + Duration::from_millis(500);
                state.redraw_at = Some(blink_deadline);
                state.schedule_redraw();
                assert!(
                    state.redraw_at.unwrap() < blink_deadline,
                    "output must preempt the pending cursor blink"
                );
                self.session = Some(state.workspace.active().session);
                self.tab = Some(state.workspace.active);
                state
                    .action(Action::EditSetting(crate::ui::settings::Field::FontSize))
                    .unwrap();
                if let Some(crate::ui::tabs::Overlay::Edit { value, .. }) = &mut state.ui.overlay {
                    *value = "20".into();
                }
                state.action(Action::Submit).unwrap();
                assert!(state.pending_maintenance.is_some());
                state
                    .active()
                    .session
                    .write(b"set POCKET_UI=ui_still_alive_5728\recho NATIVE_READY\r".to_vec());
            } else {
                assert_eq!(Some(state.workspace.active().session), self.session);
                assert_eq!(Some(state.workspace.active), self.tab);
                assert_eq!(state.settings.font_size, 20);
                state.active().session.write(b"echo %POCKET_UI%\r".to_vec());
            }
            state.save_workspace(true).unwrap();
            state.render().unwrap();
            self.state = Some(state);
        }
    }
    impl ApplicationHandler<AppEvent> for Harness {
        fn window_event(&mut self, _: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
            if let Some(state) = &mut self.state
                && state.renderer.window.id() == id
                && matches!(event, WindowEvent::RedrawRequested)
            {
                state.render().unwrap();
            }
        }

        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            self.launch(event_loop);
        }
        fn user_event(&mut self, _: &ActiveEventLoop, event: AppEvent) {
            let Some(state) = &mut self.state else {
                return;
            };
            match event {
                AppEvent::Launch(_)
                | AppEvent::Discovery(..)
                | AppEvent::Broadcast(..)
                | AppEvent::CurlFile(..)
                | AppEvent::CurlResponse(..) => {
                    panic!("Unexpected desktop action in session test")
                }
                AppEvent::Maintenance(id, response) => self
                    .state
                    .as_mut()
                    .unwrap()
                    .maintenance_result(id, response),
                AppEvent::WorkspaceSaved(token, bytes, result) => {
                    state.workspace_saved(token, bytes, result)
                }
                AppEvent::Session(id, generation, event) => {
                    state.receive_scoped(id, generation, event)
                }
                AppEvent::Output(id, generation, bytes, permit) => {
                    state.receive_output(id, generation, bytes, permit)
                }
                AppEvent::Storage(_) => panic!("Desktop must not own a storage worker"),
            }
        }
        fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
            assert!(
                Instant::now() < self.deadline,
                "Native host test stalled at stage {}",
                self.stage
            );
            let Some(state) = self.state.as_mut() else {
                return;
            };
            state.render().unwrap();
            let text = screen(state);
            match self.stage {
                0 if state.active().session.status == Status::Running
                    && state.pending_maintenance.is_none()
                    && state.settings.font_size == 20
                    && text.lines().any(|l| l.trim() == "NATIVE_READY") =>
                {
                    let weak = Arc::downgrade(&state.renderer.window);
                    assert!(state.close_host_window(vec![self.session.unwrap()]));
                    self.state.take();
                    assert!(
                        weak.upgrade().is_none(),
                        "Window/GPU surface still owns the desktop window"
                    );
                    self.stage = 1;
                    self.launch(event_loop);
                }
                1 if text.lines().any(|l| l.trim() == "ui_still_alive_5728") => {
                    assert!(!text.contains("Previous session restored"));
                    // Detach the original tab while another visible tab keeps the manager accessible.
                    state.add(state.profiles.selected()).unwrap();
                    state.request_close(vec![self.tab.unwrap()], false);
                    assert!(!state.perform(Action::KeepRunning));
                    let host = state.host.as_ref().unwrap();
                    if let pocket_terminal_protocol::Response::Sessions(sessions) = host
                        .request(pocket_terminal_protocol::Request::List)
                        .unwrap()
                    {
                        assert!(
                            sessions
                                .iter()
                                .any(|s| Some(s.id) == self.session && s.detached)
                        );
                    }
                    assert!(!state.perform(Action::Reattach(self.session.unwrap())));
                    state.active().session.write(b"echo %POCKET_UI%\r".to_vec());
                    self.stage = 2;
                }
                2 if text.lines().any(|l| l.trim() == "ui_still_alive_5728") => {
                    state.action(Action::NewPrivate).unwrap();
                    self.private = Some(state.workspace.active().session);
                    assert!(state.active().session.remote.is_none());
                    state
                        .active()
                        .session
                        .write(b"echo UI_PRIVATE_SENTINEL\r".to_vec());
                    self.stage = 3;
                }
                3 if text.lines().any(|l| l.trim() == "UI_PRIVATE_SENTINEL") => {
                    let private = self.private.unwrap();
                    let host = state.host.as_ref().unwrap();
                    if let pocket_terminal_protocol::Response::Sessions(sessions) = host
                        .request(pocket_terminal_protocol::Request::List)
                        .unwrap()
                    {
                        assert!(!sessions.iter().any(|s| s.id == private));
                    }
                    if let pocket_terminal_protocol::Response::Workspace(Some(value)) = host
                        .request(pocket_terminal_protocol::Request::Workspace)
                        .unwrap()
                    {
                        let image: crate::persistence::SavedWorkspace =
                            serde_json::from_value(value).unwrap();
                        assert!(!image.sessions.contains_key(&private));
                        assert!(
                            !image
                                .workspace
                                .tabs
                                .iter()
                                .chain(&image.workspace.recently_closed)
                                .any(|tab| tab.session == private)
                        );
                    }
                    let key = serde_json::to_value(private)
                        .unwrap()
                        .as_str()
                        .unwrap()
                        .to_owned();
                    assert!(!self.root.join("sessions").join(key).exists());
                    let tab = state.workspace.active;
                    state.request_close(vec![tab], false);
                    assert!(!state.perform(Action::Confirm));
                    assert!(!state.sessions.contains_key(&private));
                    state.action(Action::HostDiagnostics).unwrap();
                    self.stage = 4;
                }
                4 if state.pending_maintenance.is_none() => {
                    assert!(
                        matches!(&state.ui.overlay, Some(crate::ui::tabs::Overlay::Notice(message)) if message.contains("Host"))
                    );
                    assert_eq!(state.settings.font_size, 20);
                    let session_count = state.sessions.len();
                    state.action(Action::SettingsScope(true)).unwrap();
                    assert!(state.ui.settings_active());
                    assert_eq!(state.sessions.len(), session_count);
                    state
                        .action(Action::EditSetting(crate::ui::settings::Field::MemoryLines))
                        .unwrap();
                    let page = state.ui.settings.as_mut().unwrap();
                    let (_, value, _) = page.editor.as_mut().unwrap();
                    *value = "3".into();
                    let action = page
                        .key(
                            &winit::keyboard::Key::Named(winit::keyboard::NamedKey::Enter),
                            None,
                            winit::keyboard::ModifiersState::empty(),
                        )
                        .unwrap();
                    state.action(action).unwrap();
                    self.stage = 5;
                }
                5 if state.pending_maintenance.is_none() => {
                    let id = self.session.unwrap();
                    assert_eq!(state.settings.for_session(id).memory_lines, 3);
                    assert_eq!(state.settings.memory_lines, 10_000);
                    state.action(Action::SettingsScope(false)).unwrap();
                    let mut settings = state.settings.clone();
                    settings.line_height_percent = 150;
                    settings.font_family = "Consolas".into();
                    settings.font_weight = 500;
                    settings.theme = 1;
                    settings.cursor_style = 3;
                    settings.cursor_blink = true;
                    settings.opacity_percent = 80;
                    settings.tab_title_length = 32;
                    settings.default_directory = Some(self.root.to_string_lossy().into_owned());
                    settings.restore_window = false;
                    state.save_settings(settings).unwrap();
                    self.stage = 6;
                }
                6 if state.pending_maintenance.is_none() => {
                    assert_eq!(state.settings.line_height_percent, 150);
                    assert_eq!(state.settings.font_family, "Consolas");
                    assert_eq!(state.settings.theme, 1);
                    assert_eq!(state.settings.opacity_percent, 80);
                    state.ui.settings.as_mut().unwrap().wheel(-0.75);
                    state.render().unwrap();
                    state.ui.settings.as_mut().unwrap().wheel(0.75);
                    state.render().unwrap();
                    state
                        .action(Action::ManageHistory(
                            self.session,
                            pocket_terminal_protocol::HistoryOperation::Export,
                            true,
                        ))
                        .unwrap();
                    let count = state.sessions.len();
                    state.action(Action::New).unwrap();
                    assert_eq!(state.sessions.len(), count);
                    assert!(state.pending_maintenance.is_some());
                    assert!(!state.request_close(vec![state.workspace.active], false));
                    state.save_workspace(false).unwrap();
                    self.stage = 7;
                }
                7 if state.pending_maintenance.is_none() => {
                    assert!(
                        matches!(&state.ui.overlay,Some(crate::ui::tabs::Overlay::Notice(message)) if message.contains("Exported"))
                    );
                    state
                        .action(Action::ManageHistory(
                            self.session,
                            pocket_terminal_protocol::HistoryOperation::DeleteOutput,
                            false,
                        ))
                        .unwrap();
                    assert!(matches!(
                        state.ui.overlay,
                        Some(crate::ui::tabs::Overlay::Menu(_))
                    ));
                    assert!(state.pending_maintenance.is_none());
                    state
                        .action(Action::ManageHistory(
                            self.session,
                            pocket_terminal_protocol::HistoryOperation::DeleteOutput,
                            true,
                        ))
                        .unwrap();
                    self.stage = 8;
                }
                8 if state.pending_maintenance.is_none() => {
                    assert!(
                        matches!(&state.ui.overlay,Some(crate::ui::tabs::Overlay::Notice(message)) if message.contains("deleted"))
                    );
                    state.ui.overlay = None;
                    state
                        .active()
                        .session
                        .write(b"echo AFTER_NATIVE_DELETE\r".to_vec());
                    self.stage = 9;
                }
                9 if text
                    .lines()
                    .any(|line| line.trim() == "AFTER_NATIVE_DELETE") =>
                {
                    let host = state.host.as_ref().unwrap();
                    for id in state.sessions.keys() {
                        host.request(pocket_terminal_protocol::Request::Terminate {
                            id: *id,
                            force: true,
                        })
                        .unwrap();
                    }
                    assert!(state.close_host_window(Vec::new()));
                    self.state.take();
                    event_loop.exit();
                }
                _ => {}
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                Instant::now() + Duration::from_millis(30),
            ));
        }
    }
    let event_loop = EventLoop::<AppEvent>::with_user_event()
        .with_any_thread(true)
        .build()
        .unwrap();
    let mut harness = Harness {
        root,
        proxy: event_loop.create_proxy(),
        state: None,
        stage: 0,
        session: None,
        tab: None,
        private: None,
        deadline: Instant::now() + Duration::from_secs(60),
    };
    event_loop.run_app(&mut harness).unwrap();
    assert_eq!(harness.stage, 9);
}
