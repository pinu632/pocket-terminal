use super::*;
use crate::{
    session::Status,
    ui::tabs::{Action, Overlay},
    workspace::TabId,
};
use alacritty_terminal::{
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point, Side},
    selection::{Selection, SelectionType},
};
use std::path::PathBuf;
use std::time::Duration;
use winit::platform::windows::EventLoopBuilderExtWindows;

#[test]
#[ignore = "requires Windows desktop and GPU; run separately"]
fn native_api_dock_resizes_terminal_routes_input_and_restores_full_width() {
    use crate::{curl::CurlAction as C, session::SessionTransport};
    use std::sync::Mutex;
    use winit::{
        dpi::PhysicalPosition,
        event::{ElementState, MouseButton, MouseScrollDelta},
        keyboard::Key,
    };
    struct Capture(Arc<Mutex<Vec<Vec<u8>>>>);
    impl SessionTransport for Capture {
        fn input(&self, bytes: Vec<u8>) {
            self.0.lock().unwrap().push(bytes);
        }
        fn resize(&self, _: crate::terminal::Size) {}
    }
    struct Harness {
        proxy: EventLoopProxy<AppEvent>,
    }
    impl ApplicationHandler<AppEvent> for Harness {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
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
            let mut state = Running::new(renderer, profiles, self.proxy.clone()).unwrap();
            state.render().unwrap();
            let full = state.renderer.terminal_size();
            let id = state.workspace.active().session;
            let first_tab = state.workspace.active;
            state.action(Action::Curl(C::Open)).unwrap();
            if let Some(Overlay::Dialog(d)) = &mut state.ui.overlay {
                d.curl_ui.settled();
                d.fields[1].value = "https://example.test".into();
            }
            state.render().unwrap();
            let docked = state.renderer.terminal_size();
            assert!(docked.cols < full.cols && docked.cols > 10);
            assert_eq!(docked.rows, full.rows);
            assert_eq!(
                state.active().session.terminal.term.columns(),
                docked.cols as usize
            );
            let scale = state.renderer.window.scale_factor() as f32;
            let bounds = match &state.ui.overlay {
                Some(Overlay::Dialog(d)) => d.curl_ui.bounds.unwrap(),
                _ => unreachable!(),
            };
            assert!(bounds.x > 0.0);
            assert!(
                (bounds.x - docked.cols as f32 * state.renderer.cell_size().0).abs() < 40.0 * scale
            );
            let before = match &state.ui.overlay {
                Some(Overlay::Dialog(d)) => d.fields[1].value.clone(),
                _ => unreachable!(),
            };
            let input = Arc::new(Mutex::new(Vec::new()));
            state.active_mut().session.remote = Some(Box::new(Capture(input.clone())));
            state.pointer_moved(PhysicalPosition::new(
                40.0 * scale as f64,
                120.0 * scale as f64,
            ));
            state.pointer_button(MouseButton::Left, ElementState::Pressed);
            state.pointer_button(MouseButton::Left, ElementState::Released);
            assert!(state.ui.api_terminal_focus && state.ui.api_docked());
            state.key_input(Key::Character("t".into()), Some("t"), false);
            assert_eq!(*input.lock().unwrap(), vec![b"t".to_vec()]);
            assert!(
                matches!(&state.ui.overlay, Some(Overlay::Dialog(d)) if d.fields[1].value == before)
            );
            state.render().unwrap();
            let url = match &state.ui.overlay {
                Some(Overlay::Dialog(d)) => {
                    d.curl_ui
                        .editor_bounds
                        .iter()
                        .find(|(i, _)| *i == 1)
                        .unwrap()
                        .1
                }
                _ => unreachable!(),
            };
            state.pointer_moved(PhysicalPosition::new(
                (url.x + 30.0 * scale) as f64,
                (url.y + url.height * 0.5) as f64,
            ));
            state.pointer_button(MouseButton::Left, ElementState::Pressed);
            state.pointer_button(MouseButton::Left, ElementState::Released);
            assert!(!state.ui.api_terminal_focus);
            state.key_input(Key::Character("a".into()), Some("a"), false);
            assert!(
                matches!(&state.ui.overlay, Some(Overlay::Dialog(d)) if d.fields[1].value != before)
            );
            assert_eq!(input.lock().unwrap().len(), 1);
            state.active_mut().session.remote = None;
            state.pointer_moved(PhysicalPosition::new(bounds.x as f64, 180.0 * scale as f64));
            state.pointer_button(MouseButton::Left, ElementState::Pressed);
            assert!(state.ui.api_divider_drag);
            state.pointer_moved(PhysicalPosition::new(
                (bounds.x + 90.0 * scale) as f64,
                180.0 * scale as f64,
            ));
            state.render().unwrap();
            state.pointer_button(MouseButton::Left, ElementState::Released);
            assert!(state.renderer.terminal_size().cols > docked.cols);
            assert!(!state.ui.api_divider_drag);
            state.action(Action::New).unwrap();
            state.render().unwrap();
            assert!(state.ui.api_docked());
            state.action(Action::Select(first_tab)).unwrap();
            state.render().unwrap();
            assert_eq!(state.workspace.active().session, id);
            assert!(state.ui.api_docked());
            let output = (0..200)
                .map(|n| format!("DOCK_LINE_{n}\r\n"))
                .collect::<String>();
            state.receive(
                id,
                crate::session::SessionEvent::Pty(crate::pty::PtyEvent::Output(
                    output.into_bytes(),
                )),
            );
            state.pointer_moved(PhysicalPosition::new(
                40.0 * scale as f64,
                140.0 * scale as f64,
            ));
            state.wheel(MouseScrollDelta::LineDelta(0.0, 3.0));
            state.render().unwrap();
            assert!(
                state.active().scroll.is_animating()
                    || state.active().session.terminal.term.grid().display_offset() > 0
            );
            state.action(Action::Curl(C::Close)).unwrap();
            if let Some(Overlay::Dialog(d)) = &mut state.ui.overlay {
                d.curl_ui.closing = Some(Instant::now() - Duration::from_secs(1));
            }
            state.advance_curl_sheet();
            state.render().unwrap();
            assert!(!state.ui.api_docked());
            assert_eq!(state.renderer.terminal_size(), full);
            assert_eq!(
                state.active().session.terminal.term.columns(),
                full.cols as usize
            );
            // A narrow window can give the API the entire viewport before the
            // host's old terminal projection arrives. Zero-width clipping must
            // remain a valid GPU draw and recover on the next layout.
            state.renderer.set_terminal_pane(Some(0.0), false);
            state
                .renderer
                .render(&state.sessions[&id].session.terminal.term, 0.0)
                .unwrap();
            state.render().unwrap();
            event_loop.exit();
        }
        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
    }
    let event_loop = EventLoop::<AppEvent>::with_user_event()
        .with_any_thread(true)
        .build()
        .unwrap();
    let proxy = event_loop.create_proxy();
    event_loop.run_app(&mut Harness { proxy }).unwrap();
}

