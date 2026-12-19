use super::events::AppEvent;
use crate::{
    input::{clipboard, keyboard, scroll::SmoothScroll, selection::MouseSelection},
    rendering::Renderer,
    session::{Profile, Profiles, Session, SessionEvent, SessionId, Status},
    ui::tabs::{BAR_HEIGHT, Overlay, TabDisplay, TabsUi},
    workspace::Workspace,
};
use alacritty_terminal::{
    event::Event,
    grid::{Dimensions, Scroll},
};
use anyhow::Result;
use std::{collections::HashMap, time::Instant};
use winit::{dpi::PhysicalPosition, event_loop::EventLoopProxy, keyboard::ModifiersState};

pub(super) struct ViewSession {
    pub generation: uuid::Uuid,
    pub session: Session,
    pub scroll: SmoothScroll,
    pub mouse: MouseSelection,
    pub unread: bool,
}

pub(super) struct Running {
    pub api_client: crate::api_client::ApiClient,
    #[cfg(windows)]
    pub web_preview: crate::web_preview::WebPreview,
    pub projects: super::projects::ProjectState,
    pub renderer: Renderer,
    pub workspace: Workspace,
    pub sessions: HashMap<SessionId, ViewSession>,
    pub profiles: Profiles,
    pub profile_directories: HashMap<String, Option<String>>,
    pub proxy: EventLoopProxy<AppEvent>,
    pub ui: TabsUi,
    pub pointer: PhysicalPosition<f64>,
    pub modifiers: ModifiersState,
    pub redraw_at: Option<Instant>,
    pub resize_preview_session: Option<(SessionId, uuid::Uuid)>,
    pub clipboard: clipboard::SystemClipboard,
    pub caption_drag: crate::ui::caption::CaptionDrag,
    pub storage: Option<crate::persistence::Storage>,
    pub metadata_at: Instant,
    pub saved_metadata: Vec<u8>,
    #[cfg(windows)]
    pub pending_workspace_save: Option<uuid::Uuid>,
    pub save_failures: super::persistence::SaveFailures,
    pub closing: bool,
    pub saved_window: Option<crate::persistence::WindowState>,
    #[cfg(windows)]
    pub host: Option<crate::remote::Client>,
    pub settings: crate::persistence::Settings,
    pub settings_session: Option<SessionId>,
    pub pending_maintenance: Option<uuid::Uuid>,
    pub pending_default_profile: Option<String>,
    pub close_preferences: pocket_terminal_protocol::ClosePreferences,
    #[cfg(windows)]
    corners: crate::platform::windows::corners::WindowCorners,
}

impl Running {
    #[cfg(test)]
    pub fn new(
        renderer: Renderer,
        profiles: Profiles,
        proxy: EventLoopProxy<AppEvent>,
    ) -> Result<Self> {
        Self::with_storage(renderer, profiles, proxy, None)
    }

    #[cfg(test)]
    pub fn with_storage(
        renderer: Renderer,
        profiles: Profiles,
        proxy: EventLoopProxy<AppEvent>,
        recovery: Option<(
            crate::persistence::Storage,
            Option<crate::persistence::SavedWorkspace>,
        )>,
    ) -> Result<Self> {
        Self::with_backend(
            renderer,
            profiles,
            proxy,
            recovery,
            #[cfg(windows)]
            None,
            #[cfg(windows)]
            None,
        )
    }

