use std::time::{Duration, Instant};

use alacritty_terminal::{
    Term,
    event::EventListener,
    index::{Column, Line, Point, Side},
    selection::{Selection, SelectionType},
};
use winit::dpi::PhysicalPosition;

/// Physical coordinates of the exact viewport currently being rendered.
#[derive(Clone, Copy)]
pub struct SelectionViewport {
    pub padding: f32,
    pub top: f32,
    pub cell_width: f32,
    pub line_height: f32,
    pub columns: usize,
    pub rows: usize,
    pub display_offset: usize,
    pub history: usize,
    pub translation: f32,
}

impl SelectionViewport {
    fn contains(&self, position: PhysicalPosition<f64>) -> bool {
        let x = position.x - f64::from(self.padding);
        let y = position.y - f64::from(self.top);
        x >= 0.0
            && y >= 0.0
            && x < self.columns as f64 * f64::from(self.cell_width)
            && y < self.rows as f64 * f64::from(self.line_height)
    }

    pub fn point(&self, position: PhysicalPosition<f64>) -> (Point, Side) {
        let x = ((position.x - f64::from(self.padding)) / f64::from(self.cell_width))
            .clamp(0.0, self.columns as f64 - 0.0001);
        let y = ((position.y - f64::from(self.top)) / f64::from(self.line_height))
            .clamp(0.0, self.rows as f64 - 0.0001)
            - f64::from(self.translation);
        let line = (y.floor() as i32 - self.display_offset as i32)
            .clamp(-(self.history as i32), self.rows as i32 - 1);
        let side = if x.fract() < 0.5 {
            Side::Left
        } else {
            Side::Right
        };
        (Point::new(Line(line), Column(x.floor() as usize)), side)
    }
}

pub struct MouseSelection {
    pointer: Option<PhysicalPosition<f64>>,
    dragging: bool,
    last_click: Option<(PhysicalPosition<f64>, Instant)>,
    clicks: u8,
    last_scroll: Instant,
}

impl MouseSelection {
    pub fn new(now: Instant) -> Self {
        Self {
            pointer: None,
            dragging: false,
            last_click: None,
            clicks: 0,
            last_scroll: now,
        }
    }

    pub fn moved<T: EventListener>(
        &mut self,
        position: PhysicalPosition<f64>,
        view: SelectionViewport,
        term: &mut Term<T>,
    ) -> bool {
        self.pointer = Some(position);
        self.update(view, term)
    }

    pub fn begin<T: EventListener>(
        &mut self,
        view: SelectionViewport,
        term: &mut Term<T>,
        block: bool,
        now: Instant,
    ) -> bool {
        let Some(position) = self.pointer.filter(|position| view.contains(*position)) else {
            return false;
        };
        self.clicks = match self.last_click {
            Some((previous, time))
                if now.saturating_duration_since(time) < Duration::from_millis(400)
                    && (previous.x - position.x).abs() < f64::from(view.cell_width) * 0.5
                    && (previous.y - position.y).abs() < f64::from(view.line_height) * 0.5 =>
            {
                self.clicks % 3 + 1
            }
            _ => 1,
        };
        self.last_click = Some((position, now));
        self.dragging = true;
        self.last_scroll = now;
        let (point, side) = view.point(position);
        let ty = if block {
            SelectionType::Block
        } else {
            match self.clicks {
                2 => SelectionType::Semantic,
                3 => SelectionType::Lines,
                _ => SelectionType::Simple,
            }
        };
        term.selection = Some(Selection::new(ty, point, side));
        true
    }

    pub fn update<T: EventListener>(&self, view: SelectionViewport, term: &mut Term<T>) -> bool {
        if self.dragging
            && let Some(position) = self.pointer
            && let Some(selection) = &mut term.selection
        {
            let (point, side) = view.point(position);
            selection.update(point, side);
            return true;
        }
        false
    }

    pub fn end<T: EventListener>(&mut self, view: SelectionViewport, term: &mut Term<T>) {
        self.update(view, term);
        self.dragging = false;
        if term.selection.as_ref().is_some_and(Selection::is_empty) {
            term.selection = None;
        }
    }

    pub fn cancel_drag(&mut self) {
        self.dragging = false;
    }

