use super::{events::AppEvent, state::Running};
use crate::{
    persistence::Settings,
    ui::{
        settings::{Field, Section, Toggle},
        tabs::{Action, EditKind, Overlay},
    },
};
use anyhow::Result;
use pocket_terminal_protocol::{HistoryOperation, Request, Response};

impl Running {
    pub(super) fn settings_action(&mut self, action: Action) -> Result<()> {
        match action {
            Action::NewPrivate => { let mut profile = self.profiles.selected(); profile.private = true; self.add(profile)?; }
            Action::SettingsScope(session) => {
                anyhow::ensure!(!session || !self.active().session.profile.private, "Private tabs already exclude all application persistence");
                self.settings_session = if session { Some(self.workspace.tabs[self.workspace.active_index()].session) } else { None };
                self.settings_menu();
            }
            Action::RemoveOverrides => { let mut settings = self.settings.clone(); if let Some(id) = self.settings_session { settings.sessions.remove(&id); } self.save_settings(settings)?; }
            Action::Archives => self.maintenance(Request::Archives, "Loading closed archives...")?,
            Action::ArchiveMenu(id) => self.ui.menu(vec![("Export archive".into(), Action::ManageHistory(Some(id), HistoryOperation::Export, true)), ("Delete archive".into(), Action::DeleteArchive(id, false))]),
            Action::DeleteArchive(id, confirmed) => {
                if confirmed { self.maintenance(Request::DeleteArchive(id), "Deleting archive...")?; }
                else { self.ui.menu(vec![("Confirm permanent archive deletion".into(), Action::DeleteArchive(id, true)), ("Cancel".into(), Action::Cancel)]); }
            }
            Action::ManageHistory(session, operation, confirmed) => {
                if operation == HistoryOperation::Export || confirmed { self.maintenance(Request::History { session, operation }, "Processing history...")?; }
                else { self.ui.menu(vec![(format!("Confirm {} ({})", match operation { HistoryOperation::Export=>"history export", HistoryOperation::DeleteOutput=>"delete saved output", HistoryOperation::DeleteCommands=>"delete command history", HistoryOperation::DeleteCommand(_)=>"delete this command", HistoryOperation::DeleteAll=>"delete saved output and commands" }, if session.is_some() { "selected session" } else { "all saved sessions" }), Action::ManageHistory(session, operation, true)), ("Cancel".into(), Action::Cancel)]); }
            }
            Action::Settings => {
                self.settings_session = None;
                self.settings_menu();
                #[cfg(windows)]
                if self.host.is_some() { return self.maintenance(Request::Settings, "Loading settings..."); }
                self.settings_menu();
            }
            Action::SettingsSection(section) => self.settings_section(section),
            Action::SettingsCategories => {
                let mut items: Vec<_> = Section::ALL.into_iter().filter(|s| self.settings_session.is_none() || matches!(s, Section::Storage | Section::Privacy | Section::History)).map(|s| (s.label().into(), Action::SettingsSection(s))).collect();
                if self.settings_session.is_some() { items.push(("Reset session overrides".into(), Action::RemoveOverrides)); }
                self.ui.menu(items);
            }
            Action::DefaultShell => {
                let selected = self.profiles.profiles.iter().position(|p| p.name == self.profiles.default).unwrap_or(0);
                self.ui.choice_menu(Action::DefaultShell, self.profiles.profiles.iter().enumerate().map(|(i, p)| (p.name.clone(), Action::DefaultProfile(i))).collect(), selected);
            }
            Action::SettingsSearch => {
                if let Some(page) = &mut self.ui.settings { page.focus_search(); }
            }
            Action::ApplySetting(field, value) => {
                self.edit_setting(field, &value)?;
                if let Some(page) = &mut self.ui.settings { page.editor = None; }
            }
            Action::EditSetting(field) => {
                let value = field.text(&self.scoped_settings());
                if !field.choices().is_empty() {
                    let selected = field.choices().iter().position(|(_, key)| *key == value).unwrap_or(0);
                    self.ui.choice_menu(Action::EditSetting(field), field.choices().iter().map(|(label, key)| ((*label).into(), Action::ApplySetting(field, (*key).into()))).collect(), selected);
                } else if let Some(page) = &mut self.ui.settings {
                    page.search_focused = false;
                    if !page.editor.as_ref().is_some_and(|(current, _, _)| *current == field) {
                        page.editor = Some((field, value, true));
                    }
                } else {
                    self.ui.overlay = Some(Overlay::Edit { kind: EditKind::Setting(field), value, selected: true });
                }
            }
            Action::ToggleSetting(toggle) => {
                let mut settings = self.settings.clone();
                if let Some(id) = self.settings_session {
                    let current = self.settings.for_session(id);
                    let entry = settings.sessions.entry(id).or_default();
                    match toggle {
                        Toggle::Output => entry.persist_output = Some(!current.persist_output),
                        Toggle::Commands => entry.persist_commands = Some(!current.persist_commands),
                        Toggle::Unlimited => entry.unlimited_history = Some(!current.unlimited_history),
                        _ => anyhow::bail!("This setting is global"),
                    }
                } else {
                    match toggle { Toggle::LowMemory => settings.low_memory_mode = !settings.low_memory_mode, Toggle::SaveLogs => settings.save_logs = !settings.save_logs, Toggle::Output => settings.persist_output = !settings.persist_output, Toggle::Commands => settings.persist_commands = !settings.persist_commands, Toggle::Archive => settings.archive_closed = !settings.archive_closed, Toggle::Unlimited => settings.unlimited_history = !settings.unlimited_history, Toggle::Compression => settings.compress_output = !settings.compress_output, Toggle::RestoreWorkspace => settings.restore_workspace = !settings.restore_workspace, Toggle::RestoreWindow => settings.restore_window = !settings.restore_window, Toggle::CursorBlink => settings.cursor_blink = !settings.cursor_blink }
                }
                self.save_settings(settings)?;
            }
            Action::DefaultProfile(index) => {
                let name = self.profiles.profiles[index].name.clone();
                let mut settings = self.settings.clone();
                settings.default_profile = Some(name.clone());
                self.save_settings(settings)?;
                if self.pending_maintenance.is_some() { self.pending_default_profile = Some(name); }
                else { self.profiles.default = name; self.profiles.selected_by_cli = false; }
            }
            Action::StorageUsage => self.maintenance(Request::StorageUsage, "Measuring stored file sizes...")?,
            Action::CleanupStorage => self.maintenance(Request::CleanupStorage, "Applying configured retention to closed archives...")?,
            Action::ExportDiagnostics => self.maintenance(Request::ExportDiagnostics(serde_json::Value::Null), "Exporting diagnostics...")?,
            Action::HostDiagnostics => self.maintenance(Request::Diagnostics, "Reading host status...")?,
            Action::PrivacyInfo => self.ui.overlay = Some(Overlay::Notice("Recording switches affect future data; existing history remains. Commands echoed in recorded output are still saved. Private tabs end with this window and cannot detach. Private tabs do not disable shell, OS, or program logging.".into())),
            _ => unreachable!("non-settings action"),
        }
        Ok(())
    }
    fn settings_menu(&mut self) {
        let session_scope = self.settings_session.is_some();
        let page = self.ui.settings.get_or_insert_with(Default::default);
        page.active = true;
        if page.session_scope != session_scope {
            page.section(if session_scope {
                Section::Storage
            } else {
                Section::General
            });
        }
        page.session_scope = session_scope;
        if session_scope
            && !matches!(
                page.section,
                Section::Storage | Section::Privacy | Section::History
            )
        {
            page.section(Section::Storage);
        }
        self.ui.overlay = None;
        self.ui.reveal(self.workspace.tabs.len());
        self.refresh_settings_page();
        self.renderer.window.set_title("PocketTerminal - Settings");
    }
    fn settings_section(&mut self, section: Section) {
        self.settings_menu();
        self.ui.settings.as_mut().unwrap().section(section);
    }
    pub(super) fn refresh_settings_page(&mut self) {
        if self.ui.settings.is_none() {
            return;
        }
        let effective = self.scoped_settings();
        let mut rows = Vec::new();
        for section in Section::ALL {
            if self.settings_session.is_some()
                && !matches!(
                    section,
                    Section::Storage | Section::Privacy | Section::History
                )
            {
                continue;
            }
            for (label, action) in self.settings_items(section) {
                let (title, description, value, checked) = match &action {
                    Action::EditSetting(field) => (
                        field.label().to_string(),
                        field.description().to_string(),
                        field.display(&effective),
                        None,
                    ),
                    Action::ToggleSetting(toggle) => {
                        let enabled = match toggle {
                            Toggle::LowMemory => effective.low_memory_mode,
                            Toggle::SaveLogs => effective.save_logs,
                            Toggle::Output => effective.persist_output,
                            Toggle::Commands => effective.persist_commands,
                            Toggle::Archive => effective.archive_closed,
                            Toggle::Unlimited => effective.unlimited_history,
                            Toggle::Compression => effective.compress_output,
                            Toggle::RestoreWorkspace => effective.restore_workspace,
                            Toggle::RestoreWindow => effective.restore_window,
                            Toggle::CursorBlink => effective.cursor_blink,
                        };
                        let description = match toggle {
                            Toggle::LowMemory => {
                                "Limit terminal scrollback to 1,000 lines, saved scrollback to 2,000 lines and command lists to 1,000 entries. Older scrollback is trimmed; turning this off restores your configured limits."
                            }
                            Toggle::SaveLogs => {
                                "Save terminal output and command history. Turn off to keep saving only tabs and working directories. Existing saved logs remain until deleted."
                            }
                            Toggle::Output => {
                                "Save future terminal output when Save terminal logs is on. Previously saved history remains until deleted."
                            }
                            Toggle::Commands => {
                                "Save future shell-reported commands when Save terminal logs is on."
                            }
                            Toggle::Unlimited => {
                                "Remove the saved line limit while low-memory mode is off. Large histories can consume substantial disk space and memory."
                            }
                            Toggle::Compression => {
                                "Compress saved output checkpoints to reduce disk usage."
                            }
                            Toggle::Archive => {
                                "Keep eligible closed sessions for later export or recovery."
                            }
                            Toggle::RestoreWorkspace => {
                                "Reopen your saved workspace when PocketTerminal starts."
                            }
                            Toggle::RestoreWindow => "Remember the last window size and position.",
                            Toggle::CursorBlink => {
                                "Animate the cursor while the terminal is focused."
                            }
                        };
                        (
                            label
                                .rsplit_once(": ")
                                .map_or(label.clone(), |(title, _)| title.into()),
                            description.into(),
                            String::new(),
                            Some(enabled),
                        )
                    }
                    Action::DefaultShell => (
                        "Default shell".into(),
                        "Use this shell for new terminal tabs.".into(),
                        self.profiles.default.clone(),
                        None,
                    ),
                    Action::ClosePreferences => {
                        use pocket_terminal_protocol::ClosePolicy;
                        let name = |policy| match policy {
                            ClosePolicy::Ask => "Always ask",
                            ClosePolicy::Keep => "Keep running",
                            ClosePolicy::Terminate => "Exit shells",
                            ClosePolicy::Pinned => "Keep pinned",
                        };
                        (
                            label,
                            "Choose what happens when closing tabs and windows.".into(),
                            format!(
                                "Window: {} | Tabs: {}",
                                name(self.close_preferences.window),
                                name(self.close_preferences.tabs)
                            ),
                            None,
                        )
                    }
                    _ => (
                        label,
                        match &action {
                            Action::DefaultProfile(_) => "Use this shell for new terminal tabs.",
                            Action::ManageHistory(..) => {
                                "Manage the saved history in your local application storage."
                            }
                            Action::NewPrivate => {
                                "Open a temporary shell excluded from application persistence."
                            }
                            Action::CleanupStorage => {
                                "Apply your configured retention policy to eligible saved history."
                            }
                            Action::ClosePreferences => {
                                "Choose what happens when closing tabs and windows."
                            }
                            _ => "Open details and available actions.",
                        }
                        .into(),
                        String::new(),
                        None,
                    ),
                };
                rows.push(crate::ui::settings_page::SettingRow {
                    section,
                    title,
                    description,
                    value,
                    checked,
                    action,
                });
            }
        }
        self.ui.settings.as_mut().unwrap().rows = rows;
    }
    fn settings_items(&self, section: Section) -> Vec<(String, Action)> {
        let effective = self.scoped_settings();
        let number = |field: Field| {
            (
                format!("{}: {}", field.label(), field.text(&effective)),
                Action::EditSetting(field),
            )
        };
        let toggle = |label: &str, enabled: bool, value| {
            (
                format!("{label}: {}", if enabled { "on" } else { "off" }),
                Action::ToggleSetting(value),
            )
        };
        let mut items =
            match section {
                Section::General => {
                    let mut rows = vec![("Default shell".into(), Action::DefaultShell)];
                    rows.extend([
                        toggle(
                            "Low-memory mode",
                            effective.low_memory_mode,
                            Toggle::LowMemory,
                        ),
                        number(Field::DefaultDirectory),
                        toggle(
                            "Restore previous workspace",
                            effective.restore_workspace,
                            Toggle::RestoreWorkspace,
                        ),
                        toggle(
                            "Restore window size and position",
                            effective.restore_window,
                            Toggle::RestoreWindow,
                        ),
                    ]);
                    rows
                }
                Section::Persistence => vec![
                    toggle("Save terminal logs", effective.save_logs, Toggle::SaveLogs),
                    ("Close preferences".into(), Action::ClosePreferences),
                    number(Field::CheckpointSeconds),
                    number(Field::DebounceMs),
                    number(Field::RecentLimit),
                    number(Field::IdleDetachedSeconds),
                ],
                Section::Storage => vec![
                    toggle(
                        "Unlimited saved history (disk/RAM can fill)",
                        effective.unlimited_history,
                        Toggle::Unlimited,
                    ),
                    toggle(
                        "Compress output checkpoints",
                        effective.compress_output,
                        Toggle::Compression,
                    ),
                    number(Field::MemoryLines),
                    number(Field::PersistentLines),
                    number(Field::SessionMiB),
                    number(Field::GlobalMiB),
                    number(Field::CommandEntries),
                    number(Field::ArchiveDays),
                    toggle(
                        "Keep closed archives",
                        self.settings.archive_closed,
                        Toggle::Archive,
                    ),
                    ("Storage usage".into(), Action::StorageUsage),
                    (
                        "Run configured retention cleanup".into(),
                        Action::CleanupStorage,
                    ),
                ],
                Section::Appearance => vec![
                    number(Field::FontSize),
                    number(Field::FontFamily),
                    number(Field::FontWeight),
                    number(Field::Theme),
                    number(Field::CommandColorScheme),
                    number(Field::CursorStyle),
                    toggle("Blink cursor", effective.cursor_blink, Toggle::CursorBlink),
                    number(Field::Opacity),
                    number(Field::TabTitleLength),
                    number(Field::LineHeight),
                    number(Field::Padding),
                ],
                Section::History => {
                    let id = self.workspace.tabs[self.workspace.active_index()].session;
                    let mut rows = vec![
                        (
                            "Delete all saved output and commands".into(),
                            Action::ManageHistory(None, HistoryOperation::DeleteAll, false),
                        ),
                        (
                            "Delete this session saved output and commands".into(),
                            Action::ManageHistory(Some(id), HistoryOperation::DeleteAll, false),
                        ),
                        (
                            "Export this session".into(),
                            Action::ManageHistory(Some(id), HistoryOperation::Export, true),
                        ),
                        (
                            "Delete this session saved output".into(),
                            Action::ManageHistory(Some(id), HistoryOperation::DeleteOutput, false),
                        ),
                        (
                            "Delete this session commands".into(),
                            Action::ManageHistory(
                                Some(id),
                                HistoryOperation::DeleteCommands,
                                false,
                            ),
                        ),
                        (
                            "Export all saved sessions".into(),
                            Action::ManageHistory(None, HistoryOperation::Export, true),
                        ),
                        (
                            "Delete all saved output".into(),
                            Action::ManageHistory(None, HistoryOperation::DeleteOutput, false),
                        ),
                        (
                            "Delete all saved commands".into(),
                            Action::ManageHistory(None, HistoryOperation::DeleteCommands, false),
                        ),
                        ("Closed archives".into(), Action::Archives),
                    ];
                    rows.extend(self.active().session.history.iter().rev().take(128).map(
                        |command| {
                            (
                                format!("Delete command: {command}"),
                                Action::ManageHistory(
                                    Some(id),
                                    HistoryOperation::DeleteCommand(command.clone()),
                                    false,
                                ),
                            )
                        },
                    ));
                    rows
                }
                Section::Privacy => vec![
                    toggle("Save terminal logs", effective.save_logs, Toggle::SaveLogs),
                    toggle(
                        "Record terminal output",
                        effective.persist_output,
                        Toggle::Output,
                    ),
                    toggle(
                        "Record command history",
                        effective.persist_commands,
                        Toggle::Commands,
                    ),
                    ("New private tab".into(), Action::NewPrivate),
                    ("Privacy details".into(), Action::PrivacyInfo),
                ],
                Section::Diagnostics => vec![
                    ("Export diagnostic report".into(), Action::ExportDiagnostics),
                    ("Host status".into(), Action::HostDiagnostics),
                    ("Storage usage".into(), Action::StorageUsage),
                ],
            };
        if self.settings_session.is_some() {
            items.retain(|(_, action)| {
                !matches!(
                    action,
                    Action::ToggleSetting(Toggle::LowMemory | Toggle::SaveLogs)
                )
            });
        }
        if self.settings_session.is_some() && section == Section::Storage {
            items.retain(|(_, action)| {
                !matches!(
                    action,
                    Action::EditSetting(Field::GlobalMiB | Field::ArchiveDays)
                        | Action::ToggleSetting(Toggle::Archive | Toggle::Compression)
                        | Action::CleanupStorage
                )
            });
        }
        items
    }
    fn scoped_settings(&self) -> Settings {
        self.settings_session
            .map(|id| self.settings.for_session(id))
            .unwrap_or_else(|| self.settings.clone())
    }
    pub(super) fn edit_setting(&mut self, field: Field, value: &str) -> Result<()> {
        let mut effective = self.scoped_settings();
        field.apply(&mut effective, value)?;
        let mut settings = self.settings.clone();
        if let Some(id) = self.settings_session {
            let entry = settings.sessions.entry(id).or_default();
            match field {
                Field::MemoryLines => entry.memory_lines = Some(effective.memory_lines),
                Field::PersistentLines => entry.persistent_lines = Some(effective.persistent_lines),
                Field::SessionMiB => entry.session_bytes = Some(effective.session_bytes),
                Field::CommandEntries => entry.command_entries = Some(effective.command_entries),
                _ => anyhow::bail!("This setting is global"),
            }
        } else {
            settings = effective;
        }
        self.save_settings(settings)
    }
    pub(super) fn save_settings(&mut self, mut settings: Settings) -> Result<()> {
        settings.close_preferences = self.close_preferences.clone();
        settings.validate()?;
        #[cfg(windows)]
        if self.host.is_some() {
            return self.maintenance(
                Request::SetSettings(serde_json::to_value(settings)?),
                "Saving settings...",
            );
        }
        self.apply_settings(settings)?;
        self.refresh_settings_page();
        if let Some(page) = &mut self.ui.settings {
            page.status = "Applied to this temporary window".into();
        } else {
            self.ui.overlay = Some(Overlay::Notice("Settings applied to this temporary window. Persistent settings require the background host.".into()));
        }
        Ok(())
    }
    fn apply_settings(&mut self, settings: Settings) -> Result<()> {
        settings.validate()?;
        self.renderer.apply_appearance(&settings)?;
        self.renderer.set_font_size(settings.font_size);
        self.renderer
            .set_layout(settings.line_height_percent, settings.padding);
        if !self.profiles.selected_by_cli
            && let Some(name) = &settings.default_profile
            && self.profiles.profiles.iter().any(|p| &p.name == name)
        {
            self.profiles.default = name.clone();
        }
        for profile in &mut self.profiles.profiles {
            if !self.profiles.selected_by_cli && !profile.wsl {
                profile.directory = settings.default_directory.clone().or_else(|| {
                    self.profile_directories
                        .get(&profile.name)
                        .cloned()
                        .flatten()
                });
            }
        }
        self.close_preferences = settings.close_preferences.clone();
        self.settings = settings;
        self.refresh_settings_page();
        for (id, view) in &mut self.sessions {
            let effective = self.settings.for_session(*id);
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
            if effective.low_memory_mode {
                view.session.history.shrink_to_fit();
            }
        }
        self.resize_if_needed()?;
        Ok(())
    }
    fn maintenance(&mut self, request: Request, message: &str) -> Result<()> {
        #[cfg(windows)]
        if let Some(host) = &self.host {
            anyhow::ensure!(
                self.pending_maintenance.is_none(),
                "Wait for the current settings operation to finish"
            );
            let token = uuid::Uuid::new_v4();
            let proxy = self.proxy.clone();
            let request_kind = matches!(request, Request::Settings | Request::SetSettings(_));
            host.request_async(request, move |result| {
                let _ = proxy.send_event(AppEvent::Maintenance(token, result));
            })?;
            self.pending_maintenance = Some(token);
            if self.ui.settings_active() && request_kind {
                self.ui.settings.as_mut().unwrap().status = message.into();
            } else {
                self.ui.overlay = Some(Overlay::Notice(message.into()));
            }
            return Ok(());
        }
        #[cfg(not(windows))]
        let _ = (request, message);
        self.ui.overlay = Some(Overlay::Notice(
            "This temporary workspace has no persistent host or storage.".into(),
        ));
        Ok(())
    }
    pub(super) fn maintenance_result(
        &mut self,
        token: uuid::Uuid,
        result: Result<Response, String>,
    ) {
        if self.pending_maintenance != Some(token) {
            return;
        }
        self.pending_maintenance = None;
        let chosen_default = self.pending_default_profile.take();
        // Cancellation dismisses the panel; committed changes still apply without stealing input.
        let show = matches!(&self.ui.overlay, Some(Overlay::Notice(_)));
        let result = (|| -> Result<Option<String>> {
            match result.map_err(anyhow::Error::msg)? {
                Response::Settings(value) => {
                    let settings: Settings = serde_json::from_value(value)?;
                    if chosen_default
                        .as_ref()
                        .is_some_and(|name| settings.default_profile.as_ref() == Some(name))
                    {
                        self.profiles.selected_by_cli = false;
                    }
                    self.apply_settings(settings)?;
                    if let Some(page) = &mut self.ui.settings {
                        page.status = "All changes saved".into();
                    } else if show {
                        self.settings_menu();
                    }
                    if matches!(self.ui.overlay, Some(Overlay::Notice(_))) {
                        self.ui.overlay = None;
                    }
                    Ok(None)
                }
                Response::Maintenance(message) => Ok(Some(message)),
                Response::Archives(archives) => {
                    if archives.is_empty() {
                        return Ok(Some("No closed archives. Recently closed sessions remain recoverable from the Recent menu.".into()));
                    }
                    if show {
                        self.ui.menu(
                            archives
                                .into_iter()
                                .map(|a| {
                                    (
                                        format!(
                                            "{} | {:.2} MiB | {}",
                                            a.name,
                                            a.bytes as f64 / 1_048_576.0,
                                            serde_json::to_string(&a.id).unwrap()
                                        ),
                                        Action::ArchiveMenu(a.id),
                                    )
                                })
                                .collect(),
                        );
                    }
                    Ok(None)
                }
                Response::StorageUsage(usage) => Ok(Some(format!(
                    "Stored file bytes (MiB): output {:.2}; archives {:.2}; database {:.2}; other {:.2}; total {:.2}. Linked paths skipped: {}. Cleanup follows configured limits and preserves open-session metadata and visible screens.",
                    usage.sessions_bytes as f64 / 1_048_576.0,
                    usage.archives_bytes as f64 / 1_048_576.0,
                    usage.database_bytes as f64 / 1_048_576.0,
                    usage.other_bytes as f64 / 1_048_576.0,
                    usage.total_bytes as f64 / 1_048_576.0,
                    usage.skipped_links
                ))),
                Response::Diagnostics(info) => Ok(Some(format!(
                    "Host {} | protocol {} | {} sessions ({} live) | {} clients | persistence {}. Data: {}. {}. GPU: {}",
                    info.host,
                    info.protocol,
                    info.sessions,
                    info.live_sessions,
                    info.clients,
                    if info.persistence_failed {
                        "paused"
                    } else {
                        "available"
                    },
                    info.data_dir,
                    info.warning.as_deref().unwrap_or("No host warning."),
                    self.renderer.adapter_info
                ))),
                response => anyhow::bail!("Unexpected settings response: {response:?}"),
            }
        })();
        match result {
            Ok(Some(message)) if show => self.ui.overlay = Some(Overlay::Notice(message)),
            Err(error) => {
                if let Some(page) = &mut self.ui.settings {
                    page.status = "Settings were not saved".into();
                }
                let detail = format!("{error:#}");
                self.ui.overlay = Some(Overlay::Notice(if detail.contains("unknown field") {
                    "An older session host is still running and cannot save these settings. Finish its sessions and exit the host, then run cargo build --bins and cargo run. To keep those sessions running, use a separate --data-dir PATH.".into()
                } else {
                    format!("Settings operation failed: {detail}")
                }));
            }
            _ => {}
        }
        self.renderer.window.request_redraw();
    }
}
