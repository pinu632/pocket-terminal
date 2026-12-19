//! Versioned visual history, using public Alacritty cells rather than its private Term layout.
use super::rows;
use crate::terminal::{Size, Terminal};
use alacritty_terminal::{
    grid::{Dimensions, Scroll},
    index::{Column, Line},
    term::cell::Cell,
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Snapshot {
    pub version: u32,
    pub sequence: u64,
    pub size: Size,
    #[serde(with = "rows")]
    pub lines: Vec<Vec<Cell>>,
    pub cursor: (usize, usize),
    pub template: Cell,
    pub wrap: bool,
    pub truncated: bool,
    #[serde(default)]
    pub pending: Vec<u8>,
    #[serde(default)]
    pub modes: u32,
    #[serde(default)]
    pub primary: Option<Box<Snapshot>>,
    #[serde(default)]
    pub palette: Vec<(usize, [u8; 3])>,
    #[serde(default)]
    pub region: Option<(u16, u16)>,
    #[serde(default)]
    pub cursor_style: Option<(u8, bool)>,
}
impl Snapshot {
    pub fn capture_complete(
        terminal: &mut Terminal,
        sequence: u64,
        limit: usize,
        truncated: bool,
    ) -> Self {
        let mut snapshot = Self::capture(terminal, sequence, limit, truncated);
        if terminal
            .term
            .mode()
            .contains(alacritty_terminal::term::TermMode::ALT_SCREEN)
        {
            let active = terminal.term.grid().clone();
            terminal.term.swap_alt();
            let mut primary = Self::capture(terminal, sequence, limit, truncated);
            primary.pending.clear();
            terminal.term.swap_alt();
            *terminal.term.grid_mut() = active;
            snapshot.primary = Some(Box::new(primary));
        }
        snapshot
    }
    pub fn capture(terminal: &Terminal, sequence: u64, limit: usize, truncated: bool) -> Self {
        let grid = terminal.term.grid();
        let history = grid.history_size().min(limit);
        let lines = (-(history as i32)..grid.screen_lines() as i32)
            .map(|line| {
                (0..grid.columns())
                    .map(|col| grid[Line(line)][Column(col)].clone())
                    .collect()
            })
            .collect();
        Self {
            version: 1,
            sequence,
            size: Size {
                cols: grid.columns() as u16,
                rows: grid.screen_lines() as u16,
            },
            lines,
            cursor: (
                grid.cursor.point.line.0 as usize,
                grid.cursor.point.column.0,
            ),
            template: grid.cursor.template.clone(),
            wrap: grid.cursor.input_needs_wrap,
            truncated,
            pending: terminal.pending.bytes.clone(),
            modes: terminal.term.mode().bits(),
            primary: None,
            region: terminal.pending.region,
            cursor_style: Some((
                match terminal.term.cursor_style().shape {
                    alacritty_terminal::vte::ansi::CursorShape::Block => 0,
                    alacritty_terminal::vte::ansi::CursorShape::Underline => 1,
                    alacritty_terminal::vte::ansi::CursorShape::Beam => 2,
                    alacritty_terminal::vte::ansi::CursorShape::HollowBlock => 3,
                    alacritty_terminal::vte::ansi::CursorShape::Hidden => 4,
                },
                terminal.term.cursor_style().blinking,
            )),
            palette: (0..alacritty_terminal::term::color::COUNT)
                .filter_map(|index| {
                    terminal.term.colors()[index].map(|rgb| (index, [rgb.r, rgb.g, rgb.b]))
                })
                .collect(),
        }
    }
    pub fn install(&self, terminal: &mut Terminal, limit: usize) -> Result<()> {
        ensure!(self.version == 1, "Unsupported terminal snapshot version");
        ensure!(
            self.size.rows > 0
                && self.size.cols > 0
                && self.size.rows <= 2000
                && self.size.cols <= 4000,
            "Invalid snapshot dimensions"
        );
        ensure!(
            self.lines.len() >= self.size.rows as usize && self.lines.len() <= 1_002_000,
            "Invalid snapshot row count"
        );
        ensure!(
            self.lines
                .iter()
                .all(|row| row.len() == self.size.cols as usize),
            "Invalid snapshot row width"
        );
        ensure!(
            self.cursor.0 < self.size.rows as usize && self.cursor.1 < self.size.cols as usize,
            "Invalid snapshot cursor"
        );
        ensure!(
            self.pending.len() <= 64 * 1024
                && self
                    .palette
                    .iter()
                    .all(|(i, _)| *i < alacritty_terminal::term::color::COUNT),
            "Invalid snapshot metadata"
        );
        if let Some(primary) = &self.primary {
            ensure!(
                primary.primary.is_none(),
                "Invalid nested alternate-screen snapshot"
            );
            primary.install(terminal, limit)?;
            terminal.term.swap_alt();
        }
        terminal.resize(self.size);
        use alacritty_terminal::term::TermMode as M;
        let modes = M::from_bits_retain(self.modes);
        let mut seed = String::new();
        for (flag, code) in [
            (M::SHOW_CURSOR, 25),
            (M::APP_CURSOR, 1),
            (M::LINE_WRAP, 7),
            (M::ORIGIN, 6),
            (M::BRACKETED_PASTE, 2004),
            (M::MOUSE_REPORT_CLICK, 1000),
            (M::MOUSE_DRAG, 1002),
            (M::MOUSE_MOTION, 1003),
            (M::SGR_MOUSE, 1006),
            (M::FOCUS_IN_OUT, 1004),
        ] {
            seed.push_str(&format!(
                "\x1b[?{code}{}",
                if modes.contains(flag) { 'h' } else { 'l' }
            ));
        }
        for (flag, code) in [(M::INSERT, 4), (M::LINE_FEED_NEW_LINE, 20)] {
            seed.push_str(&format!(
                "\x1b[{code}{}",
                if modes.contains(flag) { 'h' } else { 'l' }
            ));
        }
        terminal.feed_silent(seed.as_bytes());
        if let Some((top, bottom)) = self.region {
            terminal.feed_silent(format!("\x1b[{top};{bottom}r").as_bytes());
        }
        use alacritty_terminal::vte::ansi::{Handler, Rgb};
        if let Some((shape, blinking)) = self.cursor_style {
            use alacritty_terminal::vte::ansi::{CursorShape, CursorStyle};
            let shape = match shape {
                0 => CursorShape::Block,
                1 => CursorShape::Underline,
                2 => CursorShape::Beam,
                3 => CursorShape::HollowBlock,
                4 => CursorShape::Hidden,
                _ => anyhow::bail!("Invalid cursor style"),
            };
            terminal.set_cursor_style_silent(CursorStyle { shape, blinking });
        }
        for (index, [r, g, b]) in &self.palette {
            terminal.term.set_color(
                *index,
                Rgb {
                    r: *r,
                    g: *g,
                    b: *b,
                },
            );
        }
        let history = (self.lines.len() - self.size.rows as usize).min(limit);
        let start = self.lines.len() - self.size.rows as usize - history;
        let grid = terminal.term.grid_mut();
        grid.update_history(limit);
        grid.clear_history();
        grid.scroll_up::<alacritty_terminal::vte::ansi::Color>(
            &(Line(0)..Line(self.size.rows as i32)),
            history,
        );
        for (index, row) in self.lines[start..].iter().enumerate() {
            let line = Line(index as i32 - history as i32);
            for (column, cell) in row.iter().enumerate() {
                grid[line][Column(column)] = cell.clone();
            }
        }
        grid.cursor.point.line = Line(self.cursor.0 as i32);
        grid.cursor.point.column = Column(self.cursor.1);
        grid.cursor.template = self.template.clone();
        grid.cursor.input_needs_wrap = self.wrap;
        grid.scroll_display(Scroll::Bottom);
        // Only parser bytes that have not changed the visual grid are replayed.
        terminal.feed_silent(&self.pending);
        Ok(())
    }
}
