mod actions;
#[cfg(all(test, windows))]
mod benchmarks;
mod curl;
#[cfg(windows)]
mod desktop_ipc;
pub(crate) mod events;
mod input;
mod live;
#[cfg(all(test, windows))]
mod live_tests;
mod persistence;
mod projects;
mod resize_preview;
mod settings;
mod state;
#[cfg(all(test, windows))]
mod tests;

use self::{events::AppEvent, state::Running};
use crate::{
    rendering::{self, Renderer},
    session::Profiles,
};
use anyhow::{Context, Result};
use std::{sync::Arc, time::Instant};
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{ElementState, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::ModifiersState,
    window::{Theme, Window, WindowId},
};

struct App {
    api_client: crate::api_client::ApiClient,
    proxy: EventLoopProxy<AppEvent>,
    running: Option<Running>,
    profiles: Profiles,
    error: Option<anyhow::Error>,
    recovery: Option<(
        crate::persistence::Storage,
        Option<crate::persistence::SavedWorkspace>,
    )>,
    storage_warning: Option<String>,
    launch: Option<crate::workspace::launch::LaunchRequest>,
    #[cfg(windows)]
    host: Option<crate::remote::Client>,
    #[cfg(windows)]
    host_image: Option<crate::persistence::SavedWorkspace>,
}

impl App {
    fn start(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        #[cfg(windows)]
        let restore_window = if let Some(host) = &self.host {
            match host.request(pocket_terminal_protocol::Request::Settings)? {
                pocket_terminal_protocol::Response::Settings(value) => {
                    serde_json::from_value::<crate::persistence::Settings>(value)?.restore_window
                }
                _ => true,
            }
        } else {
            true
        };
        #[cfg(not(windows))]
        let restore_window = self
            .recovery
            .as_ref()
            .is_none_or(|(s, _)| s.settings.restore_window);
        let attributes = Window::default_attributes()
            .with_title("PocketTerminal")
            .with_visible(false)
            .with_decorations(false)
            .with_inner_size(LogicalSize::new(1000.0, 650.0))
            .with_min_inner_size(LogicalSize::new(400.0, 300.0))
            .with_theme(Some(Theme::Dark));
        #[cfg(windows)]
        let host_window = self.host_image.as_ref().and_then(|i| i.window.as_ref());
        #[cfg(not(windows))]
        let host_window: Option<&crate::persistence::WindowState> = None;
        let attributes = if let Some(saved) = host_window
            .or_else(|| {
                self.recovery
                    .as_ref()
                    .and_then(|(_, i)| i.as_ref())
                    .and_then(|i| i.window.as_ref())
            })
            .filter(|_| restore_window)
        {
            // Clamp dimensions, and only restore coordinates that intersect a current monitor.
            let mut attributes = attributes
                .with_inner_size(winit::dpi::PhysicalSize::new(
                    saved.width.clamp(400, 16_384),
                    saved.height.clamp(300, 16_384),
                ))
                .with_maximized(saved.maximized);
            if event_loop.available_monitors().any(|monitor| {
                let p = monitor.position();
                let s = monitor.size();
                i64::from(saved.x) + 100 > i64::from(p.x)
                    && i64::from(saved.y) + 40 > i64::from(p.y)
                    && i64::from(saved.x) < i64::from(p.x) + i64::from(s.width)
                    && i64::from(saved.y) < i64::from(p.y) + i64::from(s.height)
            }) {
                attributes =
                    attributes.with_position(winit::dpi::PhysicalPosition::new(saved.x, saved.y));
            }
            attributes
        } else {
            attributes
        };
        #[cfg(windows)]
        let attributes = {
            use winit::platform::windows::WindowAttributesExtWindows;
            attributes.with_class_name(
                self.host
                    .as_ref()
                    .map_or("PocketTerminal.Window", |host| host.window_class.as_str()),
            )
        };
        let window = Arc::new(event_loop.create_window(attributes)?);
        #[cfg(windows)]
        crate::platform::windows::window::set_dark_background(&window, rendering::BACKGROUND)?;
        let renderer = pollster::block_on(Renderer::new(window))?;
        let mut state = Running::with_backend(
            renderer,
            self.profiles.clone(),
            self.proxy.clone(),
            self.recovery.take(),
            #[cfg(windows)]
            self.host.take(),
            #[cfg(windows)]
            self.host_image.take(),
        )?;
        state.api_client = std::mem::take(&mut self.api_client);
        if let Some(launch) = self.launch.take() {
            state.launch_request(launch);
        }
        state.save_workspace(true)?;
        if let Some(warning) = self.storage_warning.take() {
            state.ui.overlay = Some(crate::ui::tabs::Overlay::Notice(warning));
        }
        // Present a complete dark frame before exposing the native window.
        state.render()?;
        state.renderer.window.set_visible(true);
        state.renderer.window.request_redraw();
        self.running = Some(state);
        Ok(())
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, error: anyhow::Error) {
        self.error = Some(error);
        event_loop.exit();
    }
}

