use super::{
    caption,
    chrome::{Rect, Scene},
    icons::{ActionIcon, ApiIcon, ShellIcon},
    menu::{Menu, MenuItem},
};
use crate::workspace::TabId;
use winit::keyboard::{Key, ModifiersState, NamedKey};

pub(crate) const BAR_HEIGHT: f32 = 40.0;
const TAB_TOP: f32 = 6.0;
pub(super) const TAB_CENTER: f32 = (BAR_HEIGHT + TAB_TOP) / 2.0;
const CONTROL_TOP: f32 = TAB_CENTER - 14.0;
pub(crate) const COLORS: [[u8; 3]; 6] = [
    [112, 156, 238],
    [93, 196, 143],
    [229, 171, 80],
    [191, 133, 232],
    [231, 120, 139],
    [94, 196, 212],
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Curl(crate::curl::CurlAction),
    Children,
    Workspaces,
    SaveNamed,
    Named(uuid::Uuid),
    NamedMenu(uuid::Uuid),
    RenameNamed(uuid::Uuid),
    DuplicateNamed(uuid::Uuid),
    DeleteNamed(uuid::Uuid, bool),
    FavoriteNamed(uuid::Uuid),
    StartupNamed(uuid::Uuid),
    RunStartup(uuid::Uuid),
    Broadcast,
    Dialog(super::dialog::DialogAction),
    Select(TabId),
    New,
    NewPrivate,
    Settings,
    SettingsSearch,
    SettingsCategories,
    DefaultShell,
    ApplySetting(super::settings::Field, String),
    SettingsScope(bool),
    RemoveOverrides,
    Archives,
    ArchiveMenu(crate::session::SessionId),
    DeleteArchive(crate::session::SessionId, bool),
    ManageHistory(
        Option<crate::session::SessionId>,
        pocket_terminal_protocol::HistoryOperation,
        bool,
    ),
    SettingsSection(super::settings::Section),
    EditSetting(super::settings::Field),
    ToggleSetting(super::settings::Toggle),
    DefaultProfile(usize),
    StorageUsage,
    CleanupStorage,
    HostDiagnostics,
    ExportDiagnostics,
    PrivacyInfo,
    Profile(usize),
    Profiles,
    Close(TabId),
    CloseOthers(TabId),
    CloseRight(TabId),
    Rename(TabId),
    Duplicate(TabId),
    Directory(TabId),
    Pin(TabId),
    Color(TabId),
    Move(TabId, isize),
    Page(isize),
    Details(TabId),
    History(TabId),
    InsertHistory(String),
    Submit,
    Confirm,
    KeepRunning,
    ForceClose,
    Detached,
    Recent,
    Reattach(crate::session::SessionId),
    SessionMenu(crate::session::SessionId),
    SessionInfo(crate::session::SessionId),
    StopSession(crate::session::SessionId, bool),
    ClosePreferences,
    SetClosePreference(bool, pocket_terminal_protocol::ClosePolicy),
    RememberClose(bool),
    Cancel,
    Minimize,
    Maximize,
    CloseWindow,
}

#[derive(Clone, Copy)]
pub(crate) enum EditKind {
    SaveNamed,
    RenameNamed(uuid::Uuid),
    StartupNamed(uuid::Uuid),
    DiscoveryDepth,
    DiscoveryExclusions,
    Rename(TabId),
    Directory(TabId),
    Setting(super::settings::Field),
}

// Only one overlay is active; keep dialog ownership inline with the other overlays.
#[allow(clippy::large_enum_variant)]
pub(crate) enum Overlay {
    Dialog(super::dialog::Dialog),
    Menu(Menu),
    Edit {
        kind: EditKind,
        value: String,
        selected: bool,
    },
    Confirm {
        tabs: Vec<TabId>,
        window: bool,
        unsaved: bool,
        menu: Menu,
    },
    Notice(String),
}

pub(crate) struct TabDisplay {
    pub id: TabId,
    pub name: String,
    pub icon: ShellIcon,
    pub active: bool,
    pub pinned: bool,
    pub color: usize,
    pub status: &'static str,
    pub unread: bool,
}

