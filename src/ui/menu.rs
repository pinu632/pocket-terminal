use super::{
    chrome::{Rect, Scene},
    icons::{ActionIcon, ApiIcon, MenuIcon, ShellIcon},
    tabs::{Action, BAR_HEIGHT},
};
use std::time::{Duration, Instant};
use winit::keyboard::{Key, NamedKey};

const OPEN_DURATION: Duration = Duration::from_millis(150);

pub(crate) struct MenuItem {
    pub label: String,
    pub action: Action,
    icon: Option<MenuIcon>,
    pub default: bool,
    shortcut: Option<&'static str>,
    destructive: bool,
}

impl MenuItem {
    pub fn profile(label: String, icon: ShellIcon, default: bool, index: usize) -> Self {
        Self {
            label,
            action: Action::Profile(index),
            icon: Some(MenuIcon::Shell(icon)),
            default,
            shortcut: None,
            destructive: false,
        }
    }
}

pub(crate) enum DetailTone {
    Text,
    Muted,
    Success,
    Warning,
    Danger,
}

pub(crate) struct Menu {
    items: Vec<MenuItem>,
    selected: usize,
    first: usize,
    profiles: bool,
    anchor: (f32, f32),
    bounds: Option<Rect>,
    opened_at: Option<Instant>,
    opening_finished: bool,
    heading: Option<String>,
    details: Vec<(String, DetailTone)>,
    width: Option<f32>,
}

impl Menu {
    pub fn is_profile_menu(&self) -> bool {
        self.profiles
    }