    pub fn with_backend(
        mut renderer: Renderer,
        mut profiles: Profiles,
        proxy: EventLoopProxy<AppEvent>,
        recovery: Option<(
            crate::persistence::Storage,
            Option<crate::persistence::SavedWorkspace>,
        )>,
        #[cfg(windows)] host: Option<crate::remote::Client>,
        #[cfg(windows)] mut host_image: Option<crate::persistence::SavedWorkspace>,
    ) -> Result<Self> {
        renderer.set_header_height(BAR_HEIGHT * renderer.window.scale_factor() as f32);
        let id = SessionId::new();
        let (storage, image) = match recovery {
            Some((s, i)) => (Some(s), i),
            None => (None, None),
        };
        #[cfg(windows)]
        let settings = if let Some(host) = &host {
            match host.request(pocket_terminal_protocol::Request::Settings)? {
                pocket_terminal_protocol::Response::Settings(value) => {
                    serde_json::from_value(value)?
                }
                _ => anyhow::bail!("Invalid settings response"),
            }
        } else {
            storage
                .as_ref()
                .map(|s| s.settings.clone())
                .unwrap_or_default()
        };
        #[cfg(not(windows))]
        let settings = storage
            .as_ref()
            .map(|s| s.settings.clone())
            .unwrap_or_default();
        let settings: crate::persistence::Settings = settings;
        settings.validate()?;
        renderer.apply_appearance(&settings)?;
        renderer.set_font_size(settings.font_size);
        renderer.set_layout(settings.line_height_percent, settings.padding);
        if !profiles.selected_by_cli
            && let Some(name) = &settings.default_profile
            && profiles.profiles.iter().any(|p| &p.name == name)
        {
            profiles.default = name.clone();
        }
        let profile_directories = profiles
            .profiles
            .iter()
            .map(|p| (p.name.clone(), p.directory.clone()))
            .collect();
        for profile in &mut profiles.profiles {
            settings.configure_command_color(profile);
            if !profiles.selected_by_cli
                && !profile.wsl
                && let Some(directory) = &settings.default_directory
            {
                profile.directory = Some(directory.clone());
            }
        }
        #[cfg(windows)]
        if !settings.restore_workspace
            && let (Some(host), Some(saved)) = (&host, &mut host_image)
        {
            for tab in std::mem::take(&mut saved.workspace.tabs) {
                host.request(pocket_terminal_protocol::Request::Detach(tab.session))?;
            }
        }
        #[cfg(windows)]
        let image = host_image.or(image);
        let image = image.filter(|i| !i.workspace.tabs.is_empty() || !i.workspace.named.is_empty());
        let workspace = image
            .as_ref()
            .map(|i| {
                if i.workspace.tabs.is_empty() {
                    let mut workspace = Workspace::new(id);
                    workspace.named = i.workspace.named.clone();
                    workspace
                } else {
                    i.workspace.clone()
                }
            })
            .unwrap_or_else(|| Workspace::new(id));
        let mut sessions = HashMap::new();
        #[cfg(windows)]
        if let Some(host) = &host {
            host.set_updates_enabled(false)?;
        }
        let mut loading: Vec<_> = workspace
            .tabs
            .iter()
            .chain(workspace.named.iter().flat_map(|w| &w.tabs))
            .collect();
        let mut loaded = std::collections::HashSet::new();
        loading.retain(|tab| loaded.insert(tab.session));
        loading.sort_by_key(|tab| tab.id != workspace.active);
        for tab in loading {
            let saved = image.as_ref().and_then(|i| i.sessions.get(&tab.session));
            let mut profile = saved
                .map(|s| s.profile.clone())
                .unwrap_or_else(|| profiles.selected());
            settings.configure_command_color(&mut profile);
            let fallback = crate::session::integration::restore_directory(
                &mut profile,
                saved.and_then(|s| s.directory.as_deref()),
            );
            let restore = saved.is_some() && storage.is_some();
            let mut view = Self::create_view(
                tab.session,
                profile,
                renderer.terminal_size(),
                &proxy,
                restore,
                #[cfg(windows)]
                host.as_ref(),
            )?;
            view.session.fallback_from =
                fallback.or_else(|| saved.and_then(|s| s.fallback_from.clone()));
            if let Some(saved) = saved {
                view.session.directory = saved.directory.clone();
                view.session.restore_scroll = saved.scroll;
            }
            view.session
                .terminal
                .term
                .grid_mut()
                .update_history(settings.for_session(tab.session).memory_lines);
            if let Some(storage) = &storage {
                view.session
                    .terminal
                    .term
                    .grid_mut()
                    .update_history(storage.settings.for_session(tab.session).memory_lines);
                storage.register(
                    tab.session,
                    renderer.terminal_size(),
                    restore,
                    view.session.profile.private,
                )?;
            }
            sessions.insert(tab.session, view);
        }
        #[cfg(windows)]
        let corners = crate::platform::windows::corners::WindowCorners::new(&renderer.window)?;
        let close_preferences = settings.close_preferences.clone();
        #[cfg(windows)]
        if let Some(host) = &host {
            host.prioritize(workspace.active().session);
            host.set_updates_enabled(true)?;
        }
        Ok(Self {
            api_client: Default::default(),
            #[cfg(windows)]
            web_preview: Default::default(),
            projects: super::projects::ProjectState::default(),
            renderer,
            workspace,
            sessions,
            profiles,
            profile_directories,
            proxy,
            ui: TabsUi::default(),
            pointer: PhysicalPosition::new(-1.0, -1.0),
            modifiers: ModifiersState::empty(),
            redraw_at: None,
            resize_preview_session: None,
            clipboard: clipboard::SystemClipboard::default(),
            caption_drag: crate::ui::caption::CaptionDrag::default(),
            storage,
            metadata_at: Instant::now(),
            saved_metadata: Vec::new(),
            #[cfg(windows)]
            pending_workspace_save: None,
            save_failures: super::persistence::SaveFailures::default(),
            closing: false,
            saved_window: image.and_then(|i| i.window),
            #[cfg(windows)]
            host,
            close_preferences,
            settings,
            settings_session: None,
            pending_maintenance: None,
            pending_default_profile: None,
            #[cfg(windows)]
            corners,
        })
    }

