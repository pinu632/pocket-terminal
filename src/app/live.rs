use super::state::Running;
use crate::{
    ui::tabs::{Action, Overlay},
    workspace::TabId,
};
use anyhow::Result;

impl Running {
    pub(super) fn live_action(&mut self, action: Action, overlay: Option<Overlay>) -> Result<bool> {
        match action {
            Action::KeepRunning | Action::RememberClose(true) | Action::RememberClose(false) => {
                if let Some(Overlay::Confirm { tabs, window, .. }) = overlay {
                    #[cfg(windows)]
                    if self.host.is_some() {
                        if let Action::RememberClose(keep) = action {
                            let policy = if keep {
                                pocket_terminal_protocol::ClosePolicy::Keep
                            } else {
                                pocket_terminal_protocol::ClosePolicy::Terminate
                            };
                            if window {
                                self.close_preferences.window = policy;
                            } else if self
                                .workspace
                                .tabs
                                .iter()
                                .any(|t| tabs.contains(&t.id) && t.pinned)
                            {
                                self.close_preferences.pinned_tabs = policy;
                            } else {
                                self.close_preferences.tabs = policy;
                            }
                            self.host.as_ref().unwrap().request(
                                pocket_terminal_protocol::Request::SetClosePreferences(
                                    self.close_preferences.clone(),
                                ),
                            )?;
                            if !keep {
                                return Ok(self.close(tabs, window));
                            }
                        }
                        return Ok(self.keep_running(tabs, window));
                    }
                    self.ui.overlay = Some(Overlay::Notice("Background sessions require the persistent host. Start without --private or --no-persistence.".into()));
                }
            }
            Action::ForceClose => {
                if let Some(Overlay::Confirm { tabs, window, .. }) = overlay {
                    #[cfg(windows)]
                    if let Some(host) = &self.host {
                        for tab in self.workspace.tabs.iter().filter(|t| tabs.contains(&t.id)) {
                            host.request(pocket_terminal_protocol::Request::Terminate {
                                id: tab.session,
                                force: true,
                            })?;
                        }
                    }
                    return Ok(self.close(tabs, window));
                }
            }
            Action::Detached | Action::Recent =>
            {
                #[cfg(windows)]
                if let Some(host) = &self.host {
                    if action == Action::Detached {
                        if let pocket_terminal_protocol::Response::Sessions(sessions) =
                            host.request(pocket_terminal_protocol::Request::List)?
                        {
                            let items: Vec<_> = sessions
                                .into_iter()
                                .filter(|s| s.detached || s.status == "Terminating")
                                .map(|s| {
                                    (
                                        format!(
                                            "{} | {} | {} | {}",
                                            s.title,
                                            s.status,
                                            s.directory.as_deref().unwrap_or("directory unknown"),
                                            serde_json::to_string(&s.id).unwrap()
                                        ),
                                        Action::SessionMenu(s.id),
                                    )
                                })
                                .collect();
                            if items.is_empty() {
                                self.ui.overlay =
                                    Some(Overlay::Notice("No detached sessions.".into()));
                            } else {
                                self.ui.menu(items);
                            }
                        }
                    } else if let pocket_terminal_protocol::Response::Workspace(Some(value)) =
                        host.request(pocket_terminal_protocol::Request::Workspace)?
                    {
                        let image: crate::persistence::SavedWorkspace =
                            serde_json::from_value(value)?;
                        let items: Vec<_> = image
                            .workspace
                            .recently_closed
                            .iter()
                            .rev()
                            .map(|tab| {
                                (
                                    tab.name.clone().unwrap_or_else(|| {
                                        image.sessions[&tab.session].profile.name.clone()
                                    }),
                                    Action::Reattach(tab.session),
                                )
                            })
                            .collect();
                        if items.is_empty() {
                            self.ui.overlay =
                                Some(Overlay::Notice("No recently closed tabs.".into()));
                        } else {
                            self.ui.menu(items);
                        }
                    }
                }
            }
            Action::SessionMenu(id) => {
                self.ui.menu(vec![
                    ("Session details".into(), Action::SessionInfo(id)),
                    ("Reattach session".into(), Action::Reattach(id)),
                    ("Ask shell to exit".into(), Action::StopSession(id, false)),
                    (
                        "Force terminate session".into(),
                        Action::StopSession(id, true),
                    ),
                ]);
            }
            Action::SessionInfo(id) => {
                #[cfg(windows)]
                if let Some(host) = &self.host
                    && let pocket_terminal_protocol::Response::Sessions(sessions) =
                        host.request(pocket_terminal_protocol::Request::List)?
                    && let Some(info) = sessions.iter().find(|s| s.id == id)
                {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs();
                    self.ui.overlay = Some(Overlay::Notice(format!(
                        "{} | {} | {} | PID: {} | started {}s ago | detached {}s ago | activity {}s ago | {} output bytes since host start. Resource consumption is not sampled.",
                        info.title,
                        info.status,
                        info.directory.as_deref().unwrap_or("directory unknown"),
                        info.process_id
                            .map_or_else(|| "unavailable".into(), |pid| pid.to_string()),
                        now.saturating_sub(info.created_at),
                        info.detached_at.map_or(0, |at| now.saturating_sub(at)),
                        now.saturating_sub(info.last_activity_at),
                        info.output_bytes
                    )));
                }
                #[cfg(not(windows))]
                let _ = id;
            }
            Action::StopSession(id, force) => {
                #[cfg(windows)]
                if let Some(host) = &self.host {
                    host.request(pocket_terminal_protocol::Request::Terminate { id, force })?;
                }
                #[cfg(not(windows))]
                let _ = (id, force);
            }
            Action::Reattach(id) => {
                #[cfg(windows)]
                self.reattach(id)?;
                #[cfg(not(windows))]
                let _ = id;
            }
            Action::ClosePreferences => {
                use pocket_terminal_protocol::ClosePolicy::*;
                self.ui.choice_menu(
                    Action::ClosePreferences,
                    vec![
                        (
                            "Window: always ask".into(),
                            Action::SetClosePreference(true, Ask),
                        ),
                        (
                            "Window: preserve live sessions".into(),
                            Action::SetClosePreference(true, Keep),
                        ),
                        (
                            "Window: save and ask shells to exit".into(),
                            Action::SetClosePreference(true, Terminate),
                        ),
                        (
                            "Window: preserve pinned sessions only".into(),
                            Action::SetClosePreference(true, Pinned),
                        ),
                        (
                            "Tabs: always ask (including pinned)".into(),
                            Action::SetClosePreference(false, Ask),
                        ),
                        (
                            "Tabs: keep sessions running".into(),
                            Action::SetClosePreference(false, Keep),
                        ),
                        (
                            "Tabs: ask shells to exit".into(),
                            Action::SetClosePreference(false, Terminate),
                        ),
                    ],
                    0,
                );
                if let Some(crate::ui::tabs::Overlay::Menu(menu)) = &mut self.ui.overlay {
                    menu.mark_current(|action| match action {
                        Action::SetClosePreference(true, policy) => {
                            *policy == self.close_preferences.window
                        }
                        Action::SetClosePreference(false, policy) => {
                            *policy == self.close_preferences.tabs
                        }
                        _ => false,
                    });
                }
            }
            Action::SetClosePreference(window, policy) => {
                if window {
                    self.close_preferences.window = policy;
                } else {
                    self.close_preferences.tabs = policy;
                    self.close_preferences.pinned_tabs = pocket_terminal_protocol::ClosePolicy::Ask;
                }
                #[cfg(windows)]
                if let Some(host) = &self.host {
                    host.request(pocket_terminal_protocol::Request::SetClosePreferences(
                        self.close_preferences.clone(),
                    ))?;
                }
            }
            _ => unreachable!("non-lifecycle action"),
        }
        self.renderer.window.request_redraw();
        Ok(false)
    }
}