    pub fn mark_current(&mut self, mut current: impl FnMut(&Action) -> bool) {
        for item in &mut self.items {
            item.default = current(&item.action);
        }
        self.selected = self.items.iter().position(|item| item.default).unwrap_or(0);
    }
    pub fn choices(
        items: Vec<(String, Action)>,
        anchor: (f32, f32),
        width: f32,
        selected: usize,
    ) -> Self {
        let mut menu = Self::actions(items, anchor);
        if let Some(item) = menu.items.get_mut(selected) {
            item.default = true;
            menu.selected = selected;
        }
        menu.width = Some(width);
        menu
    }
    pub fn actions(items: Vec<(String, Action)>, anchor: (f32, f32)) -> Self {
        Self::new(
            items
                .into_iter()
                .map(|(label, action)| {
                    let shortcut = match &action {
                        Action::New => Some("Ctrl+Shift+T"),
                        Action::Profiles => Some("Ctrl+Shift+P"),
                        Action::Curl(crate::curl::CurlAction::Open) => Some("Ctrl+Shift+U"),
                        Action::Rename(_) => Some("Ctrl+Shift+R"),
                        Action::Duplicate(_) => Some("Ctrl+Shift+D"),
                        Action::Close(_) => Some("Ctrl+Shift+W"),
                        Action::Move(_, -1) => Some("Ctrl+Shift+Left"),
                        Action::Move(_, 1) => Some("Ctrl+Shift+Right"),
                        _ => None,
                    };
                    let icon = match &action {
                        Action::Profiles => Some(MenuIcon::Shell(ShellIcon::Terminal)),
                        Action::Curl(crate::curl::CurlAction::Open) => {
                            Some(MenuIcon::Api(ApiIcon::Api))
                        }
                        _ => match &action {
                            Action::Settings => Some(ActionIcon::Gear),
                            Action::New => Some(ActionIcon::Plus),
                            Action::Rename(_) => Some(ActionIcon::Pencil),
                            Action::Duplicate(_) => Some(ActionIcon::Copy),
                            Action::Directory(_) => Some(ActionIcon::Folder),
                            Action::History(_) => Some(ActionIcon::History),
                            Action::Pin(_) => Some(ActionIcon::Pin),
                            Action::Color(_) => Some(ActionIcon::Appearance),
                            Action::Move(_, -1) => Some(ActionIcon::Left),
                            Action::Move(_, 1) => Some(ActionIcon::Right),
                            Action::Close(_) => Some(ActionIcon::Close),
                            Action::CloseOthers(_) | Action::CloseRight(_) => {
                                Some(ActionIcon::CloseTabs)
                            }
                            Action::Details(_) => Some(ActionIcon::Info),
                            _ => ActionIcon::settings_action(&action),
                        }
                        .map(MenuIcon::Action),
                    };
                    MenuItem {
                        label,
                        destructive: matches!(
                            &action,
                            Action::DeleteNamed(..)
                                | Action::DeleteArchive(..)
                                | Action::StopSession(..)
                                | Action::ManageHistory(
                                    _,
                                    pocket_terminal_protocol::HistoryOperation::DeleteOutput
                                        | pocket_terminal_protocol::HistoryOperation::DeleteCommands
                                        | pocket_terminal_protocol::HistoryOperation::DeleteCommand(
                                            _
                                        )
                                        | pocket_terminal_protocol::HistoryOperation::DeleteAll,
                                    _
                                )
                        ),
                        action,
                        icon,
                        default: false,
                        shortcut,
                    }
                })
                .collect(),
            anchor,
            false,
        )
    }
    pub fn profiles(items: Vec<MenuItem>, anchor: (f32, f32)) -> Self {
        let mut items = items;
        items.push(MenuItem {
            label: "API Client".into(),
            action: Action::Curl(crate::curl::CurlAction::Open),
            icon: Some(MenuIcon::Api(ApiIcon::Api)),
            default: false,
            shortcut: Some("Ctrl+Shift+U"),
            destructive: false,
        });
        for (label, action) in [
            ("Workspaces", Action::Workspaces),
            ("Open child directories", Action::Children),
            ("Broadcast command", Action::Broadcast),
        ] {
            items.push(MenuItem {
                label: label.into(),
                action,
                icon: Some(MenuIcon::Action(ActionIcon::Folder)),
                default: false,
                shortcut: None,
                destructive: false,
            });
        }
        items.push(MenuItem {
            label: "Settings".into(),
            action: Action::Settings,
            icon: Some(MenuIcon::Action(ActionIcon::Gear)),
            default: false,
            shortcut: Some("Ctrl+,"),
            destructive: false,
        });
        Self::new(items, anchor, true)
    }
    pub fn confirmation(count: usize, window: bool, unsaved: bool, anchor: (f32, f32)) -> Self {
        let heading = if unsaved {
            "Unsaved changes will be lost".into()
        } else if window {
            "Close window? Workspace will be saved".into()
        } else if count == 1 {
            "Close this tab?".into()
        } else {
            format!("Close {count} tabs?")
        };
        let label = if unsaved {
            "Close without saving"
        } else if window {
            "Save & ask shells to exit"
        } else {
            "Ask shells to exit & close"
        };
        let mut items = vec![
            MenuItem {
                label: label.into(),
                action: Action::Confirm,
                icon: None,
                default: false,
                shortcut: Some("Enter"),
                destructive: !window || unsaved,
            },
            MenuItem {
                label: "Cancel".into(),
                action: Action::Cancel,
                icon: None,
                default: false,
                shortcut: Some("Esc"),
                destructive: false,
            },
        ];
        if !unsaved {
            items.insert(
                0,
                MenuItem {
                    label: "Keep sessions running".into(),
                    action: Action::KeepRunning,
                    icon: None,
                    default: false,
                    shortcut: None,
                    destructive: false,
                },
            );
            if !window {
                items.insert(
                    2,
                    MenuItem {
                        label: "Force terminate selected sessions".into(),
                        action: Action::ForceClose,
                        icon: None,
                        default: false,
                        shortcut: None,
                        destructive: true,
                    },
                );
            }
            items.push(MenuItem {
                label: "Always keep running for this kind of close".into(),
                action: Action::RememberClose(true),
                icon: None,
                default: false,
                shortcut: None,
                destructive: false,
            });
            items.push(MenuItem {
                label: "Always ask shells to exit for this kind of close".into(),
                action: Action::RememberClose(false),
                icon: None,
                default: false,
                shortcut: None,
                destructive: true,
            });
        }
        let mut menu = Self::new(items, anchor, false);
        menu.heading = Some(heading);
        menu
    }
    fn new(items: Vec<MenuItem>, anchor: (f32, f32), profiles: bool) -> Self {
        let selected = items.iter().position(|item| item.default).unwrap_or(0);
        Self {
            items,
            selected,
            first: 0,
            profiles,
            anchor,
            bounds: None,
            opened_at: None,
            opening_finished: false,
            heading: None,
            details: Vec::new(),
            width: None,
        }
    }

    pub fn set_details(&mut self, details: Vec<(String, DetailTone)>) {
        self.details = details;
    }

