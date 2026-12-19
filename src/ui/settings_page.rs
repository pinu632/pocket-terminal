use super::{
    chrome::{Rect, Scene},
    icons::ActionIcon,
    settings::{Field, Section},
    tabs::{Action, BAR_HEIGHT},
};
use winit::keyboard::{Key, ModifiersState, NamedKey};

pub(crate) struct SettingRow {
    pub section: Section,
    pub title: String,
    pub description: String,
    pub value: String,
    pub checked: Option<bool>,
    pub action: Action,
}

pub(crate) struct SettingsPage {
    pub active: bool,
    pub section: Section,
    pub session_scope: bool,
    pub query: String,
    pub search_focused: bool,
    search_selected: bool,
    pub editor: Option<(Field, String, bool)>,
    pub status: String,
    pub rows: Vec<SettingRow>,
    scroll: f32,
    max_scroll: f32,
    focused: Option<usize>,
}

impl Default for SettingsPage {
    fn default() -> Self {
        Self {
            active: true,
            section: Section::General,
            session_scope: false,
            query: String::new(),
            search_focused: false,
            search_selected: false,
            editor: None,
            status: "Changes are saved automatically".into(),
            rows: Vec::new(),
            scroll: 0.0,
            max_scroll: 0.0,
            focused: None,
        }
    }
}