    /// Continue selecting history when a held mouse moves beyond the viewport.
    pub fn autoscroll_lines(&mut self, view: SelectionViewport, now: Instant) -> f64 {
        let elapsed = now
            .saturating_duration_since(self.last_scroll)
            .as_secs_f64()
            .min(0.05);
        self.last_scroll = now;
        if !self.dragging {
            return 0.0;
        }
        let Some(position) = self.pointer else {
            return 0.0;
        };
        let top = f64::from(view.top);
        let bottom = top + view.rows as f64 * f64::from(view.line_height);
        let distance = if position.y < top {
            top - position.y
        } else if position.y > bottom {
            bottom - position.y
        } else {
            return 0.0;
        };
        (distance / f64::from(view.line_height)).clamp(-10.0, 10.0) * 12.0 * elapsed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::Size;
    use alacritty_terminal::{event::VoidListener, term::Config, vte::ansi::Processor};

    fn view() -> SelectionViewport {
        SelectionViewport {
            padding: 10.0,
            top: 10.0,
            cell_width: 10.0,
            line_height: 20.0,
            columns: 10,
            rows: 3,
            display_offset: 0,
            history: 0,
            translation: 0.0,
        }
    }

    #[test]
    fn hit_testing_tracks_fractional_scroll_dpi_and_history() {
        let mut viewport = view();
        viewport.display_offset = 5;
        viewport.history = 20;
        viewport.translation = -0.5;
        assert_eq!(
            viewport.point(PhysicalPosition::new(26.0, 24.0)),
            (Point::new(Line(-4), Column(1)), Side::Right)
        );
        viewport.top += 38.0;
        assert_eq!(
            viewport.point(PhysicalPosition::new(26.0, 62.0)),
            (Point::new(Line(-4), Column(1)), Side::Right)
        );
        viewport.top -= 38.0;
        viewport.padding *= 2.0;
        viewport.top *= 2.0;
        viewport.cell_width *= 2.0;
        viewport.line_height *= 2.0;
        assert_eq!(
            viewport.point(PhysicalPosition::new(52.0, 48.0)),
            (Point::new(Line(-4), Column(1)), Side::Right)
        );
        assert_eq!(
            viewport.point(PhysicalPosition::new(-100.0, -100.0)).0,
            Point::new(Line(-5), Column(0))
        );
    }

    #[test]
    fn dragging_copies_unicode_across_soft_wraps_and_reverse_ranges() {
        let start = Instant::now();
        let mut term = Term::new(Config::default(), &Size { cols: 10, rows: 3 }, VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, "abcde12345é中Z".as_bytes());
        let mut mouse = MouseSelection::new(start);
        mouse.moved(PhysicalPosition::new(11.0, 11.0), view(), &mut term);
        mouse.begin(view(), &mut term, false, start);
        mouse.moved(PhysicalPosition::new(49.0, 31.0), view(), &mut term);
        mouse.end(view(), &mut term);
        assert_eq!(
            term.selection_to_string().as_deref(),
            Some("abcde12345é中Z")
        );
        mouse.begin(view(), &mut term, false, start + Duration::from_secs(1));
        mouse.moved(PhysicalPosition::new(11.0, 11.0), view(), &mut term);
        mouse.end(view(), &mut term);
        assert_eq!(
            term.selection_to_string().as_deref(),
            Some("abcde12345é中Z")
        );
    }

    #[test]
    fn word_line_and_empty_click_selections_use_engine_rules() {
        let start = Instant::now();
        let mut term = Term::new(Config::default(), &Size { cols: 10, rows: 3 }, VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, b"one two");
        let mut mouse = MouseSelection::new(start);
        mouse.moved(PhysicalPosition::new(21.0, 11.0), view(), &mut term);
        mouse.begin(view(), &mut term, false, start);
        mouse.end(view(), &mut term);
        assert!(term.selection.is_none());
        mouse.begin(view(), &mut term, false, start + Duration::from_millis(100));
        assert_eq!(term.selection_to_string().as_deref(), Some("one"));
        mouse.end(view(), &mut term);
        mouse.begin(view(), &mut term, false, start + Duration::from_millis(200));
        assert_eq!(term.selection_to_string().as_deref(), Some("one two\n"));
    }

    #[test]
    fn selection_reaches_scrollback_and_autoscroll_stops_on_release() {
        let start = Instant::now();
        let mut term = Term::new(Config::default(), &Size { cols: 10, rows: 3 }, VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, b"old\r\nnext\r\nlive\r\nlast");
        term.scroll_display(alacritty_terminal::grid::Scroll::Delta(1));
        let viewport = SelectionViewport {
            display_offset: 1,
            history: 1,
            ..view()
        };
        let mut mouse = MouseSelection::new(start);
        mouse.moved(PhysicalPosition::new(11.0, 11.0), viewport, &mut term);
        mouse.begin(viewport, &mut term, false, start);
        mouse.moved(PhysicalPosition::new(39.0, 11.0), viewport, &mut term);
        assert_eq!(term.selection_to_string().as_deref(), Some("old"));
        mouse.moved(PhysicalPosition::new(20.0, -20.0), viewport, &mut term);
        assert!(mouse.autoscroll_lines(viewport, start + Duration::from_millis(20)) > 0.0);
        mouse.end(viewport, &mut term);
        assert_eq!(
            mouse.autoscroll_lines(viewport, start + Duration::from_millis(40)),
            0.0
        );
    }
}
