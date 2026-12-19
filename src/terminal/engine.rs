use crate::terminal::Size;
use alacritty_terminal::{
    Term,
    event::{Event, EventListener},
    term::Config,
    vte::ansi::Processor,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub struct Listener(Arc<dyn Fn(Event) + Send + Sync>, Arc<AtomicBool>);
impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        if !self.1.load(Ordering::Relaxed) {
            (self.0)(event);
        }
    }
}

pub struct Terminal {
    pub term: Term<Listener>,
    parser: Processor,
    muted: Arc<AtomicBool>,
    pub pending: super::boundary::Pending,
}
impl Terminal {
    pub fn new(size: Size, notify: impl Fn(Event) + Send + Sync + 'static) -> Self {
        let muted = Arc::new(AtomicBool::new(false));
        Self {
            term: Term::new(
                Config::default(),
                &size,
                Listener(Arc::new(notify), muted.clone()),
            ),
            parser: Processor::new(),
            muted,
            pending: super::boundary::Pending::new(),
        }
    }
    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.term, bytes);
        self.pending.feed(bytes);
    }
    pub fn feed_silent(&mut self, bytes: &[u8]) {
        self.muted.store(true, Ordering::Relaxed);
        self.feed(bytes);
        self.muted.store(false, Ordering::Relaxed);
    }
    pub fn set_cursor_style_silent(&mut self, style: alacritty_terminal::vte::ansi::CursorStyle) {
        use alacritty_terminal::vte::ansi::Handler;
        self.muted.store(true, Ordering::Relaxed);
        self.term.set_cursor_style(Some(style));
        self.muted.store(false, Ordering::Relaxed);
    }
    pub fn checkpoint_ready(&self) -> bool {
        self.pending.safe && self.parser.sync_bytes_count() == 0
    }
    /// Fresh processes use fresh parser/input modes; the visual grid is retained.
    pub fn fresh_shell(&mut self) {
        if self
            .term
            .mode()
            .contains(alacritty_terminal::term::TermMode::ALT_SCREEN)
        {
            use alacritty_terminal::{
                grid::Dimensions,
                index::{Column, Line},
                vte::ansi::Color,
            };
            let active = self.term.grid().clone();
            self.term.swap_alt();
            let grid = self.term.grid_mut();
            grid.scroll_up::<Color>(
                &(Line(0)..Line(grid.screen_lines() as i32)),
                grid.screen_lines(),
            );
            for line in 0..grid.screen_lines() {
                for column in 0..grid.columns() {
                    grid[Line(line as i32)][Column(column)] =
                        active[Line(line as i32)][Column(column)].clone();
                }
            }
            grid.cursor = active.cursor;
        }
        let point = self.term.grid().cursor.point;
        self.parser = Processor::new();
        self.pending = super::boundary::Pending::new();
        self.feed_silent(b"\x1b[0m\x1b[?1l\x1b[?6l\x1b[?7h\x1b[?25h\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1004l\x1b[?1006l\x1b[?2004l\x1b[4l\x1b[20l\x1b[r");
        self.term.grid_mut().cursor.point = point;
    }
    pub fn resize(&mut self, size: Size) {
        use alacritty_terminal::grid::Dimensions;
        if self.term.columns() != size.cols as usize
            || self.term.screen_lines() != size.rows as usize
        {
            self.pending.region = None;
        }
        self.term.resize(size);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::grid::Dimensions;
    use alacritty_terminal::{
        event::VoidListener,
        index::{Column, Line},
        vte::ansi::{Color, NamedColor},
    };
    #[test]
    fn parses_split_utf8_colors_and_cursor_updates() {
        let mut term = Term::new(
            Config::default(),
            &Size { cols: 80, rows: 24 },
            VoidListener,
        );
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, b"hello\r\x1b[31mR\x1b[0m\r\n\xc3");
        parser.advance(&mut term, b"\xa9");
        assert_eq!(term.grid()[Line(0)][Column(0)].c, 'R');
        assert_eq!(
            term.grid()[Line(0)][Column(0)].fg,
            Color::Named(NamedColor::Red)
        );
        assert_eq!(term.grid()[Line(0)][Column(1)].c, 'e');
        assert_eq!(term.grid()[Line(1)][Column(0)].c, 'é');
        term.resize(Size {
            cols: 100,
            rows: 30,
        });
        assert_eq!(term.columns(), 100);
        assert_eq!(term.screen_lines(), 30);
    }
}