#[derive(Default)]
pub(crate) struct TabsUi {
    pub curl_suggestion: bool,
    pub(super) curl_hint_started: Option<std::time::Instant>,
    curl_command_line: String,
    curl_hint_dismissed: bool,
    pub theme: u8,
    pub settings: Option<super::settings_page::SettingsPage>,
    pub maximized: bool,
    pub overlay: Option<Overlay>,
    pub api_width: f32,
    pub api_divider_drag: bool,
    pub api_terminal_focus: bool,
    pub first: usize,
    pub drag: Option<(TabId, f64)>,
    hits: Vec<(Rect, Action)>,
    text_inputs: Vec<Rect>,
    tab_hits: Vec<(Rect, TabId)>,
    scale: f32,
    visible_count: usize,
    pointer: Option<(f64, f64)>,
    wheel_remainder: f64,
    notice_scroll: usize,
    notice_message: String,
    tooltip: Option<(Action, std::time::Instant)>,
    profile_anchor: (f32, f32),
}

impl TabsUi {
    pub fn api_docked(&self) -> bool {
        matches!(&self.overlay, Some(Overlay::Dialog(d)) if matches!(d.kind, super::dialog::Kind::Curl))
    }

    pub fn api_dock_width(&self, width: f32) -> f32 {
        if !self.api_docked() {
            return 0.0;
        }
        if width < 680.0 {
            return width;
        }
        let preferred = if self.api_width > 0.0 {
            self.api_width
        } else {
            width * 0.55
        };
        preferred.clamp(420.0, width - 200.0)
    }

    pub fn api_divider_at(&self, x: f64, y: f64, width: f32, scale: f32) -> bool {
        let pane = self.api_dock_width(width);
        pane > 0.0
            && pane < width
            && y >= f64::from(BAR_HEIGHT * scale)
            && (x - f64::from((width - pane) * scale)).abs() <= f64::from(5.0 * scale)
    }

    pub fn api_terminal_at(&self, x: f64, y: f64, width: f32, scale: f32) -> bool {
        self.api_docked()
            && x < f64::from((width - self.api_dock_width(width) - 3.0).max(0.0) * scale)
            && y >= f64::from(BAR_HEIGHT * scale)
    }