    pub(super) fn create_view(
        id: SessionId,
        profile: Profile,
        size: crate::terminal::Size,
        proxy: &EventLoopProxy<AppEvent>,
        waiting: bool,
        #[cfg(windows)] host: Option<&crate::remote::Client>,
    ) -> Result<ViewSession> {
        let proxy = proxy.clone();
        let generation = uuid::Uuid::new_v4();
        let budget = crate::session::flow::Budget::global();
        let notify = move |event| {
            let event = match event {
                SessionEvent::Pty(crate::pty::PtyEvent::Output(bytes)) => {
                    let permit = budget.acquire(bytes.len());
                    AppEvent::Output(id, generation, bytes, permit)
                }
                event => AppEvent::Session(id, generation, event),
            };
            let _ = proxy.send_event(event);
        };
        #[cfg(windows)]
        if let Some(host) = host {
            let mut session = Session::waiting(profile.clone(), size, |_| {});
            session.awaiting_restore = false;
            session.remote = Some(Box::new(host.watch(id, &profile, size, notify)?));
            return Ok(ViewSession {
                generation,
                session,
                scroll: SmoothScroll::new(Instant::now()),
                mouse: MouseSelection::new(Instant::now()),
                unread: false,
            });
        }
        let session = if waiting {
            Session::waiting(profile, size, notify)
        } else {
            Session::spawn(profile, size, notify)?
        };
        Ok(ViewSession {
            generation,
            session,
            scroll: SmoothScroll::new(Instant::now()),
            mouse: MouseSelection::new(Instant::now()),
            unread: false,
        })
    }

    pub fn add(&mut self, mut profile: Profile) -> Result<()> {
        self.settings.configure_command_color(&mut profile);
        #[cfg(windows)]
        if profile.private || self.host.is_none() {
            crate::session::integration::restore_directory(&mut profile, None);
        }
        #[cfg(not(windows))]
        crate::session::integration::restore_directory(&mut profile, None);
        let id = SessionId::new();
        #[cfg(windows)]
        let backend = if profile.private {
            None
        } else {
            self.host.as_ref()
        };
        let mut session = Self::create_view(
            id,
            profile,
            self.renderer.terminal_size(),
            &self.proxy,
            false,
            #[cfg(windows)]
            backend,
        )?;
        session
            .session
            .terminal
            .term
            .grid_mut()
            .update_history(self.settings.for_session(id).memory_lines);
        if let Some(storage) = &self.storage {
            session
                .session
                .terminal
                .term
                .grid_mut()
                .update_history(storage.settings.for_session(id).memory_lines);
            storage.register(
                id,
                self.renderer.terminal_size(),
                false,
                session.session.profile.private,
            )?;
        }
        self.sessions.insert(id, session);
        self.workspace.add(id);
        self.save_workspace(true)?;
        self.activated();
        Ok(())
    }

    pub fn active(&self) -> &ViewSession {
        &self.sessions[&self.workspace.active().session]
    }
    pub fn active_mut(&mut self) -> &mut ViewSession {
        self.sessions
            .get_mut(&self.workspace.active().session)
            .unwrap()
    }

    pub fn activated(&mut self) {
        if let Some(page) = &mut self.ui.settings {
            page.active = false;
        }
        #[cfg(windows)]
        if let Some(host) = &self.host {
            host.prioritize(self.workspace.active().session);
        }

        self.active_mut().unread = false;
        for view in self.sessions.values_mut() {
            view.mouse.cancel_drag();
        }
        self.ui.reveal(self.workspace.active_index());
        self.update_title();
        self.renderer.window.request_redraw();
    }

