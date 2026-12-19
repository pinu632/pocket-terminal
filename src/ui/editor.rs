//! UTF-8 editing and cached visual rows. The request model remains plain strings.
use std::{
    collections::VecDeque,
    ops::Range,
    time::{Duration, Instant},
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;
use winit::keyboard::{Key, ModifiersState, NamedKey};

pub const LIMIT: usize = 65536;

#[derive(Clone, Debug, PartialEq)]
pub struct EditorLabel {
    pub caret_color: [u8; 3],
    pub selection_color: [u8; 3],
    pub field: usize,
    pub source_start: usize,
    pub source_end: usize,
    pub masked: bool,
    pub masked_offsets: Vec<usize>,
    pub caret: Option<usize>,
    pub selection: Option<Range<usize>>,
}
pub struct EditorHit {
    pub field: usize,
    pub at: usize,
}

pub struct EditorView {
    pub field: usize,
    pub bounds: super::chrome::Rect,
    pub focused: bool,
    pub multiline: bool,
    pub json: bool,
    pub masked: bool,
    pub scale: f32,
}

impl TextEditor {
    /// Only visible rows become scene labels. Cursor/selection are metadata,
    /// so moving either does not reshape the text.
    pub fn draw(&mut self, scene: &mut super::chrome::Scene, value: &str, view: EditorView) {
        use super::chrome::Rect;
        self.sync(value);
        let EditorView {
            field,
            bounds: b,
            focused,
            multiline,
            json,
            masked,
            scale,
        } = view;
        let c = scene.colors;
        if crate::curl::table::position(field).is_some() {
            scene.fill(b, c.surface);
            if focused {
                scene.fill(
                    Rect {
                        y: b.y + b.height - 2.0 * scale,
                        height: 2.0 * scale,
                        ..b
                    },
                    c.accent,
                );
            }
        } else {
            scene.rounded(
                b,
                4.0 * scale,
                false,
                if focused { c.accent } else { c.border },
            );
            scene.rounded(
                Rect {
                    x: b.x + scale,
                    y: b.y + scale,
                    width: b.width - 2.0 * scale,
                    height: b.height - 2.0 * scale,
                },
                3.0 * scale,
                false,
                c.background,
            );
        }
        let gutter = if multiline { 36.0 } else { 0.0 };
        let cols = ((b.width / scale - gutter - 24.0) / 8.1).max(4.0) as usize;
        self.layout.update(
            value,
            self.revision,
            if multiline { cols } else { usize::MAX },
        );
        if json && !masked {
            self.syntax.update(value, self.revision, false);
        }
        let row_h = 21.0 * scale;
        let visible = ((b.height - 16.0 * scale) / row_h).floor().max(1.0) as usize;
        self.visible_rows = visible;
        let cursor_row = self.layout.row(self.cursor);
        if focused && self.reveal_cursor {
            if cursor_row < self.first_row {
                self.first_row = cursor_row;
            }
            if cursor_row >= self.first_row + visible {
                self.first_row = cursor_row + 1 - visible;
            }
            if !multiline {
                let col = value[..self.cursor].graphemes(true).count();
                if col < self.horizontal {
                    self.horizontal = col;
                }
                if col >= self.horizontal + cols {
                    self.horizontal = col + 1 - cols;
                }
            }
            self.reveal_cursor = false;
        }
        self.first_row = self
            .first_row
            .min(self.layout.rows.len().saturating_sub(visible));
        let selection = self.selection();
        let mut content = super::chrome::Scene {
            colors: c,
            ..Default::default()
        };
        for screen_row in 0..visible {
            let row = self.first_row + screen_row;
            let mut range = self
                .layout
                .rows
                .get(row)
                .cloned()
                .unwrap_or(value.len()..value.len());
            if !multiline {
                range.start = value
                    .grapheme_indices(true)
                    .nth(self.horizontal)
                    .map_or(value.len(), |(i, _)| i);
                range.end = value[range.start..]
                    .grapheme_indices(true)
                    .nth(cols + 1)
                    .map_or(value.len(), |(i, _)| range.start + i);
            }
            let source = &value[range.clone()];
            let display = if masked {
                "•".repeat(source.graphemes(true).count())
            } else {
                source.to_string()
            };
            let map = |byte: usize| {
                if masked {
                    value[range.start..byte].graphemes(true).count() * "•".len()
                } else {
                    byte - range.start
                }
            };
            let caret = (focused
                && row == cursor_row
                && self.cursor >= range.start
                && self.cursor <= range.end)
                .then(|| map(self.cursor));
            let selected = selection.as_ref().and_then(|s| {
                let start = s.start.max(range.start);
                let end = s.end.min(range.end);
                (end > start).then(|| map(start)..map(end))
            });
            let text_h = if multiline {
                row_h
            } else {
                13.5 * 1.35 * scale
            };
            let y = if multiline {
                b.y + 8.0 * scale + screen_row as f32 * row_h
            } else {
                b.y + (b.height - text_h) * 0.5
            };
            if multiline && row < self.layout.rows.len() {
                content.label_right(
                    Rect {
                        x: b.x + 4.0 * scale,
                        y,
                        width: 25.0 * scale,
                        height: row_h,
                    },
                    format!("{}", row + 1),
                    c.muted,
                );
            }
            content.label(
                Rect {
                    x: b.x + (12.0 + gutter) * scale,
                    y,
                    width: b.width - (24.0 + gutter) * scale,
                    height: text_h,
                },
                display,
                c.text,
            );
            let label = content.labels.last_mut().unwrap();
            label.size = Some(13.5 * scale);
            label.monospace = true;
            label.editable = true;
            if json && !masked {
                label.syntax = self.syntax.spans(range.clone(), c.background[0] > 128);
            } else if field == 1 && !masked {
                label.syntax = crate::curl::variables::url_tokens(value)
                    .into_iter()
                    .filter_map(|token| {
                        let start = token.start.max(range.start);
                        let end = token.end.min(range.end);
                        (start < end).then_some(super::json::ColorSpan {
                            range: start.saturating_sub(range.start)
                                ..end.saturating_sub(range.start),
                            color: c.accent,
                        })
                    })
                    .collect();
            }
            let masked_offsets = if masked {
                source
                    .grapheme_indices(true)
                    .map(|(i, _)| range.start + i)
                    .chain(std::iter::once(range.end))
                    .collect()
            } else {
                Vec::new()
            };
            label.editor = Some(EditorLabel {
                caret_color: c.accent,
                selection_color: c.selection,
                field,
                source_start: range.start,
                source_end: range.end,
                masked,
                masked_offsets,
                caret,
                selection: selected,
            });
        }
        content.clip_to(Rect {
            x: b.x + scale,
            y: b.y + scale,
            width: b.width - 2.0 * scale,
            height: b.height - 2.0 * scale,
        });
        scene.append(content);
        if multiline && self.layout.rows.len() > visible {
            let track = (b.height - 12.0 * scale).max(1.0);
            let thumb = (track * visible as f32 / self.layout.rows.len() as f32).max(10.0 * scale);
            let y = b.y
                + 6.0 * scale
                + (track - thumb) * self.first_row as f32
                    / (self.layout.rows.len() - visible) as f32;
            scene.rounded(
                Rect {
                    x: b.x + b.width - 5.0 * scale,
                    y,
                    width: 2.0 * scale,
                    height: thumb,
                },
                scale,
                false,
                c.border,
            );
        }
    }
}

#[derive(Clone)]
struct Position {
    cursor: usize,
    anchor: Option<usize>,
}
struct Change {
    start: usize,
    removed: String,
    inserted: String,
    before: Position,
    after: Position,
}

#[derive(Default)]
pub struct TextLayout {
    pub rows: Vec<Range<usize>>,
    pub indents: Vec<usize>,
    readable: bool,
    revision: u64,
    columns: usize,
    pub builds: usize,
    source: (usize, usize),
}
impl TextLayout {
    pub fn update(&mut self, text: &str, revision: u64, columns: usize) {
        self.update_mode(text, revision, columns, false);
    }
    pub fn update_readable(&mut self, text: &str, revision: u64, columns: usize) {
        self.update_mode(text, revision, columns, true);
    }
    fn update_mode(&mut self, text: &str, revision: u64, columns: usize, readable: bool) {
        let columns = columns.max(1);
        let source = (text.as_ptr() as usize, text.len());
        if !self.rows.is_empty()
            && self.revision == revision
            && self.columns == columns
            && self.source == source
            && self.readable == readable
        {
            return;
        }
        self.rows.clear();
        self.indents.clear();
        let mut start = 0;
        let mut width = 0;
        if readable {
            self.wrap_readable(text, columns);
        } else if text.is_ascii() {
            for (i, b) in text.bytes().enumerate() {
                if b == b'\r' && text.as_bytes().get(i + 1) == Some(&b'\n') {
                    continue;
                }
                if b == b'\n' {
                    let end = if i > start && text.as_bytes()[i - 1] == b'\r' {
                        i - 1
                    } else {
                        i
                    };
                    self.rows.push(start..end);
                    start = i + 1;
                    width = 0;
                    continue;
                }
                let cells = if b == b'\t' { 4 - width % 4 } else { 1 };
                if width > 0 && width + cells > columns {
                    self.rows.push(start..i);
                    start = i;
                    width = 0;
                }
                width += cells;
            }
        } else {
            for (i, g) in text.grapheme_indices(true) {
                if g == "\n" || g == "\r\n" {
                    self.rows.push(start..i);
                    start = i + g.len();
                    width = 0;
                    continue;
                }
                let cells = if g == "\t" {
                    4 - width % 4
                } else {
                    g.width().max(1)
                };
                if width > 0 && width + cells > columns {
                    self.rows.push(start..i);
                    start = i;
                    width = 0;
                }
                width += cells;
            }
        }
        if !readable {
            self.rows.push(start..text.len());
            self.indents.resize(self.rows.len(), 0);
        }
        self.columns = columns;
        self.revision = revision;
        self.builds += 1;
        self.source = source;
        self.readable = readable;
    }
    fn wrap_readable(&mut self, text: &str, columns: usize) {
        let mut offset = 0;
        for line in text.split('\n') {
            let source_len = line.len();
            let line = line.strip_suffix('\r').unwrap_or(line);
            let leading = line.len() - line.trim_start_matches([' ', '\t']).len();
            // Align long JSON values beneath the start of their text, with a
            // bounded hanging indent so deeply nested data still has room.
            let mut value_start = leading;
            let mut quoted = false;
            let mut escaped = false;
            for (at, byte) in line.bytes().enumerate().skip(leading) {
                if escaped {
                    escaped = false;
                    continue;
                }
                if quoted && byte == b'\\' {
                    escaped = true;
                    continue;
                }
                if byte == b'"' {
                    quoted = !quoted;
                }
                if !quoted && byte == b':' {
                    value_start = at + 1;
                    while line.as_bytes().get(value_start) == Some(&b' ') {
                        value_start += 1;
                    }
                    break;
                }
            }
            if line.as_bytes().get(value_start) == Some(&b'"') {
                value_start += 1;
            }
            let indent = line[..value_start].width().min(columns / 3).min(40);
            let mut start = 0;
            let mut first = true;
            loop {
                let padding = if first { 0 } else { indent };
                let available = columns.saturating_sub(padding).max(1);
                let mut width = 0;
                let mut end = line.len();
                let mut word_break = None;
                for (relative, grapheme) in line[start..].grapheme_indices(true) {
                    let at = start + relative;
                    let cells = if grapheme == "\t" {
                        4 - width % 4
                    } else {
                        grapheme.width().max(1)
                    };
                    if width > 0 && width + cells > available {
                        end = word_break.unwrap_or(at);
                        break;
                    }
                    width += cells;
                    if at >= leading && grapheme.chars().all(char::is_whitespace) {
                        word_break = Some(at + grapheme.len());
                    }
                }
                self.rows.push(offset + start..offset + end);
                self.indents.push(padding);
                if end == line.len() {
                    break;
                }
                start = end;
                first = false;
            }
            offset += source_len + 1;
        }
    }
    pub fn row(&self, cursor: usize) -> usize {
        self.rows
            .partition_point(|r| r.start <= cursor)
            .saturating_sub(1)
    }
}

#[derive(Default)]
pub struct TextEditor {
    pub cursor: usize,
    pub anchor: Option<usize>,
    pub revision: u64,
    pub layout: TextLayout,
    syntax: super::json::JsonSyntax,
    pub first_row: usize,
    pub visible_rows: usize,
    pub horizontal: usize,
    pub reveal_cursor: bool,
    initialized: bool,
    undo: VecDeque<Change>,
    redo: Vec<Change>,
    history_bytes: usize,
    typing_at: Option<Instant>,
    preferred_column: Option<usize>,
}
impl TextEditor {
    pub fn sync(&mut self, text: &str) {
        if !self.initialized {
            self.cursor = text.len();
            self.initialized = true;
            self.reveal_cursor = true;
        }
        self.cursor = boundary(text, self.cursor.min(text.len()));
        self.anchor = self.anchor.map(|a| boundary(text, a.min(text.len())));
    }
    pub fn reset(&mut self, text: &str) {
        *self = Self::default();
        self.sync(text);
        self.revision = 1;
    }
    fn position(&self) -> Position {
        Position {
            cursor: self.cursor,
            anchor: self.anchor,
        }
    }
    fn restore(&mut self, p: &Position) {
        self.cursor = p.cursor;
        self.anchor = p.anchor;
        self.reveal_cursor = true;
        self.preferred_column = None;
    }
    pub fn selection(&self) -> Option<Range<usize>> {
        self.anchor
            .filter(|a| *a != self.cursor)
            .map(|a| a.min(self.cursor)..a.max(self.cursor))
    }
    pub fn selected<'a>(&self, text: &'a str) -> Option<&'a str> {
        self.selection().map(|r| &text[r])
    }
    pub fn move_to(&mut self, text: &str, at: usize, extend: bool) {
        self.sync(text);
        if extend {
            self.anchor.get_or_insert(self.cursor);
        } else {
            self.anchor = None;
        }
        self.cursor = grapheme_boundary(text, at.min(text.len()));
        self.typing_at = None;
        self.preferred_column = None;
        self.reveal_cursor = true;
    }
    pub fn select_word(&mut self, text: &str) {
        let at = self.cursor;
        if let Some((start, word)) = text
            .split_word_bound_indices()
            .find(|(i, w)| at >= *i && at < *i + w.len())
        {
            self.anchor = Some(start);
            self.cursor = start + word.len();
        }
    }
    pub fn replace(&mut self, text: &mut String, insert: &str, typing: bool) -> bool {
        self.sync(text);
        let range = self.selection().unwrap_or(self.cursor..self.cursor);
        let available = LIMIT.saturating_sub(text.len() - range.len());
        let end = boundary(insert, insert.len().min(available));
        let insert = &insert[..end];
        if range.is_empty() && insert.is_empty() {
            return false;
        }
        let before = self.position();
        let removed = text[range.clone()].to_owned();
        text.replace_range(range.clone(), insert);
        self.cursor = range.start + insert.len();
        self.anchor = None;
        let after = self.position();
        let grouped = typing
            && removed.is_empty()
            && !insert.contains('\n')
            && self
                .typing_at
                .is_some_and(|t| t.elapsed() < Duration::from_millis(600))
            && self.undo.back().is_some_and(|c| {
                c.removed.is_empty()
                    && c.start + c.inserted.len() == range.start
                    && c.after.anchor.is_none()
            });
        if grouped {
            let change = self.undo.back_mut().unwrap();
            change.inserted.push_str(insert);
            change.after = after;
            self.history_bytes += insert.len();
        } else {
            self.history_bytes += removed.len() + insert.len();
            self.undo.push_back(Change {
                start: range.start,
                removed,
                inserted: insert.into(),
                before,
                after,
            });
        }
        self.redo.clear();
        while self.undo.len() > 128 || self.history_bytes > 4 * 1024 * 1024 {
            if let Some(c) = self.undo.pop_front() {
                self.history_bytes = self
                    .history_bytes
                    .saturating_sub(c.removed.len() + c.inserted.len());
            } else {
                break;
            }
        }
        self.typing_at = typing.then(Instant::now);
        self.revision = self.revision.wrapping_add(1);
        self.reveal_cursor = true;
        self.preferred_column = None;
        true
    }
    pub fn undo(&mut self, text: &mut String) -> bool {
        let Some(c) = self.undo.pop_back() else {
            return false;
        };
        text.replace_range(c.start..c.start + c.inserted.len(), &c.removed);
        self.restore(&c.before);
        self.history_bytes = self
            .history_bytes
            .saturating_sub(c.removed.len() + c.inserted.len());
        self.redo.push(c);
        self.typing_at = None;
        self.revision = self.revision.wrapping_add(1);
        true
    }
    pub fn redo(&mut self, text: &mut String) -> bool {
        let Some(c) = self.redo.pop() else {
            return false;
        };
        text.replace_range(c.start..c.start + c.removed.len(), &c.inserted);
        self.restore(&c.after);
        self.history_bytes += c.removed.len() + c.inserted.len();
        self.undo.push_back(c);
        self.typing_at = None;
        self.revision = self.revision.wrapping_add(1);
        true
    }
    pub fn paste(&mut self, text: &mut String, paste: &str, multiline: bool) -> bool {
        let cleaned: String = paste
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .chars()
            .filter(|c| !c.is_control() || (multiline && matches!(c, '\n' | '\t')))
            .collect();
        self.replace(text, &cleaned, false)
    }
    pub fn key(
        &mut self,
        value: &mut String,
        key: &Key,
        text: Option<&str>,
        mods: ModifiersState,
        multiline: bool,
    ) -> bool {
        self.sync(value);
        self.layout.update(
            value,
            self.revision,
            if multiline {
                if self.layout.columns == 0 {
                    80
                } else {
                    self.layout.columns
                }
            } else {
                usize::MAX
            },
        );
        let ctrl = mods.control_key() || mods.super_key();
        let shift = mods.shift_key();
        if ctrl && let Key::Character(c) = key {
            match c.to_ascii_lowercase().as_str() {
                "a" => {
                    self.anchor = Some(0);
                    self.cursor = value.len();
                    self.reveal_cursor = true;
                    self.typing_at = None;
                    return false;
                }
                "z" => {
                    return if shift {
                        self.redo(value)
                    } else {
                        self.undo(value)
                    };
                }
                "y" => return self.redo(value),
                _ => {}
            }
        }
        match key {
            Key::Named(NamedKey::ArrowLeft | NamedKey::ArrowRight) => {
                let left = *key == Key::Named(NamedKey::ArrowLeft);
                let target = if !shift && self.selection().is_some() && !ctrl {
                    let r = self.selection().unwrap();
                    if left { r.start } else { r.end }
                } else if ctrl {
                    word_edge(value, self.cursor, left)
                } else if left {
                    previous(value, self.cursor)
                } else {
                    next(value, self.cursor)
                };
                self.move_to(value, target, shift);
            }
            Key::Named(NamedKey::Home | NamedKey::End) => {
                let home = *key == Key::Named(NamedKey::Home);
                let row = self
                    .layout
                    .rows
                    .get(self.layout.row(self.cursor))
                    .cloned()
                    .unwrap_or(0..value.len());
                let at = if ctrl {
                    if home { 0 } else { value.len() }
                } else if home {
                    row.start
                } else {
                    row.end
                };
                self.move_to(value, at, shift);
            }
            Key::Named(
                NamedKey::ArrowUp | NamedKey::ArrowDown | NamedKey::PageUp | NamedKey::PageDown,
            ) if multiline => {
                let row = self.layout.row(self.cursor);
                let rows = &self.layout.rows;
                let start = rows.get(row).map_or(0, |r| r.start);
                let col = self
                    .preferred_column
                    .unwrap_or_else(|| value[start..self.cursor].graphemes(true).count());
                let up = matches!(key, Key::Named(NamedKey::ArrowUp | NamedKey::PageUp));
                let step = if matches!(key, Key::Named(NamedKey::PageUp | NamedKey::PageDown)) {
                    8
                } else {
                    1
                };
                let target = if up {
                    row.saturating_sub(step)
                } else {
                    (row + step).min(rows.len().saturating_sub(1))
                };
                let at = rows.get(target).map_or(self.cursor, |r| {
                    value[r.clone()]
                        .grapheme_indices(true)
                        .nth(col)
                        .map_or(r.end, |(i, _)| r.start + i)
                });
                self.move_to(value, at, shift);
                self.preferred_column = Some(col);
            }
            Key::Named(NamedKey::Backspace | NamedKey::Delete) => {
                let before = self.position();
                let had_selection = self.selection().is_some();
                if self.selection().is_none() {
                    let left = *key == Key::Named(NamedKey::Backspace);
                    let at = if ctrl {
                        word_edge(value, self.cursor, left)
                    } else if left {
                        previous(value, self.cursor)
                    } else {
                        next(value, self.cursor)
                    };
                    self.anchor = Some(at);
                }
                let changed = self.replace(value, "", false);
                if changed && !had_selection {
                    self.undo.back_mut().unwrap().before = before;
                }
                return changed;
            }
            Key::Named(NamedKey::Enter) if multiline => return self.replace(value, "\n", false),
            _ if !ctrl && !mods.alt_key() => {
                if let Some(text) = text {
                    let insert: String = text.chars().filter(|c| !c.is_control()).collect();
                    return self.replace(value, &insert, true);
                }
            }
            _ => {}
        }
        false
    }
}
fn boundary(s: &str, mut at: usize) -> usize {
    while !s.is_char_boundary(at) {
        at -= 1;
    }
    at
}
fn grapheme_boundary(s: &str, at: usize) -> usize {
    if at >= s.len() {
        return s.len();
    }
    if s.is_ascii() {
        return at;
    }
    let at = boundary(s, at);
    let mut cursor = unicode_segmentation::GraphemeCursor::new(at, s.len(), true);
    if cursor.is_boundary(s, 0).unwrap_or(true) {
        at
    } else {
        cursor.prev_boundary(s, 0).ok().flatten().unwrap_or(0)
    }
}
fn previous(s: &str, at: usize) -> usize {
    s[..at]
        .grapheme_indices(true)
        .next_back()
        .map_or(0, |(i, _)| i)
}
fn next(s: &str, at: usize) -> usize {
    s[at..].graphemes(true).next().map_or(at, |g| at + g.len())
}
fn word_edge(s: &str, at: usize, left: bool) -> usize {
    let mut p = at;
    let mut word = false;
    loop {
        let q = if left { previous(s, p) } else { next(s, p) };
        if q == p {
            break;
        }
        let g = if left { &s[q..p] } else { &s[p..q] };
        let space = g.chars().all(char::is_whitespace);
        if word && space {
            break;
        }
        word |= !space;
        p = q;
    }
    p
}

