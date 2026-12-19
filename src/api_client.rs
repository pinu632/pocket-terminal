//! API request tabs. Only request drafts and shared variables go to disk.
mod storage;
use crate::ui::dialog::{Dialog, Field, Kind};
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

pub const MAX_TABS: usize = 16;
pub const VARIABLES: usize = crate::curl::FIELDS.len();

pub struct RequestTab {
    pub method: String,
    pub title: String,
    pub status: RequestStatus,
}
#[derive(Clone, Copy)]
pub enum RequestStatus {
    Draft,
    Running,
    Success,
    Error,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Draft {
    pub fields: Vec<String>,
    pub redirects: bool,
    pub section: usize,
    pub split: f32,
    #[serde(default)]
    pub tables: [crate::curl::table::Table; 2],
}

#[cfg(test)]
#[path = "api_client/tests.rs"]
mod tests;
impl Draft {
    fn capture(dialog: &Dialog) -> Self {
        Self {
            fields: dialog
                .fields
                .iter()
                .take(VARIABLES)
                .map(|f| f.value.clone())
                .collect(),
            redirects: dialog.save,
            section: dialog.curl_ui.tab,
            split: dialog.curl_ui.split_ratio,
            tables: dialog.curl_ui.tables.clone(),
        }
    }
    fn dialog(self) -> Dialog {
        let mut dialog = new_request();
        for (field, value) in dialog.fields.iter_mut().zip(self.fields) {
            field.value = value;
        }
        dialog.save = self.redirects;
        dialog.curl_ui.tab = self.section.min(5);
        dialog.curl_ui.split_ratio = self.split.clamp(0.2, 0.85);
        dialog.curl_ui.tables = self.tables;
        for (index, table) in dialog.curl_ui.tables.iter_mut().enumerate() {
            if !table.bulk
                && let Err(error) = table.json()
            {
                table.error = Some(error.to_string());
            }
            if !table.bulk && !table.rows.is_empty() {
                table.source = Some(
                    dialog.fields[crate::curl::table::source(index)]
                        .value
                        .clone(),
                );
            }
            table.hydrated = false;
        }
        dialog
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SavedClient {
    pub version: u32,
    pub active: usize,
    pub variables: String,
    pub tabs: Vec<Draft>,
}
impl SavedClient {
    pub fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(self.version == 1, "Unsupported API workspace version");
        anyhow::ensure!(
            !self.tabs.is_empty() && self.tabs.len() <= MAX_TABS && self.active < self.tabs.len(),
            "Invalid API tab list"
        );
        anyhow::ensure!(
            self.variables.len() <= crate::ui::editor::LIMIT,
            "Variables are too large"
        );
        for draft in &self.tabs {
            for table in &draft.tables {
                table.validate()?;
            }
            anyhow::ensure!(
                draft.fields.len() == VARIABLES
                    && draft
                        .fields
                        .iter()
                        .all(|v| v.len() <= crate::ui::editor::LIMIT)
                    && draft.split.is_finite(),
                "Invalid API request draft"
            );
        }
        Ok(())
    }
}

pub fn new_request() -> Dialog {
    let mut dialog = Dialog::new(Kind::Curl, "API request".into(), String::new());
    dialog.fields = crate::curl::FIELDS
        .iter()
        .map(|(label, value)| Field {
            label: (*label).into(),
            value: (*value).into(),
        })
        .collect();
    dialog.fields.push(Field {
        label: "Shared variables".into(),
        value: "{}".into(),
    });
    dialog.warning =
        "Request drafts and variables are saved locally, including credentials.".into();
    dialog
}

pub struct ApiClient {
    pub active: usize,
    // The active tab is owned by the UI while the sheet is open.
    pub tabs: Vec<Option<Box<Dialog>>>,
    variables: String,
    storage: Option<storage::Storage>,
    pub error: Option<String>,
    stamp: Vec<u64>,
    generation: u64,
    changed: Option<Instant>,
    active_draft: Option<Draft>,
}
impl Default for ApiClient {
    fn default() -> Self {
        let dialog = new_request();
        let active_draft = Some(Draft::capture(&dialog));
        Self {
            active: 0,
            tabs: vec![Some(Box::new(dialog))],
            variables: "{}".into(),
            storage: None,
            error: None,
            stamp: vec![0, 0],
            generation: 0,
            changed: None,
            active_draft,
        }
    }
}
impl ApiClient {
    pub fn find<'a>(
        &'a mut self,
        active: Option<&'a mut Dialog>,
        predicate: impl Fn(&Dialog) -> bool,
    ) -> Option<&'a mut Dialog> {
        if let Some(dialog) = active
            && predicate(dialog)
        {
            return Some(dialog);
        }
        self.tabs
            .iter_mut()
            .flatten()
            .map(|d| d.as_mut())
            .find(|d| predicate(d))
    }