    pub fn curl_command_line(&mut self, line: String) {
        if !crate::curl::suggests_builder(&line) {
            self.curl_hint_dismissed = false;
        }
        self.curl_command_line = line;
        let visible =
            !self.curl_hint_dismissed && crate::curl::suggests_builder(&self.curl_command_line);
        if visible && !self.curl_suggestion {
            self.curl_hint_started = Some(std::time::Instant::now());
        }
        self.curl_suggestion = visible;
    }
    pub fn dismiss_curl_suggestion(&mut self) {
        self.curl_hint_dismissed = true;
        self.curl_suggestion = false;
    }
    fn draw_curl_hint(&mut self, scene: &mut Scene, width: f32, height: f32, scale: f32) {
        let elapsed = self
            .curl_hint_started
            .map_or(1.0, |started| started.elapsed().as_secs_f32() / 0.230)
            .min(1.0);
        let eased = 1.0 - (1.0 - elapsed).powi(3);
        let card_w = (width - 24.0).clamp(120.0, 320.0);
        let x = -(card_w + 12.0) + (card_w + 24.0) * eased;
        let y = height - 64.0;
        let rect = |left: f32, top: f32, w: f32, h: f32| Rect {
            x: (x + left) * scale,
            y: (y + top) * scale,
            width: w * scale,
            height: h * scale,
        };
        let card = rect(0.0, 0.0, card_w, 48.0);
        let close = rect(card_w - 42.0, 10.0, 28.0, 28.0);
        let c = scene.colors.settings();
        let accent = if c.surface[0] > 128 {
            [37, 99, 235]
        } else {
            [96, 165, 250]
        };
        let hover = self
            .pointer
            .is_some_and(|(x, y)| card.contains(x, y) && !close.contains(x, y));
        let mut hint = Scene {
            colors: c,
            ..Scene::default()
        };
        hint.rounded(card, 9.0 * scale, false, c.border);
        hint.rounded(
            rect(1.0, 1.0, card_w - 2.0, 46.0),
            8.0 * scale,
            false,
            if hover { c.hover } else { c.surface },
        );
        let icon_bg = std::array::from_fn(|i| {
            ((u16::from(c.surface[i]) * 5 + u16::from(accent[i])) / 6) as u8
        });
        hint.rounded(rect(10.0, 8.0, 32.0, 32.0), 7.0 * scale, false, icon_bg);
        ApiIcon::Api.draw_in(&mut hint, rect(17.0, 15.0, 18.0, 18.0), accent);
        hint.label_weight(
            rect(54.0, 14.0, (card_w - 146.0).max(1.0), 20.0),
            "Open API Client",
            c.text,
            true,
        );
        if card_w >= 260.0 {
            let key = rect(card_w - 86.0, 13.0, 30.0, 22.0);
            hint.rounded(key, 4.0 * scale, false, c.background);
            hint.label_centered(key, "F2", c.muted);
            hint.labels.last_mut().unwrap().bold = false;
        }
        if self.pointer.is_some_and(|(x, y)| close.contains(x, y)) {
            hint.rounded(close, 5.0 * scale, false, c.hover);
        }
        ApiIcon::Close.draw_in(&mut hint, rect(card_w - 36.0, 16.0, 16.0, 16.0), c.muted);
        let viewport = Rect {
            x: 0.0,
            y: BAR_HEIGHT * scale,
            width: width * scale,
            height: (height - BAR_HEIGHT).max(0.0) * scale,
        };
        hint.clip_to(viewport);
        scene.append(hint);
        if let Some(card) = card.intersection(viewport) {
            self.hits
                .push((card, Action::Curl(crate::curl::CurlAction::Open)));
        }
        if let Some(close) = close.intersection(viewport) {
            self.hits.push((
                close,
                Action::Curl(crate::curl::CurlAction::DismissSuggestion),
            ));
        }
    }
    pub fn text_input_at(&self, x: f64, y: f64) -> bool {
        self.text_inputs.iter().any(|bounds| bounds.contains(x, y))
    }
    pub fn settings_active(&self) -> bool {
        self.settings.as_ref().is_some_and(|page| page.active)
    }
    pub fn is_animating(&self) -> bool {
        (self.curl_suggestion
            && self.overlay.is_none()
            && !self.settings_active()
            && self
                .curl_hint_started
                .is_some_and(|started| started.elapsed() < std::time::Duration::from_millis(230)))
            || matches!(&self.overlay, Some(Overlay::Menu(menu) | Overlay::Confirm {menu,..}) if menu.is_animating())
            || matches!(&self.overlay, Some(Overlay::Dialog(d)) if matches!(d.kind, super::dialog::Kind::Curl) && d.curl_ui.animating())
    }
    pub fn confirm(&mut self, tabs: Vec<TabId>, window: bool, unsaved: bool) {
        let x = self
            .pointer
            .map(|(x, _)| x as f32 / self.scale.max(1.0))
            .unwrap_or(12.0);
        let menu = Menu::confirmation(tabs.len(), window, unsaved, (x, BAR_HEIGHT + 8.0));
        self.overlay = Some(Overlay::Confirm {
            tabs,
            window,
            unsaved,
            menu,
        });
    }

    pub fn menu(&mut self, items: Vec<(String, Action)>) {
        let anchor = self
            .pointer
            .map(|(x, y)| {
                (
                    x as f32 / self.scale.max(1.0),
                    y as f32 / self.scale.max(1.0),
                )
            })
            .unwrap_or((12.0, BAR_HEIGHT + 8.0));
        self.overlay = Some(Overlay::Menu(Menu::actions(items, anchor)));
    }

    pub fn profile_menu(&mut self, items: Vec<MenuItem>) {
        self.overlay = Some(Overlay::Menu(Menu::profiles(items, self.profile_anchor)));
    }
    pub fn choice_menu(&mut self, control: Action, items: Vec<(String, Action)>, selected: usize) {
        let scale = self.scale.max(1.0);
        let (anchor, width) = self
            .hits
            .iter()
            .find(|(_, action)| *action == control)
            .map(|(r, _)| {
                (
                    (r.x / scale, (r.y + r.height) / scale + 4.0),
                    r.width / scale,
                )
            })
            .unwrap_or(((12.0, BAR_HEIGHT + 8.0), 320.0));
        self.overlay = Some(Overlay::Menu(Menu::choices(items, anchor, width, selected)));
    }