impl SettingsPage {
    pub fn blur_for_action(&mut self, action: Option<&Action>) {
        if !matches!(action, Some(Action::SettingsSearch)) {
            self.search_focused = false;
            self.search_selected = false;
        }
        let keep_editor = match (&self.editor, action) {
            (
                Some((field, _, _)),
                Some(Action::EditSetting(next) | Action::ApplySetting(next, _)),
            ) => field == next,
            _ => false,
        };
        if !keep_editor {
            self.editor = None;
        }
    }
    pub fn section(&mut self, section: Section) {
        self.section = section;
        self.query.clear();
        self.search_focused = false;
        self.editor = None;
        self.focused = None;
        self.scroll = 0.0;
    }
    pub fn wheel(&mut self, lines: f64) {
        self.scroll = (self.scroll - lines as f32 * 28.0).clamp(0.0, self.max_scroll);
    }
    pub fn focus_search(&mut self) {
        self.search_focused = true;
        self.search_selected = !self.query.is_empty();
        self.editor = None;
    }
    pub fn selected_text(&self) -> Option<&str> {
        if let Some((_, value, true)) = &self.editor {
            Some(value)
        } else if self.search_focused && self.search_selected {
            Some(&self.query)
        } else {
            None
        }
    }
    pub fn paste(&mut self, text: &str) {
        if let Some((_, value, selected)) = &mut self.editor {
            if *selected {
                value.clear();
                *selected = false;
            }
            value.extend(
                text.chars()
                    .filter(|c| !c.is_control())
                    .take(4096usize.saturating_sub(value.len())),
            );
        } else if self.search_focused {
            if self.search_selected {
                self.query.clear();
                self.search_selected = false;
            }
            self.query.extend(
                text.chars()
                    .filter(|c| !c.is_control())
                    .take(256usize.saturating_sub(self.query.len())),
            );
            self.scroll = 0.0;
            self.focused = None;
        }
    }
    pub fn key(
        &mut self,
        key: &Key,
        text: Option<&str>,
        modifiers: ModifiersState,
    ) -> Option<Action> {
        if modifiers.control_key()
            && matches!(key, Key::Character(c) if c.eq_ignore_ascii_case("f"))
        {
            self.focus_search();
            return None;
        }
        if *key == Key::Named(NamedKey::Escape) {
            self.editor = None;
            self.search_focused = false;
            return None;
        }
        if let Some((field, value, selected)) = &mut self.editor {
            match key {
                Key::Named(NamedKey::Enter) => {
                    return Some(Action::ApplySetting(*field, value.clone()));
                }
                Key::Named(NamedKey::Backspace) => {
                    if *selected {
                        value.clear();
                    } else {
                        value.pop();
                    }
                    *selected = false;
                }
                Key::Character(c) if modifiers.control_key() && c.eq_ignore_ascii_case("a") => {
                    *selected = true
                }
                _ if !modifiers.control_key() && !modifiers.super_key() => {
                    if let Some(text) = text {
                        self.paste(text);
                    }
                }
                _ => {}
            }
            return None;
        }
        if self.search_focused {
            match key {
                Key::Named(NamedKey::Backspace) => {
                    if self.search_selected {
                        self.query.clear();
                        self.search_selected = false;
                    } else {
                        self.query.pop();
                    }
                    self.scroll = 0.0;
                    self.focused = None;
                }
                Key::Character(c) if modifiers.control_key() && c.eq_ignore_ascii_case("a") => {
                    self.search_selected = true;
                }
                Key::Named(NamedKey::Tab | NamedKey::Enter | NamedKey::ArrowDown) => {
                    self.search_focused = false;
                    self.focused = Some(0);
                }
                _ if !modifiers.control_key() && !modifiers.super_key() => {
                    if let Some(text) = text {
                        self.paste(text);
                    }
                }
                _ => {}
            }
            return None;
        }
        let count = self.filtered().len();
        match key {
            Key::Named(NamedKey::Tab | NamedKey::ArrowDown) => {
                let next = if modifiers.shift_key() {
                    self.focused.unwrap_or(1).saturating_sub(1)
                } else {
                    self.focused
                        .map_or(0, |i| (i + 1).min(count.saturating_sub(1)))
                };
                self.focused = Some(next);
                self.scroll = (next as f32 * 112.0 - 112.0).clamp(0.0, self.max_scroll);
            }
            Key::Named(NamedKey::ArrowUp) => {
                let next = self.focused.unwrap_or(1).saturating_sub(1);
                self.focused = Some(next);
                self.scroll = (next as f32 * 112.0 - 112.0).clamp(0.0, self.max_scroll);
            }
            Key::Named(NamedKey::PageDown) => self.wheel(-10.0),
            Key::Named(NamedKey::PageUp) => self.wheel(10.0),
            Key::Named(NamedKey::Enter | NamedKey::Space) => {
                return self
                    .focused
                    .and_then(|i| self.filtered().get(i).map(|r| r.action.clone()));
            }
            _ => {}
        }
        None
    }
    pub fn filtered(&self) -> Vec<&SettingRow> {
        let query = self.query.trim().to_lowercase();
        self.rows
            .iter()
            .filter(|row| {
                if query.is_empty() {
                    row.section == self.section
                } else {
                    let haystack = format!(
                        "{} {} {} {}",
                        row.section.label(),
                        row.title,
                        row.description,
                        row.value
                    )
                    .to_lowercase();
                    query.split_whitespace().all(|word| haystack.contains(word))
                }
            })
            .collect()
    }

