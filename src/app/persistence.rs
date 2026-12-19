use super::{events::AppEvent, state::Running};
use crate::{
    persistence::{Record, SavedSession, SavedWorkspace, StorageEvent},
    ui::tabs::Overlay,
};
use anyhow::Result;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct SaveFailures {
    last_error: Option<String>,
}

impl SaveFailures {
    fn report(&mut self, result: Result<()>, force: bool) -> Result<()> {
        match result {
            Ok(()) => {
                self.last_error = None;
                Ok(())
            }
            Err(error) => {
                let message = format!("{error:#}");
                let repeated = self.last_error.as_ref() == Some(&message);
                self.last_error = Some(message);
                if repeated && !force {
                    Ok(())
                } else {
                    Err(error)
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::SaveFailures;

    fn paused() -> anyhow::Result<()> {
        Err(anyhow::anyhow!(
            "Persistence is paused after a storage failure"
        ))
    }

    #[test]
    fn background_save_failure_does_not_reopen_dismissed_notice() {
        let mut failures = SaveFailures::default();
        assert!(failures.report(paused(), false).is_err());
        // The UI dismisses the first error. Subsequent idle-loop retries must
        // still attempt saving, but must not return another error to display.
        for _ in 0..10 {
            assert!(failures.report(paused(), false).is_ok());
        }
        assert!(failures.report(paused(), true).is_err());
        assert!(failures.report(paused(), false).is_ok());
        assert!(
            failures
                .report(Err(anyhow::anyhow!("Host disconnected")), false)
                .is_err()
        );
        assert!(failures.report(Ok(()), false).is_ok());
        assert!(failures.report(paused(), false).is_err());
    }
}

impl Running {
    pub fn save_workspace(&mut self, force: bool) -> Result<()> {
        let active = match &self.ui.overlay {
            Some(Overlay::Dialog(d)) if matches!(d.kind, crate::ui::dialog::Kind::Curl) => Some(d),
            _ => None,
        };
        match self.api_client.save(active, force) {
            Ok(deadline) => {
                if let Some(deadline) = deadline {
                    self.redraw_at = Some(self.redraw_at.map_or(deadline, |at| at.min(deadline)));
                }
            }
            Err(error) => {
                self.api_client.error = Some(error.to_string());
                if let Some(Overlay::Dialog(dialog)) = &mut self.ui.overlay
                    && matches!(dialog.kind, crate::ui::dialog::Kind::Curl)
                {
                    dialog.warning = error.to_string();
                }
                if force {
                    return Err(error);
                }
            }
        }
        self.workspace.sync_current();
        #[cfg(windows)]
        if self.host.is_some() {
            return self.save_host_workspace(force);
        }
        let Some(storage) = &self.storage else {
            return Ok(());
        };
        if storage.is_failed() && !force {
            return Ok(());
        }
        if !force
            && self.metadata_at.elapsed()
                < Duration::from_millis(storage.settings.metadata_debounce_ms)
        {
            return Ok(());
        }
        self.metadata_at = Instant::now();
        let sessions: HashMap<_, _> = self
            .sessions
            .iter()
            .map(|(id, view)| {
                (
                    *id,
                    SavedSession {
                        profile: view.session.profile.clone(),
                        directory: view.session.directory.clone(),
                        fallback_from: view.session.fallback_from.clone(),
                        scroll: view.session.terminal.term.grid().display_offset(),
                    },
                )
            })
            .collect();
        let window = &self.renderer.window;
        if !window.is_maximized() && !window.is_minimized().unwrap_or(false) {
            let size = window.inner_size();
            let position = window.outer_position().unwrap_or_default();
            if size.width > 0 && size.height > 0 {
                self.saved_window = Some(crate::persistence::WindowState {
                    width: size.width,
                    height: size.height,
                    x: position.x,
                    y: position.y,
                    maximized: false,
                });
            }
        }
        if let Some(saved) = &mut self.saved_window {
            saved.maximized = window.is_maximized();
        }
        let mut image = SavedWorkspace {
            workspace: self.workspace.clone(),
            sessions,
            window: self.saved_window.clone(),
        };
        image.exclude_private();
        let bytes = serde_json::to_vec(&serde_json::to_value(&image)?)?;
        if force || bytes != self.saved_metadata {
            let result = storage.save(image);
            if result.is_ok() {
                self.saved_metadata = bytes;
            }
            self.save_failures.report(result, force)?;
        }
        Ok(())
    }
    pub fn save_and_close(&mut self) -> bool {
        #[cfg(windows)]
        if self.host.is_some() {
            return self.close_host_window(Vec::new());
        }
        if self.storage.is_none() {
            return true;
        }
        if self.closing {
            return false;
        }
        let result = (|| -> Result<()> {
            self.save_workspace(true)?;
            let proxy = self.proxy.clone();
            self.storage.as_ref().unwrap().finish_async(move |event| {
                let _ = proxy.send_event(AppEvent::Storage(event));
            })?;
            Ok(())
        })();
        match result {
            Ok(()) => self.closing = true,
            Err(error) => {
                self.ensure_error_view();
                self.ui.overlay = Some(Overlay::Notice(format!(
                    "Could not finish saving: {error:#}. Keep this window open to retain unsaved output."
                )));
                self.renderer.window.request_redraw();
            }
        }
        false
    }
    pub fn storage_event(&mut self, event: StorageEvent) -> bool {
        match event {
            StorageEvent::Finished(Ok(())) => return true,
            StorageEvent::Finished(Err(error)) => {
                self.closing = false;
                self.ensure_error_view();
                self.ui.overlay = Some(Overlay::Notice(format!(
                    "Could not save workspace: {error}"
                )));
            }
            StorageEvent::Error(error) => self.ui.overlay = Some(Overlay::Notice(error)),
            StorageEvent::Restored(id, result) => {
                let Some(view) = self.sessions.get_mut(&id) else {
                    return false;
                };
                let size = self.renderer.terminal_size();
                let result = (|| -> Result<()> {
                    let recovery = result.map_err(anyhow::Error::msg)?;
                    let scroll = view.session.restore_scroll;
                    let storage = self.storage.as_ref().unwrap();
                    let separator = view.session.restore(
                        recovery,
                        size,
                        scroll,
                        storage.settings.for_session(id).memory_lines,
                    )?;
                    storage.record(id, Record::FreshShell, view.session.profile.private)?;
                    storage.record(id, Record::Resize(size), view.session.profile.private)?;
                    storage.record(id, Record::Output(separator), view.session.profile.private)?;
                    view.scroll.reset(
                        view.session.terminal.term.grid().display_offset(),
                        Instant::now(),
                    );
                    Ok(())
                })();
                if let Err(error) = result {
                    view.session.status =
                        crate::session::Status::Failed(format!("Recovery: {error:#}"));
                    self.ui.overlay = Some(Overlay::Notice(format!(
                        "Session recovery failed: {error:#}. Existing recovery files are retained."
                    )));
                }
            }
        }
        self.renderer.window.request_redraw();
        false
    }
    fn ensure_error_view(&mut self) {
        if self.workspace.tabs.is_empty() {
            let mut profile = self.profiles.selected();
            profile.private = true;
            let _ = self.add(profile);
            if !self.workspace.tabs.is_empty() {
                self.activated();
            }
        }
    }
}

#[cfg(windows)]
impl Running {
    pub fn save_host_workspace(&mut self, force: bool) -> Result<()> {
        // Do not wait on the same transport behind an asynchronous maintenance job.
        if self.pending_maintenance.is_some() || (!force && self.pending_workspace_save.is_some()) {
            return Ok(());
        }
        if !force
            && self.metadata_at.elapsed()
                < Duration::from_millis(self.settings.metadata_debounce_ms)
        {
            return Ok(());
        }
        self.metadata_at = Instant::now();
        let window = &self.renderer.window;
        if !window.is_maximized() && !window.is_minimized().unwrap_or(false) {
            let size = window.inner_size();
            let position = window.outer_position().unwrap_or_default();
            self.saved_window = Some(crate::persistence::WindowState {
                width: size.width,
                height: size.height,
                x: position.x,
                y: position.y,
                maximized: false,
            });
        }
        if let Some(saved) = &mut self.saved_window {
            saved.maximized = window.is_maximized();
        }
        let sessions = self
            .sessions
            .iter()
            .map(|(id, view)| {
                (
                    *id,
                    SavedSession {
                        profile: view.session.profile.clone(),
                        directory: view.session.directory.clone(),
                        fallback_from: view.session.fallback_from.clone(),
                        scroll: view.session.terminal.term.grid().display_offset(),
                    },
                )
            })
            .collect();
        let mut image = SavedWorkspace {
            workspace: self.workspace.clone(),
            sessions,
            window: self.saved_window.clone(),
        };
        image.exclude_private();
        let bytes = serde_json::to_vec(&image)?;
        if force || bytes != self.saved_metadata {
            let request =
                pocket_terminal_protocol::Request::SaveWorkspace(serde_json::to_value(image)?);
            if !force {
                let token = uuid::Uuid::new_v4();
                let proxy = self.proxy.clone();
                let result = self
                    .host
                    .as_ref()
                    .unwrap()
                    .request_async(request, move |result| {
                        let _ = proxy.send_event(AppEvent::WorkspaceSaved(
                            token,
                            bytes,
                            result.map(|_| ()),
                        ));
                    });
                if result.is_ok() {
                    self.pending_workspace_save = Some(token);
                    return Ok(());
                }
                return self.save_failures.report(result, false);
            }
            // The transport orders this explicit save after any background save.
            // Ignore the older completion when it reaches the event loop later.
            self.pending_workspace_save = None;
            let result = self.host.as_ref().unwrap().request(request).map(|_| ());
            if result.is_ok() {
                self.saved_metadata = bytes;
            }
            // A failed background retry must not reopen a dismissed notice.
            // Only an actual successful save resets the failure, not a debounce skip.
            self.save_failures.report(result, force)?;
        }
        Ok(())
    }
    pub(super) fn workspace_saved(
        &mut self,
        token: uuid::Uuid,
        bytes: Vec<u8>,
        result: Result<(), String>,
    ) {
        if self.pending_workspace_save != Some(token) {
            return;
        }
        self.pending_workspace_save = None;
        if result.is_ok() {
            self.saved_metadata = bytes;
        }
        if let Err(error) = self
            .save_failures
            .report(result.map_err(anyhow::Error::msg), false)
        {
            if self.ui.api_docked()
                && let Some(Overlay::Dialog(dialog)) = self.ui.overlay.take()
            {
                self.api_client.park(Box::new(dialog));
            }
            self.ui.overlay = Some(Overlay::Notice(format!("Persistence paused: {error:#}")));
            self.renderer.window.request_redraw();
        }
    }
    pub fn close_host_window(&mut self, mut preserve: Vec<crate::session::SessionId>) -> bool {
        preserve.extend(
            self.sessions
                .keys()
                .filter(|id| !self.workspace.tabs.iter().any(|t| t.session == **id))
                .copied(),
        );
        let result = self.save_workspace(true).and_then(|()| {
            self.host
                .as_ref()
                .unwrap()
                .request(pocket_terminal_protocol::Request::Close { preserve })
                .map(|_| ())
        });
        match result {
            Ok(()) => true,
            Err(error) => {
                self.ui.overlay = Some(Overlay::Notice(format!(
                    "Workspace could not be saved: {error:#}"
                )));
                self.renderer.window.request_redraw();
                false
            }
        }
    }
}
