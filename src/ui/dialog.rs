//! Shared native dialog controls, with modal focus and a virtualized checkbox list.
mod curl;
use super::{
    chrome::{Rect, Scene},
    icons::{ActionIcon, ProjectIcon},
    tabs::Action,
};
use crate::session::SessionId;
use winit::keyboard::{Key, ModifiersState, NamedKey};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DialogAction {
    Toggle(usize),
    All(bool),
    Projects,
    Profile,
    SetProfile(usize),
    Save,
    Depth,
    Exclusions,
    Open,
    Preview,
    Execute,
    Stop,
    Edit(usize),
}
pub enum Kind {
    Curl,
    Children,
    Broadcast,
}
pub struct Entry {
    pub title: String,
    pub detail: String,
    pub selected: bool,
    pub project: bool,
    pub project_icon: Option<ProjectIcon>,
    pub session: Option<SessionId>,
}
pub struct Field {
    pub label: String,
    pub value: String,
}
pub struct Dialog {
    pub curl_ui: curl::CurlSheet,
    pub curl_preview: String,
    pub picker_id: Option<uuid::Uuid>,
    pub kind: Kind,
    pub title: String,
    pub subtitle: String,
    pub fields: Vec<Field>,
    pub entries: Vec<Entry>,
    pub projects_only: bool,
    pub save: bool,
    pub profiles: Vec<String>,
    pub profile: usize,
    pub depth: usize,
    pub warning: String,
    pub preview: bool,
    pub running: bool,
    pub large_confirmed: bool,
    focus: usize,
    pub hover: Option<Action>,
    first: usize,
    visible: usize,
    controls: Vec<Action>,
    draw_scale: f32,
    body_scroll: f32,
    body_max: f32,
    focus_bounds: Vec<(Rect, Action)>,
    viewport: Option<Rect>,
}
impl Dialog {
    pub fn new(kind: Kind, title: String, subtitle: String) -> Self {
        Self {
            curl_ui: curl::CurlSheet::default(),
            curl_preview: String::new(),
            picker_id: None,
            kind,
            title,
            subtitle,
            fields: Vec::new(),
            entries: Vec::new(),
            projects_only: false,
            save: false,
            profiles: Vec::new(),
            profile: 0,
            depth: 1,
            warning: String::new(),
            preview: false,
            running: false,
            large_confirmed: false,
            focus: 0,
            hover: None,
            first: 0,
            visible: 1,
            controls: Vec::new(),
            draw_scale: 1.0,
            body_scroll: 0.0,
            body_max: 0.0,
            focus_bounds: Vec::new(),
            viewport: None,
        }
    }
    pub fn reset_focus(&mut self) {
        self.focus = 0;
        self.body_scroll = 0.0;
        self.curl_ui.body_target = 0.0;
    }
    pub fn selected(&self) -> usize {
        self.entries.iter().filter(|e| e.selected).count()
    }
    pub fn filtered(&self) -> Vec<usize> {
        let search = if matches!(self.kind, Kind::Children) {
            self.fields
                .first()
                .map_or("", |f| f.value.as_str())
                .to_lowercase()
        } else {
            String::new()
        };
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                (!self.projects_only || e.project)
                    && format!("{} {}", e.title, e.detail)
                        .to_lowercase()
                        .contains(&search)
            })
            .map(|(i, _)| i)
            .collect()
    }
    pub fn wheel(&mut self, lines: f64) {
        if matches!(self.kind, Kind::Curl) {
            if self.curl_ui.network_open {
                self.curl_ui.network_scroll = (self.curl_ui.network_scroll - lines as f32 * 36.0)
                    .clamp(0.0, self.curl_ui.network_max);
                return;
            }
            if self.curl_ui.request_menu {
                self.curl_ui.request_menu_focus = self
                    .curl_ui
                    .request_menu_focus
                    .saturating_add_signed((-lines * 2.0) as isize)
                    .min(self.curl_ui.request_tabs.len().saturating_sub(1));
                return;
            }
            if self.curl_ui.over_response {
                self.curl_ui.response_target = (self.curl_ui.response_target - lines as f32 * 36.0)
                    .clamp(0.0, self.curl_ui.response_max);
            } else if let Some(index) = self.curl_ui.hover_editor {
                let editor = &mut self.curl_ui.editors[index];
                let rows = editor.layout.rows.len();
                let previous = editor.first_row;
                editor.first_row = editor
                    .first_row
                    .saturating_add_signed((-lines * 3.0) as isize)
                    .min(rows.saturating_sub(editor.visible_rows));
                editor.reveal_cursor = false;
                if previous == editor.first_row {
                    self.curl_ui.body_target =
                        (self.curl_ui.body_target - lines as f32 * 36.0).clamp(0.0, self.body_max);
                }
            } else {
                self.curl_ui.body_target =
                    (self.curl_ui.body_target - lines as f32 * 36.0).clamp(0.0, self.body_max);
            }
            return;
        }
        if self.body_max > 0.0
            && ((lines < 0.0 && self.body_scroll < self.body_max)
                || (lines > 0.0 && self.first == 0))
        {
            self.body_scroll = (self.body_scroll - lines as f32 * 36.0).clamp(0.0, self.body_max);
        } else {
            self.first = self
                .first
                .saturating_add_signed(if lines > 0.0 { -3 } else { 3 });
        }
    }
    pub fn key(
        &mut self,
        key: &Key,
        text: Option<&str>,
        modifiers: ModifiersState,
    ) -> Option<Action> {
        if matches!(self.kind, Kind::Curl) {
            if self.curl_ui.network_open {
                let amount = match key {
                    Key::Named(NamedKey::ArrowDown) => 36.0,
                    Key::Named(NamedKey::ArrowUp) => -36.0,
                    Key::Named(NamedKey::PageDown) => 240.0,
                    Key::Named(NamedKey::PageUp) => -240.0,
                    Key::Named(NamedKey::Home) => -self.curl_ui.network_max,
                    Key::Named(NamedKey::End) => self.curl_ui.network_max,
                    Key::Named(NamedKey::Enter | NamedKey::Space) => {
                        return Some(Action::Curl(crate::curl::CurlAction::DismissNetworkInfo));
                    }
                    _ => 0.0,
                };
                self.curl_ui.network_scroll =
                    (self.curl_ui.network_scroll + amount).clamp(0.0, self.curl_ui.network_max);
                return None;
            }
            if modifiers.control_key()
                && modifiers.shift_key()
                && matches!(key, Key::Character(text) if text.eq_ignore_ascii_case("f"))
                && self.curl_ui.url_variable.is_none()
                && self.curl_ui.choice.is_none()
                && !self.curl_ui.request_menu
            {
                return self
                    .json_editor_field()
                    .map(|index| Action::Curl(crate::curl::CurlAction::FormatJson(index)));
            }
            if let Some(menu) = &mut self.curl_ui.header_suggestions {
                match key {
                    Key::Named(NamedKey::ArrowDown) => {
                        menu.selected = (menu.selected + 1) % menu.values.len();
                        return None;
                    }
                    Key::Named(NamedKey::ArrowUp) => {
                        menu.selected = (menu.selected + menu.values.len() - 1) % menu.values.len();
                        return None;
                    }
                    Key::Named(NamedKey::Enter) => {
                        return Some(Action::Curl(crate::curl::CurlAction::HeaderSuggestion(
                            menu.field,
                            menu.values[menu.selected].clone(),
                        )));
                    }
                    _ => {}
                }
            }
            if self.curl_ui.url_variable.is_some()
                && *key == Key::Named(NamedKey::Enter)
                && matches!(self.controls.get(self.focus), Some(Action::Dialog(DialogAction::Edit(i))) if *i == curl::URL_VARIABLE_VALUE)
            {
                return Some(Action::Curl(crate::curl::CurlAction::SaveUrlVariable));
            }
            if modifiers.control_key() && !self.curl_ui.request_tabs.is_empty() {
                use crate::curl::CurlAction as C;
                if matches!(key, Key::Character(c) if c.eq_ignore_ascii_case("t")) {
                    return Some(Action::Curl(C::NewRequest));
                }
                if matches!(key, Key::Character(c) if c.eq_ignore_ascii_case("w")) {
                    return Some(Action::Curl(C::CloseRequest(self.curl_ui.request_active)));
                }
                let count = self.curl_ui.request_tabs.len();
                if *key == Key::Named(NamedKey::PageDown) {
                    return Some(Action::Curl(C::SelectRequest(
                        (self.curl_ui.request_active + 1) % count,
                    )));
                }
                if *key == Key::Named(NamedKey::PageUp) {
                    return Some(Action::Curl(C::SelectRequest(
                        (self.curl_ui.request_active + count - 1) % count,
                    )));
                }
            }
            if self.curl_ui.request_menu && !self.curl_ui.request_tabs.is_empty() {
                let count = self.curl_ui.request_tabs.len();
                match key {
                    Key::Named(NamedKey::ArrowDown) => {
                        self.curl_ui.request_menu_focus =
                            (self.curl_ui.request_menu_focus + 1) % count
                    }
                    Key::Named(NamedKey::ArrowUp) => {
                        self.curl_ui.request_menu_focus =
                            (self.curl_ui.request_menu_focus + count - 1) % count
                    }
                    Key::Named(NamedKey::Home) => self.curl_ui.request_menu_focus = 0,
                    Key::Named(NamedKey::End) => self.curl_ui.request_menu_focus = count - 1,
                    Key::Named(NamedKey::Enter) => {
                        return Some(Action::Curl(crate::curl::CurlAction::SelectRequest(
                            self.curl_ui.request_menu_focus,
                        )));
                    }
                    _ => {}
                }
                return None;
            }
            if let Some(index) = self.curl_ui.choice {
                use crate::curl::{CurlAction as C, choices};
                let count = choices(index).len();
                match key {
                    Key::Named(NamedKey::ArrowDown) => {
                        self.curl_ui.choice_focus = (self.curl_ui.choice_focus + 1) % count
                    }
                    Key::Named(NamedKey::ArrowUp) => {
                        self.curl_ui.choice_focus = (self.curl_ui.choice_focus + count - 1) % count
                    }
                    Key::Named(NamedKey::Enter) => {
                        return Some(Action::Curl(C::Choose(index, self.curl_ui.choice_focus)));
                    }
                    _ => {}
                }
                return None;
            }
        }
        if *key == Key::Named(NamedKey::Tab) {
            let count = self.controls.len().max(1);
            self.focus = if modifiers.shift_key() {
                (self.focus + count - 1) % count
            } else {
                (self.focus + 1) % count
            };
            if matches!(self.kind, Kind::Curl)
                && let Some(Action::Dialog(DialogAction::Edit(i))) = self.controls.get(self.focus)
            {
                self.curl_ui.editors[*i].reveal_cursor = true;
            }
        } else if let Some(Action::Dialog(DialogAction::Edit(index))) =
            self.controls.get(self.focus)
        {
            if matches!(self.kind, Kind::Curl) {
                let changed = self.curl_ui.editors[*index].key(
                    &mut self.fields[*index].value,
                    key,
                    text,
                    modifiers,
                    matches!(*index, 6 | 8 | 12 | 13),
                );
                if changed {
                    let index = *index;
                    self.curl_preview.clear();
                    self.pair_cell_changed(index);
                }
                return None;
            }
            let field = &mut self.fields[*index];
            let curl = matches!(self.kind, Kind::Curl);
            if curl {
                self.curl_preview.clear();
            }
            match key {
                Key::Named(NamedKey::Enter) if curl && matches!(*index, 6 | 8 | 12 | 13) => {
                    field.value.push('\n')
                }
                Key::Named(NamedKey::Backspace) => {
                    field.value.pop();
                }
                Key::Character(c) if modifiers.control_key() && c.eq_ignore_ascii_case("a") => {
                    field.value.clear()
                }
                _ if !modifiers.control_key() && !modifiers.alt_key() && !modifiers.super_key() => {
                    if let Some(text) = text {
                        field.value.extend(
                            text.chars().filter(|c| !c.is_control()).take(
                                (if curl { 65536usize } else { 4096usize })
                                    .saturating_sub(field.value.len()),
                            ),
                        );
                    }
                }
                _ => {}
            }
            self.first = 0;
            self.large_confirmed = false;
        } else {
            match key {
                Key::Named(NamedKey::ArrowDown) => {
                    self.focus = (self.focus + 1).min(self.controls.len().saturating_sub(1))
                }
                Key::Named(NamedKey::ArrowUp) => self.focus = self.focus.saturating_sub(1),
                Key::Named(NamedKey::Enter | NamedKey::Space) => {
                    return self.controls.get(self.focus).cloned();
                }
                _ => {}
            }
        }
        if let Some(Action::Dialog(DialogAction::Toggle(index))) = self.controls.get(self.focus)
            && let Some(position) = self.filtered().iter().position(|i| i == index)
        {
            if position < self.first {
                self.first = position;
            }
            if position >= self.first + self.visible {
                self.first = position + 1 - self.visible;
            }
        }
        if let (Some(action), Some(view)) = (self.controls.get(self.focus), self.viewport)
            && let Some((r, _)) = self.focus_bounds.iter().find(|(_, a)| a == action)
        {
            if r.y < view.y {
                self.body_scroll = (self.body_scroll - (view.y - r.y) / self.draw_scale).max(0.0);
            }
            if r.y + r.height > view.y + view.height {
                self.body_scroll = (self.body_scroll
                    + (r.y + r.height - view.y - view.height) / self.draw_scale)
                    .min(self.body_max);
            }
        }
        if matches!(self.kind, Kind::Curl) {
            self.curl_ui.body_target = self.body_scroll;
        }
        None
    }
    pub fn focus_field(&mut self, index: usize) {
        if let Some(i) = self
            .controls
            .iter()
            .position(|a| *a == Action::Dialog(DialogAction::Edit(index)))
        {
            self.focus = i;
            if matches!(self.kind, Kind::Curl) {
                self.curl_ui.editors[index].reveal_cursor = true;
            }
        }
    }
    pub fn curl_selected(&self) -> Option<String> {
        if !matches!(self.kind, Kind::Curl) {
            return None;
        }
        let Action::Dialog(DialogAction::Edit(index)) = self.controls.get(self.focus)? else {
            return None;
        };
        self.curl_ui.editors[*index]
            .selected(&self.fields[*index].value)
            .map(str::to_owned)
    }
    pub fn curl_cut(&mut self) {
        if let Some(Action::Dialog(DialogAction::Edit(index))) = self.controls.get(self.focus)
            && self.curl_ui.editors[*index].selection().is_some()
        {
            self.curl_ui.editors[*index].replace(&mut self.fields[*index].value, "", false);
            let index = *index;
            self.curl_preview.clear();
            self.pair_cell_changed(index);
        }
    }
    pub fn curl_point(&mut self, hit: crate::ui::editor::EditorHit, extend: bool, down: bool) {
        if down && !extend && hit.field == 1 && self.open_url_variable(hit.at) {
            return;
        }
        self.focus_field(hit.field);
        let editor = &mut self.curl_ui.editors[hit.field];
        editor.move_to(&self.fields[hit.field].value, hit.at, extend);
        if down {
            if self.curl_ui.last_click.is_some_and(|(at, field, pos)| {
                at.elapsed() < std::time::Duration::from_millis(400)
                    && field == hit.field
                    && pos == hit.at
            }) {
                editor.select_word(&self.fields[hit.field].value);
                self.curl_ui.last_click = None;
            } else {
                self.curl_ui.last_click = Some((std::time::Instant::now(), hit.field, hit.at));
                editor.anchor.get_or_insert(editor.cursor);
            }
            self.curl_ui.drag_field = Some(hit.field);
        }
    }
    pub fn paste(&mut self, text: &str) {
        if let Some(Action::Dialog(DialogAction::Edit(index))) = self.controls.get(self.focus) {
            if matches!(self.kind, Kind::Curl) {
                if self.curl_ui.editors[*index].paste(
                    &mut self.fields[*index].value,
                    text,
                    matches!(*index, 6 | 8 | 12 | 13),
                ) {
                    let index = *index;
                    self.curl_preview.clear();
                    self.pair_cell_changed(index);
                }
                return;
            }
            let curl = matches!(self.kind, Kind::Curl);
            if curl {
                self.curl_preview.clear();
            }
            let value = &mut self.fields[*index].value;
            value.extend(
                text.chars()
                    .filter(|c| !c.is_control() || (curl && matches!(c, '\n' | '\t')))
                    .take((if curl { 65536usize } else { 4096usize }).saturating_sub(value.len())),
            );
        }
    }
    pub fn draw(
        &mut self,
        scene: &mut Scene,
        width: f32,
        height: f32,
        scale: f32,
    ) -> (Rect, Vec<(Rect, Action)>) {
        if matches!(self.kind, Kind::Curl) {
            return self.draw_curl(scene, width, height, scale);
        }
        self.draw_scale = scale;
        let w = (width - 24.0).clamp(250.0, 720.0);
        let h = (height - 56.0).clamp(220.0, 650.0);
        let x = (width - w) / 2.0;
        let y = 48.0;
        let rect = |a, b, c, d| Rect {
            x: (x + a) * scale,
            y: (y + b) * scale,
            width: c * scale,
            height: d * scale,
        };
        let bounds = rect(0.0, 0.0, w, h);
        let c = scene.colors;
        panel(scene, bounds, scale);
        title(scene, rect(16.0, 12.0, w - 32.0, 34.0), &self.title, scale);
        scene.label(rect(16.0, 50.0, w - 32.0, 22.0), &self.subtitle, c.muted);
        let mut hits = Vec::new();
        self.controls.clear();
        let focus = self.focus;
        let control = |scene: &mut Scene,
                       b: Rect,
                       label: String,
                       action: Action,
                       enabled: bool,
                       primary: bool,
                       controls: &mut Vec<Action>,
                       hits: &mut Vec<(Rect, Action)>| {
            let focused = controls.len() == focus || self.hover.as_ref() == Some(&action);
            if matches!(
                action,
                Action::Dialog(DialogAction::Projects | DialogAction::Save)
            ) {
                checkbox_button(scene, b, &label, scale, focused);
            } else if matches!(action, Action::Dialog(DialogAction::Edit(_))) {
                input(
                    scene,
                    b,
                    &label,
                    scale,
                    enabled,
                    controls.len() == focus,
                    false,
                );
            } else if matches!(
                action,
                Action::Dialog(
                    DialogAction::Profile | DialogAction::Depth | DialogAction::Exclusions
                )
            ) {
                button(scene, b, "", scale, enabled, focused, false);
                scene.label(
                    Rect {
                        x: b.x + 10.0 * scale,
                        y: b.y + (b.height - 20.0 * scale) / 2.0,
                        width: (b.width - 20.0 * scale).max(0.0),
                        height: 20.0 * scale,
                    },
                    label,
                    if enabled { c.text } else { c.muted },
                );
            } else {
                button(scene, b, &label, scale, enabled, focused, primary);
            }
            if enabled {
                hits.push((b, action.clone()));
                controls.push(action);
            }
        };
        let footer = if matches!(self.kind, Kind::Children) {
            136.0
        } else {
            88.0
        };
        let wrap_width = ((w - 48.0) / 8.0).floor().max(12.0) as usize;
        let command_lines = if self.preview {
            wrap_text(
                self.fields.first().map_or("", |f| f.value.as_str()),
                wrap_width,
            )
        } else {
            Vec::new()
        };
        let virtual_height = h.max(if matches!(self.kind, Kind::Children) {
            650.0
        } else {
            380.0 + command_lines.len().saturating_sub(1) as f32 * 20.0
        });
        self.body_max = virtual_height - h;
        self.body_scroll = self.body_scroll.min(self.body_max);
        let viewport = rect(8.0, 80.0, w - 16.0, (h - footer - 80.0).max(24.0));
        self.viewport = Some(viewport);
        let mut body = Scene {
            colors: c,
            ..Scene::default()
        };
        let outer_scene = scene;
        let scene = &mut body;
        let body_rect = |a, b, c, d| rect(a, b - self.body_scroll, c, d);
        let mut top = 84.0;
        for (index, field) in self.fields.iter().enumerate() {
            scene.label(body_rect(16.0, top, w - 32.0, 18.0), &field.label, c.muted);
            top += 26.0;
            if self.preview && index == 0 {
                for line in &command_lines {
                    scene.label(body_rect(20.0, top, w - 40.0, 22.0), line, c.text);
                    top += 20.0;
                }
                top += 14.0;
                continue;
            }
            let editable = !self.preview && !self.running;
            control(
                scene,
                body_rect(16.0, top, w - 32.0, 32.0),
                field.value.clone(),
                Action::Dialog(DialogAction::Edit(index)),
                editable,
                false,
                &mut self.controls,
                &mut hits,
            );
            top += 42.0;
        }
        let children = matches!(self.kind, Kind::Children);
        if children {
            let half = (w - 42.0) / 2.0;
            control(
                scene,
                body_rect(16.0, top, half, 32.0),
                format!(
                    "{} Projects only",
                    if self.projects_only { "[x]" } else { "[ ]" }
                ),
                Action::Dialog(DialogAction::Projects),
                true,
                false,
                &mut self.controls,
                &mut hits,
            );
            control(
                scene,
                body_rect(26.0 + half, top, half, 32.0),
                format!(
                    "Shell: {}",
                    self.profiles
                        .get(self.profile)
                        .map_or("Default", String::as_str)
                ),
                Action::Dialog(DialogAction::Profile),
                true,
                false,
                &mut self.controls,
                &mut hits,
            );
            top += 42.0;
            control(
                scene,
                body_rect(16.0, top, half, 32.0),
                format!("Depth: {}", self.depth),
                Action::Dialog(DialogAction::Depth),
                true,
                false,
                &mut self.controls,
                &mut hits,
            );
            control(
                scene,
                body_rect(26.0 + half, top, half, 32.0),
                "Excluded directories".into(),
                Action::Dialog(DialogAction::Exclusions),
                true,
                false,
                &mut self.controls,
                &mut hits,
            );
            top += 42.0;
        }
        if !self.preview && !self.running {
            control(
                scene,
                body_rect(16.0, top, 96.0, 30.0),
                "Select all".into(),
                Action::Dialog(DialogAction::All(true)),
                true,
                false,
                &mut self.controls,
                &mut hits,
            );
            control(
                scene,
                body_rect(122.0, top, 96.0, 30.0),
                "Deselect all".into(),
                Action::Dialog(DialogAction::All(false)),
                true,
                false,
                &mut self.controls,
                &mut hits,
            );
        }
        scene.label_right(
            body_rect(w - 144.0, top + 5.0, 128.0, 20.0),
            format!("{} selected", self.selected()),
            c.muted,
        );
        top += 40.0;
        let bottom = virtual_height - footer;
        self.visible = ((bottom - top) / 50.0).floor().max(1.0) as usize;
        let filtered = self.filtered();
        self.first = self.first.min(filtered.len().saturating_sub(self.visible));
        let mut row_hits = Vec::new();
        for (position, index) in filtered.iter().enumerate() {
            let entry = &self.entries[*index];
            let action = Action::Dialog(DialogAction::Toggle(*index));
            let focused = self.controls.len() == focus || self.hover.as_ref() == Some(&action);
            if !self.preview && !self.running {
                self.controls.push(action.clone());
            }
            if position < self.first || position >= self.first + self.visible {
                continue;
            }
            let row_y = top + (position - self.first) as f32 * 50.0;
            let b = body_rect(16.0, row_y, w - 32.0, 44.0);
            scene.rounded(
                b,
                3.0 * scale,
                false,
                if focused { c.selection } else { c.background },
            );
            checkbox(
                scene,
                body_rect(24.0, row_y + 15.0, 14.0, 14.0),
                entry.selected,
            );
            let icon_bounds = body_rect(46.0, row_y + 11.0, 22.0, 22.0);
            if let Some(icon) = entry.project_icon {
                icon.draw_in(scene, icon_bounds);
            } else {
                ActionIcon::Folder.draw_in(scene, icon_bounds, c.muted);
            }
            scene.label_weight(
                body_rect(80.0, row_y + 3.0, w - 114.0, 20.0),
                &entry.title,
                c.text,
                true,
            );
            scene.label(
                body_rect(80.0, row_y + 25.0, w - 114.0, 19.0),
                &entry.detail,
                c.muted,
            );
            scene.labels.last_mut().unwrap().size = Some(12.0 * scale);
            if !self.preview && !self.running {
                row_hits.push((b, action));
            }
        }
        if filtered.is_empty() {
            scene.label(
                body_rect(20.0, top, w - 40.0, 24.0),
                "No matching directories or tabs",
                c.muted,
            );
        }
        self.focus_bounds = hits.iter().chain(&row_hits).cloned().collect();
        body.clip_to(viewport);
        let scene = outer_scene;
        scene.append(body);
        hits = hits
            .into_iter()
            .filter_map(|(r, a)| r.intersection(viewport).map(|r| (r, a)))
            .collect();
        row_hits = row_hits
            .into_iter()
            .filter_map(|(r, a)| r.intersection(viewport).map(|r| (r, a)))
            .collect();
        if children {
            control(
                scene,
                rect(16.0, h - 126.0, w - 32.0, 30.0),
                format!(
                    "{} Save as workspace",
                    if self.save { "[x]" } else { "[ ]" }
                ),
                Action::Dialog(DialogAction::Save),
                true,
                false,
                &mut self.controls,
                &mut hits,
            );
        }
        for (index, line) in wrap_text(&self.warning, wrap_width)
            .iter()
            .take(2)
            .enumerate()
        {
            scene.label(
                rect(
                    16.0,
                    h - if children { 88.0 } else { 82.0 } + index as f32 * 18.0,
                    w - 32.0,
                    18.0,
                ),
                line,
                message_color(&self.warning, c),
            );
        }
        let footer_button_width = ((w - 40.0) / 2.0).min(140.0);
        control(
            scene,
            rect(
                w - 24.0 - 2.0 * footer_button_width,
                h - 44.0,
                footer_button_width,
                32.0,
            ),
            if self.running { "Stop" } else { "Cancel" }.into(),
            if self.running {
                Action::Dialog(DialogAction::Stop)
            } else {
                Action::Cancel
            },
            true,
            false,
            &mut self.controls,
            &mut hits,
        );
        let action = if children {
            DialogAction::Open
        } else if self.preview {
            DialogAction::Execute
        } else {
            DialogAction::Preview
        };
        let label = if children {
            format!("Open {} tabs", self.selected())
        } else if self.preview {
            "Confirm & send".into()
        } else {
            "Preview".into()
        };
        let enabled = self.selected() > 0
            && !self.running
            && (children
                || self
                    .fields
                    .first()
                    .is_some_and(|f| !f.value.trim().is_empty()));
        control(
            scene,
            rect(
                w - 16.0 - footer_button_width,
                h - 44.0,
                footer_button_width,
                32.0,
            ),
            label,
            Action::Dialog(action),
            enabled,
            true,
            &mut self.controls,
            &mut hits,
        );
        hits.extend(row_hits);
        (bounds, hits)
    }
}
pub fn checkbox(scene: &mut Scene, rect: Rect, checked: bool) {
    let c = scene.colors;
    scene.rounded(rect, 2.0, false, if checked { c.accent } else { c.border });
    if checked {
        let s = rect.width / 14.0;
        scene.line(
            [rect.x + 3.0 * s, rect.y + 7.0 * s],
            [rect.x + 6.0 * s, rect.y + 10.0 * s],
            s,
            c.background,
        );
        scene.line(
            [rect.x + 6.0 * s, rect.y + 10.0 * s],
            [rect.x + 11.0 * s, rect.y + 4.0 * s],
            s,
            c.background,
        );
    }
}