    pub fn key(&mut self, key: &Key) -> Option<Action> {
        if self.items.is_empty() {
            return None;
        }
        match key {
            Key::Named(NamedKey::ArrowDown) => {
                self.selected = (self.selected + 1) % self.items.len()
            }
            Key::Named(NamedKey::ArrowUp) => {
                self.selected = (self.selected + self.items.len() - 1) % self.items.len()
            }
            Key::Named(NamedKey::Home) => self.selected = 0,
            Key::Named(NamedKey::End) => self.selected = self.items.len() - 1,
            Key::Named(NamedKey::Enter) => return Some(self.items[self.selected].action.clone()),
            _ => {}
        }
        None
    }
    pub fn wheel(&mut self, lines: f64) {
        if self.items.is_empty() {
            return;
        }
        self.selected = if lines > 0.0 {
            self.selected.saturating_sub(1)
        } else {
            (self.selected + 1).min(self.items.len() - 1)
        };
    }
    pub fn hover(&mut self, action: &Action) -> bool {
        if let Some(index) = self.items.iter().position(|item| &item.action == action) {
            let changed = self.selected != index;
            self.selected = index;
            return changed;
        }
        false
    }
    pub fn outside(&self, x: f64, y: f64) -> bool {
        self.bounds.is_some_and(|bounds| !bounds.contains(x, y))
    }
    pub fn bounds(&self) -> Option<Rect> {
        self.bounds
    }

    pub fn is_animating(&self) -> bool {
        !self.opening_finished
    }