    pub fn update_title(&self) {
        if self.ui.settings_active() {
            self.renderer.window.set_title("PocketTerminal — Settings");
            return;
        }
        let tab = self.workspace.active();
        let session = &self.sessions[&tab.session].session;
        let name = tab.name.as_ref().unwrap_or(&session.title);
        let status = match session.status {
            Status::Running => "",
            Status::Starting => " [starting]",
            Status::Terminating => " [terminating]",
            Status::Exited => " [exited]",
            Status::Failed(_) => " [error]",
        };
        self.renderer
            .window
            .set_title(&format!("PocketTerminal — {name}{status}"));
    }

    pub fn receive(&mut self, id: SessionId, event: SessionEvent) {
        self.receive_inner(id, event, None);
    }
    pub fn receive_scoped(&mut self, id: SessionId, generation: uuid::Uuid, event: SessionEvent) {
        if self
            .sessions
            .get(&id)
            .is_some_and(|view| view.generation == generation)
        {
            self.receive(id, event);
        }
    }
    pub fn receive_output(
        &mut self,
        id: SessionId,
        generation: uuid::Uuid,
        bytes: Vec<u8>,
        permit: crate::session::flow::Permit,
    ) {
        if !self
            .sessions
            .get(&id)
            .is_some_and(|view| view.generation == generation)
        {
            return;
        }
        self.receive_inner(
            id,
            SessionEvent::Pty(crate::pty::PtyEvent::Output(bytes)),
            Some(permit),
        );
    }
    fn receive_inner(
        &mut self,
        id: SessionId,
        event: SessionEvent,
        permit: Option<crate::session::flow::Permit>,
    ) {
        if let SessionEvent::Warning(error)
        | SessionEvent::Pty(crate::pty::PtyEvent::Warning(error)) = event
        {
            self.ui.overlay = Some(Overlay::Notice(error));
            self.renderer.window.request_redraw();
            return;
        }
        if self.workspace.tabs.is_empty() || self.closing {
            return;
        }
        let active = id == self.workspace.active().session;
        let (width, height) = self.renderer.cell_size();
        let Some(view) = self.sessions.get_mut(&id) else {
            return;
        };
        let output = matches!(&event, SessionEvent::Pty(crate::pty::PtyEvent::Output(_))) || {
            #[cfg(windows)]
            {
                matches!(&event, SessionEvent::Remote(..))
            }
            #[cfg(not(windows))]
            {
                false
            }
        };
        let mut report_directory = view.session.directory.clone();
        let was_unread = view.unread;
        match event {
            SessionEvent::Terminal(Event::TextAreaSizeRequest(format)) => {
                view.session.write(
                    format(alacritty_terminal::event::WindowSize {
                        num_lines: view.session.terminal.term.screen_lines() as u16,
                        num_cols: view.session.terminal.term.columns() as u16,
                        cell_width: width as u16,
                        cell_height: height as u16,
                    })
                    .into_bytes(),
                );
            }
            SessionEvent::Terminal(Event::ColorRequest(index, format)) => {
                let [r, g, b] = self.settings.palette_color(index);
                view.session
                    .write(format(alacritty_terminal::vte::ansi::Rgb { r, g, b }).into_bytes());
            }
            event => view.session.receive(event),
        }
        let effective = self.settings.for_session(id);
        view.session
            .terminal
            .term
            .grid_mut()
            .update_history(effective.memory_lines);
        let excess = view
            .session
            .history
            .len()
            .saturating_sub(effective.command_entries);
        view.session.history.drain(..excess);
        let clean = view.session.output.take();
        let reports = std::mem::take(&mut view.session.reports);
        let private = view.session.profile.private;
        if let Some(storage) = &self.storage
            && !storage.is_failed()
        {
            let result = (|| -> Result<()> {
                if let Some(bytes) = clean
                    && !bytes.is_empty()
                {
                    storage.record_output(id, bytes, private, permit)?;
                }
                for report in reports {
                    match report {
                        crate::session::integration::Report::Directory(directory) => {
                            report_directory = Some(directory)
                        }
                        crate::session::integration::Report::Command(command) => {
                            storage.command(id, command, report_directory.clone(), private)?
                        }
                    }
                }
                Ok(())
            })();
            if let Err(error) = result {
                self.ui.overlay = Some(Overlay::Notice(error.to_string()));
            }
        }
        if output {
            if !active {
                view.unread = true;
            }
            if view.session.terminal.term.selection.is_none() {
                view.mouse.cancel_drag();
            }
            let grid = view.session.terminal.term.grid();
            view.scroll
                .synchronize(grid.display_offset(), grid.history_size());
        }
        if active || !output || was_unread != view.unread {
            self.schedule_redraw();
        }
        if active && !output {
            self.update_title();
        }
    }

