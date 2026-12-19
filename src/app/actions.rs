use super::state::Running;
use crate::{
    session::Status,
    ui::tabs::{Action, COLORS, EditKind, Overlay},
    workspace::TabId,
};
use anyhow::{Result, ensure};

impl Running {
    pub fn tab_menu(&mut self, id: TabId) {
        if id == TabId::NONE {
            self.ui
                .menu(vec![("Close Settings".into(), Action::Close(TabId::NONE))]);
            self.renderer.window.request_redraw();
            return;
        }
        let tab = self.workspace.tabs.iter().find(|t| t.id == id).unwrap();
        let mut items = vec![
            ("Workspaces".into(), Action::Workspaces),
            ("Open child directories".into(), Action::Children),
            ("Broadcast command".into(), Action::Broadcast),
            (
                "API Client".into(),
                Action::Curl(crate::curl::CurlAction::Open),
            ),
            ("New tab".into(), Action::New),
            ("New private tab".into(), Action::NewPrivate),
            ("Settings".into(), Action::Settings),
            ("Shell profiles".into(), Action::Profiles),
            ("Rename".into(), Action::Rename(id)),
            ("Duplicate tab".into(), Action::Duplicate(id)),
            ("New tab in directory".into(), Action::Directory(id)),
            ("Command history".into(), Action::History(id)),
            (
                if tab.pinned {
                    "Unpin".into()
                } else {
                    "Pin".into()
                },
                Action::Pin(id),
            ),
            ("Tab color".into(), Action::Color(id)),
            ("Move left".into(), Action::Move(id, -1)),
            ("Move right".into(), Action::Move(id, 1)),
            ("Close tab".into(), Action::Close(id)),
            ("Close other unpinned tabs".into(), Action::CloseOthers(id)),
            (
                "Close unpinned tabs to the right".into(),
                Action::CloseRight(id),
            ),
            ("Session details".into(), Action::Details(id)),
            ("Detached sessions".into(), Action::Detached),
            ("Recently closed tabs".into(), Action::Recent),
            ("Close preferences".into(), Action::ClosePreferences),
        ];
        // Keep actions reachable by mouse and keyboard, even in short windows.
        items.shrink_to_fit();
        self.ui.menu(items);
        self.renderer.window.request_redraw();
    }