    pub fn reveal(&mut self, index: usize) {
        let count = self.visible_count.max(1);
        if index < self.first {
            self.first = index;
        }
        if index >= self.first + count {
            self.first = index + 1 - count;
        }
    }

    pub fn hit(&self, x: f64, y: f64) -> Option<Action> {
        self.hits
            .iter()
            .rev()
            .find(|(r, _)| r.contains(x, y))
            .map(|(_, a)| a.clone())
    }

    pub fn hover(&mut self, x: f64, y: f64) -> bool {
        let previous = self.pointer.and_then(|(x, y)| self.hit(x, y));
        self.pointer = Some((x, y));
        let next = self.hit(x, y);
        if previous != next {
            self.tooltip = next.clone().map(|a| {
                (
                    a,
                    std::time::Instant::now() + std::time::Duration::from_millis(600),
                )
            });
        }
        if let Some(Overlay::Dialog(dialog)) = &mut self.overlay {
            dialog.hover = next.clone();
            dialog.curl_ui.hover_editor = dialog
                .curl_ui
                .editor_bounds
                .iter()
                .find(|(_, r)| r.contains(x, y))
                .map(|(i, _)| *i);
            dialog.curl_ui.over_response = dialog
                .curl_ui
                .response_viewport
                .is_some_and(|r| r.contains(x, y));
        }
        let changed =
            if let (Some(Overlay::Menu(menu) | Overlay::Confirm { menu, .. }), Some(action)) =
                (&mut self.overlay, &next)
            {
                menu.hover(action)
            } else {
                false
            };
        changed || previous != next
    }

    pub fn tooltip_deadline(&self) -> Option<std::time::Instant> {
        self.tooltip
            .as_ref()
            .filter(|(_, at)| self.overlay.is_none() && *at > std::time::Instant::now())
            .map(|(_, at)| *at)
    }
    pub fn tab_at(&self, x: f64, y: f64) -> Option<TabId> {
        self.tab_hits
            .iter()
            .find(|(r, _)| r.contains(x, y))
            .map(|(_, id)| *id)
    }

    pub fn in_bar(&self, y: f64) -> bool {
        y < f64::from(BAR_HEIGHT * self.scale)
    }