#[test]
#[ignore = "requires Windows desktop and GPU; run separately"]
fn native_resource_settings_toggle_and_trim_existing_terminal() {
    use crate::ui::settings::{Section, Toggle};
    struct Harness {
        proxy: EventLoopProxy<AppEvent>,
    }
    impl ApplicationHandler<AppEvent> for Harness {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            let window = Arc::new(
                event_loop
                    .create_window(
                        Window::default_attributes()
                            .with_visible(false)
                            .with_inner_size(LogicalSize::new(1000, 750)),
                    )
                    .unwrap(),
            );
            let renderer = pollster::block_on(Renderer::new(window)).unwrap();
            let profiles = Profiles {
                default: "CMD".into(),
                ..Default::default()
            };
            let mut state = Running::new(renderer, profiles, self.proxy.clone()).unwrap();
            let id = state.workspace.active().session;
            let output = (0..1_500)
                .map(|n| format!("LINE_{n}\r\n"))
                .collect::<String>();
            state.receive(
                id,
                crate::session::SessionEvent::Pty(crate::pty::PtyEvent::Output(
                    output.into_bytes(),
                )),
            );
            assert!(state.active().session.terminal.term.history_size() > 1_000);
            state.action(Action::Settings).unwrap();
            state
                .action(Action::ToggleSetting(Toggle::LowMemory))
                .unwrap();
            assert!(state.settings.low_memory_mode);
            assert!(state.active().session.terminal.term.history_size() <= 1_000);
            state.render().unwrap();
            let page = state.ui.settings.as_ref().unwrap();
            assert!(
                page.rows
                    .iter()
                    .any(|row| row.title == "Low-memory mode" && row.checked == Some(true))
            );
            state
                .action(Action::SettingsSection(Section::Persistence))
                .unwrap();
            state
                .action(Action::ToggleSetting(Toggle::SaveLogs))
                .unwrap();
            state.render().unwrap();
            assert!(!state.settings.save_logs);
            assert!(state.settings.restore_workspace);
            assert!(
                state
                    .ui
                    .settings
                    .as_ref()
                    .unwrap()
                    .rows
                    .iter()
                    .any(|row| row.title == "Save terminal logs" && row.checked == Some(false))
            );
            state
                .action(Action::ToggleSetting(Toggle::LowMemory))
                .unwrap();
            assert_eq!(state.settings.for_session(id).memory_lines, 10_000);
            state.action(Action::SettingsScope(true)).unwrap();
            assert!(
                !state
                    .ui
                    .settings
                    .as_ref()
                    .unwrap()
                    .rows
                    .iter()
                    .any(|row| matches!(
                        row.action,
                        Action::ToggleSetting(Toggle::SaveLogs | Toggle::LowMemory)
                    ))
            );
            event_loop.exit();
        }
        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
    }
    let event_loop = EventLoop::<AppEvent>::with_user_event()
        .with_any_thread(true)
        .build()
        .unwrap();
    let proxy = event_loop.create_proxy();
    event_loop.run_app(&mut Harness { proxy }).unwrap();
}