impl ApplicationHandler<AppEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.running.is_none()
            && let Err(error) = self.start(event_loop)
        {
            self.fail(event_loop, error);
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: AppEvent) {
        let Some(state) = &mut self.running else {
            return;
        };
        match event {
            #[cfg(windows)]
            AppEvent::WorkspaceSaved(token, bytes, result) => {
                state.workspace_saved(token, bytes, result)
            }
            AppEvent::CurlFile(id, result) => state.curl_file_result(id, result),
            AppEvent::CurlResponse(id, result) => state.curl_response(id, result),
            AppEvent::Broadcast(job, id, status) => state.broadcast_status(job, id, status),
            AppEvent::Launch(launch) => state.launch_request(launch),
            AppEvent::Discovery(id, result) => state.discovery_result(id, result),
            AppEvent::Maintenance(id, response) => state.maintenance_result(id, response),
            AppEvent::Session(id, generation, event) => state.receive_scoped(id, generation, event),
            AppEvent::Output(id, generation, bytes, permit) => {
                state.receive_output(id, generation, bytes, permit)
            }
            AppEvent::Storage(event) => {
                if state.storage_event(event) {
                    event_loop.exit();
                }
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(state) = &mut self.running else {
            return;
        };
        if state.renderer.window.id() != id || state.workspace.tabs.is_empty() {
            return;
        }
        if state.closing {
            return;
        }
        match event {
            WindowEvent::CloseRequested => {
                let ids = state.workspace.tabs.iter().map(|tab| tab.id).collect();
                if state.request_close(ids, true) {
                    event_loop.exit();
                }
            }
            WindowEvent::Resized(_)
            | WindowEvent::ScaleFactorChanged { .. }
            | WindowEvent::Occluded(false) => state.renderer.window.request_redraw(),
            WindowEvent::RedrawRequested => {
                if let Err(error) = state.render() {
                    self.fail(event_loop, error);
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => state.modifiers = modifiers.state(),
            WindowEvent::Focused(false) => {
                state.modifiers = ModifiersState::empty();
                state.ui.drag = None;
                state.ui.api_divider_drag = false;
                if let Some(crate::ui::tabs::Overlay::Dialog(d)) = &mut state.ui.overlay {
                    d.curl_ui.split_drag = None;
                    d.curl_ui.drag_field = None;
                }
                state.active_mut().mouse.cancel_drag();
            }
            WindowEvent::CursorMoved { position, .. } => state.pointer_moved(position),
            WindowEvent::CursorLeft { .. } => {
                if state.ui.hover(-1.0, -1.0) {
                    state.renderer.window.request_redraw();
                }
            }
            WindowEvent::MouseInput {
                state: button_state,
                button,
                ..
            } => {
                if state.pointer_button(button, button_state) {
                    event_loop.exit();
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                if state.key(event) {
                    event_loop.exit();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => state.wheel(delta),
            _ => {}
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.running.take();
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(state) = &mut self.running {
            state.advance_curl_sheet();
        }
        if let Some(state) = &mut self.running
            && !state.closing
        {
            state.advance_opening();
        }
        if let Some(state) = &mut self.running
            && state.settings.cursor_blink
            && state.renderer.window.has_focus()
            && state.redraw_at.is_none()
        {
            state.redraw_at = Some(Instant::now() + std::time::Duration::from_millis(500));
        }

        if let Some(state) = &mut self.running
            && !state.closing
            && let Err(error) = state.save_workspace(false)
        {
            state.ui.overlay = Some(crate::ui::tabs::Overlay::Notice(error.to_string()));
        }
        if let Some(state) = &mut self.running
            && let Some(deadline) = state.redraw_at
        {
            if Instant::now() < deadline {
                event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
                return;
            }
            state.redraw_at = None;
            state.renderer.window.request_redraw();
        }
        if let Some(state) = &self.running
            && (state.storage.is_some() || {
                #[cfg(windows)]
                {
                    state.host.is_some()
                }
                #[cfg(not(windows))]
                {
                    false
                }
            })
            && !state.closing
        {
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                Instant::now()
                    + std::time::Duration::from_millis(state.settings.metadata_debounce_ms),
            ));
        } else {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }
}

fn profiles_from_args(args: &crate::workspace::launch::Arguments) -> Result<Profiles> {
    let mut profiles = Profiles::load(args.profiles.as_deref())?;
    if let Some(name) = &args.launch.profile {
        anyhow::ensure!(
            profiles.profiles.iter().any(|p| &p.name == name),
            "Shell profile not found: {name}"
        );
        profiles.default = name.clone();
        profiles.selected_by_cli = true;
    }
    if args.private {
        for profile in &mut profiles.profiles {
            profile.private = true;
        }
    }
    Ok(profiles)
}

pub(crate) fn run() -> Result<()> {
    let mut args = crate::workspace::launch::Arguments::parse(std::env::args().skip(1))?;
    if let Some(directory) = &mut args.launch.directory {
        *directory = directory
            .canonicalize()
            .with_context(|| format!("Opening directory {}", directory.display()))?;
        anyhow::ensure!(directory.is_dir(), "Select a directory, not a file");
    }
    let profiles = profiles_from_args(&args)?;
    let data_dir = args.data_dir.clone();
    let no_persistence = args.no_persistence;
    let event_loop = EventLoop::<AppEvent>::with_user_event().build()?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let proxy = event_loop.create_proxy();
    #[cfg(windows)]
    if !no_persistence {
        let root = data_dir
            .clone()
            .map(Ok)
            .unwrap_or_else(crate::persistence::Storage::default_root)?;
        let activation_proxy = proxy.clone();
        if !desktop_ipc::claim(&root, &args.launch, move |launch| {
            activation_proxy
                .send_event(AppEvent::Launch(launch))
                .map_err(|_| anyhow::anyhow!("Desktop is closing"))
        })? {
            return Ok(());
        }
    }
    #[cfg(windows)]
    let (host, host_image) = if no_persistence {
        (None, None)
    } else {
        let root = data_dir
            .clone()
            .map(Ok)
            .unwrap_or_else(crate::persistence::Storage::default_root)?;
        let (client, image) = crate::remote::Client::start(root)?;
        (Some(client), image)
    };
    #[cfg(windows)]
    let (recovery, storage_warning) = (None, None);
    #[cfg(not(windows))]
    let (recovery, storage_warning) = if no_persistence {
        (None, None)
    } else {
        let storage_proxy = proxy.clone();
        match crate::persistence::Storage::open(
            data_dir
                .clone()
                .map(Ok)
                .unwrap_or_else(crate::persistence::Storage::default_root)?,
            move |event| {
                let _ = storage_proxy.send_event(AppEvent::Storage(event));
            },
        ) {
            Ok(recovery) => (Some(recovery), None),
            Err(error) => (
                None,
                Some(format!(
                    "Recovery storage is unavailable: {error:#}. This window is temporary and will not save tabs or output. Existing data has not been replaced."
                )),
            ),
        }
    };
    let api_root = if no_persistence || args.private {
        None
    } else {
        Some(
            data_dir
                .clone()
                .map(Ok)
                .unwrap_or_else(crate::persistence::Storage::default_root)?,
        )
    };
    let mut app = App {
        api_client: crate::api_client::ApiClient::load(api_root),
        proxy,
        running: None,
        profiles,
        error: None,
        recovery,
        storage_warning,
        launch: Some(args.launch),
        #[cfg(windows)]
        host,
        #[cfg(windows)]
        host_image,
    };
    event_loop
        .run_app(&mut app)
        .context("Window event loop failed")?;
    if let Some(error) = app.error {
        return Err(error);
    }
    Ok(())
}
