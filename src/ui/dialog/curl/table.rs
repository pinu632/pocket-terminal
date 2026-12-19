use super::*;
use crate::curl::table as pairs;

impl Dialog {
    fn ensure_pair_cells(&mut self, table: usize) {
        let rows = self.curl_ui.tables[table].rows.len();
        let last = pairs::cell(table, rows.min(pairs::MAX_ROWS - 1), 2);
        while self.fields.len() <= last {
            self.fields.push(Field {
                label: String::new(),
                value: if self.fields.len() == crate::api_client::VARIABLES {
                    "{}".into()
                } else {
                    String::new()
                },
            });
        }
        self.curl_ui
            .editors
            .resize_with(self.fields.len(), Default::default);
        if self.curl_ui.tables[table].hydrated {
            return;
        }
        for row in 0..=rows.min(pairs::MAX_ROWS - 1) {
            for column in 0..3 {
                let field = pairs::cell(table, row, column);
                let value = self.curl_ui.tables[table]
                    .rows
                    .get(row)
                    .map(|row| match column {
                        0 => row.key.clone(),
                        1 => row.value.clone(),
                        _ => row.description.clone(),
                    })
                    .unwrap_or_default();
                self.fields[field].value = value.clone();
                self.curl_ui.editors[field].reset(&value);
            }
        }
        self.curl_ui.tables[table].hydrated = true;
    }

    pub fn sync_pair_table(&mut self, table: usize) -> bool {
        if table > 1 {
            return false;
        }
        let field = pairs::source(table);
        if self.curl_ui.tables[table].source.as_deref() != Some(&self.fields[field].value)
            && let Err(error) = self.curl_ui.tables[table].import(&self.fields[field].value)
        {
            self.curl_ui.tables[table].error = Some(format!("Cannot show rows: {error}"));
            self.curl_ui.tables[table].bulk = true;
            return false;
        }
        self.ensure_pair_cells(table);
        true
    }

    fn write_pair_json(&mut self, table: usize) {
        match self.curl_ui.tables[table].json() {
            Ok(json) => {
                let source = pairs::source(table);
                self.fields[source].value = json.clone();
                // Table cells own undo history; reloading Bulk Edit starts at
                // this current map rather than replaying an obsolete snapshot.
                self.curl_ui.editors[source].reset(&json);
                self.curl_ui.tables[table].source = Some(json);
                self.curl_ui.tables[table].error = None;
                self.curl_preview.clear();
            }
            Err(error) => self.curl_ui.tables[table].error = Some(error.to_string()),
        }
    }

    pub fn pair_cell_changed(&mut self, field: usize) {
        let Some((table, row, column)) = pairs::position(field) else {
            return;
        };
        if row >= pairs::MAX_ROWS || row > self.curl_ui.tables[table].rows.len() {
            return;
        }
        let value = self.fields[field].value.clone();
        if row == self.curl_ui.tables[table].rows.len() {
            if value.is_empty() {
                return;
            }
            self.curl_ui.tables[table].rows.push(Default::default());
        }
        let entry = &mut self.curl_ui.tables[table].rows[row];
        match column {
            0 => entry.key = value,
            1 => entry.value = value,
            _ => entry.description = value,
        }
        self.write_pair_json(table);
        self.ensure_pair_cells(table);
        self.curl_ui.dismissed_header = None;
    }

    pub fn pair_table_action(&mut self, action: C) {
        match action {
            C::TableBulk(table) if table < 2 => {
                self.curl_ui.header_suggestions = None;
                if !self.curl_ui.tables[table].bulk && self.curl_ui.tables[table].error.is_some() {
                    self.warning = "Reduce the row values before switching to Bulk Edit.".into();
                    return;
                }
                if self.curl_ui.tables[table].bulk {
                    if self.sync_pair_table(table) {
                        self.curl_ui.tables[table].bulk = false;
                        self.curl_ui.tables[table].error = None;
                    }
                } else {
                    self.curl_ui.tables[table].bulk = true;
                }
                self.body_scroll = 0.0;
                self.curl_ui.body_target = 0.0;
                self.reset_focus();
            }
            C::TableToggle(table, row)
                if table < 2 && row < self.curl_ui.tables[table].rows.len() =>
            {
                let entry = &mut self.curl_ui.tables[table].rows[row];
                entry.enabled = !entry.enabled;
                self.write_pair_json(table);
            }
            C::TableDelete(table, row)
                if table < 2 && row < self.curl_ui.tables[table].rows.len() =>
            {
                self.curl_ui.tables[table].rows.remove(row);
                self.curl_ui.tables[table].hydrated = false;
                self.curl_ui.header_suggestions = None;
                self.write_pair_json(table);
                self.ensure_pair_cells(table);
                self.reset_focus();
            }
            C::HeaderSuggestion(field, value)
                if pairs::position(field).is_some_and(|(table, row, column)| {
                    table == 1
                        && column < 2
                        && row <= self.curl_ui.tables[1].rows.len()
                        && row < pairs::MAX_ROWS
                }) && field < self.fields.len() =>
            {
                let editor = &mut self.curl_ui.editors[field];
                editor.move_to(&self.fields[field].value, 0, false);
                editor.move_to(
                    &self.fields[field].value,
                    self.fields[field].value.len(),
                    true,
                );
                editor.replace(&mut self.fields[field].value, &value, false);
                self.pair_cell_changed(field);
                self.curl_ui.header_suggestions = None;
                self.curl_ui.dismissed_header = Some((field, value));
                // Selecting a header name advances to its value cell.
                let next = if pairs::position(field).unwrap().2 == 0 {
                    field + 1
                } else {
                    field
                };
                self.focus_field(next);
            }
            C::DismissHeaderSuggestions => {
                if let Some(menu) = self.curl_ui.header_suggestions.take() {
                    self.curl_ui.dismissed_header =
                        Some((menu.field, self.fields[menu.field].value.clone()));
                }
            }
            _ => {}
        }
    }