/// Wrap at word boundaries, splitting only words or paths wider than a line.
/// Keep whitespace intact so command previews preserve their original content.
pub fn wrap_text(text: &str, columns: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for ch in text.chars() {
        if ch == '\n' {
            lines.push(std::mem::take(&mut line));
        } else if line.chars().count() >= columns.max(1) {
            if let Some((index, space)) = line.char_indices().rev().find(|(_, c)| c.is_whitespace())
            {
                let remainder = line.split_off(index + space.len_utf8());
                lines.push(std::mem::replace(&mut line, remainder));
            } else {
                lines.push(std::mem::take(&mut line));
            }
        }
        if ch != '\n' && ch != '\r' {
            line.push(ch);
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// Compact headings leave room for form fields and supporting copy.
pub fn title(scene: &mut Scene, bounds: Rect, text: &str, scale: f32) {
    scene.heading(bounds, text, scene.colors.text, 18.0 * scale);
}

pub fn message_color(text: &str, colors: super::theme::Palette) -> [u8; 3] {
    let lower = text.to_lowercase();
    if ["error", "failed", "could not", "paused", "denied"]
        .iter()
        .any(|s| lower.contains(s))
    {
        colors.danger
    } else if [
        "warning",
        "cannot",
        "will be lost",
        "permissions",
        "more than",
    ]
    .iter()
    .any(|s| lower.contains(s))
    {
        colors.warning
    } else if ["exported", "settings applied", "deleted", "successfully"]
        .iter()
        .any(|s| lower.starts_with(s))
    {
        colors.success
    } else {
        colors.muted
    }
}

pub fn input(
    scene: &mut Scene,
    bounds: Rect,
    text: &str,
    scale: f32,
    enabled: bool,
    focused: bool,
    selected: bool,
) {
    let c = scene.colors;
    scene.rounded(
        bounds,
        5.0 * scale,
        false,
        if enabled && focused {
            c.accent
        } else {
            c.border
        },
    );
    scene.rounded(
        Rect {
            x: bounds.x + scale,
            y: bounds.y + scale,
            width: (bounds.width - 2.0 * scale).max(0.0),
            height: (bounds.height - 2.0 * scale).max(0.0),
        },
        4.0 * scale,
        false,
        c.surface,
    );
    if selected && !text.is_empty() {
        scene.rounded(
            Rect {
                x: bounds.x + 12.0 * scale,
                y: bounds.y + (bounds.height - 20.0 * scale) / 2.0,
                width: (text.chars().count() as f32 * 8.0 * scale)
                    .min((bounds.width - 24.0 * scale).max(0.0)),
                height: 20.0 * scale,
            },
            2.0 * scale,
            false,
            c.hover,
        );
    }
    scene.label(
        Rect {
            x: bounds.x + 12.0 * scale,
            y: bounds.y + (bounds.height - 20.0 * scale) / 2.0,
            width: (bounds.width - 24.0 * scale).max(0.0),
            height: 20.0 * scale,
        },
        text,
        if enabled { c.text } else { c.muted },
    );
    let label = scene.labels.last_mut().unwrap();
    label.editable = enabled;
    label.caret = enabled && focused;
}

pub fn panel(scene: &mut Scene, bounds: Rect, scale: f32) {
    scene.rounded(bounds, 6.0 * scale, false, scene.colors.border);
    scene.rounded(
        Rect {
            x: bounds.x + scale,
            y: bounds.y + scale,
            width: bounds.width - 2.0 * scale,
            height: bounds.height - 2.0 * scale,
        },
        5.0 * scale,
        false,
        scene.colors.surface,
    );
}

/// Non-interactive, window-bounded tooltip shared by native chrome controls.
pub fn tooltip(scene: &mut Scene, text: &str, anchor: (f32, f32), window: (f32, f32), scale: f32) {
    let width = (text.chars().count() as f32 * 7.5 + 20.0).min((window.0 - 16.0).max(1.0));
    let x = anchor.0.clamp(8.0, (window.0 - width - 8.0).max(8.0));
    let y = anchor.1.clamp(8.0, (window.1 - 36.0).max(8.0));
    let bounds = Rect {
        x: x * scale,
        y: y * scale,
        width: width * scale,
        height: 28.0 * scale,
    };
    let labels = scene.labels.len();
    let icons = scene.icons.len();
    panel(scene, bounds, scale);
    scene.obscure_labels(labels, bounds);
    scene.obscure_icons(icons, bounds);
    scene.label(
        Rect {
            x: (x + 9.0) * scale,
            y: (y + 4.0) * scale,
            width: (width - 18.0) * scale,
            height: 22.0 * scale,
        },
        text,
        scene.colors.text,
    );
}
pub fn button(
    scene: &mut Scene,
    bounds: Rect,
    text: &str,
    scale: f32,
    enabled: bool,
    focused: bool,
    primary: bool,
) {
    let c = scene.colors;
    if enabled && focused {
        scene.rounded(bounds, 3.0 * scale, false, c.accent);
    }
    let inner = Rect {
        x: bounds.x + scale,
        y: bounds.y + scale,
        width: bounds.width - 2.0 * scale,
        height: bounds.height - 2.0 * scale,
    };
    scene.rounded(
        inner,
        3.0 * scale,
        false,
        if primary && enabled {
            c.selection
        } else if focused && enabled {
            c.hover
        } else {
            c.background
        },
    );
    scene.label_centered(
        Rect {
            x: bounds.x + 7.0 * scale,
            y: bounds.y,
            width: bounds.width - 14.0 * scale,
            height: bounds.height,
        },
        text,
        if enabled { c.text } else { c.muted },
    );
}

pub fn checkbox_button(scene: &mut Scene, bounds: Rect, text: &str, scale: f32, focused: bool) {
    button(scene, bounds, "", scale, true, focused, false);
    let checked = text.starts_with("[x]");
    checkbox(
        scene,
        Rect {
            x: bounds.x + 8.0 * scale,
            y: bounds.y + (bounds.height - 14.0 * scale) / 2.0,
            width: 14.0 * scale,
            height: 14.0 * scale,
        },
        checked,
    );
    scene.label(
        Rect {
            x: bounds.x + 30.0 * scale,
            y: bounds.y + (bounds.height - 20.0 * scale) / 2.0,
            width: bounds.width - 38.0 * scale,
            height: 20.0 * scale,
        },
        text.get(4..).unwrap_or(text),
        scene.colors.text,
    );
}