#[cfg(windows)]
impl Running {
    pub(super) fn keep_running(&mut self, tabs: Vec<TabId>, window: bool) -> bool {
        let Some(host) = self.host.clone() else {
            return false;
        };
        if window {
            let preserve = self.workspace.tabs.iter().map(|t| t.session).collect();
            return self.close_host_window(preserve);
        }
        if self
            .workspace
            .tabs
            .iter()
            .filter(|t| tabs.contains(&t.id))
            .any(|t| self.sessions[&t.session].session.profile.private)
        {
            self.ui.overlay = Some(Overlay::Notice("Private tabs cannot run detached. Close them to terminate their processes, or cancel.".into()));
            return false;
        }
        for tab in self.workspace.tabs.iter().filter(|t| tabs.contains(&t.id)) {
            if let Err(error) = host.request(pocket_terminal_protocol::Request::Detach(tab.session))
            {
                self.ui.overlay = Some(Overlay::Notice(error.to_string()));
                return false;
            }
            if !self
                .workspace
                .named
                .iter()
                .flat_map(|w| &w.tabs)
                .any(|t| t.session == tab.session)
            {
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
        if self.workspace.tabs.is_empty() {
            return self.close_host_window(Vec::new());
        }
        if let Err(error) = self.save_workspace(true) {
            self.ui.overlay = Some(Overlay::Notice(error.to_string()));
        }
        self.activated();
        false
    }
    fn reattach(&mut self, id: crate::session::SessionId) -> Result<()> {
        let host = self
            .host
            .clone()
            .ok_or_else(|| anyhow::anyhow!("Live host unavailable"))?;
        let image = match host.request(pocket_terminal_protocol::Request::Workspace)? {
            pocket_terminal_protocol::Response::Workspace(Some(value)) => {
                serde_json::from_value::<crate::persistence::SavedWorkspace>(value)?
            }
            _ => anyhow::bail!("Session workspace is unavailable"),
        };
        let tab = image
            .workspace
            .detached
            .iter()
            .chain(&image.workspace.recently_closed)
            .find(|t| t.session == id)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("Session is no longer available"))?;
        let profile = image
            .sessions
            .get(&id)
            .ok_or_else(|| anyhow::anyhow!("Session profile unavailable"))?
            .profile
            .clone();
        host.request(pocket_terminal_protocol::Request::Attach(id))?;
        let view = Self::create_view(
            id,
            profile,
            self.renderer.terminal_size(),
            &self.proxy,
            false,
            Some(&host),
        )?;
        self.sessions.insert(id, view);
        self.workspace.tabs.push(tab.clone());
        self.workspace.active = tab.id;
        self.workspace.tabs.sort_by_key(|t| !t.pinned);
        self.save_workspace(true)?;
        self.activated();
        Ok(())
    }
}