    pub(super) fn draw_pair_table(
        &mut self,
        scene: &mut Scene,
        area: Rect,
        scale: f32,
        table: usize,
        focus: Option<&Action>,
        hits: &mut Vec<(Rect, Action)>,
    ) -> f32 {
        let c = scene.colors;
        let rect = |x: f32, y: f32, width: f32, height: f32| Rect {
            x: area.x + x * scale,
            y: area.y + y * scale,
            width: width * scale,
            height: height * scale,
        };
        let width = area.width / scale;
        let count = self.curl_ui.tables[table]
            .rows
            .iter()
            .filter(|row| row.enabled && !row.key.is_empty())
            .count();
        scene.label(
            rect(0.0, 0.0, (width - 114.0).max(30.0), 24.0),
            format!(
                "{}  •  {count} active",
                if table == 0 {
                    "Query parameters"
                } else {
                    "Request headers"
                }
            ),
            c.muted,
        );
        let bulk = rect(width - 92.0, -2.0, 92.0, 28.0);
        let action = Action::Curl(C::TableBulk(table));
        api_button(
            scene,
            bulk,
            "Bulk Edit",
            None,
            scale,
            self.hover.as_ref() == Some(&action),
            false,
            None,
        );
        self.controls.push(action.clone());
        hits.push((bulk, action));
        let leading = 28.0;
        let available = (width - leading - 32.0).max(30.0);
        let columns = [available * 0.32, available * 0.42, available * 0.26];
        let starts = [
            leading,
            leading + columns[0],
            leading + columns[0] + columns[1],
        ];
        let rule =
            std::array::from_fn(|i| ((u16::from(c.surface[i]) + u16::from(c.border[i])) / 2) as u8);
        for column in 0..3 {
            scene.label(
                rect(
                    starts[column] + 12.0,
                    38.0,
                    (columns[column] - 14.0).max(1.0),
                    20.0,
                ),
                ["Key", "Value", "Notes"][column],
                c.muted,
            );
        }
        scene.fill(rect(0.0, 64.0, width, 1.0), rule);
        let rows = self.curl_ui.tables[table].rows.len();
        let visible_rows = if rows < pairs::MAX_ROWS {
            rows + 1
        } else {
            rows
        };
        for row in 0..visible_rows {
            let top = 65.0 + row as f32 * 38.0;
            let row_bounds = rect(0.0, top, width, 38.0);
            if !self
                .viewport
                .is_some_and(|viewport| row_bounds.intersection(viewport).is_some())
            {
                continue;
            }
            let enabled = self.curl_ui.tables[table]
                .rows
                .get(row)
                .is_none_or(|row| row.enabled);
            if row < rows {
                let check = rect(4.0, top + 12.0, 14.0, 14.0);
                checkbox(scene, check, enabled);
                let action = Action::Curl(C::TableToggle(table, row));
                self.controls.push(action.clone());
                hits.push((rect(0.0, top, leading, 38.0), action));
            } else {
                scene.label_centered(rect(0.0, top, leading, 36.0), "+", c.muted);
            }
            for column in 0..3 {
                let field = pairs::cell(table, row, column);
                let bounds = rect(starts[column], top, columns[column], 37.0);
                let action = Action::Dialog(DialogAction::Edit(field));
                let focused = focus == Some(&action);
                let saved = scene.colors.text;
                if !enabled {
                    scene.colors.text = c.muted;
                }
                self.curl_ui.editors[field].draw(
                    scene,
                    &self.fields[field].value,
                    EditorView {
                        field,
                        bounds,
                        focused,
                        multiline: false,
                        json: false,
                        masked: false,
                        scale,
                    },
                );
                scene.colors.text = saved;
                if self.fields[field].value.is_empty() {
                    scene.label(
                        rect(
                            starts[column] + 12.0,
                            top + 9.0,
                            (columns[column] - 16.0).max(1.0),
                            20.0,
                        ),
                        ["Add key", "Value", "Optional note"][column],
                        c.muted,
                    );
                }
                if let Some(clipped) = self.viewport.and_then(|view| bounds.intersection(view)) {
                    self.curl_ui.editor_bounds.push((field, clipped));
                }
                self.controls.push(action.clone());
                hits.push((bounds, action));
            }
            if row < rows {
                let action = Action::Curl(C::TableDelete(table, row));
                let bounds = rect(width - 28.0, top + 5.0, 28.0, 28.0);
                if self.hover.as_ref() == Some(&action) {
                    scene.rounded(bounds, 4.0 * scale, false, c.hover);
                }
                ActionIcon::Trash.draw_in(
                    scene,
                    rect(width - 22.0, top + 11.0, 16.0, 16.0),
                    c.muted,
                );
                self.controls.push(action.clone());
                hits.push((bounds, action));
            }
            scene.fill(rect(0.0, top + 37.0, width, 1.0), rule);
        }
        65.0 + visible_rows as f32 * 38.0
    }

