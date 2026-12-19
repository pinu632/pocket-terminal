use crate::{
    persistence::Snapshot,
    terminal::{Size, Terminal},
};
use anyhow::Result;

/// Only the visible rows participate in a drag preview. The authoritative
/// terminal, parser, scrollback, and shell size continue to belong to the host.
pub(super) fn prepare(source: &Terminal, size: Size) -> Result<Terminal> {
    let mut snapshot = Snapshot::capture(source, 0, 0, false);
    snapshot.pending.clear();
    let mut preview = Terminal::new(snapshot.size, |_| {});
    // Allow rows displaced by narrowing to survive reflow, while keeping the
    // allocation bounded by the visible cells rather than stored scrollback.
    let history = usize::from(snapshot.size.rows) * usize::from(snapshot.size.cols)
        / usize::from(size.cols.max(1))
        + usize::from(snapshot.size.rows);
    snapshot.install(&mut preview, history)?;
    preview.resize(size);
    Ok(preview)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::{
        grid::Dimensions,
        index::{Column, Line},
    };

    #[test]
    fn drag_preview_reflows_visible_text_without_copying_scrollback_or_changing_source() {
        let mut source = Terminal::new(Size { cols: 40, rows: 5 }, |_| panic!("External event"));
        for _ in 0..2000 {
            source.feed_silent(b"saved history\r\n");
        }
        source.feed_silent(b"\x1b[2J\x1b[Habcdefghijklmnopqrstuvwxyz");
        let history = source.term.history_size();
        let preview = prepare(&source, Size { cols: 20, rows: 5 }).unwrap();
        assert_eq!(preview.term.columns(), 20);
        assert_eq!(preview.term.grid()[Line(-1)][Column(0)].c, 'a');
        assert_eq!(preview.term.grid()[Line(0)][Column(0)].c, 'u');
        assert!(preview.term.history_size() < 10);
        assert_eq!(source.term.columns(), 40);
        assert_eq!(source.term.history_size(), history);
        assert_eq!(source.term.grid()[Line(0)][Column(25)].c, 'z');
    }
}