#[test]
#[ignore = "requires Windows desktop and GPU; run separately"]
fn native_api_client_switches_requests_routes_results_and_restores_saved_tabs() {
    use crate::curl::CurlAction as C;
    use std::sync::atomic::{AtomicBool, Ordering};
    struct Harness {
        proxy: EventLoopProxy<AppEvent>,
        root: PathBuf,
    }
    impl ApplicationHandler<AppEvent> for Harness {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            let window = Arc::new(
                event_loop
                    .create_window(
                        Window::default_attributes()
                            .with_visible(false)
                            .with_inner_size(LogicalSize::new(1000, 750)),
                    )
                    .unwrap(),
            );
            let renderer = pollster::block_on(Renderer::new(window)).unwrap();
            let profiles = Profiles {
                default: "CMD".into(),
                ..Default::default()
            };
            let mut state = Running::new(renderer, profiles, self.proxy.clone()).unwrap();
            state.api_client = crate::api_client::ApiClient::load(Some(self.root.clone()));
            state.action(Action::Curl(C::Open)).unwrap();
            let job = uuid::Uuid::new_v4();
            let picker = uuid::Uuid::new_v4();
            let cancel = Arc::new(AtomicBool::new(false));
            if let Some(Overlay::Dialog(dialog)) = &mut state.ui.overlay {
                dialog.fields[0].value = "POST".into();
                dialog.fields[1].value = "[base_url]/posts".into();
                dialog.fields[7].value = "json".into();
                dialog.fields[8].value = "{\"id\":[id]}".into();
                dialog.fields[crate::api_client::VARIABLES].value =
                    "{\"base_url\":\"https://example.test\",\"id\":7}".into();
                dialog.curl_ui.job = Some(job);
                dialog.curl_ui.cancel = Some(cancel.clone());
                dialog.running = true;
                dialog.picker_id = Some(picker);
                dialog.curl_ui.settled();
            }
            state.render().unwrap();
            let url = match &state.ui.overlay {
                Some(Overlay::Dialog(d)) => {
                    d.curl_ui
                        .editor_bounds
                        .iter()
                        .find(|(field, _)| *field == 1)
                        .unwrap()
                        .1
                }
                _ => unreachable!(),
            };
            let scale = state.renderer.window.scale_factor();
            let hit = state
                .renderer
                .editor_hit(
                    f64::from(url.x) + 28.0 * scale,
                    f64::from(url.y + url.height * 0.5),
                    1,
                )
                .unwrap();
            if let Some(Overlay::Dialog(d)) = &mut state.ui.overlay {
                d.curl_point(hit, false, true);
                assert_eq!(d.curl_ui.url_variable.as_deref(), Some("base_url"));
            }
            state.render().unwrap();
            if let Some(Overlay::Dialog(d)) = &mut state.ui.overlay {
                d.key(
                    &winit::keyboard::Key::Character("a".into()),
                    None,
                    winit::keyboard::ModifiersState::CONTROL,
                );
                d.paste("https://example.test");
            }
            state.action(Action::Curl(C::SaveUrlVariable)).unwrap();
            assert!(
                matches!(&state.ui.overlay, Some(Overlay::Dialog(d)) if d.curl_ui.url_variable.is_none())
            );
            state.action(Action::Curl(C::Tab(2))).unwrap();
            state.render().unwrap();
            let header_key = crate::curl::table::cell(1, 0, 0);
            if let Some(Overlay::Dialog(d)) = &mut state.ui.overlay {
                d.focus_field(header_key);
                d.paste("Content-T");
            }
            state.render().unwrap();
            let choose_header = match &mut state.ui.overlay {
                Some(Overlay::Dialog(d)) => d
                    .key(
                        &winit::keyboard::Key::Named(winit::keyboard::NamedKey::Enter),
                        None,
                        winit::keyboard::ModifiersState::empty(),
                    )
                    .unwrap(),
                _ => unreachable!(),
            };
            state.action(choose_header).unwrap();
            state.render().unwrap();
            let choose_value = match &mut state.ui.overlay {
                Some(Overlay::Dialog(d)) => {
                    let menu = d.curl_ui.header_suggestions.as_ref().unwrap();
                    assert_eq!(menu.field, header_key + 1);
                    assert_eq!(menu.values[0], "application/json");
                    d.key(
                        &winit::keyboard::Key::Named(winit::keyboard::NamedKey::Enter),
                        None,
                        winit::keyboard::ModifiersState::empty(),
                    )
                    .unwrap()
                }
                _ => unreachable!(),
            };
            state.action(choose_value).unwrap();
            assert!(
                matches!(&state.ui.overlay, Some(Overlay::Dialog(d)) if d.fields[6].value.contains("application/json"))
            );
            state.action(Action::Curl(C::NewRequest)).unwrap();
            assert!(!cancel.load(Ordering::Relaxed));
            state.render().unwrap();
            state.action(Action::Curl(C::RequestMenu)).unwrap();
            state.render().unwrap();
            assert!(
                matches!(&state.ui.overlay, Some(Overlay::Dialog(d)) if d.curl_ui.request_menu)
            );
            state.action(Action::Curl(C::DismissChoices)).unwrap();
            assert!(
                matches!(&state.ui.overlay, Some(Overlay::Dialog(d)) if !d.curl_ui.request_menu)
            );
            state.curl_file_result(picker, Ok(Some("C:/request.txt".into())));
            state.curl_response(
                job,
                Ok(crate::curl::CurlResponse {
                    info: Some(crate::curl::response::ResponseInfo::capture(Some(&serde_json::json!({"response_code":200,"http_version":"2","scheme":"https","time_total":0.283,"size_download":7946,"remote_ip":"1.2.3.4","remote_port":443})), "HTTP/2 200", 283.0, 7946, None)),
                    summary: "200 OK".into(),
                    headers: "Content-Type: application/json".into(),
                    body: "{\"created\":true}".into(),
                    success: true,
                }),
            );
            assert_eq!(state.api_client.active, 1);
            if let Some(Overlay::Dialog(dialog)) = &state.ui.overlay {
                assert!(dialog.curl_ui.response.is_none());
            }
            state.action(Action::Curl(C::SelectRequest(0))).unwrap();
            state.action(Action::Curl(C::NetworkInfo)).unwrap();
            state.render().unwrap();
            assert!(
                matches!(&state.ui.overlay, Some(Overlay::Dialog(d)) if d.curl_ui.network_open && d.curl_ui.editor_bounds.is_empty())
            );
            state.action(Action::Curl(C::DismissNetworkInfo)).unwrap();
            state.render().unwrap();
            assert!(
                matches!(&state.ui.overlay, Some(Overlay::Dialog(d)) if !d.curl_ui.network_open)
            );
            state.action(Action::Curl(C::Preview)).unwrap();
            if let Some(Overlay::Dialog(dialog)) = &state.ui.overlay {
                assert_eq!(dialog.fields[9].value, "C:/request.txt");
                assert_eq!(
                    dialog.curl_ui.response.as_ref().unwrap().body,
                    "{\"created\":true}"
                );
                assert!(dialog.curl_preview.contains("https://example.test/posts"));
                assert!(dialog.curl_preview.contains("\"id\":7"));
                assert_eq!(dialog.fields[1].value, "[base_url]/posts");
            }
            state.action(Action::Curl(C::Tab(5))).unwrap();
            state.render().unwrap();
            state.save_workspace(true).unwrap();
            state.action(Action::Curl(C::Close)).unwrap();
            if let Some(Overlay::Dialog(dialog)) = &mut state.ui.overlay {
                dialog.curl_ui.closing = Some(Instant::now() - Duration::from_secs(1));
            }
            state.advance_curl_sheet();
            assert!(state.ui.overlay.is_none());
            state.action(Action::Curl(C::Open)).unwrap();
            if let Some(Overlay::Dialog(dialog)) = &mut state.ui.overlay {
                dialog.curl_ui.settled();
            }
            state.render().unwrap();
            state.save_workspace(true).unwrap();
            drop(state);
            let mut restored = crate::api_client::ApiClient::load(Some(self.root.clone()));
            assert!(restored.error.is_none());
            assert_eq!(restored.tabs.len(), 2);
            assert_eq!(restored.active, 0);
            let dialog = restored.take_active();
            assert_eq!(dialog.fields[1].value, "[base_url]/posts");
            assert_eq!(dialog.curl_ui.tab, 5);
            assert!(!dialog.running);
            restored.park(dialog);
            event_loop.exit();
        }
        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
    }
    let root = std::env::current_dir()
        .unwrap()
        .join("target")
        .join(format!("native-api-client-{}", uuid::Uuid::new_v4()));
    let event_loop = EventLoop::<AppEvent>::with_user_event()
        .with_any_thread(true)
        .build()
        .unwrap();
    let proxy = event_loop.create_proxy();
    event_loop
        .run_app(&mut Harness {
            proxy,
            root: root.clone(),
        })
        .unwrap();
    std::fs::remove_file(root.join("api-client.json")).unwrap();
    std::fs::remove_dir(root).unwrap();
}