    pub fn draw(
        &mut self,
        scene: &mut Scene,
        width: f32,
        height: f32,
        scale: f32,
    ) -> Vec<(Rect, Action)> {
        let colors = scene.colors.settings();
        let bg = colors.background;
        let panel = colors.surface;
        let border = colors.border;
        let text = colors.text;
        let muted = colors.muted;
        let accent = colors.accent;
        let stroke = 1.0 / scale;
        let rect = |x, y, w: f32, h: f32| Rect {
            x: x * scale,
            y: y * scale,
            width: w.max(0.0) * scale,
            height: h.max(0.0) * scale,
        };
        let mut hits = Vec::new();
        scene.fill(rect(0.0, BAR_HEIGHT, width, height - BAR_HEIGHT), bg);
        let compact = height < 540.0 || width < 600.0;
        let search_y = if compact { 52.0 } else { 98.0 };
        let scope_y = if compact { 104.0 } else { 150.0 };
        if !compact {
            ActionIcon::Gear.draw_in(scene, rect(28.0, 59.0, 26.0, 26.0), text);
            scene.heading(
                rect(66.0, 54.0, 250.0, 36.0),
                "Settings",
                text,
                24.0 * scale,
            );
            if width >= 600.0 {
                scene.label(
                    rect(width - 242.0, 64.0, 218.0, 24.0),
                    "Customize your workspace",
                    muted,
                );
            }
        }
        let search = rect(24.0, search_y, width - 48.0, 38.0);
        scene.rounded(
            search,
            5.0 * scale,
            false,
            if self.search_focused { accent } else { border },
        );
        scene.rounded(
            rect(
                24.0 + stroke,
                search_y + stroke,
                width - 48.0 - 2.0 * stroke,
                38.0 - 2.0 * stroke,
            ),
            5.0 * scale - 1.0,
            false,
            panel,
        );
        ActionIcon::Search.draw_in(scene, rect(36.0, search_y + 10.0, 18.0, 18.0), muted);
        scene.label(
            rect(64.0, search_y + 9.0, width - 186.0, 24.0),
            if self.query.is_empty() && !self.search_focused {
                "Search settings".into()
            } else {
                self.query.clone()
            },
            if self.query.is_empty() { muted } else { text },
        );
        scene.labels.last_mut().unwrap().editable = true;
        scene.labels.last_mut().unwrap().caret = self.search_focused;
        scene.label(
            rect(width - 105.0, search_y + 9.0, 70.0, 24.0),
            "Ctrl+F",
            muted,
        );
        hits.push((search, Action::SettingsSearch));
        for (x, label, session) in [(24.0, "Application", false), (148.0, "This session", true)] {
            let selected = self.session_scope == session;
            let bounds = rect(x, scope_y, 114.0, 30.0);
            scene.rounded(
                bounds,
                4.0 * scale,
                false,
                if selected { colors.selection } else { bg },
            );
            let color = if selected { text } else { muted };
            (if session {
                ActionIcon::Sessions
            } else {
                ActionIcon::Application
            })
            .draw_in(scene, rect(x + 8.0, scope_y + 7.0, 16.0, 16.0), color);
            scene.label_centered(rect(x + 28.0, scope_y, 82.0, 30.0), label, color);
            hits.push((bounds, Action::SettingsScope(session)));
        }
        let sidebar = if compact { 0.0 } else { 256.0 };
        if !compact {
            scene.fill(rect(sidebar, 198.0, stroke, height - 242.0), border);
        }
        if compact {
            let bounds = rect(width - 122.0, scope_y, 100.0, 30.0);
            scene.rounded(bounds, 4.0 * scale, false, panel);
            scene.label_centered(bounds, "Categories", accent);
            hits.push((bounds, Action::SettingsCategories));
        }
        let mut y = 204.0;
        for section in Section::ALL {
            if compact {
                break;
            }
            if self.session_scope
                && !matches!(
                    section,
                    Section::Storage | Section::Privacy | Section::History
                )
            {
                continue;
            }
            let selected = self.query.is_empty() && self.section == section;
            let bounds = rect(16.0, y, sidebar - 44.0, 36.0);
            if selected {
                scene.rounded(bounds, 4.0 * scale, false, colors.hover);
            }
            section.icon().draw_in(
                scene,
                rect(28.0, y + 9.0, 18.0, 18.0),
                if selected { text } else { muted },
            );
            scene.label_weight(
                rect(56.0, y + 8.0, sidebar - 96.0, 24.0),
                section.label(),
                if selected { text } else { muted },
                true,
            );
            hits.push((bounds, Action::SettingsSection(section)));
            y += 40.0;
        }
        if self.session_scope && !compact {
            let bounds = rect(20.0, y + 20.0, sidebar - 36.0, 40.0);
            ActionIcon::Reset.draw_in(scene, rect(28.0, y + 31.0, 18.0, 18.0), text);
            scene.label_weight(
                rect(56.0, y + 30.0, sidebar - 92.0, 20.0),
                "Reset overrides",
                text,
                true,
            );
            hits.push((bounds, Action::RemoveOverrides));
        }
        let x = sidebar + if compact { 30.0 } else { 56.0 };
        let content_width = (width - x - 30.0).clamp(90.0, 860.0);
        let rows_top = if compact { 148.0 } else { 282.0 };
        let bottom = (height - 38.0).max(rows_top);
        let count = self.filtered().len();
        self.max_scroll = (count as f32 * 112.0 - (bottom - rows_top)).max(0.0);
        self.scroll = self.scroll.clamp(0.0, self.max_scroll);
        if !compact {
            scene.heading(
                rect(x, 198.0, content_width, 36.0),
                if self.query.trim().is_empty() {
                    self.section.label().to_string()
                } else {
                    format!("Search results ({count})")
                },
                text,
                22.0 * scale,
            );
            scene.label(
                rect(x, 237.0, content_width, 24.0),
                if self.query.trim().is_empty() {
                    self.section.description()
                } else {
                    "Matching settings across all categories"
                },
                muted,
            );
        }
        if count == 0 {
            scene.label(
                rect(x, 300.0, content_width, 28.0),
                "No settings found. Try another search.",
                muted,
            );
        }
        let viewport = rect(x - 10.0, rows_top, content_width + 16.0, bottom - rows_top);
        let mut rows_scene = Scene {
            colors,
            ..Scene::default()
        };
        let first_row_hit = hits.len();
        for (index, row) in self.filtered().into_iter().enumerate() {
            let scene = &mut rows_scene;
            let y = rows_top + index as f32 * 112.0 - self.scroll;
            if y + 112.0 <= rows_top || y - 4.0 >= bottom {
                continue;
            }
            if self.focused == Some(index) {
                scene.rounded(
                    rect(x - 10.0, y - 4.0, content_width + 16.0, 106.0),
                    5.0 * scale,
                    false,
                    colors.selection,
                );
            }
            scene.label_weight(rect(x, y, content_width, 24.0), &row.title, text, true);
            scene.label(
                rect(x, y + 25.0, content_width, 24.0),
                &row.description,
                muted,
            );
            let control_width = content_width.min(if row.checked.is_some() {
                120.0
            } else if matches!(
                row.action,
                Action::ClosePreferences | Action::EditSetting(Field::CommandColorScheme)
            ) {
                520.0
            } else {
                370.0
            });
            let control = rect(x, y + 56.0, control_width, 32.0);
            if let Some(enabled) = row.checked {
                scene.rounded(
                    rect(x, y + 61.0, 20.0, 20.0),
                    2.0 * scale,
                    false,
                    if enabled { accent } else { border },
                );
                if enabled {
                    ActionIcon::Checkmark.draw_in(scene, rect(x + 2.0, y + 63.0, 16.0, 16.0), bg);
                } else {
                    scene.rounded(
                        rect(
                            x + stroke,
                            y + 61.0 + stroke,
                            20.0 - 2.0 * stroke,
                            20.0 - 2.0 * stroke,
                        ),
                        2.0 * scale - 1.0,
                        false,
                        panel,
                    );
                }
                scene.label(
                    rect(x + 30.0, y + 61.0, 86.0, 24.0),
                    if enabled { "Enabled" } else { "Disabled" },
                    text,
                );
                hits.push((control, row.action.clone()));
            } else {
                let editing = match (&self.editor, &row.action) {
                    (Some((field, value, selected)), Action::EditSetting(f)) if field == f => {
                        Some((value, *selected))
                    }
                    _ => None,
                };
                let action_button = !matches!(
                    row.action,
                    Action::EditSetting(_) | Action::DefaultShell | Action::ClosePreferences
                );
                scene.rounded(
                    control,
                    4.0 * scale,
                    false,
                    if editing.is_some() { accent } else { border },
                );
                scene.rounded(
                    rect(
                        x + stroke,
                        y + 56.0 + stroke,
                        control_width - 2.0 * stroke,
                        32.0 - 2.0 * stroke,
                    ),
                    4.0 * scale - 1.0,
                    false,
                    if editing.is_some_and(|(_, selected)| selected) {
                        colors.selection
                    } else {
                        panel
                    },
                );
                let value = if let Some((value, _)) = editing {
                    value.clone()
                } else if action_button {
                    "Open".into()
                } else if row.value.is_empty() {
                    "Use shell profile default".into()
                } else {
                    row.value.clone()
                };
                if action_button {
                    let icon =
                        ActionIcon::settings_action(&row.action).unwrap_or(ActionIcon::Right);
                    let center = x + control_width / 2.0;
                    icon.draw_in(scene, rect(center - 32.0, y + 64.0, 16.0, 16.0), text);
                    scene.label_centered(rect(center - 8.0, y + 56.0, 40.0, 32.0), value, text);
                } else {
                    let scheme = if control_width >= 240.0
                        && row.action == Action::EditSetting(Field::CommandColorScheme)
                    {
                        crate::session::command_colors::SCHEMES
                            .iter()
                            .find(|scheme| scheme.name == row.value)
                    } else {
                        None
                    };
                    if let Some(scheme) = scheme {
                        for (i, color) in scheme
                            .colors(colors.background == [246; 3])
                            .into_iter()
                            .enumerate()
                        {
                            scene.rounded(
                                rect(
                                    x + control_width - 104.0 + (i % 5) as f32 * 14.0,
                                    y + 62.0 + (i / 5) as f32 * 12.0,
                                    10.0,
                                    9.0,
                                ),
                                2.0 * scale,
                                false,
                                color,
                            );
                        }
                    }
                    scene.label(
                        rect(
                            x + 10.0,
                            y + 62.0,
                            control_width - if scheme.is_some() { 122.0 } else { 42.0 },
                            24.0,
                        ),
                        value,
                        text,
                    );
                    let label = scene.labels.last_mut().unwrap();
                    label.editable = matches!(row.action, Action::EditSetting(field) if field.choices().is_empty());
                    label.caret = editing.is_some();
                }
                hits.push((control, row.action.clone()));
                if editing.is_some() {
                    let save = rect(x + control_width - 34.0, y + 57.0, 33.0, 30.0);
                    scene.label_centered(save, "OK", colors.success);
                    if let Some((field, value, _)) = &self.editor {
                        hits.push((save, Action::ApplySetting(*field, value.clone())));
                    }
                } else if matches!(row.action, Action::EditSetting(f) if !f.choices().is_empty())
                    || row.action == Action::DefaultShell
                    || row.action == Action::ClosePreferences
                {
                    ActionIcon::ChevronDown.draw_in(
                        scene,
                        rect(x + control_width - 26.0, y + 65.0, 14.0, 14.0),
                        muted,
                    );
                }
            }
        }
        rows_scene.clip_to(viewport);
        scene.append(rows_scene);
        for (bounds, action) in hits.split_off(first_row_hit) {
            if let Some(bounds) = bounds.intersection(viewport) {
                hits.push((bounds, action));
            }
        }
        if self.max_scroll > 0.0 && bottom > rows_top {
            let track = bottom - rows_top;
            let thumb = (track * track / (count as f32 * 112.0))
                .max(24.0)
                .min(track);
            let top = rows_top + (track - thumb) * self.scroll / self.max_scroll;
            scene.rounded(
                rect(width - 10.0, top, 4.0, thumb),
                2.0 * scale,
                false,
                colors.muted,
            );
        }
        scene.fill(rect(0.0, height - 36.0, width, 36.0), panel);
        scene.label(
            rect(24.0, height - 28.0, width - 48.0, 24.0),
            &self.status,
            muted,
        );
        hits
    }
}
