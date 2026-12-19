use super::*;

impl Host {
    pub(super) fn request(&mut self, client: Uuid, request: Request) -> Result<Response> {
        match request {
            Request::Hello { version } => {
                ensure!(version == wire::VERSION, "Incompatible host protocol");
                // A workspace currently has one editing desktop. Reconnection follows disconnect.
                ensure!(
                    self.clients.is_empty() || self.clients.contains(&client),
                    "This workspace is attached to another window"
                );
                self.clients.insert(client);
                Ok(Response::Hello {
                    version: wire::VERSION,
                    host: self.id,
                })
            }
            request => {
                ensure!(self.clients.contains(&client), "Handshake required");
                match request {
                    Request::ClosePreferences => Ok(Response::ClosePreferences(
                        self.storage.settings.close_preferences.clone(),
                    )),
                    Request::SetClosePreferences(preferences) => {
                        let mut settings = self.storage.settings.clone();
                        settings.close_preferences = preferences;
                        self.storage.update_settings(settings)?;
                        Ok(Response::Ok)
                    }
                    Request::Settings => Ok(Response::Settings(serde_json::to_value(
                        &self.storage.settings,
                    )?)),
                    Request::SetSettings(value) => {
                        let settings: crate::persistence::Settings = serde_json::from_value(value)?;
                        self.storage.update_settings(settings)?;
                        for (id, hosted) in &mut self.sessions {
                            use alacritty_terminal::grid::Dimensions;
                            hosted.session.terminal.term.grid_mut().update_history(
                                self.storage.settings.for_session(*id).memory_lines,
                            );
                            let excess = hosted.session.history.len().saturating_sub(
                                self.storage.settings.for_session(*id).command_entries,
                            );
                            hosted.session.history.drain(..excess);
                            if self.storage.settings.low_memory_mode {
                                hosted.session.history.shrink_to_fit();
                            }
                            hosted.sequence += 1;
                            if let Err(error) = self.storage.record(
                                *id,
                                Record::Resize(Size {
                                    cols: hosted.session.terminal.term.columns() as u16,
                                    rows: hosted.session.terminal.term.screen_lines() as u16,
                                }),
                                hosted.session.profile.private,
                            ) {
                                self.warning =
                                    Some(format!("Settings saved; persistence paused: {error:#}"));
                            }
                        }
                        Ok(Response::Settings(serde_json::to_value(
                            &self.storage.settings,
                        )?))
                    }
                    Request::Watch {
                        id,
                        profile,
                        cols,
                        rows,
                    } => {
                        self.request(
                            client,
                            Request::Create {
                                id,
                                profile,
                                cols,
                                rows,
                            },
                        )?;
                        self.request(client, Request::Attach(id))?;
                        self.request(client, Request::Resize { id, cols, rows })
                    }
                    Request::ExportDiagnostics(_) => {
                        let diagnostics = serde_json::json!({"host":self.id,"protocol":wire::VERSION,"sessions":self.sessions.len(),"clients":self.clients.len(),"persistence_failed":self.storage.is_failed(),"warning":self.warning,"data_dir":self.root,"settings":self.storage.settings,"usage":self.storage.usage(false)?});
                        self.storage
                            .maintenance(Request::ExportDiagnostics(diagnostics))
                    }
                    Request::Archives => self.storage.maintenance(request),
                    Request::DeleteArchive(id) => {
                        let response = self.storage.maintenance(request)?;
                        if self.storage.settings.sessions.contains_key(&id) {
                            let mut settings = self.storage.settings.clone();
                            settings.sessions.remove(&id);
                            self.storage.update_settings(settings)?;
                        }
                        Ok(response)
                    }
                    Request::History {
                        session,
                        ref operation,
                    } => {
                        let operation = operation.clone();
                        let response = self.storage.maintenance(request)?;
                        for (id, hosted) in &mut self.sessions {
                            if session.is_some_and(|selected| selected != *id) {
                                continue;
                            }
                            match &operation {
                                wire::HistoryOperation::DeleteCommands
                                | wire::HistoryOperation::DeleteAll => {
                                    hosted.session.history.clear()
                                }
                                wire::HistoryOperation::DeleteCommand(command) => {
                                    hosted.session.history.retain(|c| c != command)
                                }
                                _ => {}
                            }
                            hosted.sequence += 1;
                        }
                        Ok(response)
                    }
                    Request::StorageUsage => Ok(Response::StorageUsage(self.storage.usage(false)?)),
                    Request::CleanupStorage => {
                        Ok(Response::StorageUsage(self.storage.usage(true)?))
                    }
                    Request::Diagnostics => Ok(Response::Diagnostics(wire::Diagnostics {
                        host: self.id,
                        protocol: wire::VERSION,
                        sessions: self.sessions.len(),
                        live_sessions: self.sessions.values().filter(|s| s.live()).count(),
                        clients: self.clients.len(),
                        persistence_failed: self.storage.is_failed(),
                        data_dir: self.root.to_string_lossy().into_owned(),
                        warning: self.warning.clone(),
                    })),
                    Request::Workspace => Ok(Response::Workspace(
                        self.image.as_ref().map(serde_json::to_value).transpose()?,
                    )),
                    Request::SaveWorkspace(value) => {
                        let mut image: SavedWorkspace = serde_json::from_value(value)?;
                        // Detached records belong to the host and survive ordinary UI metadata saves.
                        if let Some(old) = &self.image {
                            image.workspace.detached = old.workspace.detached.clone();
                            image.workspace.recently_closed = old.workspace.recently_closed.clone();
                            // Removing a saved layout must not orphan its live
                            // sessions or allow their recording tracks to archive.
                            for tab in old.workspace.named.iter().flat_map(|w| &w.tabs) {
                                let referenced = image
                                    .workspace
                                    .tabs
                                    .iter()
                                    .chain(image.workspace.named.iter().flat_map(|w| &w.tabs))
                                    .any(|t| t.session == tab.session);
                                if !referenced
                                    && !image
                                        .workspace
                                        .detached
                                        .iter()
                                        .any(|t| t.session == tab.session)
                                    && self.sessions.get(&tab.session).is_some_and(|s| {
                                        matches!(
                                            s.session.status,
                                            Status::Starting | Status::Running
                                        )
                                    })
                                {
                                    image.workspace.detached.push(tab.clone());
                                    if let Some(session) = self.sessions.get_mut(&tab.session) {
                                        session.detached = true;
                                        session.detached_at = Some(now());
                                    }
                                }
                            }
                            for tab in &old.workspace.tabs {
                                if !image
                                    .workspace
                                    .tabs
                                    .iter()
                                    .chain(&image.workspace.detached)
                                    .any(|t| t.session == tab.session)
                                    && old
                                        .sessions
                                        .get(&tab.session)
                                        .is_some_and(|s| !s.profile.private)
                                {
                                    image
                                        .workspace
                                        .recently_closed
                                        .retain(|t| t.session != tab.session);
                                    image.workspace.recently_closed.push(tab.clone());
                                }
                            }
                            let excess = image
                                .workspace
                                .recently_closed
                                .len()
                                .saturating_sub(self.storage.settings.recent_limit);
                            image.workspace.recently_closed.drain(..excess);
                        }
                        image.workspace.recently_closed.retain(|t| {
                            !image
                                .workspace
                                .tabs
                                .iter()
                                .any(|open| open.session == t.session)
                        });
                        image.workspace.detached.retain(|t| {
                            !image
                                .workspace
                                .tabs
                                .iter()
                                .any(|open| open.session == t.session)
                        });
                        for tab in image
                            .workspace
                            .detached
                            .iter()
                            .chain(&image.workspace.recently_closed)
                        {
                            if let Some(saved) = self
                                .image
                                .as_ref()
                                .and_then(|i| i.sessions.get(&tab.session))
                            {
                                image.sessions.insert(tab.session, saved.clone());
                            }
                        }
                        self.image = Some(image);
                        self.save()?;
                        Ok(Response::Ok)
                    }
                    Request::Create {
                        id,
                        profile,
                        cols,
                        rows,
                    } => {
                        self.create(
                            id,
                            serde_json::from_value(profile)?,
                            size(cols, rows)?,
                            None,
                        )?;
                        Ok(Response::Ok)
                    }
                    Request::Attach(id) => {
                        if !self.sessions.contains_key(&id) {
                            let saved = self
                                .image
                                .as_ref()
                                .and_then(|i| i.sessions.get(&id))
                                .cloned()
                                .context("Session is unavailable")?;
                            self.create(
                                id,
                                saved.profile.clone(),
                                Size {
                                    cols: 100,
                                    rows: 30,
                                },
                                Some(saved),
                            )?;
                        }
                        let session = self.sessions.get_mut(&id).unwrap();
                        session.detached = false;
                        session.detached_at = None;
                        self.screens.entry(client).or_default().remove(&id);
                        if let Some(image) = &mut self.image {
                            let tab = image
                                .workspace
                                .detached
                                .iter()
                                .chain(&image.workspace.recently_closed)
                                .find(|t| t.session == id)
                                .cloned();
                            image.workspace.detached.retain(|t| t.session != id);
                            image.workspace.recently_closed.retain(|t| t.session != id);
                            if let Some(tab) = tab {
                                image.workspace.active = tab.id;
                                image.workspace.tabs.push(tab);
                                image.workspace.tabs.sort_by_key(|t| !t.pinned);
                            }
                        }
                        self.save()?;
                        Ok(Response::Ok)
                    }
                    Request::Detach(id) => {
                        let session = self.sessions.get_mut(&id).context("Unknown session")?;
                        session.detached = true;
                        session.detached_at = Some(now());
                        if let Some(image) = &mut self.image
                            && let Some(tab) = image
                                .workspace
                                .tabs
                                .iter()
                                .find(|t| t.session == id)
                                .cloned()
                        {
                            image.workspace.tabs.retain(|t| t.session != id);
                            if !image.workspace.detached.iter().any(|t| t.session == id) {
                                image.workspace.detached.push(tab);
                            }
                        }
                        self.save()?;
                        Ok(Response::Ok)
                    }
                    Request::Terminate { id, force } => {
                        if let Some(session) = self.sessions.get_mut(&id) {
                            session.session.terminate(force);
                            session.sequence += 1;
                        }
                        Ok(Response::Ok)
                    }
                    Request::BroadcastInput {
                        id,
                        directory,
                        bytes,
                    } => {
                        ensure!(
                            !bytes.is_empty() && bytes.len() <= wire::MAX_INPUT,
                            "Invalid broadcast input size"
                        );
                        let session = &self
                            .sessions
                            .get(&id)
                            .context("Unknown broadcast session")?
                            .session;
                        ensure!(
                            matches!(session.status, crate::session::Status::Running),
                            "Broadcast session is not running"
                        );
                        ensure!(
                            session
                                .directory
                                .as_ref()
                                .or(session.profile.directory.as_ref())
                                .is_some_and(|d| d == &directory),
                            "Working directory changed; broadcast skipped"
                        );
                        session.write(bytes);
                        Ok(Response::Ok)
                    }
                    Request::Input { id, bytes } => {
                        ensure!(bytes.len() <= wire::MAX_INPUT, "Input exceeds limit");
                        self.sessions
                            .get(&id)
                            .context("Unknown session")?
                            .session
                            .write(bytes);
                        Ok(Response::Ok)
                    }
                    Request::Resize { id, cols, rows } => {
                        let size = size(cols, rows)?;
                        let session = self.sessions.get_mut(&id).context("Unknown session")?;
                        use alacritty_terminal::grid::Dimensions;
                        if session.session.terminal.term.columns() == size.cols as usize
                            && session.session.terminal.term.screen_lines() == size.rows as usize
                        {
                            return Ok(Response::Ok);
                        }
                        session.session.resize(size);
                        session.sequence += 1;
                        self.storage.record(
                            id,
                            Record::Resize(size),
                            session.session.profile.private,
                        )?;
                        Ok(Response::Ok)
                    }
                    Request::Poll { known } => {
                        let screens = self.screens.entry(client).or_default();
                        let mut updates = Vec::new();
                        let mut response_bytes = 0;
                        for (id, sequence) in known {
                            let Some(hosted) = self.sessions.get_mut(&id) else {
                                continue;
                            };
                            if hosted.sequence == sequence {
                                continue;
                            }
                            let snapshot = Snapshot::capture_complete(
                                &mut hosted.session.terminal,
                                hosted.sequence,
                                self.storage.settings.for_session(id).memory_lines,
                                false,
                            );
                            let screen = serde_json::to_value(snapshot)?;
                            let mut update = Update {
                                info: hosted.info(id),
                                sequence: hosted.sequence,
                                base: None,
                                screen: screen.clone(),
                                rows: Vec::new(),
                                history: hosted.session.history.clone(),
                            };
                            if let Some((base, old)) = screens.get(&id)
                                && *base == sequence
                                && old["lines"].as_array().map(Vec::len)
                                    == screen["lines"].as_array().map(Vec::len)
                                && old["size"] == screen["size"]
                                && old["primary"] == screen["primary"]
                            {
                                update.base = Some(sequence);
                                for (index, (a, b)) in old["lines"]
                                    .as_array()
                                    .unwrap()
                                    .iter()
                                    .zip(screen["lines"].as_array().unwrap())
                                    .enumerate()
                                {
                                    if a != b {
                                        update.rows.push((index, b.clone()));
                                    }
                                }
                                update.screen["lines"] = Value::Null;
                            }
                            let bytes = serde_json::to_vec(&update)?.len();
                            ensure!(
                                bytes < wire::MAX_FRAME - 4096,
                                "Session projection exceeds the IPC frame limit; reduce its in-memory history setting"
                            );
                            if !updates.is_empty() && response_bytes + bytes > 4 * 1024 * 1024 {
                                break;
                            }
                            response_bytes += bytes;
                            screens.insert(id, (hosted.sequence, screen));
                            updates.push(update);
                        }
                        Ok(Response::Updates {
                            updates,
                            warning: self.warning.clone(),
                        })
                    }
                    Request::List => {
                        let mut list: Vec<_> = self
                            .sessions
                            .iter()
                            .map(|(id, s)| {
                                let mut info = s.info(*id);
                                if let Some(name) = self
                                    .image
                                    .as_ref()
                                    .and_then(|image| {
                                        image
                                            .workspace
                                            .tabs
                                            .iter()
                                            .chain(&image.workspace.detached)
                                            .chain(&image.workspace.recently_closed)
                                            .find(|tab| tab.session == *id)
                                    })
                                    .and_then(|tab| tab.name.as_ref())
                                {
                                    info.title = name.clone();
                                }
                                info
                            })
                            .collect();
                        if let Some(image) = &self.image {
                            for tab in &image.workspace.detached {
                                if !self.sessions.contains_key(&tab.session)
                                    && let Some(saved) = image.sessions.get(&tab.session)
                                {
                                    list.push(SessionInfo {
                                        id: tab.session,
                                        profile: serde_json::to_value(&saved.profile)?,
                                        title: tab
                                            .name
                                            .clone()
                                            .unwrap_or_else(|| saved.profile.name.clone()),
                                        directory: saved.directory.clone(),
                                        status: "Restorable (fresh shell)".into(),
                                        process_id: None,
                                        output_bytes: 0,
                                        detached: true,
                                        created_at: 0,
                                        detached_at: None,
                                        last_activity_at: 0,
                                    });
                                }
                            }
                        }
                        Ok(Response::Sessions(list))
                    }
                    Request::Close { preserve } => {
                        self.save()?;
                        // Close acknowledges durability before the desktop releases its resources.
                        self.storage.flush()?;
                        for (id, session) in &mut self.sessions {
                            if !preserve.contains(id) && !session.detached {
                                session.session.terminate(false);
                            }
                        }
                        Ok(Response::Ok)
                    }
                    Request::Hello { .. } => unreachable!(),
                }
            }
        }
    }
}