    pub fn key(
        &mut self,
        key: &Key,
        text: Option<&str>,
        modifiers: ModifiersState,
    ) -> Option<Action> {
        if *key == Key::Named(NamedKey::Escape) {
            if let Some(Overlay::Dialog(d)) = &self.overlay
                && matches!(d.kind, super::dialog::Kind::Curl)
            {
                if d.curl_ui.network_open {
                    return Some(Action::Curl(crate::curl::CurlAction::DismissNetworkInfo));
                }
                if d.curl_ui.header_suggestions.is_some() {
                    return Some(Action::Curl(
                        crate::curl::CurlAction::DismissHeaderSuggestions,
                    ));
                }
                return Some(Action::Curl(
                    if d.curl_ui.choice.is_some()
                        || d.curl_ui.request_menu
                        || d.curl_ui.url_variable.is_some()
                    {
                        crate::curl::CurlAction::DismissChoices
                    } else {
                        crate::curl::CurlAction::Close
                    },
                ));
            }
            return Some(Action::Cancel);
        }
        match self.overlay.as_mut()? {
            Overlay::Dialog(dialog) => return dialog.key(key, text, modifiers),
            Overlay::Menu(menu) | Overlay::Confirm { menu, .. } => return menu.key(key),
            Overlay::Edit {
                value, selected, ..
            } => match key {
                Key::Named(NamedKey::Enter) => return Some(Action::Submit),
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
                        if *selected {
                            value.clear();
                            *selected = false;
                        }
                        value.extend(
                            text.chars()
                                .filter(|c| !c.is_control())
                                .take(4096usize.saturating_sub(value.len())),
                        );
                    }
                }
                _ => {}
            },
            Overlay::Notice(_) if *key == Key::Named(NamedKey::PageDown) => {
                self.notice_scroll = self.notice_scroll.saturating_add(4);
            }
            Overlay::Notice(_) if *key == Key::Named(NamedKey::PageUp) => {
                self.notice_scroll = self.notice_scroll.saturating_sub(4);
            }
            Overlay::Notice(_) if *key == Key::Named(NamedKey::Enter) => {
                return Some(Action::Cancel);
            }
            _ => {}
        }
        None
    }

    pub fn wheel(&mut self, lines: f64, count: usize) {
        if matches!(self.overlay, Some(Overlay::Notice(_))) {
            self.notice_scroll =
                self.notice_scroll
                    .saturating_add_signed(if lines > 0.0 { -3 } else { 3 });
        } else if let Some(Overlay::Dialog(dialog)) = &mut self.overlay {
            dialog.wheel(lines);
        } else if let Some(Overlay::Menu(menu) | Overlay::Confirm { menu, .. }) = &mut self.overlay
        {
            menu.wheel(lines);
        } else if self.overlay.is_none() {
            self.wheel_remainder -= lines;
            let steps = self.wheel_remainder.trunc() as isize;
            self.wheel_remainder -= steps as f64;
            let end = count.saturating_sub(self.visible_count.max(1));
            self.first = self.first.saturating_add_signed(steps).min(end);
            if (self.first == 0 && self.wheel_remainder < 0.0)
                || (self.first == end && self.wheel_remainder > 0.0)
            {
                self.wheel_remainder = 0.0;
            }
        }
    }

    pub fn scene(&mut self, width: u32, height: u32, scale: f32, tabs: &[TabDisplay]) -> Scene {
        self.scale = scale;
        self.hits.clear();
        self.tab_hits.clear();
        let mut scene = Scene {
            colors: if self.settings_active() {
                super::theme::Palette::new(self.theme).settings()
            } else {
                super::theme::Palette::new(self.theme)
            },
            ..Scene::default()
        };
        let colors = scene.colors;
        let text = colors.text;
        let muted = colors.muted;
        let width = width as f32 / scale;
        let height = height as f32 / scale;
        let rect = |x, y, width, height| Rect {
            x: x * scale,
            y: y * scale,
            width: width * scale,
            height: height * scale,
        };
        let active = colors.background;
        let ink = colors.text;
        scene.fill(rect(0.0, 0.0, width, BAR_HEIGHT), colors.strip);
        let content_width = width - caption::CONTROLS_WIDTH - 12.0;
        let overflow = tabs.len() as f32 * 150.0 > content_width - 92.0;
        let available = (content_width - 92.0 - if overflow { 48.0 } else { 0.0 }).max(88.0);
        let capacity = (available / 150.0).floor().max(1.0) as usize;
        let count = tabs.len().min(capacity).max(1);
        let tab_width = (available / count as f32).min(300.0);
        if count != self.visible_count {
            self.visible_count = count;
            if let Some(index) = tabs.iter().position(|t| t.active) {
                self.reveal(index);
            }
        }
        self.first = self.first.min(tabs.len().saturating_sub(count));
        let hovered = |bounds: Rect| self.pointer.is_some_and(|(x, y)| bounds.contains(x, y));
        for (visible, tab) in tabs.iter().skip(self.first).take(count).enumerate() {
            let x = 8.0 + visible as f32 * tab_width;
            let bounds = rect(x, TAB_TOP, tab_width, BAR_HEIGHT - TAB_TOP);
            if tab.active || hovered(bounds) {
                scene.rounded(
                    bounds,
                    8.0 * scale,
                    true,
                    if tab.active { active } else { colors.hover },
                );
            }
            if tab.color != 0 {
                scene.fill(
                    rect(x + 12.0, BAR_HEIGHT - 2.0, tab_width - 24.0, 2.0),
                    COLORS[tab.color % COLORS.len()],
                );
            }
            if self.theme == 2 && tab.active {
                scene.fill(
                    rect(x + 12.0, TAB_TOP, tab_width - 24.0, 2.0),
                    colors.accent,
                );
            }
            if tab.id == TabId::NONE {
                ActionIcon::Gear.draw_in(
                    &mut scene,
                    rect(x + 15.0, TAB_CENTER - 9.0, 18.0, 18.0),
                    text,
                );
            } else {
                tab.icon.draw(
                    &mut scene,
                    (x + 16.0) * scale,
                    (TAB_CENTER - 8.0) * scale,
                    scale,
                );
            }
            if tab.unread {
                scene.rounded(
                    rect(x + 37.0, TAB_CENTER - 3.0, 6.0, 6.0),
                    3.0 * scale,
                    false,
                    colors.accent,
                );
            }
            let pin = if tab.pinned { "[P] " } else { "" };
            let status = if tab.status == "●" { "" } else { tab.status };
            scene.label_weight(
                rect(x + 48.0, TAB_CENTER - 10.0, tab_width - 88.0, 23.0),
                format!(
                    "{pin}{status}{}{name}",
                    if status.is_empty() { "" } else { " " },
                    name = tab.name
                ),
                ink,
                tab.active,
            );
            self.hits.push((bounds, Action::Select(tab.id)));
            self.tab_hits.push((bounds, tab.id));
            let close = rect(x + tab_width - 40.0, CONTROL_TOP, 32.0, 28.0);
            if hovered(close) {
                scene.rounded(close, 4.0 * scale, false, colors.hover);
            }
            ActionIcon::TabClose.draw_tab_control(
                &mut scene,
                x + tab_width - 24.0,
                TAB_CENTER,
                scale,
                ink,
            );
            self.hits.push((close, Action::Close(tab.id)));
        }
        let mut controls_x = 8.0 + count as f32 * tab_width;
        if overflow {
            for (offset, direction) in [(0.0, -1), (24.0, 1)] {
                let bounds = rect(controls_x + offset, CONTROL_TOP, 24.0, 28.0);
                if hovered(bounds) {
                    scene.rounded(bounds, 4.0 * scale, false, colors.hover);
                }
                let icon = if direction < 0 {
                    ActionIcon::TabLeft
                } else {
                    ActionIcon::TabRight
                };
                icon.draw_tab_control(
                    &mut scene,
                    controls_x + offset + 12.0,
                    TAB_CENTER,
                    scale,
                    ink,
                );
                self.hits.push((bounds, Action::Page(direction)));
            }
            controls_x += 48.0;
        }
        for (offset, action) in [(0.0, Action::New), (40.0, Action::Profiles)] {
            let bounds = rect(controls_x + offset, CONTROL_TOP, 40.0, 28.0);
            if hovered(bounds) {
                scene.rounded(bounds, 4.0 * scale, false, colors.hover);
            }
            self.hits.push((bounds, action));
        }
        ActionIcon::TabPlus.draw_tab_control(&mut scene, controls_x + 20.0, TAB_CENTER, scale, ink);
        scene.fill(
            rect(controls_x + 40.0, CONTROL_TOP + 2.0, 1.0, 24.0),
            colors.border,
        );
        let profiles_open =
            matches!(&self.overlay, Some(Overlay::Menu(menu)) if menu.is_profile_menu());
        let dropdown_icon = if profiles_open {
            ActionIcon::TabUp
        } else {
            ActionIcon::TabDown
        };
        dropdown_icon.draw_tab_control(&mut scene, controls_x + 60.0, TAB_CENTER, scale, ink);
        // Paint shoulders after neighboring tabs and controls so hover fills
        // cannot cut off the active tab's connection to the terminal surface.
        if let Some(visible) = tabs
            .iter()
            .skip(self.first)
            .take(count)
            .position(|tab| tab.active)
        {
            scene.outward_bottom_corners(
                rect(
                    8.0 + visible as f32 * tab_width,
                    TAB_TOP,
                    tab_width,
                    BAR_HEIGHT - TAB_TOP,
                ),
                8.0 * scale,
                active,
            );
        }
        self.profile_anchor = (controls_x, BAR_HEIGHT + 8.0);
        if let Some(page) = &mut self.settings
            && page.active
        {
            self.hits
                .extend(page.draw(&mut scene, width, height, scale));
        }
        if self.overlay.is_none()
            && let Some((action, at)) = &self.tooltip
            && *at <= std::time::Instant::now()
        {
            let text = match action {
                Action::New => Some("New tab (Ctrl+Shift+T)".to_owned()),
                Action::Profiles => Some("Shell profiles, API Client and project tools".to_owned()),
                Action::Select(id) => tabs.iter().find(|t| &t.id == id).map(|t| t.name.clone()),
                Action::Close(_) => Some("Close tab (Ctrl+Shift+W)".to_owned()),
                _ => None,
            };
            if let Some(text) = text {
                super::dialog::tooltip(
                    &mut scene,
                    &text,
                    self.pointer.map_or((12.0, BAR_HEIGHT + 4.0), |(x, y)| {
                        (x as f32 / scale, y as f32 / scale + 20.0)
                    }),
                    (width, height),
                    scale,
                );
            }
        }
        let mut input_labels_start = 0;
        if let Some(overlay) = &mut self.overlay {
            input_labels_start = scene.labels.len();
            let background_labels = scene.labels.len();
            let background_icons = scene.icons.len();
            let docked = matches!(overlay, Overlay::Dialog(d) if matches!(d.kind, super::dialog::Kind::Curl));
            if !docked {
                self.hits.clear();
                self.tab_hits.clear();
            }
            let panel_width = 480.0f32.min(width - 24.0);
            let x = ((width - panel_width) / 2.0).max(8.0);
            let y = BAR_HEIGHT + 8.0;
            match overlay {
                Overlay::Dialog(dialog) => {
                    let (bounds, hits) = dialog.draw(&mut scene, width, height, scale);
                    if docked && bounds.x > 0.0 {
                        let color = if self.api_divider_drag {
                            scene.colors.accent
                        } else {
                            scene.colors.border
                        };
                        scene.fill(
                            Rect {
                                x: bounds.x - 3.0 * scale,
                                y: BAR_HEIGHT * scale,
                                width: 3.0 * scale,
                                height: (height - BAR_HEIGHT).max(0.0) * scale,
                            },
                            color,
                        );
                    }
                    self.hits.extend(hits);
                    scene.obscure_labels(background_labels, bounds);
                    scene.obscure_icons(background_icons, bounds);
                }
                Overlay::Menu(menu) | Overlay::Confirm { menu, .. } => {
                    self.hits
                        .extend(menu.draw(&mut scene, width, height, scale));
                    if let Some(bounds) = menu.bounds() {
                        scene.obscure_labels(background_labels, bounds);
                        scene.obscure_icons(background_icons, bounds);
                    }
                }
                Overlay::Edit {
                    kind,
                    value,
                    selected,
                } => {
                    let panel_height = (height - y - 12.0).clamp(180.0, 250.0);
                    let bounds = rect(x, y, panel_width, panel_height);
                    scene.obscure_labels(background_labels, bounds);
                    scene.obscure_icons(background_icons, bounds);
                    super::dialog::panel(&mut scene, bounds, scale);
                    let (title, subtitle) = match kind {
                        EditKind::SaveNamed => (
                            "Save workspace",
                            "Enter a unique name for the current tabs.",
                        ),
                        EditKind::RenameNamed(_) => {
                            ("Rename workspace", "Choose a unique workspace name.")
                        }
                        EditKind::StartupNamed(_) => (
                            "Startup command",
                            "Run this command from the workspace menu after reviewing its targets.",
                        ),
                        EditKind::DiscoveryDepth => (
                            "Discovery depth",
                            "Choose a depth from 1 to 32. Use 1 for immediate children.",
                        ),
                        EditKind::DiscoveryExclusions => (
                            "Excluded directories",
                            "Separate directory names with commas.",
                        ),
                        EditKind::Setting(field) => (field.label(), field.description()),
                        EditKind::Rename(_) => {
                            ("Rename tab", "Leave the name empty to use the shell title.")
                        }
                        EditKind::Directory(_) => (
                            "New tab in directory",
                            "Enter a native or WSL path. The new tab uses the same shell profile.",
                        ),
                    };
                    super::dialog::title(
                        &mut scene,
                        rect(x + 20.0, y + 16.0, panel_width - 40.0, 34.0),
                        title,
                        scale,
                    );
                    let subtitle_lines = super::dialog::wrap_text(
                        subtitle,
                        ((panel_width - 40.0) / 8.0).max(12.0) as usize,
                    );
                    let subtitle_count =
                        subtitle_lines
                            .len()
                            .min(if panel_height < 220.0 { 1 } else { 2 });
                    for (row, line) in subtitle_lines.iter().take(subtitle_count).enumerate() {
                        scene.label(
                            rect(
                                x + 20.0,
                                y + 58.0 + row as f32 * 20.0,
                                panel_width - 40.0,
                                20.0,
                            ),
                            line,
                            muted,
                        );
                    }
                    let input_y =
                        (y + 68.0 + subtitle_count as f32 * 20.0).min(y + panel_height - 96.0);
                    super::dialog::input(
                        &mut scene,
                        rect(x + 20.0, input_y, panel_width - 40.0, 38.0),
                        value,
                        scale,
                        true,
                        true,
                        *selected,
                    );
                    if input_y + 76.0 <= y + panel_height - 48.0 {
                        scene.label(
                            rect(x + 20.0, input_y + 48.0, panel_width - 40.0, 20.0),
                            "Enter to apply / Esc to cancel / Ctrl+A to select all",
                            muted,
                        );
                        scene.labels.last_mut().unwrap().size = Some(12.0 * scale);
                    }
                    let button_width = ((panel_width - 48.0) / 2.0).min(100.0);
                    for (offset, label, action, primary) in [
                        (2.0 * button_width + 8.0, "Cancel", Action::Cancel, false),
                        (button_width, "Apply", Action::Submit, true),
                    ] {
                        let button = rect(
                            x + panel_width - 20.0 - offset,
                            y + panel_height - 48.0,
                            button_width,
                            32.0,
                        );
                        super::dialog::button(
                            &mut scene, button, label, scale, true, primary, primary,
                        );
                        self.hits.push((button, action));
                    }
                }
                Overlay::Notice(message) => {
                    if self.notice_message != *message {
                        self.notice_scroll = 0;
                        self.notice_message = message.clone();
                    }
                    let panel_height = (height - y - 12.0).clamp(120.0, 260.0);
                    let bounds = rect(x, y, panel_width, panel_height);
                    scene.obscure_labels(background_labels, bounds);
                    scene.obscure_icons(background_icons, bounds);
                    super::dialog::panel(&mut scene, bounds, scale);
                    super::dialog::title(
                        &mut scene,
                        rect(x + 16.0, y + 12.0, panel_width - 32.0, 34.0),
                        "PocketTerminal",
                        scale,
                    );
                    let lines = super::dialog::wrap_text(
                        message,
                        ((panel_width - 28.0) / 8.0).max(12.0) as usize,
                    );
                    let visible = ((panel_height - 98.0) / 22.0).floor().max(1.0) as usize;
                    let message_color = super::dialog::message_color(message, scene.colors);
                    self.notice_scroll =
                        self.notice_scroll.min(lines.len().saturating_sub(visible));
                    for (row, line) in lines
                        .iter()
                        .skip(self.notice_scroll)
                        .take(visible)
                        .enumerate()
                    {
                        scene.label(
                            rect(
                                x + 14.0,
                                y + 56.0 + row as f32 * 22.0,
                                panel_width - 28.0,
                                22.0,
                            ),
                            line,
                            message_color,
                        );
                    }
                    if lines.len() > visible {
                        scene.label(
                            rect(x + 14.0, y + panel_height - 34.0, panel_width - 124.0, 24.0),
                            "Scroll / Page Up / Page Down",
                            muted,
                        );
                    }
                    let dismiss = rect(x + panel_width - 94.0, y + panel_height - 38.0, 80.0, 28.0);
                    super::dialog::button(&mut scene, dismiss, "Dismiss", scale, true, true, false);
                    self.hits.push((dismiss, Action::Cancel));
                }
            }
        }
        if self.curl_suggestion && self.overlay.is_none() && !self.settings_active() {
            self.draw_curl_hint(&mut scene, width, height, scale);
        }
        self.text_inputs = scene
            .labels
            .iter()
            .skip(input_labels_start)
            .filter(|label| label.editable)
            .filter_map(|label| {
                label
                    .bounds
                    .intersection(label.clip.unwrap_or(label.bounds))
            })
            .collect();
        self.hits.extend(caption::draw(
            &mut scene,
            width,
            scale,
            self.maximized,
            self.pointer,
        ));
        scene
    }
}