    pub fn resize_if_needed(&mut self) -> Result<()> {
        let physical = self.renderer.window.inner_size();
        if self.renderer.window.is_minimized() == Some(true)
            || physical.width == 0
            || physical.height == 0
        {
            return Ok(());
        }
        #[cfg(windows)]
        self.corners.update(&self.renderer.window)?;
        self.renderer
            .set_header_height(BAR_HEIGHT * self.renderer.window.scale_factor() as f32);
        self.renderer.resize();
        let scale = self.renderer.window.scale_factor() as f32;
        let width = physical.width as f32 / scale;
        let dock = self.ui.api_dock_width(width);
        if let Some(Overlay::Dialog(dialog)) = &mut self.ui.overlay
            && matches!(dialog.kind, crate::ui::dialog::Kind::Curl)
        {
            dialog.curl_ui.dock_width = Some(dock);
            dialog.curl_ui.pane_focused = !self.ui.api_terminal_focus;
        }
        self.renderer.set_terminal_pane(
            (dock > 0.0).then_some(((width - dock - 3.0).max(0.0)) * scale),
            dock == 0.0 || self.ui.api_terminal_focus,
        );
        let size = self.renderer.terminal_size();
        let active = self.workspace.active().session;
        for (id, view) in &mut self.sessions {
            // Reflow hidden tabs when selected, rather than putting every
            // scrollback ahead of the visible terminal during a resize.
            if *id != active || (dock > 0.0 && width - dock <= 3.0) {
                continue;
            }
            if view.session.terminal.term.columns() != usize::from(size.cols)
                || view.session.terminal.term.screen_lines() != usize::from(size.rows)
            {
                view.session.resize(size);
                if let Some(storage) = &self.storage
                    && !storage.is_failed()
                    && !view.session.awaiting_restore
                    && let Err(error) = storage.record(
                        *id,
                        crate::persistence::Record::Resize(size),
                        view.session.profile.private,
                    )
                {
                    self.ui.overlay =
                        Some(Overlay::Notice(format!("Persistence paused: {error:#}")));
                }
                view.session.terminal.term.selection = None;
                view.mouse.cancel_drag();
                view.scroll.reset(
                    view.session.terminal.term.grid().display_offset(),
                    Instant::now(),
                );
            }
        }
        Ok(())
    }