#[test]
#[ignore = "requires a Windows desktop and GPU; run separately"]
fn native_project_selection_opens_workspace_and_broadcasts() {
    use crate::{ui::dialog::DialogAction as D, workspace::launch::LaunchRequest};
    struct Harness {
        state: Option<Running>,
        proxy: EventLoopProxy<AppEvent>,
        root: PathBuf,
        stage: u8,
        deadline: Instant,
    }
    impl ApplicationHandler<AppEvent> for Harness {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            let window = Arc::new(
                event_loop
                    .create_window(
                        Window::default_attributes()
                            .with_visible(false)
                            .with_inner_size(LogicalSize::new(800, 600)),
                    )
                    .unwrap(),
            );
            let renderer = pollster::block_on(Renderer::new(window)).unwrap();
            let profiles = Profiles {
                default: "CMD".into(),
                ..Default::default()
            };
            let mut state = Running::new(renderer, profiles, self.proxy.clone()).unwrap();
            state.launch_request(LaunchRequest {
                directory: Some(self.root.clone()),
                children: true,
                ..Default::default()
            });
            self.state = Some(state);
        }
        fn user_event(&mut self, _: &ActiveEventLoop, event: AppEvent) {
            let state = self.state.as_mut().unwrap();
            match event {
                AppEvent::CurlFile(id, result) => state.curl_file_result(id, result),
                AppEvent::CurlResponse(id, result) => state.curl_response(id, result),
                AppEvent::Launch(request) => state.launch_request(request),
                AppEvent::Discovery(id, result) => state.discovery_result(id, result),
                AppEvent::Broadcast(job, id, status) => state.broadcast_status(job, id, status),
                AppEvent::Session(id, generation, event) => {
                    state.receive_scoped(id, generation, event)
                }
                AppEvent::Output(id, generation, bytes, permit) => {
                    state.receive_output(id, generation, bytes, permit)
                }
                AppEvent::Maintenance(id, result) => state.maintenance_result(id, result),
                #[cfg(windows)]
                AppEvent::WorkspaceSaved(token, bytes, result) => {
                    state.workspace_saved(token, bytes, result)
                }
                AppEvent::Storage(_) => {}
            }
        }
        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
            if matches!(event, WindowEvent::RedrawRequested) {
                self.state.as_mut().unwrap().render().unwrap();
            }
        }
        fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
            assert!(
                Instant::now() < self.deadline,
                "Project workflow stalled at stage {}",
                self.stage
            );
            let state = self.state.as_mut().unwrap();
            state.advance_opening();
            match self.stage {
                0 if matches!(&state.ui.overlay, Some(Overlay::Dialog(_))) => {
                    state.render().unwrap();
                    if let Some(Overlay::Dialog(dialog)) = &mut state.ui.overlay {
                        assert_eq!(
                            dialog.entries.len(),
                            2,
                            "Generated dist directory must be skipped"
                        );
                        assert!(dialog.entries.iter().all(|e| e.project));
                        assert_eq!(dialog.selected(), 0);
                        for entry in &mut dialog.entries {
                            entry.selected = true;
                        }
                        dialog.save = true;
                        dialog.fields[1].value = "Selected projects".into();
                    }
                    state.action(Action::Dialog(D::Open)).unwrap();
                    self.stage = 1;
                }
                1 if state.workspace.named.len() == 1
                    && state.workspace.tabs.len() == 2
                    && state
                        .workspace
                        .tabs
                        .iter()
                        .all(|t| state.sessions[&t.session].session.status == Status::Running) =>
                {
                    let names: Vec<_> = state
                        .workspace
                        .tabs
                        .iter()
                        .map(|t| t.name.as_deref().unwrap())
                        .collect();
                    assert_eq!(names, ["alpha", "beta"]);
                    for tab in &state.workspace.tabs {
                        let session = &state.sessions[&tab.session].session;
                        assert!(
                            session
                                .profile
                                .directory
                                .as_ref()
                                .unwrap()
                                .ends_with(tab.name.as_ref().unwrap())
                        );
                    }
                    state.action(Action::Broadcast).unwrap();
                    if let Some(Overlay::Dialog(dialog)) = &mut state.ui.overlay {
                        assert_eq!(dialog.selected(), 0);
                        dialog.fields[0].value = "echo PROJECT_BROADCAST_RESULT".into();
                        for entry in &mut dialog.entries {
                            entry.selected = true;
                        }
                    }
                    state.action(Action::Dialog(D::Preview)).unwrap();
                    state.render().unwrap();
                    state.action(Action::Dialog(D::Execute)).unwrap();
                    self.stage = 2;
                }
                2 if state.workspace.tabs.iter().all(|t| {
                    text(&state.sessions[&t.session])
                        .lines()
                        .any(|line| line.trim() == "PROJECT_BROADCAST_RESULT")
                }) =>
                {
                    let all = state.workspace.named[0].id;
                    let generations: Vec<_> = state
                        .workspace
                        .tabs
                        .iter()
                        .map(|t| (t.session, state.sessions[&t.session].generation))
                        .collect();
                    state.workspace.current = None;
                    state.workspace.tabs.truncate(1);
                    state.workspace.active = state.workspace.tabs[0].id;
                    let single = state.workspace.save_named("One project").unwrap();
                    state.action(Action::Named(all)).unwrap();
                    assert_eq!(state.workspace.tabs.len(), 2);
                    for (id, generation) in generations {
                        assert_eq!(state.sessions[&id].generation, generation);
                        assert_eq!(state.sessions[&id].session.status, Status::Running);
                    }
                    state.action(Action::DeleteNamed(single, true)).unwrap();
                    assert_eq!(state.workspace.named.len(), 1);
                    state.render().unwrap();
                    event_loop.exit();
                }
                _ => {}
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                Instant::now() + Duration::from_millis(20),
            ));
        }
    }
    let root = std::env::current_dir()
        .unwrap()
        .join("target")
        .join(format!("native-projects-{}", uuid::Uuid::new_v4()));
    for dir in ["alpha", "beta", "dist"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    std::fs::write(root.join("alpha/Cargo.toml"), "").unwrap();
    std::fs::write(root.join("beta/package.json"), "{}").unwrap();
    let event_loop = EventLoop::<AppEvent>::with_user_event()
        .with_any_thread(true)
        .build()
        .unwrap();
    let mut harness = Harness {
        state: None,
        proxy: event_loop.create_proxy(),
        root: root.clone(),
        stage: 0,
        deadline: Instant::now() + Duration::from_secs(30),
    };
    event_loop.run_app(&mut harness).unwrap();
    drop(harness);
    assert!(
        root.canonicalize().unwrap().starts_with(
            std::env::current_dir()
                .unwrap()
                .join("target")
                .canonicalize()
                .unwrap()
        )
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
#[ignore = "requires a Windows desktop and GPU; run separately from other native event-loop tests"]
fn native_disk_workspace_restores_five_tabs_and_respects_explicit_close() {
    struct Harness {
        proxy: EventLoopProxy<AppEvent>,
        state: Option<Running>,
        root: PathBuf,
        stage: u8,
        ids: Vec<TabId>,
        active: Option<TabId>,
        deadline: Instant,
    }
    impl Harness {
        fn launch(&mut self, event_loop: &ActiveEventLoop) {
            let window = Arc::new(
                event_loop
                    .create_window(
                        Window::default_attributes()
                            .with_visible(false)
                            .with_decorations(false)
                            .with_inner_size(LogicalSize::new(900, 600)),
                    )
                    .unwrap(),
            );
            let renderer = pollster::block_on(Renderer::new(window)).unwrap();
            let profiles = Profiles {
                default: "CMD".into(),
                ..Profiles::default()
            };
            let proxy = self.proxy.clone();
            let recovery = crate::persistence::Storage::open(self.root.clone(), move |event| {
                let _ = proxy.send_event(AppEvent::Storage(event));
            })
            .unwrap();
            let mut state =
                Running::with_storage(renderer, profiles, self.proxy.clone(), Some(recovery))
                    .unwrap();
            if self.stage == 0 {
                for _ in 0..4 {
                    state.add(state.profiles.selected()).unwrap();
                }
                for (index, tab) in state.workspace.tabs.iter_mut().enumerate() {
                    tab.name = Some(format!("Saved {index}"));
                    tab.color = index;
                    state.sessions[&tab.session].session.write(
                        format!("set POCKET_DISK={index}\recho DISK_%POCKET_DISK%\r").into_bytes(),
                    );
                }
                let first = state.workspace.tabs[0].id;
                state.workspace.toggle_pin(first);
                let fourth = state.workspace.tabs[3].id;
                state.workspace.active = fourth;
                state.activated();
                self.ids = state.workspace.tabs.iter().map(|tab| tab.id).collect();
                self.active = Some(fourth);
            } else {
                assert_eq!(
                    state
                        .workspace
                        .tabs
                        .iter()
                        .map(|tab| tab.id)
                        .collect::<Vec<_>>(),
                    self.ids
                );
                assert_eq!(Some(state.workspace.active), self.active);
                assert!(state.workspace.tabs[0].pinned);
                for (index, tab) in state.workspace.tabs.iter().enumerate() {
                    assert_eq!(tab.name.as_deref(), Some(format!("Saved {index}").as_str()));
                    assert_eq!(tab.color, index);
                }
            }
            state.save_workspace(true).unwrap();
            state.render().unwrap();
            self.state = Some(state);
        }
    }
    impl ApplicationHandler<AppEvent> for Harness {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            self.launch(event_loop);
        }
        fn user_event(&mut self, event_loop: &ActiveEventLoop, event: AppEvent) {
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
                #[cfg(windows)]
                AppEvent::WorkspaceSaved(token, bytes, result) => self
                    .state
                    .as_mut()
                    .unwrap()
                    .workspace_saved(token, bytes, result),
                AppEvent::Session(id, generation, event) => self
                    .state
                    .as_mut()
                    .unwrap()
                    .receive_scoped(id, generation, event),
                AppEvent::Output(id, generation, bytes, permit) => self
                    .state
                    .as_mut()
                    .unwrap()
                    .receive_output(id, generation, bytes, permit),
                AppEvent::Storage(crate::persistence::StorageEvent::Finished(result)) => {
                    result.unwrap();
                    self.state.take();
                    if self.stage == 1 {
                        self.stage = 2;
                        self.launch(event_loop);
                    } else {
                        assert_eq!(self.stage, 3);
                        let (storage, saved) =
                            crate::persistence::Storage::open(self.root.clone(), |_| {}).unwrap();
                        let saved = saved.unwrap();
                        assert_eq!(saved.workspace.tabs.len(), 4);
                        assert!(!saved.workspace.tabs.iter().any(|tab| tab.id == self.ids[2]));
                        storage.finish().unwrap();
                        event_loop.exit();
                    }
                }
                AppEvent::Storage(event) => {
                    self.state.as_mut().unwrap().storage_event(event);
                }
            }
        }
        fn window_event(&mut self, _: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
            if let Some(state) = &mut self.state
                && state.renderer.window.id() == id
                && matches!(event, WindowEvent::RedrawRequested)
            {
                state.render().unwrap();
            }
        }
        fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
            assert!(
                Instant::now() < self.deadline,
                "native disk recovery test timed out: stage={}, tabs={:?}, notice={:?}",
                self.stage,
                self.state.as_ref().map(|s| s
                    .workspace
                    .tabs
                    .iter()
                    .map(|tab| (
                        &tab.name,
                        &s.sessions[&tab.session].session.status,
                        s.sessions[&tab.session].session.awaiting_restore,
                        text(&s.sessions[&tab.session])
                            .chars()
                            .take(500)
                            .collect::<String>()
                    ))
                    .collect::<Vec<_>>()),
                self.state.as_ref().and_then(|s| {
                    if let Some(Overlay::Notice(text)) = &s.ui.overlay {
                        Some(text)
                    } else {
                        None
                    }
                })
            );
            let Some(state) = &mut self.state else {
                return;
            };
            if !state.closing {
                state.save_workspace(false).unwrap();
            }
            if self.stage == 0
                && state.workspace.tabs.iter().enumerate().all(|(index, tab)| {
                    text(&state.sessions[&tab.session]).contains(&format!("DISK_{index}"))
                })
            {
                state.action(Action::CloseWindow).unwrap();
                assert!(!state.action(Action::Confirm).unwrap());
                assert!(state.closing);
                self.stage = 1;
            } else if self.stage == 2
                && state.sessions.values().all(|view| {
                    !view.session.awaiting_restore && view.session.status == Status::Running
                })
            {
                for (index, tab) in state.workspace.tabs.iter().enumerate() {
                    let output = text(&state.sessions[&tab.session]);
                    assert!(output.contains(&format!("DISK_{index}")));
                    assert!(output.contains("Previous session restored - New shell started"));
                }
                state.action(Action::Close(self.ids[2])).unwrap();
                assert!(!state.action(Action::Confirm).unwrap());
                assert_eq!(state.workspace.tabs.len(), 4);
                state.action(Action::CloseWindow).unwrap();
                assert!(!state.action(Action::Confirm).unwrap());
                self.stage = 3;
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                Instant::now() + Duration::from_millis(20),
            ));
        }
    }
    let root = std::env::current_dir()
        .unwrap()
        .join("target")
        .join(format!("native-recovery-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let event_loop = EventLoop::<AppEvent>::with_user_event()
        .with_any_thread(true)
        .build()
        .unwrap();
    let mut harness = Harness {
        proxy: event_loop.create_proxy(),
        state: None,
        root: root.clone(),
        stage: 0,
        ids: Vec::new(),
        active: None,
        deadline: Instant::now() + Duration::from_secs(60),
    };
    event_loop.run_app(&mut harness).unwrap();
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
    std::fs::remove_dir_all(resolved).unwrap();
}

fn text(view: &state::ViewSession) -> String {
    let term = &view.session.terminal.term;
    let mut text = String::new();
    for row in -(term.history_size() as i32)..term.screen_lines() as i32 {
        for column in 0..term.columns() {
            text.push(term.grid()[Line(row)][Column(column)].c);
        }
        text.push('\n');
    }
    text
}

#[test]
#[ignore = "requires a Windows desktop and GPU; run separately from other native event-loop tests"]
fn native_tabs_route_inactive_output_and_preserve_shells() {
    struct Harness {
        proxy: EventLoopProxy<AppEvent>,
        state: Option<Running>,
        stage: u8,
        first: Option<TabId>,
        second: Option<TabId>,
        deadline: Instant,
        saved_selection: String,
    }
    impl ApplicationHandler<AppEvent> for Harness {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            let window = Arc::new(
                event_loop
                    .create_window(
                        Window::default_attributes()
                            .with_visible(false)
                            .with_decorations(false)
                            .with_inner_size(LogicalSize::new(1000, 650)),
                    )
                    .unwrap(),
            );
            let renderer = pollster::block_on(Renderer::new(window)).unwrap();
            let profiles = Profiles {
                default: "CMD".into(),
                ..Profiles::default()
            };
            let mut state = Running::new(renderer, profiles, self.proxy.clone()).unwrap();
            assert!(!state.renderer.window.is_decorated());
            self.first = Some(state.workspace.active);
            state.render().unwrap();
            // Exercise the actual pointer route used by the embedded maximize button.
            let scale = state.renderer.window.scale_factor();
            let width = f64::from(state.renderer.window.inner_size().width);
            state.pointer_moved(winit::dpi::PhysicalPosition::new(
                width - 69.0 * scale,
                28.0 * scale,
            ));
            assert!(!state.pointer_button(winit::event::MouseButton::Left, ElementState::Pressed));
            assert!(state.renderer.window.is_maximized());
            state.action(Action::Maximize).unwrap();
            assert!(!state.renderer.window.is_maximized());
            state.resize_if_needed().unwrap();
            let grid_before_minimize = (
                state.active().session.terminal.term.columns(),
                state.active().session.terminal.term.screen_lines(),
            );
            state.action(Action::Minimize).unwrap();
            assert_eq!(state.renderer.window.is_minimized(), Some(true));
            state.render().unwrap();
            assert_eq!(
                (
                    state.active().session.terminal.term.columns(),
                    state.active().session.terminal.term.screen_lines()
                ),
                grid_before_minimize,
                "minimizing must not resize the terminal to the iconic client area {:?}",
                state.renderer.window.inner_size()
            );
            state.renderer.window.set_minimized(false);
            state.render().unwrap();
            self.state = Some(state);
        }
        fn user_event(&mut self, _: &ActiveEventLoop, event: AppEvent) {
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
                AppEvent::Session(id, generation, event) => self
                    .state
                    .as_mut()
                    .unwrap()
                    .receive_scoped(id, generation, event),
                AppEvent::Output(id, generation, bytes, permit) => self
                    .state
                    .as_mut()
                    .unwrap()
                    .receive_output(id, generation, bytes, permit),
                #[cfg(windows)]
                AppEvent::WorkspaceSaved(token, bytes, result) => self
                    .state
                    .as_mut()
                    .unwrap()
                    .workspace_saved(token, bytes, result),
                AppEvent::Storage(_) => {}
            }
        }
        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
            if matches!(event, WindowEvent::RedrawRequested) {
                self.state.as_mut().unwrap().render().unwrap();
            }
        }
        fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
            assert!(
                Instant::now() < self.deadline,
                "native tab test timed out at stage {}",
                self.stage
            );
            let state = self.state.as_mut().unwrap();
            let first = self.first.unwrap();
            match self.stage {
                0 if state.active().session.status == Status::Running
                    && text(state.active()).contains('>') =>
                {
                    state.active().session.write(b"for /L %i in (1,1,60) do @echo FIRST_ROW_%i\rset POCKET_STATE=kept\rset MARK=FIRST_\recho %MARK%READY\r".to_vec());
                    state.action(Action::New).unwrap();
                    self.second = Some(state.workspace.active);
                    self.stage = 1;
                }
                1 if state.active().session.status == Status::Running
                    && text(state.active()).contains('>') =>
                {
                    state
                        .active()
                        .session
                        .write(b"set MARK=SECOND_\recho %MARK%READY\r".to_vec());
                    self.stage = 2;
                }
                2 => {
                    let first_session = state
                        .workspace
                        .tabs
                        .iter()
                        .find(|t| t.id == first)
                        .unwrap()
                        .session;
                    if text(&state.sessions[&first_session]).contains("FIRST_READY")
                        && text(state.active()).contains("SECOND_READY")
                    {
                        assert!(state.sessions[&first_session].unread);
                        assert!(!text(state.active()).contains("FIRST_READY"));
                        let generations: std::collections::HashMap<_, _> = state
                            .sessions
                            .iter()
                            .map(|(id, v)| (*id, v.generation))
                            .collect();
                        let all = state.workspace.save_named("All projects").unwrap();
                        state.workspace.current = None;
                        state.workspace.tabs.retain(|t| t.id == first);
                        state.workspace.active = first;
                        let one = state.workspace.save_named("First project").unwrap();
                        state.action(Action::Named(all)).unwrap();
                        assert_eq!(state.workspace.tabs.len(), 2);
                        state.action(Action::Named(one)).unwrap();
                        assert_eq!(state.workspace.tabs.len(), 1);
                        state.action(Action::Named(all)).unwrap();
                        for (id, generation) in generations {
                            assert_eq!(
                                state.sessions[&id].generation, generation,
                                "Switching must retain each running shell/view"
                            );
                        }
                        state.action(Action::Broadcast).unwrap();
                        if let Some(Overlay::Dialog(dialog)) = &mut state.ui.overlay {
                            assert_eq!(dialog.entries.len(), 2);
                            assert_eq!(dialog.selected(), 0);
                            dialog.fields[0].value = "echo PREVIEW_ONLY".into();
                            dialog.entries[0].selected = true;
                        } else {
                            panic!("Expected broadcast dialog");
                        }
                        state
                            .action(Action::Dialog(crate::ui::dialog::DialogAction::Preview))
                            .unwrap();
                        assert!(matches!(&state.ui.overlay,Some(Overlay::Dialog(d)) if d.preview));
                        state.action(Action::Cancel).unwrap();

                        // Minimized HWNDs can report a nonzero iconic client area.
                        // Preserve every live tab's grid and output until a real restore.
                        for _ in 0..3 {
                            state.render().unwrap();
                            let size = state.renderer.terminal_size();
                            let preserved: Vec<_> = state
                                .sessions
                                .iter()
                                .map(|(id, view)| {
                                    (
                                        *id,
                                        view.session.terminal.term.columns(),
                                        view.session.terminal.term.screen_lines(),
                                        text(view),
                                    )
                                })
                                .collect();
                            state.action(Action::Minimize).unwrap();
                            state.resize_if_needed().unwrap();
                            state.render().unwrap();
                            assert_eq!(state.renderer.terminal_size(), size);
                            for (id, columns, rows, output) in &preserved {
                                let view = &state.sessions[id];
                                assert_eq!(
                                    (
                                        view.session.terminal.term.columns(),
                                        view.session.terminal.term.screen_lines()
                                    ),
                                    (*columns, *rows)
                                );
                                assert_eq!(&text(view), output);
                            }
                            state.renderer.window.set_minimized(false);
                            state.render().unwrap();
                            for (id, _, _, output) in &preserved {
                                assert_eq!(&text(&state.sessions[id]), output);
                            }
                            for _ in 0..2 {
                                state.action(Action::Maximize).unwrap();
                                state.render().unwrap();
                            }
                            assert!(text(&state.sessions[&first_session]).contains("FIRST_READY"));
                            assert!(text(state.active()).contains("SECOND_READY"));
                        }
                        state.action(Action::Select(first)).unwrap();
                        assert!(!state.active().unread);
                        let view = state.active_mut();
                        view.session.terminal.term.scroll_display(Scroll::Delta(5));
                        view.scroll.reset(5, Instant::now());
                        let mut selection = Selection::new(
                            SelectionType::Simple,
                            Point::new(Line(-5), Column(0)),
                            Side::Left,
                        );
                        selection.update(Point::new(Line(-5), Column(8)), Side::Right);
                        view.session.terminal.term.selection = Some(selection);
                        self.saved_selection =
                            view.session.terminal.term.selection_to_string().unwrap();
                        state.action(Action::Select(self.second.unwrap())).unwrap();
                        state.action(Action::Select(first)).unwrap();
                        assert_eq!(
                            state.active().session.terminal.term.grid().display_offset(),
                            5
                        );
                        assert_eq!(
                            state
                                .active()
                                .session
                                .terminal
                                .term
                                .selection_to_string()
                                .unwrap(),
                            self.saved_selection
                        );
                        state.prepare_input();
                        state
                            .active()
                            .session
                            .write(b"echo STATE_%POCKET_STATE%\r".to_vec());
                        self.stage = 3;
                    }
                }
                3 if text(state.active()).contains("STATE_kept") => {
                    state.action(Action::Rename(first)).unwrap();
                    if let Some(Overlay::Edit { value, .. }) = &mut state.ui.overlay {
                        *value = "Build shell".into();
                    }
                    state.action(Action::Submit).unwrap();
                    state.action(Action::Color(first)).unwrap();
                    state.action(Action::Pin(first)).unwrap();
                    assert_eq!(
                        state.workspace.active().name.as_deref(),
                        Some("Build shell")
                    );
                    assert!(state.workspace.active().pinned);
                    // Drag reorder and keyboard reorder use the same model operation.
                    state.action(Action::Move(first, 1)).unwrap();
                    assert_eq!(state.workspace.tabs[0].id, first);
                    state.tab_menu(first);
                    state.render().unwrap();
                    state.action(Action::Profiles).unwrap();
                    state.render().unwrap();
                    let size = state.renderer.window.inner_size();
                    state.pointer_moved(winit::dpi::PhysicalPosition::new(
                        f64::from(size.width) / 2.0,
                        f64::from(size.height) - 30.0,
                    ));
                    assert!(
                        !state
                            .pointer_button(winit::event::MouseButton::Left, ElementState::Pressed)
                    );
                    assert!(state.ui.overlay.is_none());
                    state.action(Action::Cancel).unwrap();
                    state.action(Action::Duplicate(first)).unwrap();
                    assert_eq!(state.workspace.tabs.len(), 3);
                    assert_ne!(
                        state.workspace.active().session,
                        state.workspace.tabs[0].session
                    );
                    state.active().session.write(
                        b"set FRESH=FRESH_\rif defined POCKET_STATE (echo BAD_INHERITED) else (echo %FRESH%SHELL)\r"
                            .to_vec(),
                    );
                    self.stage = 4;
                }
                4 if text(state.active()).contains("FRESH_SHELL") => {
                    // Closing other tabs protects the pinned shell and asks about live shells.
                    state.action(Action::CloseOthers(first)).unwrap();
                    assert!(
                        matches!(&state.ui.overlay, Some(Overlay::Confirm { tabs, .. }) if tabs.len() == 2 && !tabs.contains(&first))
                    );
                    state.render().unwrap();
                    state.action(Action::Cancel).unwrap();
                    assert_eq!(state.workspace.tabs.len(), 3);
                    state.action(Action::CloseOthers(first)).unwrap();
                    assert!(!state.action(Action::Confirm).unwrap());
                    assert_eq!(state.workspace.tabs.len(), 1);
                    assert_eq!(state.workspace.active, first);
                    // Late output for a removed tab is ignored by ID, never delivered to its neighbor.
                    state.receive(
                        crate::session::SessionId::new(),
                        crate::session::SessionEvent::Pty(crate::pty::PtyEvent::Output(
                            b"STALE_OUTPUT".to_vec(),
                        )),
                    );
                    assert!(!text(state.active()).contains("STALE_OUTPUT"));
                    state.active().session.write(b"exit\r".to_vec());
                    self.stage = 5;
                }
                5 if state.active().session.status == Status::Exited => {
                    assert_eq!(state.workspace.tabs.len(), 1);
                    assert!(text(state.active()).contains("STATE_kept"));
                    state.render().unwrap();
                    // Pinned exited tabs also require explicit confirmation.
                    state.action(Action::Close(first)).unwrap();
                    state.action(Action::Cancel).unwrap();
                    state.action(Action::CloseWindow).unwrap();
                    assert!(matches!(
                        state.ui.overlay,
                        Some(Overlay::Confirm { window: true, .. })
                    ));
                    assert!(state.action(Action::Confirm).unwrap());
                    self.stage = 6;
                    event_loop.exit();
                    return;
                }
                _ => {}
            }
            state.render().unwrap();
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                Instant::now() + Duration::from_millis(10),
            ));
        }
    }
    let mut builder = EventLoop::<AppEvent>::with_user_event();
    builder.with_any_thread(true);
    let event_loop = builder.build().unwrap();
    let mut test = Harness {
        proxy: event_loop.create_proxy(),
        state: None,
        stage: 0,
        first: None,
        second: None,
        deadline: Instant::now() + Duration::from_secs(30),
        saved_selection: String::new(),
    };
    event_loop.run_app(&mut test).unwrap();
    assert_eq!(test.stage, 6);
}
