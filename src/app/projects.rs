use super::{events::AppEvent, state::Running};
use crate::{
    session::{SessionId, Status},
    ui::{
        dialog::{Dialog, DialogAction as D, Entry, Field, Kind},
        tabs::{Action, EditKind, Overlay},
    },
    workspace::{
        discovery::{self, Directory, Discovery, DiscoveryOptions},
        launch::LaunchRequest,
    },
};
use anyhow::{Context, Result, ensure};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Default)]
pub(super) struct ProjectState {
    parent: PathBuf,
    options: DiscoveryOptions,
    directories: Vec<Directory>,
    job: Option<(uuid::Uuid, Arc<AtomicBool>)>,
    suspended: Option<Dialog>,
    profile: Option<String>,
    broadcast: Option<(uuid::Uuid, Arc<AtomicBool>)>,
    opening: Option<Opening>,
}
struct Opening {
    pending: std::collections::VecDeque<Directory>,
    opened: Vec<crate::workspace::Tab>,
    profile: crate::session::Profile,
    save: Option<String>,
    next: std::time::Instant,
    total: usize,
}
fn path_key(path: &str) -> String {
    path.trim_start_matches(r"\\?\")
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

impl Running {
    pub(super) fn dismiss_project_overlay(&mut self) {
        if let Some(dialog) = self.projects.suspended.take() {
            self.ui.overlay = Some(Overlay::Dialog(dialog));
        } else {
            self.cancel_discovery();
        }
    }
    pub(super) fn cancel_discovery(&mut self) {
        if let Some((_, cancel)) = self.projects.job.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.projects.suspended = None;
        self.projects.opening = None;
        if let Some((_, cancel)) = self.projects.broadcast.take() {
            cancel.store(true, Ordering::Relaxed);
        }
    }
    pub(super) fn launch_request(&mut self, launch: LaunchRequest) {
        self.renderer.window.set_minimized(false);
        self.renderer.window.focus_window();
        let Some(directory) = launch.directory else {
            return;
        };
        if launch.children {
            self.projects.parent = directory;
            self.projects.options = launch.discovery;
            let defaults = DiscoveryOptions::default();
            if self.projects.options.excluded == defaults.excluded {
                self.projects.options.excluded = self.settings.discovery.excluded.clone();
            }
            self.projects.profile = launch.profile;
            self.discover_children();
        } else {
            let result = (|| -> Result<()> {
                let mut profile = if let Some(name) = launch.profile {
                    self.profiles
                        .profiles
                        .iter()
                        .find(|p| p.name == name)
                        .context("Shell profile not available in this window")?
                        .clone()
                } else {
                    self.profiles.selected()
                };
                profile.directory = Some(directory.to_string_lossy().into_owned());
                self.add(profile)
            })();
            if let Err(e) = result {
                self.ui.overlay = Some(Overlay::Notice(format!("Could not open directory: {e:#}")));
            }
        }
        self.renderer.window.request_redraw();
    }
    fn discover_children(&mut self) {
        self.cancel_discovery();
        let id = uuid::Uuid::new_v4();
        let cancel = Arc::new(AtomicBool::new(false));
        self.projects.job = Some((id, cancel.clone()));
        let parent = self.projects.parent.clone();
        let options = self.projects.options.clone();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let result =
                discovery::discover(&parent, &options, &cancel).map_err(|e| format!("{e:#}"));
            let _ = proxy.send_event(AppEvent::Discovery(id, result));
        });
        self.ui.overlay = Some(Overlay::Notice(
            "Discovering directories in the background. Press Escape to cancel.".into(),
        ));
        self.renderer.window.request_redraw();
    }
    pub(super) fn discovery_result(&mut self, id: uuid::Uuid, result: Result<Discovery, String>) {
        if self.projects.job.as_ref().map(|j| j.0) != Some(id) {
            return;
        }
        self.projects.job = None;
        match result {
            Err(e) => {
                self.ui.overlay = Some(Overlay::Notice(format!("Directory discovery failed: {e}")))
            }
            Ok(result) => {
                let parent = &self.projects.parent;
                let mut dialog = Dialog::new(
                    Kind::Children,
                    format!(
                        "Open children of {}",
                        parent
                            .file_name()
                            .unwrap_or(parent.as_os_str())
                            .to_string_lossy()
                    ),
                    parent.display().to_string(),
                );
                dialog.fields = vec![
                    Field {
                        label: "Search directories and project types".into(),
                        value: String::new(),
                    },
                    Field {
                        label: "Workspace name".into(),
                        value: parent
                            .file_name()
                            .unwrap_or(parent.as_os_str())
                            .to_string_lossy()
                            .into_owned(),
                    },
                ];
                dialog.profiles = self
                    .profiles
                    .profiles
                    .iter()
                    .map(|p| p.name.clone())
                    .collect();
                dialog.profile = dialog
                    .profiles
                    .iter()
                    .position(|name| Some(name) == self.projects.profile.as_ref())
                    .unwrap_or_else(|| {
                        dialog
                            .profiles
                            .iter()
                            .position(|name| name == &self.profiles.default)
                            .unwrap_or(0)
                    });
                dialog.depth = self.projects.options.depth;
                dialog.warning = if result.warnings.is_empty() {
                    "Select directories to open. Existing matching tabs are reused.".into()
                } else {
                    format!(
                        "{} directories could not be read. Check folder permissions.",
                        result.warnings.len()
                    )
                };
                dialog.entries = result
                    .directories
                    .iter()
                    .map(|d| Entry {
                        title: if d.projects.is_empty() {
                            d.name.clone()
                        } else {
                            format!("{}  |  {}", d.name, d.projects.join(", "))
                        },
                        detail: d
                            .path
                            .display()
                            .to_string()
                            .trim_start_matches(r"\\?\")
                            .to_owned(),
                        selected: false,
                        project: !d.projects.is_empty(),
                        project_icon: crate::ui::icons::ProjectIcon::for_types(&d.projects),
                        session: None,
                    })
                    .collect();
                self.projects.directories = result.directories;
                self.ui.overlay = Some(Overlay::Dialog(dialog));
            }
        }
        self.renderer.window.request_redraw();
    }
    fn broadcast_dialog(&mut self, command: String) {
        let mut dialog = Dialog::new(
            Kind::Broadcast,
            "Broadcast command".into(),
            "Only checked tabs receive the command. Review paths before confirming.".into(),
        );
        dialog.fields.push(Field {
            label: "Command (preview required)".into(),
            value: command,
        });
        dialog.entries = self
            .workspace
            .tabs
            .iter()
            .map(|tab| {
                let session = &self.sessions[&tab.session].session;
                Entry {
                    title: tab.name.clone().unwrap_or_else(|| session.title.clone()),
                    detail: session
                        .directory
                        .clone()
                        .or_else(|| session.profile.directory.clone())
                        .unwrap_or_else(|| "Directory unknown".into()),
                    selected: false,
                    project: false,
                    project_icon: None,
                    session: Some(tab.session),
                }
            })
            .collect();
        self.ui.overlay = Some(Overlay::Dialog(dialog));
    }
    pub(super) fn project_action(
        &mut self,
        action: Action,
        overlay: Option<Overlay>,
    ) -> Result<()> {
        match action {
            Action::Children => {
                self.projects.options = self.settings.discovery.clone();
                self.projects.parent = self
                    .active()
                    .session
                    .directory
                    .clone()
                    .or_else(|| self.active().session.profile.directory.clone())
                    .map(PathBuf::from)
                    .unwrap_or(std::env::current_dir()?);
                self.discover_children();
            }
            Action::Workspaces => {
                let mut named: Vec<_> = self.workspace.named.iter().collect();
                named.sort_by_key(|w| {
                    (
                        !w.favorite,
                        std::cmp::Reverse(w.last_opened),
                        w.name.to_lowercase(),
                    )
                });
                let mut items = vec![("Save current tabs as workspace".into(), Action::SaveNamed)];
                items.extend(named.iter().map(|w| {
                    (
                        format!(
                            "{}{}{}  |  {} tabs",
                            if w.favorite { "[Favorite] " } else { "" },
                            w.name,
                            if self.workspace.current == Some(w.id) {
                                " (current)"
                            } else {
                                ""
                            },
                            w.tabs.len()
                        ),
                        Action::NamedMenu(w.id),
                    )
                }));
                self.ui.menu(items);
            }
            Action::SaveNamed => self.edit_project(EditKind::SaveNamed, String::new()),
            Action::NamedMenu(id) => {
                let w = self
                    .workspace
                    .named
                    .iter()
                    .find(|w| w.id == id)
                    .context("Workspace no longer exists")?;
                self.ui.menu(vec![
                    (format!("Switch to {}", w.name), Action::Named(id)),
                    ("Rename".into(), Action::RenameNamed(id)),
                    ("Duplicate".into(), Action::DuplicateNamed(id)),
                    (
                        if w.favorite {
                            "Remove from favorites"
                        } else {
                            "Add to favorites"
                        }
                        .into(),
                        Action::FavoriteNamed(id),
                    ),
                    ("Configure startup command".into(), Action::StartupNamed(id)),
                    ("Preview startup command".into(), Action::RunStartup(id)),
                    ("Delete workspace".into(), Action::DeleteNamed(id, false)),
                ]);
            }
            Action::Named(id) => {
                // Keep every ViewSession alive. Switching only changes the tab layout.
                self.workspace.switch_named(id)?;
                #[cfg(windows)]
                if let Some(host) = &self.host {
                    for tab in &self.workspace.tabs {
                        host.request(pocket_terminal_protocol::Request::Attach(tab.session))?;
                    }
                }
                self.activated();
                self.save_workspace(true)?;
            }
            Action::RenameNamed(id) => {
                let name = self
                    .workspace
                    .named
                    .iter()
                    .find(|w| w.id == id)
                    .context("Workspace no longer exists")?
                    .name
                    .clone();
                self.edit_project(EditKind::RenameNamed(id), name);
            }
            Action::DuplicateNamed(id) => {
                self.workspace.sync_current();
                let mut w = self
                    .workspace
                    .named
                    .iter()
                    .find(|w| w.id == id)
                    .context("Workspace no longer exists")?
                    .clone();
                w.id = uuid::Uuid::new_v4();
                let base: String = w.name.chars().take(118).collect();
                let mut n = 2;
                while self
                    .workspace
                    .named
                    .iter()
                    .any(|other| other.name.eq_ignore_ascii_case(&w.name))
                {
                    w.name = format!("{base} ({n})");
                    n += 1;
                }
                let id = w.id;
                self.workspace.named.push(w);
                self.save_workspace(true)?;
                self.project_action(Action::RenameNamed(id), None)?;
            }
            Action::DeleteNamed(id, false) => self.ui.menu(vec![
                (
                    "Delete saved workspace (sessions keep running)".into(),
                    Action::DeleteNamed(id, true),
                ),
                ("Cancel".into(), Action::Cancel),
            ]),
            Action::DeleteNamed(id, true) => {
                let removed = self
                    .workspace
                    .named
                    .iter()
                    .find(|w| w.id == id)
                    .map(|w| w.tabs.clone())
                    .unwrap_or_default();
                self.workspace.delete_named(id);
                for tab in removed {
                    if !self
                        .workspace
                        .tabs
                        .iter()
                        .chain(self.workspace.named.iter().flat_map(|w| &w.tabs))
                        .chain(&self.workspace.detached)
                        .any(|t| t.session == tab.session)
                    {
                        self.workspace.detached.push(tab);
                    }
                }
                self.save_workspace(true)?;
            }
            Action::FavoriteNamed(id) => {
                let w = self
                    .workspace
                    .named
                    .iter_mut()
                    .find(|w| w.id == id)
                    .context("Workspace no longer exists")?;
                w.favorite = !w.favorite;
                self.save_workspace(true)?;
            }
            Action::StartupNamed(id) => {
                let command = self
                    .workspace
                    .named
                    .iter()
                    .find(|w| w.id == id)
                    .context("Workspace no longer exists")?
                    .startup_command
                    .clone()
                    .unwrap_or_default();
                self.edit_project(EditKind::StartupNamed(id), command);
            }
            Action::RunStartup(id) => {
                let command = self
                    .workspace
                    .named
                    .iter()
                    .find(|w| w.id == id)
                    .and_then(|w| w.startup_command.clone())
                    .context("Configure a startup command first")?;
                self.workspace.switch_named(id)?;
                #[cfg(windows)]
                if let Some(host) = &self.host {
                    for tab in &self.workspace.tabs {
                        host.request(pocket_terminal_protocol::Request::Attach(tab.session))?;
                    }
                }
                self.activated();
                self.broadcast_dialog(command);
            }
            Action::Broadcast => self.broadcast_dialog(String::new()),
            Action::Dialog(action) => {
                let dialog = if matches!(action, D::SetProfile(_)) {
                    self.projects.suspended.take()
                } else if let Some(Overlay::Dialog(dialog)) = overlay {
                    Some(dialog)
                } else {
                    None
                };
                let Some(mut dialog) = dialog else {
                    return Ok(());
                };
                match action {
                    D::Edit(index) => dialog.focus_field(index),
                    D::Toggle(index) if !dialog.preview && !dialog.running => {
                        if let Some(e) = dialog.entries.get_mut(index) {
                            e.selected = !e.selected;
                        }
                        dialog.large_confirmed = false;
                    }
                    D::All(selected) if !dialog.preview && !dialog.running => {
                        for index in dialog.filtered() {
                            dialog.entries[index].selected = selected;
                        }
                        dialog.large_confirmed = false;
                    }
                    D::Projects => dialog.projects_only = !dialog.projects_only,
                    D::Profile => {
                        let items = dialog
                            .profiles
                            .iter()
                            .enumerate()
                            .map(|(i, name)| (name.clone(), Action::Dialog(D::SetProfile(i))))
                            .collect();
                        self.projects.suspended = Some(dialog);
                        self.ui.menu(items);
                        return Ok(());
                    }
                    D::SetProfile(index) => {
                        dialog.profile = index.min(dialog.profiles.len().saturating_sub(1));
                        self.projects.profile = dialog.profiles.get(dialog.profile).cloned();
                    }
                    D::Save => dialog.save = !dialog.save,
                    D::Depth | D::Exclusions => {
                        let (kind, value) = if action == D::Depth {
                            (
                                EditKind::DiscoveryDepth,
                                self.projects.options.depth.to_string(),
                            )
                        } else {
                            (
                                EditKind::DiscoveryExclusions,
                                self.projects.options.excluded.join(", "),
                            )
                        };
                        self.projects.suspended = Some(dialog);
                        self.edit_project(kind, value);
                        return Ok(());
                    }
                    D::Open => {
                        ensure!(dialog.selected() > 0, "Select at least one directory");
                        if dialog.selected() > 10 && !dialog.large_confirmed {
                            dialog.warning = format!(
                                "Opening {} tabs can use substantial resources. Click Open again to confirm.",
                                dialog.selected()
                            );
                            dialog.large_confirmed = true;
                        } else {
                            if dialog.save {
                                let name = dialog.fields[1].value.trim();
                                ensure!(
                                    !name.is_empty() && name.chars().count() <= 128,
                                    "Enter a workspace name of 1 to 128 characters"
                                );
                                ensure!(
                                    !self
                                        .workspace
                                        .named
                                        .iter()
                                        .any(|w| w.name.eq_ignore_ascii_case(name)),
                                    "Workspace name already exists"
                                );
                            }
                            if dialog.save {
                                self.workspace.sync_current();
                                self.workspace.current = None;
                            }
                            let pending: std::collections::VecDeque<_> = dialog
                                .entries
                                .iter()
                                .enumerate()
                                .filter(|(_, e)| e.selected)
                                .map(|(i, _)| self.projects.directories[i].clone())
                                .collect();
                            self.projects.opening = Some(Opening {
                                total: pending.len(),
                                pending,
                                opened: Vec::new(),
                                profile: self.profiles.profiles[dialog.profile].clone(),
                                save: dialog.save.then(|| dialog.fields[1].value.clone()),
                                next: std::time::Instant::now(),
                            });
                            self.ui.overlay=Some(Overlay::Notice("Opening selected directories. Press Escape to cancel pending tabs.".into()));
                            self.redraw_at = Some(std::time::Instant::now());
                            return Ok(());
                        }
                    }
                    D::Preview => {
                        ensure!(dialog.selected() > 0, "Select target tabs");
                        ensure!(
                            dialog
                                .fields
                                .first()
                                .is_some_and(|f| !f.value.trim().is_empty()),
                            "Enter a command"
                        );
                        dialog.preview = true;
                        dialog.reset_focus();
                        dialog.warning="Review the exact command and checked working directories. Confirm & send executes it.".into();
                    }
                    D::Execute if dialog.preview && !dialog.running => {
                        let command = dialog.fields[0].value.clone();
                        ensure!(
                            !command.contains(['\r', '\n', '\0']),
                            "Use a single command line"
                        );
                        let mut targets = Vec::new();
                        for entry in dialog.entries.iter_mut().filter(|e| e.selected) {
                            let id = entry.session.context("Invalid broadcast target")?;
                            let visible = self.workspace.tabs.iter().any(|t| t.session == id);
                            let valid = self.sessions.get(&id).is_some_and(|v| {
                                matches!(v.session.status, Status::Running)
                                    && v.session
                                        .directory
                                        .as_ref()
                                        .or(v.session.profile.directory.as_ref())
                                        .map_or("Directory unknown", String::as_str)
                                        == entry.detail
                            });
                            if visible && valid {
                                #[cfg(windows)]
                                let hosted = self.sessions[&id].session.remote.is_some();
                                #[cfg(not(windows))]
                                let hosted = false;
                                if hosted {
                                    targets.push((id, entry.detail.clone()));
                                } else {
                                    self.sessions[&id]
                                        .session
                                        .write(format!("{command}\r").into_bytes());
                                    entry.title.push_str(" | Queued to local shell");
                                }
                            } else {
                                entry
                                    .title
                                    .push_str(" | Skipped: session or directory changed");
                            }
                        }
                        let job = uuid::Uuid::new_v4();
                        let cancel = Arc::new(AtomicBool::new(false));
                        self.projects.broadcast = Some((job, cancel.clone()));
                        #[cfg(windows)]
                        if let Some(host) = self.host.clone() {
                            let proxy = self.proxy.clone();
                            std::thread::spawn(move || {
                                for (id, directory) in targets {
                                    let status = if cancel.load(Ordering::Relaxed) {
                                        "Cancelled before send".to_owned()
                                    } else {
                                        match host.request(
                                            pocket_terminal_protocol::Request::BroadcastInput {
                                                id,
                                                directory,
                                                bytes: format!("{command}\r").into_bytes(),
                                            },
                                        ) {
                                            Ok(_) => {
                                                "Sent to shell (completion reported in terminal)"
                                                    .into()
                                            }
                                            Err(e) => format!("Failed: {e:#}"),
                                        }
                                    };
                                    let _ = proxy.send_event(AppEvent::Broadcast(job, id, status));
                                }
                            });
                        }
                        dialog.running = true;
                        dialog.warning="Commands are sent only to checked, unchanged sessions. Cancel pending does not undo sent commands.".into();
                    }
                    D::Stop => {
                        if let Some((_, cancel)) = &self.projects.broadcast {
                            cancel.store(true, Ordering::Relaxed);
                        }
                        dialog.warning="Pending sends cancelled. Already sent commands continue; use Ctrl+C in their tabs to interrupt.".into();
                    }
                    _ => {}
                }
                self.ui.overlay = Some(Overlay::Dialog(dialog));
            }
            _ => {}
        }
        Ok(())
    }
    /// Pace shell creation between event-loop turns so input, painting and
    /// cancellation remain available even for large directory selections.
    pub(super) fn advance_opening(&mut self) {
        let Some(mut batch) = self.projects.opening.take() else {
            return;
        };
        if std::time::Instant::now() < batch.next {
            self.redraw_at = Some(self.redraw_at.map_or(batch.next, |at| at.min(batch.next)));
            self.projects.opening = Some(batch);
            return;
        }
        let result = (|| -> Result<()> {
            if let Some(directory) = batch.pending.pop_front() {
                let path = directory.path.to_string_lossy().into_owned();
                let existing = self
                    .workspace
                    .tabs
                    .iter()
                    .find(|t| {
                        let s = &self.sessions[&t.session].session;
                        s.profile.name == batch.profile.name
                            && s.directory
                                .as_ref()
                                .or(s.profile.directory.as_ref())
                                .is_some_and(|d| path_key(d) == path_key(&path))
                            && matches!(s.status, Status::Running | Status::Starting)
                    })
                    .map(|t| t.id);
                if let Some(id) = existing {
                    self.workspace.active = id;
                } else {
                    let mut profile = batch.profile.clone();
                    profile.directory = Some(path);
                    self.add(profile)?;
                    let active = self.workspace.active;
                    self.workspace
                        .tabs
                        .iter_mut()
                        .find(|t| t.id == active)
                        .unwrap()
                        .name = Some(directory.name);
                }
                batch.opened.push(self.workspace.active().clone());
            }
            if batch.pending.is_empty() {
                if let Some(name) = &batch.save {
                    self.workspace.tabs = batch.opened.clone();
                    self.workspace.save_named(name)?;
                }
                self.save_workspace(true)?;
                self.activated();
            }
            Ok(())
        })();
        match result {
            Err(e) => {
                self.ui.overlay = Some(Overlay::Notice(format!(
                    "Some directories could not be opened: {e:#}. Already opened tabs remain available."
                )))
            }
            Ok(()) if batch.pending.is_empty() => self.ui.overlay = None,
            Ok(()) => {
                self.ui.overlay = Some(Overlay::Notice(format!(
                    "Opened {} of {} directories. Escape cancels pending tabs.",
                    batch.opened.len(),
                    batch.total
                )));
                batch.next = std::time::Instant::now() + std::time::Duration::from_millis(20);
                self.redraw_at = Some(batch.next);
                self.projects.opening = Some(batch);
            }
        }
        self.renderer.window.request_redraw();
    }
    pub(super) fn broadcast_status(&mut self, job: uuid::Uuid, id: SessionId, status: String) {
        if self.projects.broadcast.as_ref().map(|j| j.0) != Some(job) {
            return;
        }
        if let Some(Overlay::Dialog(dialog)) = &mut self.ui.overlay
            && let Some(e) = dialog.entries.iter_mut().find(|e| e.session == Some(id))
        {
            e.title = format!("{} | {status}", e.title);
        }
        self.renderer.window.request_redraw();
    }
    fn save_discovery_options(&mut self) -> Result<()> {
        let mut settings = self.settings.clone();
        settings.discovery = self.projects.options.clone();
        #[cfg(windows)]
        if let Some(host) = &self.host {
            host.request(pocket_terminal_protocol::Request::SetSettings(
                serde_json::to_value(&settings)?,
            ))?;
        }
        if let Some(storage) = &mut self.storage {
            storage.update_settings(settings.clone())?;
        }
        self.settings = settings;
        Ok(())
    }
    fn edit_project(&mut self, kind: EditKind, value: String) {
        self.ui.overlay = Some(Overlay::Edit {
            kind,
            value,
            selected: true,
        });
    }
    pub(super) fn project_edit(&mut self, kind: EditKind, value: &str) -> Result<()> {
        match kind {
            EditKind::SaveNamed => {
                self.workspace.save_named(value)?;
            }
            EditKind::RenameNamed(id) => self.workspace.rename_named(id, value)?,
            EditKind::StartupNamed(id) => {
                self.workspace
                    .named
                    .iter_mut()
                    .find(|w| w.id == id)
                    .context("Workspace no longer exists")?
                    .startup_command = if value.is_empty() {
                    None
                } else {
                    Some(value.into())
                };
            }
            EditKind::DiscoveryDepth => {
                let depth = value
                    .parse::<usize>()
                    .context("Enter a depth between 1 and 32")?;
                ensure!((1..=32).contains(&depth), "Depth must be between 1 and 32");
                self.projects.options.depth = depth;
                self.save_discovery_options()?;
                self.discover_children();
                return Ok(());
            }
            EditKind::DiscoveryExclusions => {
                self.projects.options.excluded = value
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect();
                self.save_discovery_options()?;
                self.discover_children();
                return Ok(());
            }
            _ => {}
        }
        self.save_workspace(true)
    }
}