    pub fn render(&mut self) -> Result<()> {
        if self.workspace.tabs.is_empty() || self.renderer.window.is_minimized() == Some(true) {
            return Ok(());
        }
        self.resize_if_needed()?;
        self.redraw_at = None;
        self.refresh_settings_page();
        let term = &self.active().session.terminal.term;
        let line = if term
            .mode()
            .contains(alacritty_terminal::term::TermMode::ALT_SCREEN)
        {
            String::new()
        } else {
            use alacritty_terminal::index::Column;
            let cursor = term.grid().cursor.point;
            (0..cursor.column.0.min(term.columns()))
                .map(|col| term.grid()[cursor.line][Column(col)].c)
                .collect()
        };
        self.ui.curl_command_line(line);
        let mut displays: Vec<_> = self
            .workspace
            .tabs
            .iter()
            .map(|tab| {
                let view = &self.sessions[&tab.session];
                TabDisplay {
                    id: tab.id,
                    icon: crate::ui::icons::ShellIcon::for_executable(
                        &view.session.profile.executable,
                        view.session.profile.wsl,
                    ),
                    name: format!(
                        "{}{}",
                        tab.name
                            .as_ref()
                            .unwrap_or(&view.session.title)
                            .chars()
                            .take(self.settings.tab_title_length as usize)
                            .collect::<String>(),
                        if view.session.profile.private {
                            " [private]"
                        } else {
                            ""
                        }
                    ),
                    active: tab.id == self.workspace.active && !self.ui.settings_active(),
                    pinned: tab.pinned,
                    color: tab.color,
                    unread: view.unread,
                    status: match view.session.status {
                        Status::Terminating => "...",
                        Status::Starting => "◌",
                        Status::Running => "●",
                        Status::Exited => "■",
                        Status::Failed(_) => "!",
                    },
                }
            })
            .collect();
        if let Some(page) = &self.ui.settings {
            displays.push(TabDisplay {
                id: crate::workspace::TabId::NONE,
                name: "Settings".into(),
                icon: crate::ui::icons::ShellIcon::Terminal,
                active: page.active,
                pinned: false,
                color: 0,
                unread: false,
                status: "",
            });
        }
        let size = self.renderer.window.inner_size();
        self.ui.maximized = self.renderer.window.is_maximized();
        self.ui.theme = self.settings.theme;
        if let Some(Overlay::Dialog(dialog)) = &mut self.ui.overlay
            && matches!(dialog.kind, crate::ui::dialog::Kind::Curl)
        {
            self.api_client.decorate(dialog);
        }
        let scene = self.ui.scene(
            size.width,
            size.height,
            self.renderer.window.scale_factor() as f32,
            &displays,
        );
        let id = self.workspace.active().session;
        let view = self.sessions.get_mut(&id).unwrap();
        let term = &mut view.session.terminal.term;
        view.scroll
            .synchronize(term.grid().display_offset(), term.history_size());
        let now = Instant::now();
        let auto_lines = view
            .mouse
            .autoscroll_lines(self.renderer.selection_view(term), now);
        if auto_lines != 0.0 {
            view.scroll.add_lines(auto_lines, term.history_size(), now);
        }
        view.scroll.advance(now);
        let (offset, translation) = view.scroll.viewport();
        let delta = offset as i32 - term.grid().display_offset() as i32;
        if delta != 0 {
            term.scroll_display(Scroll::Delta(delta));
        }
        view.scroll.applied(term.grid().display_offset());
        let mut viewport = self.renderer.selection_view(term);
        viewport.translation = translation;
        view.mouse.update(viewport, term);
        let size = self.renderer.terminal_size();
        let preview_session = (id, view.generation);
        let preview = if (self.ui.api_divider_drag
            || self.resize_preview_session == Some(preview_session))
            && term.grid().display_offset() == 0
            && term.selection.is_none()
            && !term
                .mode()
                .contains(alacritty_terminal::term::TermMode::ALT_SCREEN)
            && (term.columns() != size.cols as usize || term.screen_lines() != size.rows as usize)
        {
            self.resize_preview_session = Some(preview_session);
            Some(super::resize_preview::prepare(
                &view.session.terminal,
                size,
            )?)
        } else {
            self.resize_preview_session = None;
            None
        };
        let draw_term = preview
            .as_ref()
            .map(|p| &p.term)
            .unwrap_or(&view.session.terminal.term);
        self.renderer.render_scene(draw_term, translation, &scene)?;
        if view.scroll.is_animating() || self.ui.is_animating() {
            self.renderer.window.request_redraw();
        }
        self.sync_curl_web_preview();
        Ok(())
    }

    pub fn prepare_input(&mut self) {
        let view = self.active_mut();
        let changed = view.session.terminal.term.selection.take().is_some()
            || view.session.terminal.term.grid().display_offset() != 0;
        view.mouse.cancel_drag();
        view.session.terminal.term.scroll_display(Scroll::Bottom);
        view.scroll.reset(0, Instant::now());
        if changed {
            self.schedule_redraw();
        }
    }

    pub fn shortcut(&mut self, shortcut: keyboard::Shortcut) {
        let id = self.workspace.active().session;
        let view = self.sessions.get_mut(&id).unwrap();
        let result = match shortcut {
            keyboard::Shortcut::Copy => {
                clipboard::copy_selection(&view.session.terminal.term, &mut self.clipboard)
            }
            keyboard::Shortcut::Paste => {
                clipboard::read_paste(&mut self.clipboard, *view.session.terminal.term.mode()).map(
                    |bytes| {
                        if !bytes.is_empty() {
                            self.prepare_input();
                            self.active().session.write(bytes);
                        }
                    },
                )
            }
            keyboard::Shortcut::ClearSelection => {
                view.session.terminal.term.selection = None;
                view.mouse.cancel_drag();
                self.renderer.window.request_redraw();
                Ok(())
            }
        };
        if let Err(error) = result {
            self.ui.overlay = Some(Overlay::Notice(format!(
                "Clipboard operation failed: {error:#}"
            )));
            self.renderer.window.request_redraw();
        }
    }

    pub fn schedule_redraw(&mut self) {
        // Output must preempt a future cursor-blink deadline. Winit coalesces
        // redraw requests; let the next event-loop turn present the new text.
        self.redraw_at = Some(Instant::now());
    }
}