    pub fn request_close(&mut self, tabs: Vec<TabId>, window: bool) -> bool {
        self.cancel_discovery();
        if self.pending_maintenance.is_some() {
            self.ui.overlay = Some(Overlay::Notice(
                "Wait for storage maintenance to finish before closing sessions.".into(),
            ));
            return false;
        }
        if tabs.is_empty() {
            return false;
        }
        let live = self
            .workspace
            .tabs
            .iter()
            .filter(|tab| tabs.contains(&tab.id))
            .any(|tab| self.sessions[&tab.session].session.status != Status::Exited || tab.pinned);
        let unsaved = window
            && self
                .storage
                .as_ref()
                .is_some_and(|storage| storage.is_failed());
        #[cfg(windows)]
        if self.host.is_some() && !unsaved {
            use pocket_terminal_protocol::ClosePolicy;
            let pinned = self
                .workspace
                .tabs
                .iter()
                .any(|t| tabs.contains(&t.id) && t.pinned);
            let private = self
                .workspace
                .tabs
                .iter()
                .filter(|t| tabs.contains(&t.id))
                .any(|t| self.sessions[&t.session].session.profile.private);
            let policy = if private && !window {
                ClosePolicy::Ask
            } else if window {
                self.close_preferences.window
            } else if pinned {
                self.close_preferences.pinned_tabs
            } else {
                self.close_preferences.tabs
            };
            match policy {
                ClosePolicy::Keep => return self.keep_running(tabs, window),
                ClosePolicy::Terminate => return self.close(tabs, window),
                ClosePolicy::Pinned if window => {
                    let preserve = self
                        .workspace
                        .tabs
                        .iter()
                        .filter(|t| t.pinned)
                        .map(|t| t.session)
                        .collect();
                    return self.close_host_window(preserve);
                }
                _ => {}
            }
        }
        if live || unsaved {
            self.active_mut().mouse.cancel_drag();
            let details = self
                .workspace
                .tabs
                .iter()
                .find(|t| tabs.contains(&t.id))
                .map(|tab| {
                    let session = &self.sessions[&tab.session].session;
                    use crate::ui::menu::DetailTone;
                    let (status, tone) = match &session.status {
                        crate::session::Status::Running => {
                            ("Running".to_owned(), DetailTone::Success)
                        }
                        crate::session::Status::Starting => {
                            ("Starting".to_owned(), DetailTone::Warning)
                        }
                        crate::session::Status::Terminating => {
                            ("Stopping".to_owned(), DetailTone::Warning)
                        }
                        crate::session::Status::Exited => ("Exited".to_owned(), DetailTone::Muted),
                        crate::session::Status::Failed(error) => {
                            (format!("Failed: {error}"), DetailTone::Danger)
                        }
                    };
                    let mut details = vec![
                        (
                            tab.name.as_ref().unwrap_or(&session.title).clone(),
                            DetailTone::Text,
                        ),
                        (format!("{} | {status}", session.profile.name), tone),
                        (
                            session
                                .directory
                                .as_deref()
                                .unwrap_or("Directory unknown")
                                .trim_start_matches(r"\\?\")
                                .to_owned(),
                            DetailTone::Muted,
                        ),
                    ];
                    if tab.pinned {
                        details.push(("Pinned tab".into(), DetailTone::Warning));
                    }
                    details
                });
            self.ui.confirm(tabs, window, unsaved);
            if let (Some(details), Some(Overlay::Confirm { menu, .. })) =
                (details, &mut self.ui.overlay)
            {
                menu.set_details(details);
            }
            self.renderer.window.request_redraw();
            false
        } else {
            self.close(tabs, window)
        }
    }

    pub(super) fn close(&mut self, tabs: Vec<TabId>, window: bool) -> bool {
        if window {
            return self.save_and_close();
        }
        #[cfg(windows)]
        if let Some(host) = &self.host {
            for tab in self.workspace.tabs.iter().filter(|t| tabs.contains(&t.id)) {
                if let Err(error) = host.request(pocket_terminal_protocol::Request::Terminate {
                    id: tab.session,
                    force: false,
                }) {
                    self.ui.overlay = Some(Overlay::Notice(error.to_string()));
                    return false;
                }
                host.unwatch(tab.session);
            }
        }
        for id in self.workspace.close(&tabs) {
            if !self
                .workspace
                .named
                .iter()
                .flat_map(|w| &w.tabs)
                .any(|t| t.session == id)
            {
                self.sessions.remove(&id);
            }
        }
        if let Err(error) = self.save_workspace(true) {
            self.ui.overlay = Some(Overlay::Notice(format!(
                "Tab closure could not be saved: {error:#}"
            )));
        }
        if self.workspace.tabs.is_empty() {
            self.save_and_close()
        } else {
            self.activated();
            false
        }
    }

    pub fn action(&mut self, action: Action) -> Result<bool> {
        // Terminal navigation is independent of the docked request editor.
        let terminal_navigation = matches!(action, Action::Select(id) if id != TabId::NONE)
            || matches!(
                action,
                Action::New
                    | Action::Profile(_)
                    | Action::Page(_)
                    | Action::Move(..)
                    | Action::Pin(_)
            );
        if self.ui.api_docked() && terminal_navigation {
            if matches!(action, Action::Select(_) | Action::New | Action::Profile(_)) {
                self.ui.api_terminal_focus = true;
            }
            let dock = self.ui.overlay.take();
            let result = self.action_inner(action);
            if self.ui.overlay.is_none() {
                self.ui.overlay = dock;
            } else if let Some(Overlay::Dialog(dialog)) = dock {
                self.api_client.park(Box::new(dialog));
            }
            return result;
        }
        self.action_inner(action)
    }

    fn action_inner(&mut self, action: Action) -> Result<bool> {
        if let Some(page) = &mut self.ui.settings {
            page.blur_for_action(Some(&action));
        }
        // Window controls remain usable without dismissing a tab dialog.
        if action == Action::Minimize {
            self.renderer.window.set_minimized(true);
            return Ok(false);
        }
        if action == Action::Maximize {
            self.renderer
                .window
                .set_maximized(!self.renderer.window.is_maximized());
            self.renderer.window.request_redraw();
            return Ok(false);
        }
        if self.pending_maintenance.is_some()
            && !matches!(
                action,
                Action::Select(_)
                    | Action::Cancel
                    | Action::Page(_)
                    | Action::SettingsSearch
                    | Action::SettingsSection(_)
                    | Action::Close(TabId::NONE)
            )
        {
            self.ui.overlay=Some(Overlay::Notice("Storage maintenance is in progress. You can switch tabs or dismiss this message; retry this action when it finishes.".into()));
            self.renderer.window.request_redraw();
            return Ok(false);
        }
        let mut overlay = self.ui.overlay.take();
        if !matches!(action, Action::Curl(_) | Action::Dialog(_))
            && matches!(&overlay, Some(Overlay::Dialog(d)) if matches!(d.kind, crate::ui::dialog::Kind::Curl))
            && let Some(Overlay::Dialog(dialog)) = overlay.take()
        {
            self.api_client.park(Box::new(dialog));
        }
        self.ui.drag = None;
        match action {
            Action::Curl(action) => self.curl_action(action, overlay)?,
            Action::Children
            | Action::Workspaces
            | Action::SaveNamed
            | Action::Named(_)
            | Action::NamedMenu(_)
            | Action::RenameNamed(_)
            | Action::DuplicateNamed(_)
            | Action::DeleteNamed(..)
            | Action::FavoriteNamed(_)
            | Action::StartupNamed(_)
            | Action::RunStartup(_)
            | Action::Broadcast
            | Action::Dialog(_) => self.project_action(action, overlay)?,
            Action::Minimize | Action::Maximize => unreachable!(),
            Action::CloseWindow => {
                let tabs = self.workspace.tabs.iter().map(|t| t.id).collect();
                return Ok(self.request_close(tabs, true));
            }
            Action::Select(id) => {
                if id == TabId::NONE {
                    if let Some(page) = &mut self.ui.settings {
                        page.active = true;
                    }
                    self.ui.reveal(self.workspace.tabs.len());
                    self.update_title();
                } else {
                    self.workspace.active = id;
                    self.activated();
                }
            }
            Action::New => self.add(self.profiles.selected())?,
            Action::Profile(index) => self.add(self.profiles.profiles[index].clone())?,
            Action::Profiles => {
                let items = self
                    .profiles
                    .profiles
                    .iter()
                    .enumerate()
                    .map(|(i, p)| {
                        crate::ui::menu::MenuItem::profile(
                            p.name.clone(),
                            crate::ui::icons::ShellIcon::for_executable(&p.executable, p.wsl),
                            p.name == self.profiles.default,
                            i,
                        )
                    })
                    .collect();
                self.ui.profile_menu(items);
            }
            Action::Duplicate(id) => {
                let tab = self.workspace.tabs.iter().find(|t| t.id == id).unwrap();
                let session = &self.sessions[&tab.session].session;
                let mut profile = session.profile.clone();
                profile.directory = session.directory.clone().or(profile.directory);
                self.add(profile)?;
            }
            Action::Directory(id) => {
                let tab = self.workspace.tabs.iter().find(|t| t.id == id).unwrap();
                let profile = &self.sessions[&tab.session].session.profile;
                self.ui.overlay = Some(Overlay::Edit {
                    kind: EditKind::Directory(id),
                    value: profile.directory.clone().unwrap_or_default(),
                    selected: true,
                });
            }
            Action::Rename(id) => {
                let tab = self.workspace.tabs.iter().find(|t| t.id == id).unwrap();
                let name = tab
                    .name
                    .as_ref()
                    .unwrap_or(&self.sessions[&tab.session].session.title)
                    .clone();
                self.ui.overlay = Some(Overlay::Edit {
                    kind: EditKind::Rename(id),
                    value: name,
                    selected: true,
                });
            }
            Action::Submit => {
                if let Some(Overlay::Edit { kind, value, .. }) = overlay {
                    let value = value.trim();
                    match kind {
                        EditKind::SaveNamed
                        | EditKind::RenameNamed(_)
                        | EditKind::StartupNamed(_)
                        | EditKind::DiscoveryDepth
                        | EditKind::DiscoveryExclusions => self.project_edit(kind, value)?,
                        EditKind::Rename(id) => {
                            let tab = self.workspace.tabs.iter_mut().find(|t| t.id == id).unwrap();
                            tab.name = if value.is_empty() {
                                None
                            } else {
                                Some(value.chars().take(128).collect())
                            };
                            self.update_title();
                        }
                        EditKind::Setting(field) => {
                            self.edit_setting(field, value)?;
                        }
                        EditKind::Directory(id) => {
                            ensure!(!value.is_empty(), "Enter a starting directory");
                            let tab = self.workspace.tabs.iter().find(|t| t.id == id).unwrap();
                            let mut profile = self.sessions[&tab.session].session.profile.clone();
                            profile.directory = Some(value.into());
                            self.add(profile)?;
                        }
                    }
                }
            }
            Action::Pin(id) => {
                self.workspace.toggle_pin(id);
                self.ui.reveal(self.workspace.active_index());
            }
            Action::Color(id) => {
                let tab = self.workspace.tabs.iter_mut().find(|t| t.id == id).unwrap();
                tab.color = (tab.color + 1) % COLORS.len();
            }
            Action::Move(id, delta) => {
                let index = self.workspace.tabs.iter().position(|t| t.id == id).unwrap();
                self.workspace
                    .reorder(id, index.saturating_add_signed(delta));
                self.ui.reveal(self.workspace.active_index());
            }
            Action::Page(delta) => {
                self.ui.first =
                    self.ui.first.saturating_add_signed(delta).min(
                        self.workspace.tabs.len() + usize::from(self.ui.settings.is_some()) - 1,
                    )
            }
            Action::Close(TabId::NONE) => {
                self.ui.settings = None;
                self.settings_session = None;
                self.activated();
            }
            Action::Close(id) => return Ok(self.request_close(vec![id], false)),
            Action::CloseOthers(id) => {
                let tabs = self
                    .workspace
                    .tabs
                    .iter()
                    .filter(|t| t.id != id && !t.pinned)
                    .map(|t| t.id)
                    .collect();
                return Ok(self.request_close(tabs, false));
            }
            Action::CloseRight(id) => {
                let index = self.workspace.tabs.iter().position(|t| t.id == id).unwrap();
                let tabs = self
                    .workspace
                    .tabs
                    .iter()
                    .skip(index + 1)
                    .filter(|t| !t.pinned)
                    .map(|t| t.id)
                    .collect();
                return Ok(self.request_close(tabs, false));
            }
            Action::Confirm => {
                if let Some(Overlay::Confirm {
                    tabs,
                    window,
                    unsaved,
                    ..
                }) = overlay
                {
                    if unsaved {
                        return Ok(true);
                    }
                    return Ok(self.close(tabs, window));
                }
            }
            Action::NewPrivate
            | Action::Settings
            | Action::SettingsSearch
            | Action::SettingsCategories
            | Action::DefaultShell
            | Action::ApplySetting(..)
            | Action::SettingsScope(_)
            | Action::RemoveOverrides
            | Action::Archives
            | Action::ArchiveMenu(_)
            | Action::DeleteArchive(..)
            | Action::ManageHistory(..)
            | Action::SettingsSection(_)
            | Action::EditSetting(_)
            | Action::ToggleSetting(_)
            | Action::DefaultProfile(_)
            | Action::StorageUsage
            | Action::CleanupStorage
            | Action::ExportDiagnostics
            | Action::HostDiagnostics
            | Action::PrivacyInfo => self.settings_action(action)?,
            Action::KeepRunning
            | Action::ForceClose
            | Action::Detached
            | Action::Recent
            | Action::Reattach(_)
            | Action::SessionMenu(_)
            | Action::SessionInfo(_)
            | Action::StopSession(..)
            | Action::ClosePreferences
            | Action::SetClosePreference(..)
            | Action::RememberClose(_) => return self.live_action(action, overlay),
            Action::Details(id) => {
                let tab = self.workspace.tabs.iter().find(|t| t.id == id).unwrap();
                let session = &self.sessions[&tab.session].session;
                let status = match &session.status {
                    Status::Starting => "Starting".into(),
                    Status::Terminating => {
                        "Terminating; use force termination if the shell does not exit".into()
                    }
                    Status::Running => "Running".into(),
                    Status::Exited => "Exited; output remains inspectable".into(),
                    Status::Failed(error) => format!("Error: {error}"),
                };
                self.ui.overlay = Some(Overlay::Notice(format!(
                    "{}: {status}. Directory: {}. The background host owns persistent sessions. Use Detached sessions to manage background work. Private sessions are excluded from application storage; shell and application logs may still exist.",
                    session.profile.name,
                    session.directory.as_deref().unwrap_or("not reported")
                )));
            }
            Action::Cancel => {
                self.dismiss_project_overlay();
            }
            Action::History(id) => {
                self.workspace.active = id;
                self.activated();
                let tab = self.workspace.tabs.iter().find(|t| t.id == id).unwrap();
                let history = &self.sessions[&tab.session].session.history;
                if history.is_empty() {
                    self.ui.overlay=Some(Overlay::Notice("No shell-reported commands yet. PowerShell supports command capture and native reverse search (Ctrl+R).".into()));
                } else {
                    self.ui.menu(
                        history
                            .iter()
                            .rev()
                            .map(|command| {
                                (
                                    command.replace(['\r', '\n'], " "),
                                    Action::InsertHistory(command.clone()),
                                )
                            })
                            .collect(),
                    );
                }
            }
            Action::InsertHistory(command) => {
                self.prepare_input();
                let command = command.replace(['\r', '\n'], " ");
                self.active()
                    .session
                    .write(crate::input::keyboard::encode_paste(
                        &command,
                        *self.active().session.terminal.term.mode(),
                    ));
            }
        }
        self.renderer.window.request_redraw();
        Ok(false)
    }

    pub fn perform(&mut self, action: Action) -> bool {
        match self.action(action) {
            Ok(quit) => quit,
            Err(error) => {
                if self.ui.api_docked()
                    && let Some(Overlay::Dialog(dialog)) = self.ui.overlay.take()
                {
                    self.api_client.park(Box::new(dialog));
                }
                self.ui.overlay = Some(Overlay::Notice(format!("{error:#}")));
                self.renderer.window.request_redraw();
                false
            }
        }
    }
}
