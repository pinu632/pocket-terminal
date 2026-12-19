use super::state::Running;
use crate::{
    input::{clipboard::TextClipboard, keyboard},
    ui::caption,
    ui::tabs::{Action, Overlay},
};
use alacritty_terminal::{grid::Dimensions, term::TermMode};
use std::time::Instant;
use winit::{
    dpi::PhysicalPosition,
    event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta},
    keyboard::{Key, NamedKey},
    window::CursorIcon,
};

impl Running {
    pub fn key(&mut self, event: KeyEvent) -> bool {
        self.key_input(event.logical_key, event.text.as_deref(), event.repeat)
    }

    pub(super) fn key_input(&mut self, logical_key: Key, text: Option<&str>, repeat: bool) -> bool {
        if self.ui.overlay.is_some() && !(self.ui.api_docked() && self.ui.api_terminal_focus) {
            if self.modifiers.control_key()
                && matches!(&logical_key,Key::Character(c) if c.eq_ignore_ascii_case("c") || c.eq_ignore_ascii_case("x"))
                && let Some(Overlay::Dialog(dialog)) = &mut self.ui.overlay
                && matches!(dialog.kind, crate::ui::dialog::Kind::Curl)
            {
                if let Some(text) = dialog.curl_selected()
                    && self.clipboard.write(text).is_ok()
                    && matches!(&logical_key,Key::Character(c) if c.eq_ignore_ascii_case("x"))
                {
                    dialog.curl_cut();
                }
                self.renderer.window.request_redraw();
                return false;
            }
            if self.modifiers.control_key()
                && matches!(&logical_key, Key::Character(c) if c.eq_ignore_ascii_case("v"))
                && matches!(
                    self.ui.overlay,
                    Some(Overlay::Edit { .. } | Overlay::Dialog(_))
                )
            {
                match self.clipboard.read() {
                    Ok(text) => {
                        if let Some(Overlay::Dialog(dialog)) = &mut self.ui.overlay {
                            dialog.paste(&text);
                        }
                        if let Some(Overlay::Edit {
                            value, selected, ..
                        }) = &mut self.ui.overlay
                        {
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
                    Err(error) => {
                        eprintln!("Reading clipboard: {error:#}");
                    }
                }
                self.renderer.window.request_redraw();
                return false;
            }
            if let Some(action) = self.ui.key(&logical_key, text, self.modifiers) {
                return self.perform(action);
            }
            self.renderer.window.request_redraw();
            return false;
        }
        if self.ui.curl_suggestion && !self.ui.settings_active() {
            if logical_key == Key::Named(NamedKey::F2) {
                return self.perform(Action::Curl(crate::curl::CurlAction::Open));
            }
            if logical_key == Key::Named(NamedKey::Escape) {
                return self.perform(Action::Curl(crate::curl::CurlAction::DismissSuggestion));
            }
        }
        if let Some(action) = self.tab_shortcut(&logical_key) {
            if !repeat {
                return self.perform(action);
            }
            return false;
        }
        if self.ui.settings_active() {
            if self.modifiers.control_key()
                && matches!(&logical_key, Key::Character(c) if c.eq_ignore_ascii_case("c"))
            {
                if let Some(text) = self.ui.settings.as_ref().unwrap().selected_text() {
                    let _ = self.clipboard.write(text.to_string());
                }
                return false;
            }
            if self.modifiers.control_key()
                && matches!(&logical_key, Key::Character(c) if c.eq_ignore_ascii_case("v"))
            {
                if let Ok(text) = self.clipboard.read() {
                    self.ui.settings.as_mut().unwrap().paste(&text);
                }
            } else if let Some(action) =
                self.ui
                    .settings
                    .as_mut()
                    .unwrap()
                    .key(&logical_key, text, self.modifiers)
            {
                return self.perform(action);
            }
            self.renderer.window.request_redraw();
            return false;
        }
        if logical_key == Key::Named(NamedKey::F10) && self.modifiers.shift_key() {
            self.tab_menu(self.workspace.active);
            return false;
        }
        let selected = self
            .active()
            .session
            .terminal
            .term
            .selection
            .as_ref()
            .is_some_and(|s| !s.is_empty());
        if let Some(shortcut) = keyboard::shortcut(&logical_key, self.modifiers, selected) {
            if !repeat {
                self.shortcut(shortcut);
            }
            return false;
        }
        if let Some(bytes) = keyboard::encode(
            &logical_key,
            text,
            self.modifiers,
            *self.active().session.terminal.term.mode(),
        ) {
            self.prepare_input();
            self.active().session.write(bytes);
        }
        false
    }

    fn tab_shortcut(&self, key: &Key) -> Option<Action> {
        let modifiers = self.modifiers;
        let id = if self.ui.settings_active() {
            crate::workspace::TabId::NONE
        } else {
            self.workspace.active
        };
        if modifiers.control_key() && !modifiers.alt_key() && !modifiers.super_key() {
            if *key == Key::Named(NamedKey::Tab) {
                let index = if self.ui.settings_active() {
                    self.workspace.tabs.len()
                } else {
                    self.workspace.active_index()
                };
                let count = self.workspace.tabs.len() + usize::from(self.ui.settings.is_some());
                let next = if modifiers.shift_key() {
                    (index + count - 1) % count
                } else {
                    (index + 1) % count
                };
                return Some(Action::Select(
                    self.workspace
                        .tabs
                        .get(next)
                        .map_or(crate::workspace::TabId::NONE, |tab| tab.id),
                ));
            }
            if !modifiers.shift_key() && matches!(key, Key::Character(c) if c == ",") {
                return Some(Action::Settings);
            }
            if modifiers.shift_key() {
                return match key {
                    Key::Character(c) => match c.to_lowercase().as_str() {
                        "t" => Some(Action::New),
                        "w" => Some(Action::Close(id)),
                        "d" if !self.ui.settings_active() => Some(Action::Duplicate(id)),
                        "r" if !self.ui.settings_active() => Some(Action::Rename(id)),
                        "p" => Some(Action::Profiles),
                        "u" => Some(Action::Curl(crate::curl::CurlAction::Open)),
                        _ => None,
                    },
                    Key::Named(NamedKey::ArrowLeft) if !self.ui.settings_active() => {
                        Some(Action::Move(id, -1))
                    }
                    Key::Named(NamedKey::ArrowRight) if !self.ui.settings_active() => {
                        Some(Action::Move(id, 1))
                    }
                    _ => None,
                };
            }
        }
        if modifiers.alt_key()
            && !modifiers.control_key()
            && !modifiers.super_key()
            && let Key::Character(c) = key
            && let Ok(number) = c.parse::<usize>()
            && (1..=9).contains(&number)
        {
            let index = if number == 9 {
                self.workspace.tabs.len() + usize::from(self.ui.settings.is_some()) - 1
            } else {
                number - 1
            };
            if index == self.workspace.tabs.len() && self.ui.settings.is_some() {
                return Some(Action::Select(crate::workspace::TabId::NONE));
            }
            return self.workspace.tabs.get(index).map(|t| Action::Select(t.id));
        }
        None
    }

    pub fn pointer_moved(&mut self, position: PhysicalPosition<f64>) {
        self.pointer = position;
        let scale = self.renderer.window.scale_factor() as f32;
        let logical_width = self.renderer.window.inner_size().width as f32 / scale;
        if self.ui.api_divider_drag {
            self.ui.api_width = (logical_width - position.x as f32 / scale).max(1.0);
            self.renderer.window.set_cursor(CursorIcon::ColResize);
            self.renderer.window.request_redraw();
            return;
        }
        if let Some(Overlay::Dialog(d)) = &mut self.ui.overlay
            && d.curl_ui.resize_to(position.y, scale)
        {
            self.renderer.window.request_redraw();
        }
        let drag_field = match &self.ui.overlay {
            Some(Overlay::Dialog(d)) => d.curl_ui.drag_field,
            _ => None,
        };
        if let Some(field) = drag_field
            && let Some(hit) = self.renderer.editor_hit(position.x, position.y, field)
        {
            if let Some(Overlay::Dialog(d)) = &mut self.ui.overlay {
                d.curl_point(hit, true, false);
            }
            self.renderer.window.request_redraw();
        }
        if self.ui.hover(position.x, position.y) {
            self.renderer.window.request_redraw();
        }
        if let Some(deadline) = self.ui.tooltip_deadline() {
            self.redraw_at = Some(self.redraw_at.map_or(deadline, |at| at.min(deadline)));
        }
        let in_bar = self.ui.in_bar(position.y);
        let resize = caption::resize_direction(
            position,
            self.renderer.window.inner_size(),
            self.renderer.window.scale_factor(),
            self.renderer.window.is_maximized(),
        );
        let response_resize = matches!(&self.ui.overlay,Some(Overlay::Dialog(d)) if d.curl_ui.resize_hover(position.x,position.y,scale));
        self.renderer
            .window
            .set_cursor(if let Some(direction) = resize {
                direction.into()
            } else if self
                .ui
                .api_divider_at(position.x, position.y, logical_width, scale)
            {
                CursorIcon::ColResize
            } else if response_resize {
                CursorIcon::RowResize
            } else if self.ui.text_input_at(position.x, position.y) {
                CursorIcon::Text
            } else if self
                .ui
                .api_terminal_at(position.x, position.y, logical_width, scale)
            {
                CursorIcon::Text
            } else if in_bar || self.ui.overlay.is_some() || self.ui.settings_active() {
                CursorIcon::Default
            } else {
                CursorIcon::Text
            });
        if let Some((id, start_x)) = self.ui.drag {
            if (position.x - start_x).abs() > 5.0 * self.renderer.window.scale_factor()
                && let Some(target) = self.ui.tab_at(position.x, position.y)
                && let Some(index) = self.workspace.tabs.iter().position(|t| t.id == target)
            {
                self.workspace.reorder(id, index);
                self.renderer.window.request_redraw();
            }
            return;
        }
        if (self.ui.overlay.is_some() && !self.ui.api_docked()) || self.ui.settings_active() {
            return;
        }
        let viewport = self
            .renderer
            .selection_view(&self.active().session.terminal.term);
        let view = self.active_mut();
        if view
            .mouse
            .moved(position, viewport, &mut view.session.terminal.term)
        {
            self.renderer.window.request_redraw();
        }
    }

    pub fn pointer_button(&mut self, button: MouseButton, state: ElementState) -> bool {
        if state == ElementState::Released {
            if button == MouseButton::Left && std::mem::take(&mut self.ui.api_divider_drag) {
                self.renderer.window.request_redraw();
                return false;
            }
            if button == MouseButton::Left
                && let Some(Overlay::Dialog(d)) = &mut self.ui.overlay
            {
                if d.curl_ui.split_drag.take().is_some() {
                    self.renderer.window.request_redraw();
                    return false;
                }
                if d.curl_ui.drag_field.take().is_some() {
                    return false;
                }
            }
            if self.ui.settings_active() {
                self.ui.drag = None;
                return false;
            }
            if button == MouseButton::Left {
                if self.ui.drag.take().is_some() {
                    return false;
                }
                let viewport = self
                    .renderer
                    .selection_view(&self.active().session.terminal.term);
                let view = self.active_mut();
                view.mouse.end(viewport, &mut view.session.terminal.term);
                self.renderer.window.request_redraw();
            }
            return false;
        }
        let position = self.pointer;
        let scale = self.renderer.window.scale_factor() as f32;
        let logical_width = self.renderer.window.inner_size().width as f32 / scale;
        if button == MouseButton::Left
            && self
                .ui
                .api_divider_at(position.x, position.y, logical_width, scale)
        {
            self.ui.api_divider_drag = true;
            self.active_mut().mouse.cancel_drag();
            self.renderer.window.set_cursor(CursorIcon::ColResize);
            return false;
        }
        let terminal_pane = self
            .ui
            .api_terminal_at(position.x, position.y, logical_width, scale);
        if self.ui.api_docked() && !self.ui.in_bar(position.y) {
            self.ui.api_terminal_focus = terminal_pane;
            self.renderer.window.request_redraw();
        }
        #[cfg(windows)]
        self.web_preview.focus_parent();
        if button == MouseButton::Left
            && let Some(direction) = caption::resize_direction(
                position,
                self.renderer.window.inner_size(),
                self.renderer.window.scale_factor(),
                self.renderer.window.is_maximized(),
            )
        {
            self.active_mut().mouse.cancel_drag();
            let _ = self.renderer.window.drag_resize_window(direction);
            return false;
        }
        let dock_bar_click =
            self.ui.api_docked() && self.ui.in_bar(position.y) && button == MouseButton::Left;
        if self.ui.overlay.is_some() && !terminal_pane && !dock_bar_click {
            if button == MouseButton::Left {
                if let Some(Overlay::Dialog(d)) = &mut self.ui.overlay
                    && d.curl_ui.begin_resize(
                        position.x,
                        position.y,
                        self.renderer.window.scale_factor() as f32,
                    )
                {
                    self.renderer.window.set_cursor(CursorIcon::RowResize);
                    self.renderer.window.request_redraw();
                    return false;
                }
                let field = match &self.ui.overlay {
                    Some(Overlay::Dialog(d))
                        if matches!(d.kind, crate::ui::dialog::Kind::Curl)
                            && d.curl_ui.choice.is_none()
                            && !d.curl_ui.request_menu =>
                    {
                        d.curl_ui
                            .editor_bounds
                            .iter()
                            .find(|(_, r)| r.contains(position.x, position.y))
                            .map(|(field, _)| *field)
                    }
                    _ => None,
                };
                if let Some(field) = field
                    && let Some(hit) = self.renderer.editor_hit(position.x, position.y, field)
                {
                    if let Some(Overlay::Dialog(d)) = &mut self.ui.overlay {
                        d.curl_point(hit, self.modifiers.shift_key(), true);
                    }
                    self.renderer.window.request_redraw();
                    return false;
                }
            }
            if button == MouseButton::Left
                && let Some(action) = self.ui.hit(position.x, position.y)
            {
                return self.perform(action);
            }
            if button == MouseButton::Left
                && matches!(&self.ui.overlay, Some(Overlay::Menu(menu) | Overlay::Confirm {menu,..}) if menu.outside(position.x, position.y))
            {
                return self.perform(Action::Cancel);
            }
            return false;
        }
        if self.ui.in_bar(position.y) {
            if button == MouseButton::Right
                && let Some(id) = self.ui.tab_at(position.x, position.y)
            {
                self.tab_menu(id);
            } else if button == MouseButton::Middle
                && let Some(id) = self.ui.tab_at(position.x, position.y)
            {
                return self.perform(Action::Close(id));
            } else if button == MouseButton::Left
                && let Some(action) = self.ui.hit(position.x, position.y)
            {
                let drag = if let Action::Select(id) = action
                    && id != crate::workspace::TabId::NONE
                {
                    Some((id, position.x))
                } else {
                    None
                };
                let quit = self.perform(action);
                self.ui.drag = drag;
                return quit;
            } else if button == MouseButton::Left {
                self.active_mut().mouse.cancel_drag();
                if self.caption_drag.double_click(
                    position,
                    self.renderer.window.scale_factor(),
                    Instant::now(),
                ) {
                    return self.perform(Action::Maximize);
                }
                let _ = self.renderer.window.drag_window();
            } else if button == MouseButton::Right {
                self.renderer.window.show_window_menu(position);
            }
            return false;
        }
        if self.ui.settings_active() {
            if button == MouseButton::Left {
                if let Some(action) = self.ui.hit(position.x, position.y) {
                    return self.perform(action);
                }
                let page = self.ui.settings.as_mut().unwrap();
                page.blur_for_action(None);
                self.renderer.window.request_redraw();
            }
            return false;
        }
        if button == MouseButton::Left
            && self.ui.curl_suggestion
            && let Some(action) = self.ui.hit(position.x, position.y)
        {
            return self.perform(action);
        }
        if button == MouseButton::Left {
            let viewport = self
                .renderer
                .selection_view(&self.active().session.terminal.term);
            let block = self.modifiers.alt_key();
            let view = self.active_mut();
            view.mouse.begin(
                viewport,
                &mut view.session.terminal.term,
                block,
                Instant::now(),
            );
            self.renderer.window.request_redraw();
        }
        false
    }

    pub fn wheel(&mut self, delta: MouseScrollDelta) {
        let in_bar = self.ui.in_bar(self.pointer.y);
        let lines = match delta {
            MouseScrollDelta::LineDelta(x, y) => {
                f64::from(if in_bar && x.abs() > y.abs() { -x } else { y })
                    * if in_bar { 1.0 } else { 3.0 }
            }
            MouseScrollDelta::PixelDelta(point) => {
                (if in_bar && point.x.abs() > point.y.abs() {
                    -point.x
                } else {
                    point.y
                }) / if in_bar {
                    40.0 * self.renderer.window.scale_factor()
                } else {
                    f64::from(self.renderer.cell_size().1)
                }
            }
        };
        if lines == 0.0 {
            return;
        }
        if in_bar
            && matches!(
                self.ui.hit(self.pointer.x, self.pointer.y),
                Some(Action::Minimize | Action::Maximize | Action::CloseWindow)
            )
        {
            return;
        }
        let scale = self.renderer.window.scale_factor() as f32;
        let width = self.renderer.window.inner_size().width as f32 / scale;
        let terminal_pane = self
            .ui
            .api_terminal_at(self.pointer.x, self.pointer.y, width, scale);
        if self.ui.overlay.is_some() && !terminal_pane || in_bar {
            let dock = if in_bar && self.ui.api_docked() {
                self.ui.overlay.take()
            } else {
                None
            };
            self.ui.wheel(
                lines,
                self.workspace.tabs.len() + usize::from(self.ui.settings.is_some()),
            );
            if dock.is_some() {
                self.ui.overlay = dock;
            }
            self.renderer.window.request_redraw();
            return;
        }
        if self.ui.settings_active() {
            self.ui.settings.as_mut().unwrap().wheel(lines);
            self.renderer.window.request_redraw();
            return;
        }
        let view = self.active_mut();
        if view
            .session
            .terminal
            .term
            .mode()
            .contains(TermMode::ALT_SCREEN)
        {
            return;
        }
        let grid = view.session.terminal.term.grid();
        view.scroll
            .synchronize(grid.display_offset(), grid.history_size());
        view.scroll
            .add_lines(lines, grid.history_size(), Instant::now());
        if view.scroll.is_animating() {
            self.renderer.window.request_redraw();
        }
    }
}
