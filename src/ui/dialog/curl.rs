use super::*;
use crate::{
    curl::CurlAction as C,
    ui::{editor::EditorView, icons::ApiIcon},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use unicode_segmentation::UnicodeSegmentation;

const SLIDE: Duration = Duration::from_millis(260);
mod network;
mod table;
pub struct HeaderSuggestions {
    pub field: usize,
    pub values: Vec<String>,
    pub selected: usize,
}
pub const URL_VARIABLE_VALUE: usize = crate::api_client::VARIABLES + 1;
pub struct CurlSheet {
    pub dock_width: Option<f32>,
    pub pane_focused: bool,
    pub network_open: bool,
    pub network_scroll: f32,
    pub network_max: f32,
    pub tables: [crate::curl::table::Table; 2],
    pub header_suggestions: Option<HeaderSuggestions>,
    pub dismissed_header: Option<(usize, String)>,
    pub url_variable: Option<String>,
    pub url_variable_at: usize,
    pub request_tabs: Vec<crate::api_client::RequestTab>,
    pub request_menu: bool,
    pub request_menu_focus: usize,
    pub request_active: usize,
    pub request_offset: f32,
    pub autosave: String,
    pub split_ratio: f32,
    pub split_top: f32,
    pub split_handle: Option<Rect>,
    pub split_drag: Option<f32>,
    pub editors: Vec<crate::ui::editor::TextEditor>,
    pub editor_bounds: Vec<(usize, Rect)>,
    pub drag_field: Option<usize>,
    pub hover_editor: Option<usize>,
    pub last_click: Option<(Instant, usize, usize)>,
    pub response_layout: crate::ui::editor::TextLayout,
    pub response_syntax: crate::ui::json::JsonSyntax,
    pub response_revision: u64,
    pub body_target: f32,
    pub response_target: f32,
    pub scroll_at: Instant,
    pub tab: usize,
    pub show_code: bool,
    pub opened: Instant,
    pub closing: Option<Instant>,
    pub close_from: f32,
    pub body_animating: bool,
    pub choice: Option<usize>,
    pub choice_focus: usize,
    pub reveal: bool,
    pub job: Option<uuid::Uuid>,
    pub cancel: Option<Arc<AtomicBool>>,
    pub response: Option<crate::curl::CurlResponse>,
    pub response_headers: bool,
    pub response_preview: bool,
    pub preview_id: uuid::Uuid,
    pub preview_error: Option<String>,
    pub response_url: String,
    pub response_scroll: f32,
    pub response_max: f32,
    pub response_viewport: Option<Rect>,
    pub over_response: bool,
    pub bounds: Option<Rect>,
}
impl Default for CurlSheet {
    fn default() -> Self {
        Self {
            dock_width: None,
            pane_focused: true,
            network_open: false,
            network_scroll: 0.0,
            network_max: 0.0,
            tables: Default::default(),
            header_suggestions: None,
            dismissed_header: None,
            url_variable: None,
            url_variable_at: 0,
            request_tabs: Vec::new(),
            request_menu: false,
            request_menu_focus: 0,
            request_active: 0,
            request_offset: 0.0,
            autosave: String::new(),
            split_ratio: 0.57,
            split_top: 0.0,
            split_handle: None,
            split_drag: None,
            editors: (0..crate::curl::FIELDS.len() + 2)
                .map(|_| Default::default())
                .collect(),
            editor_bounds: Vec::new(),
            drag_field: None,
            hover_editor: None,
            last_click: None,
            response_layout: Default::default(),
            response_syntax: Default::default(),
            response_revision: 0,
            body_target: 0.0,
            response_target: 0.0,
            scroll_at: Instant::now(),
            tab: 0,
            show_code: false,
            opened: Instant::now(),
            closing: None,
            close_from: 1.0,
            body_animating: false,
            choice: None,
            choice_focus: 0,
            reveal: false,
            job: None,
            cancel: None,
            response: None,
            response_headers: false,
            response_preview: false,
            preview_id: uuid::Uuid::new_v4(),
            preview_error: None,
            response_url: String::new(),
            response_scroll: 0.0,
            response_max: 0.0,
            response_viewport: None,
            over_response: false,
            bounds: None,
        }
    }
}
impl Drop for CurlSheet {
    fn drop(&mut self) {
        if let Some(cancel) = &self.cancel {
            cancel.store(true, Ordering::Relaxed);
        }
    }
}
impl CurlSheet {
    pub fn split_limits(h: f32) -> (f32, f32) {
        let footer = 32.0;
        if h < 480.0 {
            let fixed = (h * 0.57).max(180.0).min((h - footer - 76.0).max(178.0));
            return (fixed, fixed);
        }
        // Preserve the request toolbar + 108 px editor, and at least 152 px
        // for response tabs, content and footer.
        (262.0, h - footer - 120.0)
    }
    fn request_split_limits(&self, h: f32) -> (f32, f32) {
        let (min, max) = Self::split_limits(h);
        ((min + self.request_offset).min(max), max)
    }
    pub fn resize_hover(&self, x: f64, y: f64, scale: f32) -> bool {
        if self.choice.is_some()
            || self.request_menu
            || self.url_variable.is_some()
            || self.network_open
        {
            return false;
        }
        let Some(bounds) = self.bounds else {
            return false;
        };
        let (min, max) = self.request_split_limits(bounds.height / scale);
        max > min
            && (self.split_drag.is_some() || self.split_handle.is_some_and(|r| r.contains(x, y)))
    }
    pub fn begin_resize(&mut self, x: f64, y: f64, scale: f32) -> bool {
        if !self.resize_hover(x, y, scale) {
            return false;
        }
        let bounds = self.bounds.unwrap();
        self.split_drag = Some((y as f32 - bounds.y) / scale - self.split_top);
        self.drag_field = None;
        true
    }
    pub fn resize_to(&mut self, y: f64, scale: f32) -> bool {
        let (Some(offset), Some(bounds)) = (self.split_drag, self.bounds) else {
            return false;
        };
        let h = bounds.height / scale;
        let (min, max) = self.request_split_limits(h);
        let top = ((y as f32 - bounds.y) / scale - offset).clamp(min, max);
        let changed = (top - self.split_top).abs() > 0.01;
        self.split_top = top;
        self.split_ratio = top / h;
        changed
    }
    pub fn animating(&self) -> bool {
        self.closing.unwrap_or(self.opened).elapsed() < SLIDE
            || self.body_animating
            || (self.response_target - self.response_scroll).abs() > 0.1
    }
    pub fn begin_close(&mut self) {
        let t = (self.opened.elapsed().as_secs_f32() / SLIDE.as_secs_f32()).min(1.0);
        self.close_from = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
        self.closing = Some(Instant::now());
    }
    pub fn closed(&self) -> bool {
        self.closing.is_some_and(|at| at.elapsed() >= SLIDE)
    }
    #[cfg(test)]
    pub fn settled(&mut self) {
        self.opened = Instant::now() - SLIDE;
    }
}

// Sheet coordinates stay logical until drawing, including on high-DPI monitors.
impl Dialog {
    pub fn json_editor_field(&self) -> Option<usize> {
        match self.curl_ui.tab {
            0 if self.curl_ui.tables[0].bulk => Some(12),
            2 if self.curl_ui.tables[1].bulk => Some(6),
            3 if matches!(self.fields[7].value.as_str(), "json" | "multipart") => Some(8),
            5 if self.fields.len() > crate::api_client::VARIABLES => {
                Some(crate::api_client::VARIABLES)
            }
            _ => None,
        }
    }
    pub fn format_json(&mut self, index: usize) -> anyhow::Result<()> {
        anyhow::ensure!(
            matches!(index, 6 | 8 | 12 | 13) && index < self.fields.len(),
            "Select a JSON editor to format."
        );
        let value: serde_json::Value = serde_json::from_str(&self.fields[index].value)
            .map_err(|error| anyhow::anyhow!("Invalid JSON: {error}"))?;
        let formatted = serde_json::to_string_pretty(&value)?;
        anyhow::ensure!(
            formatted.len() <= crate::ui::editor::LIMIT,
            "Formatted JSON exceeds the editor size limit."
        );
        if formatted != self.fields[index].value {
            let editor = &mut self.curl_ui.editors[index];
            let cursor = editor.cursor;
            editor.move_to(&self.fields[index].value, 0, false);
            editor.move_to(
                &self.fields[index].value,
                self.fields[index].value.len(),
                true,
            );
            editor.replace(&mut self.fields[index].value, &formatted, false);
            editor.move_to(&formatted, cursor, false);
            self.curl_preview.clear();
        }
        self.warning.clear();
        self.focus_field(index);
        Ok(())
    }
    pub fn dismiss_url_variable(&mut self) {
        if self.curl_ui.url_variable.take().is_some() {
            self.controls.clear();
            self.controls.push(Action::Dialog(DialogAction::Edit(1)));
            self.focus = 0;
        }
    }
    pub fn open_url_variable(&mut self, at: usize) -> bool {
        let Some(token) = crate::curl::variables::url_tokens(&self.fields[1].value)
            .into_iter()
            .find(|token| token.contains(&at))
        else {
            return false;
        };
        let name = self.fields[1].value[token.start + 1..token.end - 1].to_owned();
        while self.fields.len() <= URL_VARIABLE_VALUE {
            self.fields.push(Field {
                label: String::new(),
                value: "{}".into(),
            });
        }
        let existing = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(
            &self.fields[crate::api_client::VARIABLES].value,
        )
        .ok()
        .and_then(|values| values.get(&name).cloned());
        let value = existing.map_or(String::new(), |value| value.to_string());
        self.fields[URL_VARIABLE_VALUE].value = value.clone();
        self.curl_ui.editors[URL_VARIABLE_VALUE].reset(&value);
        self.curl_ui.url_variable = Some(name);
        self.curl_ui.header_suggestions = None;
        self.curl_ui.url_variable_at = token.start;
        self.curl_ui.choice = None;
        self.curl_ui.request_menu = false;
        self.curl_ui.drag_field = None;
        self.warning = "Set the variable value and save. Text or a JSON scalar is accepted.".into();
        self.controls
            .push(Action::Dialog(DialogAction::Edit(URL_VARIABLE_VALUE)));
        self.focus = self.controls.len() - 1;
        true
    }

    pub fn save_url_variable(&mut self) -> anyhow::Result<()> {
        let Some(name) = self.curl_ui.url_variable.clone() else {
            return Ok(());
        };
        let index = crate::api_client::VARIABLES;
        let mut values: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(&self.fields[index].value)
                .map_err(|e| anyhow::anyhow!("Fix the Variables JSON first: {e}"))?;
        let text = &self.fields[URL_VARIABLE_VALUE].value;
        let value = serde_json::from_str::<serde_json::Value>(text)
            .unwrap_or_else(|_| serde_json::Value::String(text.clone()));
        anyhow::ensure!(
            !value.is_array() && !value.is_object(),
            "Use text, a number, boolean or null."
        );
        values.insert(name.clone(), value);
        let json = serde_json::to_string_pretty(&values)?;
        anyhow::ensure!(
            json.len() <= crate::ui::editor::LIMIT,
            "Variables are too large."
        );
        let editor = &mut self.curl_ui.editors[index];
        editor.move_to(&self.fields[index].value, 0, false);
        editor.move_to(
            &self.fields[index].value,
            self.fields[index].value.len(),
            true,
        );
        editor.replace(&mut self.fields[index].value, &json, false);
        self.curl_preview.clear();
        self.dismiss_url_variable();
        self.warning = format!("Saved [{name}] to Variables.");
        self.focus_field(1);
        Ok(())
    }

    pub(super) fn draw_curl(
        &mut self,
        scene: &mut Scene,
        width: f32,
        height: f32,
        scale: f32,
    ) -> (Rect, Vec<(Rect, Action)>) {
        self.draw_scale = scale;
        let dt = self.curl_ui.scroll_at.elapsed().as_secs_f32().min(0.05);
        self.curl_ui.scroll_at = Instant::now();
        let alpha = 1.0 - (-24.0 * dt).exp();
        self.body_scroll += (self.curl_ui.body_target - self.body_scroll) * alpha;
        self.curl_ui.response_scroll +=
            (self.curl_ui.response_target - self.curl_ui.response_scroll) * alpha;
        if (self.body_scroll - self.curl_ui.body_target).abs() < 0.1 {
            self.body_scroll = self.curl_ui.body_target;
        }
        if (self.curl_ui.response_scroll - self.curl_ui.response_target).abs() < 0.1 {
            self.curl_ui.response_scroll = self.curl_ui.response_target;
        }
        self.curl_ui.body_animating = (self.body_scroll - self.curl_ui.body_target).abs() > 0.1;
        self.curl_ui.editor_bounds.clear();
        let w = if let Some(docked) = self.curl_ui.dock_width {
            docked.min(width)
        } else if width >= 900.0 {
            (width * 0.8).min(1080.0)
        } else {
            width
        };
        let h = (height - super::super::tabs::BAR_HEIGHT).max(1.0);
        let t = (self
            .curl_ui
            .closing
            .unwrap_or(self.curl_ui.opened)
            .elapsed()
            .as_secs_f32()
            / SLIDE.as_secs_f32())
        .min(1.0);
        let eased = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
        let progress = if self.curl_ui.closing.is_some() {
            self.curl_ui.close_from * (1.0 - eased)
        } else {
            eased
        };
        let x = width - w * progress;
        let rect = |a, b, c, d| Rect {
            x: (x + a) * scale,
            y: (40.0 + b) * scale,
            width: c * scale,
            height: d * scale,
        };
        let bounds = rect(0.0, 0.0, w, h);
        self.curl_ui.bounds = Some(bounds);
        let mut layer = Scene {
            colors: scene.colors,
            ..Scene::default()
        };
        let c = layer.colors.api_client();
        layer.colors = c;
        layer.fill(bounds, c.surface);
        layer.fill(rect(0.0, 0.0, 1.0, h), c.border);
        let focus_action = self.controls.get(self.focus).cloned();
        self.controls.clear();
        let mut hits = Vec::new();
        let mut choice_anchor = None;
        let mut request_menu_anchor = None;
        let has_tabs = !self.curl_ui.request_tabs.is_empty();
        let request_offset = if has_tabs && h >= 480.0 { 40.0 } else { 0.0 };
        layer.fill(rect(1.0, 0.0, w - 1.0, 44.0 + request_offset), c.strip);
        self.curl_ui.request_offset = request_offset;
        if has_tabs {
            let bar = if request_offset > 0.0 {
                rect(16.0, 44.0, w - 32.0, 40.0)
            } else {
                rect(16.0, 10.0, (w - 272.0).max(96.0), 28.0)
            };
            let content_y = bar.y + bar.height;
            layer.fill(
                Rect {
                    x: bounds.x + scale,
                    y: content_y,
                    width: (bounds.width - scale).max(0.0),
                    height: (bounds.y + bounds.height - content_y).max(0.0),
                },
                c.surface,
            );
            request_menu_anchor = Some(request_tabs(
                &mut layer,
                bar,
                scale,
                &self.curl_ui.request_tabs,
                self.curl_ui.request_active,
                self.hover.as_ref(),
                focus_action.as_ref(),
                &mut self.controls,
                &mut hits,
            ));
        }

        if !has_tabs || request_offset > 0.0 {
            ApiIcon::Api.draw_in(&mut layer, rect(20.0, 16.0, 16.0, 16.0), c.muted);
            layer.heading(
                rect(44.0, 12.0, (w - 304.0).max(60.0), 26.0),
                "API Client",
                c.text,
                16.0 * scale,
            );
        }
        let mut control =
            |scene: &mut Scene, b: Rect, label: &str, action: Action, primary: bool| {
                let focused =
                    self.controls.len() == self.focus || self.hover.as_ref() == Some(&action);
                api_button(
                    scene,
                    b,
                    label,
                    icon_for(&action),
                    scale,
                    focused,
                    primary,
                    if matches!(action, Action::Curl(C::Cycle(0))) {
                        Some(method_color(label))
                    } else {
                        None
                    },
                );
                self.controls.push(action.clone());
                hits.push((b, action));
            };
        control(
            &mut layer,
            rect(w - 240.0, 10.0, 84.0, 28.0),
            "Code",
            Action::Curl(C::Preview),
            false,
        );
        control(
            &mut layer,
            rect(w - 148.0, 10.0, 84.0, 28.0),
            "Copy",
            Action::Curl(C::Copy),
            false,
        );
        control(
            &mut layer,
            rect(w - 56.0, 10.0, 40.0, 28.0),
            "×",
            Action::Curl(C::Close),
            false,
        );
        let method = rect(16.0, 58.0 + request_offset, 104.0, 32.0);
        control(
            &mut layer,
            method,
            &self.fields[0].value,
            Action::Curl(C::Cycle(0)),
            false,
        );
        if self.curl_ui.choice == Some(0) {
            choice_anchor = Some(method);
        }
        let url = rect(128.0, 58.0 + request_offset, (w - 248.0).max(40.0), 32.0);
        let url_action = Action::Dialog(DialogAction::Edit(1));
        self.curl_ui.editors[1].draw(
            &mut layer,
            &self.fields[1].value,
            EditorView {
                field: 1,
                bounds: url,
                focused: self.controls.len() == self.focus,
                multiline: false,
                masked: false,
                json: false,
                scale,
            },
        );
        self.curl_ui.editor_bounds.push((1, url));
        if self.fields[1].value.is_empty() {
            layer.label(
                rect(138.0, 64.0 + request_offset, (w - 270.0).max(20.0), 20.0),
                "https://api.example.com",
                c.muted,
            );
        }
        self.controls.push(url_action.clone());
        hits.push((url, url_action));
        let send_action = if self.running { C::Stop } else { C::Run };
        let send = rect(w - 112.0, 58.0 + request_offset, 96.0, 32.0);
        api_button(
            &mut layer,
            send,
            if self.running { "Stop" } else { "Send" },
            Some(if self.running {
                ApiIcon::Stop
            } else {
                ApiIcon::Send
            }),
            scale,
            self.controls.len() == self.focus,
            true,
            None,
        );
        let action = Action::Curl(send_action);
        self.controls.push(action.clone());
        hits.push((send, action));
        let mut names = if w < 620.0 {
            vec!["Params", "Auth", "Headers", "Body", "Settings"]
        } else {
            vec!["Params", "Authorization", "Headers", "Body", "Settings"]
        };
        if self.fields.len() > crate::api_client::VARIABLES {
            names.push("Variables");
        }
        let widths = [88.0, 142.0, 102.0, 88.0, 110.0, 116.0];
        let total: f32 = widths[..names.len()].iter().sum();
        let factor = ((w - 32.0) / total).min(1.0);
        let mut tab_x = 16.0;
        layer.fill(rect(0.0, 144.0 + request_offset, w, 1.0), c.border);
        for (i, label) in names.iter().enumerate() {
            let tw = widths[i] * factor;
            let b = rect(tab_x, 108.0 + request_offset, tw, 37.0);
            let active = self.curl_ui.tab == i;
            let ink = if active { c.accent } else { c.muted };
            if active {
                layer.fill(rect(tab_x, 143.0 + request_offset, tw, 2.0), c.accent);
            }
            let slot = rect(tab_x + 6.0, 116.0 + request_offset, 16.0, 16.0);
            match i {
                0 => ActionIcon::Sliders.draw_in(&mut layer, slot, ink),
                1 => ApiIcon::Key.draw_in(&mut layer, slot, ink),
                2 => ApiIcon::List.draw_in(&mut layer, slot, ink),
                3 => ApiIcon::Braces.draw_in(&mut layer, slot, ink),
                4 => ActionIcon::Gear.draw_in(&mut layer, slot, ink),
                _ => ApiIcon::Code.draw_in(&mut layer, slot, ink),
            }
            layer.label(
                rect(tab_x + 28.0, 115.0 + request_offset, tw - 30.0, 22.0),
                *label,
                ink,
            );
            let a = Action::Curl(C::Tab(i));
            self.controls.push(a.clone());
            hits.push((b, a));
            tab_x += tw;
        }
        let footer_h = 32.0;
        let (split_min, split_max) = self.curl_ui.request_split_limits(h);
        let response_top = (h * self.curl_ui.split_ratio).clamp(split_min, split_max);
        self.curl_ui.split_top = response_top;
        self.curl_ui.split_handle = Some(rect(1.0, response_top - 5.0, w - 2.0, 10.0));
        let viewport = rect(
            12.0,
            145.0 + request_offset,
            w - 24.0,
            (response_top - 145.0 - request_offset).max(24.0),
        );
        self.viewport = Some(viewport);
        let mut body = Scene {
            colors: c,
            ..Scene::default()
        };
        let mut body_hits = Vec::new();
        let wide_auth = self.curl_ui.tab == 1 && w >= 650.0;
        let left = if wide_auth { 242.0 } else { 20.0 };
        let content_width = w - left - 20.0;
        let mut top = 152.0 + request_offset;
        let tab = self.curl_ui.tab;
        let pair_table = match tab {
            0 => Some(0),
            2 => Some(1),
            _ => None,
        };
        if let Some(table) = pair_table {
            self.sync_pair_table(table);
        }
        let row_table = pair_table.filter(|table| !self.curl_ui.tables[*table].bulk);
        let fields: Vec<usize> = match tab {
            0 | 2 if row_table.is_some() => Vec::new(),
            0 => vec![12],
            1 => match self.fields[2].value.as_str() {
                "bearer" => vec![2, 3],
                "basic" => vec![2, 4, 5],
                _ => vec![2],
            },
            2 => vec![6],
            3 => match self.fields[7].value.as_str() {
                "json" | "raw" => vec![7, 8],
                "file" | "json-file" => vec![7, 9],
                "multipart" => vec![7, 8, 9, 10],
                _ => vec![7],
            },
            5 if self.fields.len() > crate::api_client::VARIABLES => {
                vec![crate::api_client::VARIABLES]
            }
            _ => vec![11],
        };
        if let Some(table) = row_table {
            let area = rect(
                left,
                top - self.body_scroll,
                content_width,
                response_top - top,
            );
            top += self.draw_pair_table(
                &mut body,
                area,
                scale,
                table,
                focus_action.as_ref(),
                &mut body_hits,
            );
        }
        if wide_auth {
            body.fill(
                rect(
                    224.0,
                    145.0 + request_offset,
                    1.0,
                    (response_top - 145.0 - request_offset).max(24.0),
                ),
                c.border,
            );
        }
        for index in fields {
            let selector = matches!(index, 2 | 7);
            let label = match index {
                2 => "Auth type",
                3 => "Token",
                4 => "Username",
                5 => "Password",
                6 => "Headers • JSON object",
                7 => "Body type",
                8 => {
                    if self.fields[7].value == "multipart" {
                        "Text fields • JSON object"
                    } else {
                        "Request body"
                    }
                }
                9 => "File",
                10 => "File field name",
                11 => "Timeout (seconds)",
                13 => "Shared variables - JSON object",
                12 => "Query parameters • JSON object",
                _ => "",
            };
            let field_left = if wide_auth && index == 2 { 20.0 } else { left };
            let field_width = if selector {
                content_width.min(if wide_auth && index == 2 {
                    188.0
                } else {
                    210.0
                })
            } else if index == 11 {
                120.0
            } else if wide_auth && index == 2 {
                188.0
            } else {
                content_width
            };
            let field_top = if wide_auth && index != 2 {
                top.max(152.0 + request_offset)
            } else {
                top
            };
            let json_field = matches!(index, 6 | 12 | 13)
                || (index == 8 && matches!(self.fields[7].value.as_str(), "json" | "multipart"));
            let toolbar_width = if json_field { 100.0 } else { 0.0 }
                + if pair_table.is_some() { 96.0 } else { 0.0 };
            body.label(
                rect(
                    field_left,
                    field_top - self.body_scroll,
                    (field_width - toolbar_width).max(1.0),
                    20.0,
                ),
                label,
                c.muted,
            );
            if json_field {
                let b = rect(
                    field_left + field_width - toolbar_width,
                    field_top - self.body_scroll - 2.0,
                    96.0,
                    24.0,
                );
                let action = Action::Curl(C::FormatJson(index));
                api_button(
                    &mut body,
                    b,
                    "Format",
                    Some(ApiIcon::Braces),
                    scale,
                    self.hover.as_ref() == Some(&action),
                    false,
                    None,
                );
                self.controls.push(action.clone());
                body_hits.push((b, action));
            }
            let mut y = field_top + 24.0;
            if let Some(error) =
                pair_table.and_then(|table| self.curl_ui.tables[table].error.as_deref())
            {
                body.label(
                    rect(field_left, y - self.body_scroll, field_width, 20.0),
                    error,
                    c.danger,
                );
                y += 24.0;
            }
            if let Some(table) = pair_table {
                let b = rect(w - 112.0, field_top - self.body_scroll - 2.0, 92.0, 24.0);
                let action = Action::Curl(C::TableBulk(table));
                api_button(
                    &mut body,
                    b,
                    "Rows",
                    None,
                    scale,
                    self.hover.as_ref() == Some(&action),
                    false,
                    None,
                );
                self.controls.push(action.clone());
                body_hits.push((b, action));
            }
            let action = if selector {
                Action::Curl(C::Cycle(index))
            } else {
                Action::Dialog(DialogAction::Edit(index))
            };
            let focused = self.controls.len() == self.focus;
            let secret = matches!(index, 3 | 5) && !self.curl_ui.reveal;
            let multiline = matches!(index, 6 | 8 | 12 | 13);
            let fills_section = multiline
                && (matches!(tab, 0 | 2 | 5)
                    || (tab == 3 && matches!(self.fields[7].value.as_str(), "json" | "raw")));
            let field_h = if fills_section {
                (response_top - y).max(84.0)
            } else if multiline {
                124.0
            } else {
                36.0
            };
            let b = rect(field_left, y - self.body_scroll, field_width, field_h);
            if selector {
                let value = match self.fields[index].value.as_str() {
                    "none" => "None",
                    "bearer" => "Bearer Token",
                    "basic" => "Basic Auth",
                    "json" => "JSON",
                    "raw" => "Raw text",
                    "file" => "File",
                    "json-file" => "JSON file",
                    "multipart" => "Multipart form",
                    v => v,
                };
                api_button(
                    &mut body,
                    b,
                    value,
                    Some(ApiIcon::Chevron),
                    scale,
                    focused || self.hover.as_ref() == Some(&action),
                    false,
                    None,
                );
                if self.curl_ui.choice == Some(index) {
                    choice_anchor = Some(b);
                }
            } else {
                self.curl_ui.editors[index].draw(
                    &mut body,
                    &self.fields[index].value,
                    EditorView {
                        field: index,
                        bounds: b,
                        focused,
                        multiline,
                        masked: secret,
                        json: json_field,
                        scale,
                    },
                );
                if let Some(clipped) = b.intersection(viewport) {
                    self.curl_ui.editor_bounds.push((index, clipped));
                }
            }
            self.controls.push(action.clone());
            body_hits.push((b, action));
            if !(wide_auth && index == 2) {
                top = y + field_h + if fills_section { 0.0 } else { 16.0 };
            }
            if index == 9 || matches!(index, 3 | 5) {
                let (text, action) = if index == 9 {
                    ("Choose file", C::Browse)
                } else {
                    (
                        if self.curl_ui.reveal {
                            "Hide secret"
                        } else {
                            "Show secret"
                        },
                        C::Reveal,
                    )
                };
                let b = rect(
                    field_left,
                    top - self.body_scroll,
                    field_width.min(150.0),
                    30.0,
                );
                let action = Action::Curl(action);
                api_button(
                    &mut body,
                    b,
                    text,
                    Some(if index == 9 {
                        ApiIcon::Folder
                    } else if self.curl_ui.reveal {
                        ApiIcon::EyeOff
                    } else {
                        ApiIcon::Eye
                    }),
                    scale,
                    self.controls.len() == self.focus || self.hover.as_ref() == Some(&action),
                    false,
                    None,
                );
                self.controls.push(action.clone());
                body_hits.push((b, action));
                top += 42.0;
            }
        }
        if tab == 1 {
            let lines = wrap_text(
                "Authorization is added automatically when you send the request.",
                if wide_auth {
                    24
                } else {
                    ((w - 40.0) / 8.0).max(12.0) as usize
                },
            );
            let help_top = if wide_auth {
                224.0 + request_offset
            } else {
                top
            };
            for (i, line) in lines.iter().enumerate() {
                body.label(
                    rect(
                        20.0,
                        help_top - self.body_scroll + i as f32 * 20.0,
                        if wide_auth { 188.0 } else { w - 40.0 },
                        20.0,
                    ),
                    line,
                    c.muted,
                );
            }
            top = top.max(help_top + lines.len() as f32 * 20.0);
        }
        if tab == 4 {
            let action = Action::Curl(C::Redirects);
            let b = rect(20.0, top - self.body_scroll, (w - 40.0).min(220.0), 34.0);
            button(
                &mut body,
                b,
                &format!("Follow redirects: {}", if self.save { "On" } else { "Off" }),
                scale,
                true,
                self.controls.len() == self.focus,
                false,
            );
            self.controls.push(action.clone());
            body_hits.push((b, action));
            top += 54.0;
        }
        self.body_max = (top - response_top).max(0.0);
        self.body_scroll = self.body_scroll.min(self.body_max);
        self.curl_ui.body_target = self.curl_ui.body_target.min(self.body_max);
        self.focus_bounds = body_hits.clone();
        body.clip_to(viewport);
        layer.append(body);
        hits.extend(
            body_hits
                .into_iter()
                .filter_map(|(r, a)| r.intersection(viewport).map(|r| (r, a))),
        );
        if self.body_max > 0.0 {
            let track_h = viewport.height / scale;
            let thumb_h = (track_h * track_h / (track_h + self.body_max)).max(20.0);
            let y = 145.0 + request_offset + (track_h - thumb_h) * self.body_scroll / self.body_max;
            layer.rounded(rect(w - 7.0, y, 3.0, thumb_h), 1.5 * scale, false, c.border);
        }
        layer.fill(rect(0.0, response_top, w, 1.0), c.border);
        if split_max > split_min {
            layer.rounded(
                rect(w * 0.5 - 20.0, response_top - 1.5, 40.0, 3.0),
                1.5 * scale,
                false,
                if self.curl_ui.split_drag.is_some() {
                    c.accent
                } else {
                    c.muted
                },
            );
        }
        if w >= 560.0 {
            layer.label(
                rect(20.0, response_top + 12.0, 96.0, 22.0),
                if self.curl_ui.show_code {
                    "Code"
                } else {
                    "Response"
                },
                c.muted,
            );
        }
        let response_y = response_top + 44.0;
        let response_view = rect(
            16.0,
            response_y,
            w - 32.0,
            (h - response_y - footer_h).max(1.0),
        );
        self.curl_ui.response_viewport = Some(response_view);
        {
            let html = self.curl_ui.response.as_ref().is_some_and(|response| {
                crate::web_preview::is_html(&response.headers, &response.body)
            });
            let tab_start = if w >= 560.0 { 128.0 } else { 16.0 };
            let tab_width = if w >= 560.0 {
                78.0
            } else {
                ((w - 140.0) / 3.0).clamp(56.0, 78.0)
            };
            for (i, (label, action, selected, enabled)) in [
                (
                    "Body",
                    C::ResponseTab(false),
                    !self.curl_ui.response_headers && !self.curl_ui.response_preview,
                    true,
                ),
                (
                    "Headers",
                    C::ResponseTab(true),
                    self.curl_ui.response_headers && !self.curl_ui.response_preview,
                    true,
                ),
                (
                    "Preview",
                    C::ResponsePreview,
                    self.curl_ui.response_preview,
                    html && !self.running,
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let b = rect(
                    tab_start + i as f32 * tab_width,
                    response_top + 8.0,
                    tab_width - 4.0,
                    28.0,
                );
                button(
                    &mut layer,
                    b,
                    label,
                    scale,
                    enabled,
                    selected && !self.curl_ui.show_code,
                    false,
                );
                if enabled {
                    let action = Action::Curl(action);
                    self.controls.push(action.clone());
                    hits.push((b, action));
                }
            }
            let copy = rect(w - 104.0, response_top + 8.0, 84.0, 28.0);
            button(
                &mut layer,
                copy,
                "Copy",
                scale,
                self.curl_ui.response.is_some(),
                false,
                false,
            );
            if self.curl_ui.response.is_some() {
                let a = Action::Curl(C::CopyResponse);
                self.controls.push(a.clone());
                hits.push((copy, a));
            }
        }
        let (text, tone) =
            if self.curl_ui.response_preview && !self.curl_ui.show_code && !self.running {
                let message = if let Some(error) = &self.curl_ui.preview_error {
                    error.as_str()
                } else if !self.curl_ui.response.as_ref().is_some_and(|response| {
                    crate::web_preview::is_html(&response.headers, &response.body)
                }) {
                    "This response is not HTML. Select Body to view its contents."
                } else if cfg!(windows) {
                    "Loading webpage preview..."
                } else {
                    "Webpage preview is currently available on Windows."
                };
                (message, c.muted)
            } else if self.curl_ui.show_code {
                (self.curl_preview.as_str(), c.text)
            } else if self.running {
                ("Sending request…", c.muted)
            } else if let Some(response) = &self.curl_ui.response {
                (
                    if self.curl_ui.response_headers {
                        response.headers.as_str()
                    } else {
                        response.body.as_str()
                    },
                    c.text,
                )
            } else {
                ("No response yet.", c.muted)
            };
        let columns = ((w - 52.0) / 8.1).max(12.0) as usize;
        let revision = self.curl_ui.response_revision.wrapping_mul(4)
            + (self.curl_ui.show_code as u64) * 2
            + self.curl_ui.response_headers as u64;
        let json_response = !self.curl_ui.response_preview
            && !self.curl_ui.show_code
            && !self.running
            && !self.curl_ui.response_headers
            && self.curl_ui.response.is_some();
        if json_response {
            self.curl_ui.response_syntax.update(text, revision, true);
        }
        if json_response && self.curl_ui.response_syntax.has_tokens() {
            self.curl_ui
                .response_layout
                .update_readable(text, revision, columns);
        } else {
            self.curl_ui.response_layout.update(text, revision, columns);
        }
        let response_lines = &self.curl_ui.response_layout.rows;
        self.curl_ui.response_max =
            (response_lines.len() as f32 * 20.0 - response_view.height / scale).max(0.0);
        self.curl_ui.response_target = self.curl_ui.response_target.min(self.curl_ui.response_max);
        self.curl_ui.response_scroll = self.curl_ui.response_scroll.min(self.curl_ui.response_max);
        let mut response_layer = Scene {
            colors: c,
            ..Default::default()
        };
        let first = (self.curl_ui.response_scroll / 20.0).floor() as usize;
        let visible = (response_view.height / scale / 20.0).ceil() as usize + 2;
        for (i, range) in response_lines.iter().enumerate().skip(first).take(visible) {
            let indent = self.curl_ui.response_layout.indents[i];
            response_layer.label(
                rect(
                    20.0,
                    response_y + i as f32 * 20.0 - self.curl_ui.response_scroll,
                    w - 40.0,
                    20.0,
                ),
                format!("{}{}", " ".repeat(indent), &text[range.clone()]),
                tone,
            );
            let label = response_layer.labels.last_mut().unwrap();
            label.monospace = true;
            label.size = Some(13.0 * scale);
            if json_response {
                label.syntax = self
                    .curl_ui
                    .response_syntax
                    .spans(range.clone(), c.background[0] > 128);
                for span in &mut label.syntax {
                    span.range.start += indent;
                    span.range.end += indent;
                }
            }
        }
        response_layer.clip_to(response_view);
        layer.append(response_layer);
        layer.fill(rect(0.0, h - footer_h, w, 1.0), c.border);
        let has_error = message_color(&self.warning, c) == c.danger;
        let network_anchor = if has_error {
            layer.label(
                rect(16.0, h - footer_h + 6.0, w - 32.0, 20.0),
                &self.warning,
                c.danger,
            );
            None
        } else {
            self.draw_response_summary(
                &mut layer,
                rect(0.0, h - footer_h, w, footer_h),
                scale,
                &mut hits,
            )
        };
        if let (Some(index), Some(anchor)) = (self.curl_ui.choice, choice_anchor) {
            let choices = crate::curl::choices(index);
            let pad = 8.0 * scale;
            let gap = 4.0 * scale;
            let available = (height * scale - anchor.y - anchor.height - 12.0 * scale).max(0.0);
            let row_h =
                ((available - 2.0 * pad) / choices.len() as f32).clamp(28.0 * scale, 36.0 * scale);
            let menu_h = choices.len() as f32 * row_h + 2.0 * pad;
            let menu = Rect {
                x: anchor.x,
                y: (anchor.y + anchor.height + gap)
                    .min((height * scale - menu_h - 8.0 * scale).max(40.0 * scale)),
                width: anchor.width.max(160.0 * scale),
                height: menu_h,
            };
            hits.push((rect(0.0, 0.0, w, h), Action::Curl(C::DismissChoices)));
            let previous = layer.labels.len();
            let previous_icons = layer.icons.len();
            panel(&mut layer, menu, scale);
            layer.obscure_labels(previous, menu);
            layer.obscure_icons(previous_icons, menu);
            for (i, label) in choices.iter().enumerate() {
                let b = Rect {
                    x: menu.x + pad,
                    y: menu.y + pad + i as f32 * row_h,
                    width: menu.width - 2.0 * pad,
                    height: row_h,
                };
                if self.curl_ui.choice_focus == i {
                    layer.rounded(b, 4.0 * scale, false, c.selection);
                }
                layer.label(
                    Rect {
                        x: b.x + 10.0 * scale,
                        y: b.y + (b.height - 20.0 * scale) * 0.5,
                        width: b.width - 20.0 * scale,
                        height: 20.0 * scale,
                    },
                    choice_label(index, label),
                    c.text,
                );
                hits.push((b, Action::Curl(C::Choose(index, i))));
            }
        }
        if self.curl_ui.request_menu
            && has_tabs
            && let Some(anchor) = request_menu_anchor
        {
            hits.push((bounds, Action::Curl(C::DismissChoices)));
            let menu_width = (340.0 * scale).min(bounds.width - 24.0 * scale);
            let row_h = 32.0 * scale;
            let pad = 8.0 * scale;
            let y = anchor.y + anchor.height + 4.0 * scale;
            let count = self.curl_ui.request_tabs.len();
            let visible = (((height * scale - y - 12.0 * scale - 2.0 * pad) / row_h).floor()
                as usize)
                .max(1)
                .min(count);
            let first = self
                .curl_ui
                .request_menu_focus
                .saturating_sub(visible - 1)
                .min(count - visible);
            let menu = Rect {
                x: (anchor.x + anchor.width - menu_width).clamp(
                    bounds.x + 8.0 * scale,
                    bounds.x + bounds.width - menu_width - 8.0 * scale,
                ),
                y,
                width: menu_width,
                height: visible as f32 * row_h + 2.0 * pad,
            };
            let labels = layer.labels.len();
            let icons = layer.icons.len();
            panel(&mut layer, menu, scale);
            layer.obscure_labels(labels, menu);
            layer.obscure_icons(icons, menu);
            for (index, tab) in self
                .curl_ui
                .request_tabs
                .iter()
                .enumerate()
                .skip(first)
                .take(visible)
            {
                let row = Rect {
                    x: menu.x + pad,
                    y: menu.y + pad + (index - first) as f32 * row_h,
                    width: menu.width - 2.0 * pad,
                    height: row_h,
                };
                let action = Action::Curl(C::SelectRequest(index));
                if index == self.curl_ui.request_menu_focus || self.hover.as_ref() == Some(&action)
                {
                    layer.rounded(row, 4.0 * scale, false, c.hover);
                }
                layer.label_weight(
                    Rect {
                        x: row.x + 8.0 * scale,
                        y: row.y + 7.0 * scale,
                        width: 56.0 * scale,
                        height: 18.0 * scale,
                    },
                    &tab.method,
                    tab_method_color(&tab.method, c.surface[0] > 128),
                    true,
                );
                layer.labels.last_mut().unwrap().size = Some(11.0 * scale);
                layer.label(
                    Rect {
                        x: row.x + 66.0 * scale,
                        y: row.y + 6.0 * scale,
                        width: row.width - 76.0 * scale,
                        height: 20.0 * scale,
                    },
                    tab_ellipsis(
                        &tab.title,
                        ((row.width / scale - 76.0) / 7.0).floor() as usize,
                    ),
                    if index == self.curl_ui.request_active {
                        c.text
                    } else {
                        c.muted
                    },
                );
                hits.push((row, action));
            }
            if count > visible {
                let track = menu.height - 2.0 * pad;
                let thumb = (track * visible as f32 / count as f32).max(12.0 * scale);
                layer.rounded(
                    Rect {
                        x: menu.x + menu.width - 4.0 * scale,
                        y: menu.y + pad + (track - thumb) * first as f32 / (count - visible) as f32,
                        width: 2.0 * scale,
                        height: thumb,
                    },
                    scale,
                    false,
                    c.muted,
                );
            }
        }
        self.draw_header_suggestions(&mut layer, bounds, scale, focus_action.as_ref(), &mut hits);
        if let Some(name) = self.curl_ui.url_variable.clone() {
            let menu_w = (w - 32.0).clamp(96.0, 360.0) * scale;
            let error = self.warning.starts_with("Error:");
            let menu_h = (h - 16.0).min(if error { 152.0 } else { 124.0 }) * scale;
            let visible_start = self.fields[1]
                .value
                .grapheme_indices(true)
                .nth(self.curl_ui.editors[1].horizontal)
                .map_or(self.fields[1].value.len(), |(at, _)| at);
            let token_at = self
                .curl_ui
                .url_variable_at
                .max(visible_start)
                .min(self.fields[1].value.len());
            let col = self.fields[1].value[visible_start..token_at]
                .graphemes(true)
                .count();
            let menu = Rect {
                x: (url.x + (12.0 + col as f32 * 8.1) * scale)
                    .min(bounds.x + bounds.width - menu_w - 16.0 * scale)
                    .max(bounds.x + 16.0 * scale),
                y: (url.y + url.height + 4.0 * scale)
                    .min(bounds.y + bounds.height - menu_h - 8.0 * scale),
                width: menu_w,
                height: menu_h,
            };
            let area = |x: f32, y: f32, width: f32, height: f32| Rect {
                x: menu.x + x * scale,
                y: menu.y + y * scale,
                width: width * scale,
                height: height * scale,
            };
            hits.push((bounds, Action::Curl(C::DismissChoices)));
            let previous = layer.labels.len();
            let previous_icons = layer.icons.len();
            panel(&mut layer, menu, scale);
            layer.obscure_labels(previous, menu);
            layer.obscure_icons(previous_icons, menu);
            let inner_w = menu_w / scale - 24.0;
            layer.label_weight(
                area(12.0, 10.0, inner_w, 22.0),
                format!("[{name}]"),
                c.accent,
                true,
            );
            let input = area(12.0, 40.0, inner_w, 36.0);
            self.controls.clear();
            self.curl_ui.editor_bounds.clear();
            let edit_action = Action::Dialog(DialogAction::Edit(URL_VARIABLE_VALUE));
            hits.push((menu, edit_action.clone()));
            self.controls.push(edit_action.clone());
            self.curl_ui.editors[URL_VARIABLE_VALUE].draw(
                &mut layer,
                &self.fields[URL_VARIABLE_VALUE].value,
                EditorView {
                    field: URL_VARIABLE_VALUE,
                    bounds: input,
                    focused: focus_action.as_ref() == Some(&edit_action),
                    multiline: false,
                    json: false,
                    masked: false,
                    scale,
                },
            );
            self.curl_ui.editor_bounds.push((URL_VARIABLE_VALUE, input));
            hits.push((input, edit_action));
            if error {
                layer.label(area(12.0, 84.0, inner_w, 22.0), &self.warning, c.danger);
            }
            let button_w = ((inner_w - 8.0) * 0.5).clamp(24.0, 80.0);
            for (x, label, action, primary) in [
                (
                    12.0 + inner_w - 2.0 * button_w - 8.0,
                    "Cancel",
                    C::DismissChoices,
                    false,
                ),
                (12.0 + inner_w - button_w, "Save", C::SaveUrlVariable, true),
            ] {
                let button = area(x.max(12.0), menu_h / scale - 40.0, button_w, 28.0);
                let action = Action::Curl(action);
                api_button(
                    &mut layer,
                    button,
                    label,
                    None,
                    scale,
                    focus_action.as_ref() == Some(&action),
                    primary,
                    None,
                );
                self.controls.push(action.clone());
                hits.push((button, action));
            }
        }
        self.draw_network_info(&mut layer, bounds, network_anchor, scale, &mut hits);
        if let Some(action) = focus_action
            && let Some(index) = self.controls.iter().position(|a| *a == action)
            && self.focus != index
        {
            self.focus = index;
            self.curl_ui.body_animating = true;
        }
        self.focus = self.focus.min(self.controls.len().saturating_sub(1));
        let window = Rect {
            x: 0.0,
            y: 40.0 * scale,
            width: width * scale,
            height: h * scale,
        };
        for label in &mut layer.labels {
            label.size.get_or_insert(14.0 * scale);
            if !self.curl_ui.pane_focused {
                label.caret = false;
                if let Some(editor) = &mut label.editor {
                    editor.caret = None;
                }
            }
        }
        layer.clip_to(window);
        scene.append(layer);
        hits = hits
            .into_iter()
            .filter_map(|(r, a)| r.intersection(window).map(|r| (r, a)))
            .collect();
        (bounds, hits)
    }
}

// Drawing helpers receive layout, appearance and interaction state together.
#[allow(clippy::too_many_arguments)]
fn request_tabs(
    scene: &mut Scene,
    bar: Rect,
    scale: f32,
    tabs: &[crate::api_client::RequestTab],
    active: usize,
    hover: Option<&Action>,
    focus: Option<&Action>,
    controls: &mut Vec<Action>,
    hits: &mut Vec<(Rect, Action)>,
) -> Rect {
    let c = scene.colors;
    let control_w = if bar.width < 250.0 * scale {
        22.0
    } else {
        40.0
    } * scale;
    let available = (bar.width - control_w * 2.0 - 8.0 * scale).max(28.0 * scale);
    let visible = ((available / (150.0 * scale)).floor() as usize)
        .max(1)
        .min(tabs.len());
    let start = (active / visible) * visible;
    let width = (available / visible as f32).min(300.0 * scale);
    let count = tabs.len().saturating_sub(start).min(visible);
    let tab_bounds = |index: usize| Rect {
        x: bar.x + (index - start) as f32 * width,
        y: bar.y + 6.0 * scale,
        width: (width - 3.0 * scale).max(1.0),
        height: bar.height - 6.0 * scale,
    };
    for (index, tab) in tabs.iter().enumerate().skip(start).take(visible) {
        let b = tab_bounds(index);
        let select = Action::Curl(C::SelectRequest(index));
        let close_action = Action::Curl(C::CloseRequest(index));
        let hovered = hover == Some(&select) || hover == Some(&close_action);
        let selected = index == active;
        let surface = if selected {
            c.surface
        } else if hovered {
            c.hover
        } else {
            c.strip
        };
        // The active tab joins the pane with rounded corners and no outline.
        if selected {
            scene.rounded(
                Rect {
                    height: b.height + 1.0,
                    ..b
                },
                8.0 * scale,
                true,
                surface,
            );
        } else if hovered {
            scene.rounded(b, 8.0 * scale, true, surface);
        }
        let inset = 16.0 * scale;
        let method_w = (tab.method.len() as f32 * 6.2 + 6.0) * scale;
        let center_y = b.y + b.height * 0.5;
        scene.label_weight(
            Rect {
                x: b.x + inset,
                y: center_y - 8.5 * scale,
                width: method_w.min((b.width - inset).max(1.0)),
                height: 17.0 * scale,
            },
            &tab.method,
            tab_method_color(&tab.method, c.surface[0] > 128),
            true,
        );
        scene.labels.last_mut().unwrap().size = Some(10.5 * scale);
        let title_x = b.x + inset + method_w;
        let title_w = (b.width - inset - method_w - 56.0 * scale).max(0.0);
        if title_w >= 8.0 * scale {
            scene.label_weight(
                Rect {
                    x: title_x,
                    y: center_y - 10.0 * scale,
                    width: title_w,
                    height: 23.0 * scale,
                },
                tab_ellipsis(&tab.title, (title_w / (7.6 * scale)).floor() as usize),
                if selected || hovered { c.text } else { c.muted },
                selected,
            );
            scene.labels.last_mut().unwrap().size = Some(14.0 * scale);
        }
        controls.push(select.clone());
        hits.push((b, select));
        if b.width >= 96.0 * scale {
            let close = Rect {
                x: b.x + b.width - 40.0 * scale,
                y: center_y - 14.0 * scale,
                width: 32.0 * scale,
                height: 28.0 * scale,
            };
            if hover == Some(&close_action) || focus == Some(&close_action) {
                scene.rounded(close, 4.0 * scale, false, c.hover);
            }
            let cx = b.x + b.width - 24.0 * scale;
            ActionIcon::TabClose.draw_tab_control(
                scene,
                cx / scale,
                center_y / scale,
                scale,
                c.text,
            );
            let tone = match tab.status {
                crate::api_client::RequestStatus::Draft => c.muted,
                crate::api_client::RequestStatus::Running => c.accent,
                crate::api_client::RequestStatus::Success => c.success,
                crate::api_client::RequestStatus::Error => c.danger,
            };
            scene.rounded(
                Rect {
                    x: close.x - 11.0 * scale,
                    y: center_y - 3.0 * scale,
                    width: 6.0 * scale,
                    height: 6.0 * scale,
                },
                3.0 * scale,
                false,
                tone,
            );
            controls.push(close_action.clone());
            hits.push((close, close_action));
        }
    }
    let tools_x =
        (bar.x + count as f32 * width + 4.0 * scale).min(bar.x + bar.width - 2.0 * control_w);
    let center_y = bar.y + 6.0 * scale + (bar.height - 6.0 * scale) * 0.5;
    let mut menu = bar;
    for (slot, action, enabled) in [
        (0, C::NewRequest, tabs.len() < crate::api_client::MAX_TABS),
        (1, C::RequestMenu, true),
    ] {
        let b = Rect {
            x: tools_x + slot as f32 * control_w,
            y: center_y - 14.0 * scale,
            width: control_w,
            height: 28.0 * scale,
        };
        let action = Action::Curl(action);
        if hover == Some(&action) || focus == Some(&action) {
            scene.rounded(b, 4.0 * scale, false, c.hover);
        }
        let cx = b.x + b.width * 0.5;
        let ink = if enabled { c.muted } else { c.border };
        let icon = if slot == 0 {
            ActionIcon::TabPlus
        } else {
            ActionIcon::TabDown
        };
        icon.draw_tab_control(scene, cx / scale, center_y / scale, scale, ink);
        if enabled {
            controls.push(action.clone());
            hits.push((b, action));
        }
        if slot == 1 {
            menu = b;
        }
    }
    // Paint after neighboring tabs so the active tab flares into the pane.
    if active >= start && active < start + count {
        let active_bounds = tab_bounds(active);
        // Overlap the pane by one physical pixel, including the shoulders, so
        // fractional DPI and neighboring tab edge antialiasing leave no seam.
        scene.outward_bottom_corners(
            Rect {
                height: active_bounds.height + 1.0,
                ..active_bounds
            },
            8.0 * scale,
            c.surface,
        );
    }
    menu
}

fn tab_method_color(method: &str, light: bool) -> [u8; 3] {
    if !light {
        return method_color(method);
    }
    match method {
        "GET" => [23, 121, 78],
        "POST" => [144, 95, 16],
        "PUT" => [36, 93, 164],
        "PATCH" => [122, 61, 169],
        "DELETE" => [180, 47, 60],
        _ => [25, 114, 126],
    }
}

fn tab_ellipsis(text: &str, max: usize) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    let mut graphemes = text.graphemes(true);
    let title: String = graphemes.by_ref().take(max.saturating_sub(1)).collect();
    if graphemes.next().is_some() {
        format!("{title}\u{2026}")
    } else {
        title
    }
}

fn choice_label(index: usize, value: &str) -> String {
    if index == 0 {
        return value.to_string();
    }
    match value {
        "none" => "None",
        "bearer" => "Bearer Token",
        "basic" => "Basic Auth",
        "json" => "JSON",
        "raw" => "Raw text",
        "file" => "File",
        "json-file" => "JSON file",
        "multipart" => "Multipart form",
        other => other,
    }
    .to_string()
}

fn icon_for(action: &Action) -> Option<ApiIcon> {
    match action {
        Action::Curl(C::Preview) => Some(ApiIcon::Code),
        Action::Curl(C::Copy | C::CopyResponse) => Some(ApiIcon::Copy),
        Action::Curl(C::Close) => Some(ApiIcon::Close),
        Action::Curl(C::Cycle(_)) => Some(ApiIcon::Chevron),
        _ => None,
    }
}
#[allow(clippy::too_many_arguments)]
fn api_button(
    scene: &mut Scene,
    b: Rect,
    label: &str,
    icon: Option<ApiIcon>,
    scale: f32,
    focused: bool,
    primary: bool,
    tone: Option<[u8; 3]>,
) {
    let c = scene.colors;
    let chevron = matches!(icon, Some(ApiIcon::Chevron));
    let close = matches!(icon, Some(ApiIcon::Close));
    let high_contrast = c.background == [0; 3];
    let ink = tone.unwrap_or(if primary {
        if high_contrast { [0; 3] } else { [255; 3] }
    } else {
        c.text
    });
    if primary || focused || chevron {
        scene.rounded(
            b,
            4.0 * scale,
            false,
            if primary {
                if high_contrast {
                    c.text
                } else if focused {
                    [29, 78, 216]
                } else {
                    [37, 99, 235]
                }
            } else if focused {
                c.hover
            } else {
                c.background
            },
        );
    }
    let with_leading_icon = icon.is_some() && !chevron && !close;
    let text_width =
        (label.graphemes(true).count() as f32 * 7.5 * scale).min((b.width - 40.0 * scale).max(1.0));
    let group_x = b.x + (b.width - text_width - 24.0 * scale) * 0.5;
    if let Some(icon) = icon {
        let x = if chevron {
            b.x + b.width - 24.0 * scale
        } else if close {
            b.x + (b.width - 16.0 * scale) / 2.0
        } else {
            group_x
        };
        if chevron || close {
            let icon = if close {
                ActionIcon::TabClose
            } else {
                ActionIcon::TabDown
            };
            icon.draw_tab_control(
                scene,
                x / scale + 8.0,
                (b.y + b.height * 0.5) / scale,
                scale,
                ink,
            );
        } else {
            icon.draw_in(
                scene,
                Rect {
                    x,
                    y: b.y + (b.height - 16.0 * scale) / 2.0,
                    width: 16.0 * scale,
                    height: 16.0 * scale,
                },
                ink,
            );
        }
    }
    if !close {
        if chevron {
            scene.label(
                Rect {
                    x: b.x + 10.0 * scale,
                    y: b.y + (b.height - 20.0 * scale) * 0.5,
                    width: (b.width - 38.0 * scale).max(1.0),
                    height: 20.0 * scale,
                },
                label,
                ink,
            );
        } else {
            scene.label_centered(
                Rect {
                    x: if with_leading_icon {
                        group_x + 24.0 * scale
                    } else {
                        b.x
                    },
                    y: b.y,
                    width: if with_leading_icon {
                        text_width
                    } else {
                        b.width
                    },
                    height: b.height,
                },
                label,
                ink,
            );
            scene.labels.last_mut().unwrap().bold = false;
        }
        scene.labels.last_mut().unwrap().size = Some(13.0 * scale);
    }
}

fn method_color(method: &str) -> [u8; 3] {
    match method {
        "GET" => [52, 180, 125],
        "POST" => [225, 166, 45],
        "PUT" => [82, 147, 224],
        "PATCH" => [173, 116, 221],
        "DELETE" => [227, 95, 107],
        _ => [65, 174, 188],
    }
}