    pub fn draw(
        &mut self,
        scene: &mut Scene,
        width: f32,
        height: f32,
        scale: f32,
    ) -> Vec<(Rect, Action)> {
        let colors = scene.colors;
        let scheme_menu = self.items.iter().any(|item| {
            matches!(
                item.action,
                Action::ApplySetting(super::settings::Field::CommandColorScheme, _)
            )
        });
        let panel_width = self
            .width
            .unwrap_or(if self.profiles { 320.0_f32 } else { 480.0_f32 })
            .min((width - 24.0).max(1.0));
        let row_height = if scheme_menu { 104.0 } else { 36.0 };
        let heading_lines = self
            .heading
            .as_ref()
            .map(|heading| {
                super::dialog::wrap_text(heading, ((panel_width - 32.0) / 9.0).max(1.0) as usize)
            })
            .unwrap_or_default();
        let detail_columns = ((panel_width - 32.0) / 7.5).max(1.0) as usize;
        let detail_rows: Vec<_> = self
            .details
            .iter()
            .flat_map(|(text, tone)| {
                let mut lines = super::dialog::wrap_text(text, detail_columns);
                if lines.len() > 2 {
                    lines.truncate(2);
                    if let Some(last) = lines.last_mut() {
                        last.pop();
                        last.push('\u{2026}');
                    }
                }
                lines.into_iter().map(move |line| (line, tone))
            })
            .collect();
        let title_height = if heading_lines.is_empty() {
            0.0
        } else {
            12.0 + heading_lines.len() as f32 * 26.0
        };
        let heading_height = title_height
            + if detail_rows.is_empty() {
                0.0
            } else {
                8.0 + detail_rows.len() as f32 * 18.0
            };
        let overhead = 12.0 + heading_height;
        let visible = (((height - BAR_HEIGHT - 20.0 - overhead) / row_height)
            .floor()
            .max(1.0) as usize)
            .min(self.items.len().max(1));
        if self.selected < self.first {
            self.first = self.selected;
        }
        if self.selected >= self.first + visible {
            self.first = self.selected + 1 - visible;
        }
        self.first = self.first.min(self.items.len().saturating_sub(visible));
        let panel_height = overhead + visible as f32 * row_height;
        let x = self
            .anchor
            .0
            .clamp(12.0, (width - panel_width - 12.0).max(12.0));
        let y = self.anchor.1.clamp(
            BAR_HEIGHT + 8.0,
            (height - panel_height - 12.0).max(BAR_HEIGHT + 8.0),
        );
        // Time-based ease-out keeps the slide consistent across refresh rates.
        // Start on the first painted frame rather than while awaiting redraw.
        let now = Instant::now();
        let started = *self.opened_at.get_or_insert(now);
        let progress = (now.saturating_duration_since(started).as_secs_f32()
            / OPEN_DURATION.as_secs_f32())
        .clamp(0.0, 1.0);
        self.opening_finished = progress >= 1.0;
        let y = y - 8.0 * (1.0 - progress).powi(3);
        let rect = |x, y, width, height| Rect {
            x: x * scale,
            y: y * scale,
            width: width * scale,
            height: height * scale,
        };
        let bounds = rect(x, y, panel_width, panel_height);
        self.bounds = Some(bounds);
        scene.rounded(bounds, 8.0 * scale, false, colors.border);
        let stroke = 1.0 / scale;
        scene.rounded(
            rect(
                x + stroke,
                y + stroke,
                panel_width - 2.0 * stroke,
                panel_height - 2.0 * stroke,
            ),
            8.0 * scale - 1.0,
            false,
            colors.surface,
        );
        for (row, heading) in heading_lines.iter().enumerate() {
            super::dialog::title(
                scene,
                rect(
                    x + 16.0,
                    y + 10.0 + row as f32 * 26.0,
                    panel_width - 32.0,
                    26.0,
                ),
                heading,
                scale,
            );
        }
        for (row, (line, tone)) in detail_rows.iter().enumerate() {
            let color = match tone {
                DetailTone::Text => colors.text,
                DetailTone::Muted => colors.muted,
                DetailTone::Success => colors.success,
                DetailTone::Warning => colors.warning,
                DetailTone::Danger => colors.danger,
            };
            scene.label(
                rect(
                    x + 16.0,
                    y + title_height + 6.0 + row as f32 * 18.0,
                    panel_width - 32.0,
                    18.0,
                ),
                line,
                color,
            );
            scene.labels.last_mut().unwrap().size = Some(13.0 * scale);
        }
        let mut hits = Vec::with_capacity(visible);
        for (index, item) in self.items.iter().enumerate().skip(self.first).take(visible) {
            let row_y = y + heading_height + 6.0 + (index - self.first) as f32 * row_height;
            let row = rect(x + 5.0, row_y, panel_width - 10.0, row_height);
            if index == self.selected {
                scene.rounded(row, 4.0 * scale, false, colors.hover);
            }
            let label_x = if let Some(icon) = item.icon {
                icon.draw(scene, (x + 14.0) * scale, (row_y + 8.0) * scale, scale);
                x + 44.0
            } else {
                x + 16.0
            };
            let shortcut_width = if item.shortcut.is_some_and(|text| text.contains('+')) {
                152.0_f32
            } else {
                48.0
            }
            .min((panel_width - 48.0).max(0.0));
            scene.label_weight(
                rect(
                    label_x,
                    row_y + 8.0,
                    (panel_width
                        - (label_x - x)
                        - 16.0
                        - if item.shortcut.is_some() {
                            shortcut_width + 16.0
                        } else if item.default {
                            28.0
                        } else {
                            0.0
                        })
                    .max(0.0),
                    22.0,
                ),
                &item.label,
                if item.destructive {
                    colors.danger
                } else if item.action == Action::KeepRunning {
                    colors.success
                } else {
                    colors.text
                },
                item.default,
            );
            if item.default && item.shortcut.is_none() {
                ActionIcon::Checkmark.draw_in(
                    scene,
                    rect(x + panel_width - 32.0, row_y + 10.0, 16.0, 16.0),
                    colors.accent,
                );
            }
            if let Action::ApplySetting(super::settings::Field::CommandColorScheme, key) =
                &item.action
            {
                if let Some(scheme) = crate::session::command_colors::find(key) {
                    let palette = scheme.colors(colors.background == [246; 3]);
                    let cell = (panel_width - 32.0) / 5.0;
                    for (i, (name, color)) in crate::session::command_colors::ROLES
                        .iter()
                        .zip(palette)
                        .enumerate()
                    {
                        let sx = x + 16.0 + (i % 5) as f32 * cell;
                        let sy = row_y + 34.0 + (i / 5) as f32 * 32.0;
                        scene.rounded(
                            rect(sx, sy, (cell - 8.0).min(30.0), 8.0),
                            2.0 * scale,
                            false,
                            color,
                        );
                        scene.label(rect(sx, sy + 10.0, cell - 6.0, 20.0), *name, colors.muted);
                    }
                } else {
                    scene.label(
                        rect(x + 16.0, row_y + 42.0, panel_width - 32.0, 24.0),
                        "Use the shell's own syntax colors",
                        colors.muted,
                    );
                }
            }
            if let Some(shortcut) = item.shortcut {
                scene.label_right(
                    rect(
                        x + panel_width - 16.0 - shortcut_width,
                        row_y + 8.0,
                        shortcut_width,
                        22.0,
                    ),
                    shortcut,
                    colors.muted,
                );
            }
            hits.push((row, item.action.clone()));
        }
        hits
    }
}