#[cfg(test)]
mod tests {
    #[test]
    fn response_wrapping_keeps_json_indentation_words_and_source_offsets() {
        let text = "[\r\n  {\r\n    \"body\": \"alpha beta gamma delta epsilon zeta eta theta iota kappa\",\r\n    \"title\": \"Unicode café 日本語 remains intact\"\r\n  }\r\n]";
        let mut layout = super::TextLayout::default();
        layout.update_readable(text, 1, 36);
        assert!(layout.indents.iter().any(|indent| *indent > 0));
        let first = layout
            .rows
            .iter()
            .position(|range| text[range.clone()].contains("\"body\""))
            .unwrap();
        let continuation = &layout.rows[first + 1];
        assert_eq!(layout.indents[first + 1], 12); // Bounded to one third of 36 columns.
        assert!(text[layout.rows[first].clone()].ends_with(' '));
        assert!(!text[continuation.clone()].starts_with(' '));
        let reconstructed = layout
            .rows
            .iter()
            .map(|range| &text[range.clone()])
            .collect::<String>();
        assert_eq!(reconstructed, text.replace("\r\n", ""));
        for (range, indent) in layout.rows.iter().zip(&layout.indents) {
            assert!(range.start <= range.end);
            assert!(super::UnicodeWidthStr::width(&text[range.clone()]) + indent <= 36);
        }
        let builds = layout.builds;
        layout.update_readable(text, 1, 36);
        assert_eq!(layout.builds, builds);
        layout.update(text, 1, 36);
        assert_eq!(layout.builds, builds + 1);
        assert!(layout.indents.iter().all(|indent| *indent == 0));
    }
    use super::*;
    fn key(e: &mut TextEditor, s: &mut String, k: NamedKey, mods: ModifiersState) {
        e.key(s, &Key::Named(k), None, mods, true);
    }
    #[test]
    fn editing_at_the_caret_selects_replaces_and_restores_undo_redo() {
        let mut value = "hello world".to_string();
        let mut e = TextEditor::default();
        e.sync(&value);
        key(&mut e, &mut value, NamedKey::Home, ModifiersState::empty());
        e.key(
            &mut value,
            &Key::Character("Say ".into()),
            Some("Say "),
            ModifiersState::empty(),
            false,
        );
        assert_eq!(value, "Say hello world");
        e.key(
            &mut value,
            &Key::Character("z".into()),
            None,
            ModifiersState::CONTROL,
            false,
        );
        assert_eq!(value, "hello world");
        e.key(
            &mut value,
            &Key::Character("y".into()),
            None,
            ModifiersState::CONTROL,
            false,
        );
        assert_eq!(value, "Say hello world");
        e.key(
            &mut value,
            &Key::Character("a".into()),
            None,
            ModifiersState::CONTROL,
            false,
        );
        assert_eq!(e.selected(&value), Some("Say hello world"));
        e.paste(&mut value, "{\r\n\"ok\":true\r\n}", true);
        assert_eq!(value, "{\n\"ok\":true\n}");
        e.undo(&mut value);
        assert_eq!(value, "Say hello world");
        assert_eq!(e.selected(&value), Some(value.as_str()));
        e.replace(&mut value, "new branch", false);
        assert!(!e.redo(&mut value));
    }
    #[test]
    fn cursor_deletes_whole_emoji_and_combining_graphemes() {
        let mut s = "a👩‍💻e\u{301}🦀".to_string();
        let mut e = TextEditor::default();
        e.sync(&s);
        key(&mut e, &mut s, NamedKey::ArrowLeft, ModifiersState::empty());
        key(&mut e, &mut s, NamedKey::Backspace, ModifiersState::empty());
        assert_eq!(s, "a👩‍💻🦀");
        key(&mut e, &mut s, NamedKey::ArrowLeft, ModifiersState::SHIFT);
        assert_eq!(e.selected(&s), Some("👩‍💻"));
        e.replace(&mut s, "X", false);
        assert_eq!(s, "aX🦀");
        e.undo(&mut s);
        assert_eq!(s, "a👩‍💻🦀");
        e.move_to(&s, 3, false);
        assert_eq!(e.cursor, 1);
    }
    #[test]
    fn vertical_navigation_and_delete_work_after_multiline_paste() {
        let mut s = "one\ntwo\nthree".to_string();
        let mut e = TextEditor::default();
        e.sync(&s);
        key(&mut e, &mut s, NamedKey::Home, ModifiersState::CONTROL);
        key(
            &mut e,
            &mut s,
            NamedKey::ArrowRight,
            ModifiersState::empty(),
        );
        key(&mut e, &mut s, NamedKey::ArrowDown, ModifiersState::SHIFT);
        assert_eq!(e.selected(&s), Some("ne\nt"));
        e.replace(&mut s, "X\nY", false);
        key(&mut e, &mut s, NamedKey::End, ModifiersState::CONTROL);
        key(&mut e, &mut s, NamedKey::Backspace, ModifiersState::CONTROL);
        assert_eq!(s, "oX\nYwo\n");
        e.undo(&mut s);
        assert_eq!(s, "oX\nYwo\nthree");
    }
    #[test]
    fn typing_groups_undo_and_respects_the_utf8_size_limit() {
        let mut s = String::new();
        let mut e = TextEditor::default();
        for c in ["a", "b", "c"] {
            e.replace(&mut s, c, true);
        }
        e.undo(&mut s);
        assert!(s.is_empty());
        e.redo(&mut s);
        assert_eq!(s, "abc");
        e.reset(&"x".repeat(LIMIT - 1));
        s = "x".repeat(LIMIT - 1);
        e.paste(&mut s, "🦀", false);
        assert_eq!(s.len(), LIMIT - 1);
    }
}