    pub fn load(root: Option<PathBuf>) -> Self {
        let Some(root) = root else {
            return Self::default();
        };
        match storage::Storage::open(root) {
            Ok((storage, saved)) => {
                let mut client = Self {
                    storage: Some(storage),
                    ..Default::default()
                };
                if let Some(saved) = saved {
                    client.active = saved.active;
                    client.variables = saved.variables;
                    client.tabs = saved
                        .tabs
                        .into_iter()
                        .map(|draft| Some(Box::new(draft.dialog())))
                        .collect();
                }
                client.stamp = vec![0, client.active as u64];
                client
            }
            Err(error) => Self {
                error: Some(format!(
                    "API storage unavailable: {error:#}. Existing saved tabs were left unchanged."
                )),
                ..Default::default()
            },
        }
    }

    pub fn dirty(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn take_active(&mut self) -> Box<Dialog> {
        let mut dialog = self.tabs[self.active].take().unwrap_or_else(|| {
            Box::new(
                self.active_draft
                    .clone()
                    .map(Draft::dialog)
                    .unwrap_or_else(new_request),
            )
        });
        self.apply_variables(&mut dialog);
        self.active_draft = Some(Draft::capture(&dialog));
        dialog.curl_ui.opened = Instant::now();
        dialog.curl_ui.closing = None;
        self.decorate(&mut dialog);
        if self.storage.is_none()
            && self.error.is_none()
            && dialog
                .warning
                .starts_with("Request drafts and variables are saved locally")
        {
            dialog.warning =
                "Temporary API session. Restart without --no-persistence to save request tabs."
                    .into();
        }
        dialog
    }

    fn apply_variables(&self, dialog: &mut Dialog) {
        if dialog.fields[VARIABLES].value != self.variables {
            dialog.fields[VARIABLES].value.clone_from(&self.variables);
            dialog.curl_ui.editors[VARIABLES].reset(&self.variables);
            dialog.curl_preview.clear();
        }
    }

    pub fn park(&mut self, mut dialog: Box<Dialog>) {
        self.variables.clone_from(&dialog.fields[VARIABLES].value);
        dialog.curl_ui.choice = None;
        dialog.curl_ui.request_menu = false;
        dialog.curl_ui.url_variable = None;
        dialog.curl_ui.network_open = false;
        dialog.curl_ui.header_suggestions = None;
        dialog.curl_ui.dismissed_header = None;
        dialog.curl_ui.drag_field = None;
        dialog.curl_ui.split_drag = None;
        self.tabs[self.active] = Some(dialog);
    }

    pub fn switch(&mut self, dialog: Box<Dialog>, action: crate::curl::CurlAction) -> Box<Dialog> {
        use crate::curl::CurlAction as C;
        let opened = dialog.curl_ui.opened;
        self.park(dialog);
        match action {
            C::NewRequest if self.tabs.len() < MAX_TABS => {
                self.tabs.push(Some(Box::new(new_request())));
                self.active = self.tabs.len() - 1;
            }
            C::SelectRequest(index) if index < self.tabs.len() => self.active = index,
            C::CloseRequest(index) if index < self.tabs.len() => {
                self.tabs.remove(index); // Dropping a tab cancels only that tab's request.
                if index < self.active {
                    self.active -= 1;
                }
                if self.tabs.is_empty() {
                    self.tabs.push(Some(Box::new(new_request())));
                }
                self.active = self.active.min(self.tabs.len() - 1);
            }
            _ => {}
        }
        self.dirty();
        let mut next = self.take_active();
        next.curl_ui.opened = opened;
        next
    }

    pub fn decorate(&self, dialog: &mut Dialog) {
        dialog.curl_ui.request_active = self.active;
        dialog.curl_ui.request_tabs = self
            .tabs
            .iter()
            .enumerate()
            .map(|(index, parked)| {
                let request = if index == self.active {
                    &*dialog
                } else {
                    parked.as_deref().unwrap()
                };
                let target = request.fields[1]
                    .value
                    .trim()
                    .split('?')
                    .next()
                    .unwrap_or("");
                let title = if target.is_empty() {
                    "New request".into()
                } else {
                    let mut short: String = target.chars().take(40).collect();
                    if short.len() < target.len() {
                        short.push('…');
                    }
                    short
                };
                RequestTab {
                    method: request.fields[0].value.clone(),
                    title,
                    status: if request.running {
                        RequestStatus::Running
                    } else {
                        request
                            .curl_ui
                            .response
                            .as_ref()
                            .map_or(RequestStatus::Draft, |r| {
                                if r.success {
                                    RequestStatus::Success
                                } else {
                                    RequestStatus::Error
                                }
                            })
                    },
                }
            })
            .collect();
        dialog.curl_ui.autosave = if self.error.is_some() {
            "Save unavailable"
        } else if self.storage.is_some() {
            "Autosave on"
        } else {
            "Temporary session"
        }
        .into();
    }

    fn snapshot(&self, active: Option<&Dialog>) -> SavedClient {
        SavedClient {
            version: 1,
            active: self.active,
            variables: active.map_or_else(
                || self.variables.clone(),
                |d| d.fields[VARIABLES].value.clone(),
            ),
            tabs: self
                .tabs
                .iter()
                .enumerate()
                .map(|(index, parked)| {
                    if index == self.active {
                        active
                            .or(parked.as_deref())
                            .map(Draft::capture)
                            .unwrap_or_else(|| self.active_draft.clone().unwrap())
                    } else {
                        Draft::capture(parked.as_deref().unwrap())
                    }
                })
                .collect(),
        }
    }

    /// Track actual edits; cursor-only frames do not copy drafts or schedule disk writes.
    pub fn save(
        &mut self,
        active: Option<&Dialog>,
        force: bool,
    ) -> anyhow::Result<Option<Instant>> {
        let mut stamp = vec![self.generation, self.active as u64];
        if let Some(dialog) = active {
            stamp.extend(dialog.curl_ui.editors.iter().map(|e| e.revision));
            stamp.extend([
                dialog.curl_ui.tab as u64,
                dialog.curl_ui.split_ratio.to_bits() as u64,
            ]);
        }
        if stamp != self.stamp {
            self.stamp = stamp;
            self.changed = Some(Instant::now());
            if let Some(dialog) = active {
                self.active_draft = Some(Draft::capture(dialog));
                self.variables.clone_from(&dialog.fields[VARIABLES].value);
            }
        }
        if let Some(storage) = &self.storage {
            if force && storage.check().is_err() {
                self.changed = Some(Instant::now());
            } else {
                storage.check()?;
            }
        } else {
            return Ok(None);
        }
        let Some(changed) = self.changed else {
            return Ok(None);
        };
        let deadline = changed + Duration::from_millis(500);
        if force || Instant::now() >= deadline {
            let saved = self.snapshot(active);
            if self.storage.as_ref().unwrap().save(saved, force)? {
                self.changed = None;
                self.error = None;
            }
        }
        Ok(self
            .changed
            .map(|_| deadline.max(Instant::now() + Duration::from_millis(50))))
    }
}