    pub(super) fn draw_header_suggestions(
        &mut self,
        scene: &mut Scene,
        sheet: Rect,
        scale: f32,
        focus: Option<&Action>,
        hits: &mut Vec<(Rect, Action)>,
    ) {
        let Some(Action::Dialog(DialogAction::Edit(field))) = focus else {
            self.curl_ui.header_suggestions = None;
            return;
        };
        let field = *field;
        let Some((1, row, column @ 0..=1)) = pairs::position(field) else {
            self.curl_ui.header_suggestions = None;
            return;
        };
        if self.curl_ui.tab != 2
            || self.curl_ui.tables[1].bulk
            || self.curl_ui.url_variable.is_some()
            || self.curl_ui.choice.is_some()
            || self.curl_ui.request_menu
        {
            self.curl_ui.header_suggestions = None;
            return;
        }
        let query = &self.fields[field].value;
        if self
            .curl_ui
            .dismissed_header
            .as_ref()
            .is_some_and(|(at, text)| *at == field && text == query)
        {
            self.curl_ui.header_suggestions = None;
            return;
        }
        let key = &self.fields[pairs::cell(1, row, 0)].value;
        let values = pairs::suggestions(key, column, query);
        let Some((_, anchor)) = self
            .curl_ui
            .editor_bounds
            .iter()
            .find(|(index, _)| *index == field)
        else {
            self.curl_ui.header_suggestions = None;
            return;
        };
        if values.is_empty() {
            self.curl_ui.header_suggestions = None;
            return;
        }
        let selected = self
            .curl_ui
            .header_suggestions
            .as_ref()
            .filter(|menu| menu.field == field && menu.values == values)
            .map_or(0, |menu| menu.selected.min(values.len() - 1));
        let width = anchor
            .width
            .max(240.0 * scale)
            .min(sheet.width - 32.0 * scale);
        let height = (values.len() as f32 * 30.0 + 12.0) * scale;
        let below = anchor.y + anchor.height + 2.0 * scale;
        let y = if below + height <= sheet.y + sheet.height - 8.0 * scale {
            below
        } else {
            (anchor.y - height).max(sheet.y + 8.0 * scale)
        };
        let menu = Rect {
            x: anchor.x.min(sheet.x + sheet.width - width - 16.0 * scale),
            y,
            width,
            height,
        };
        let previous = scene.labels.len();
        let previous_icons = scene.icons.len();
        panel(scene, menu, scale);
        scene.obscure_labels(previous, menu);
        scene.obscure_icons(previous_icons, menu);
        self.curl_ui
            .editor_bounds
            .retain(|(_, bounds)| bounds.intersection(menu).is_none());
        for (index, value) in values.iter().enumerate() {
            let bounds = Rect {
                x: menu.x + 6.0 * scale,
                y: menu.y + (6.0 + index as f32 * 30.0) * scale,
                width: menu.width - 12.0 * scale,
                height: 30.0 * scale,
            };
            let action = Action::Curl(C::HeaderSuggestion(field, value.clone()));
            if index == selected || self.hover.as_ref() == Some(&action) {
                scene.rounded(bounds, 4.0 * scale, false, scene.colors.selection);
            }
            scene.label(
                Rect {
                    x: bounds.x + 10.0 * scale,
                    y: bounds.y + 5.0 * scale,
                    width: bounds.width - 20.0 * scale,
                    height: 20.0 * scale,
                },
                value,
                scene.colors.text,
            );
            hits.push((bounds, action));
        }
        self.curl_ui.header_suggestions = Some(HeaderSuggestions {
            field,
            values,
            selected,
        });
    }
}
