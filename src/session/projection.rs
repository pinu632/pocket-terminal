//! Reconstruct host screens away from the window's event thread.
use crate::{persistence::Snapshot, terminal::Terminal};
use anyhow::Result;
use pocket_terminal_protocol::{SessionInfo, Update};

pub struct Projection {
    pub terminal: Terminal,
    pub info: SessionInfo,
    pub history: Vec<String>,
}

#[derive(Default)]
pub struct Decoder {
    screen: Option<(u64, serde_json::Value)>,
}

impl Decoder {
    pub fn prepare(&mut self, mut update: Update) -> Result<Option<Projection>> {
        if !pocket_terminal_protocol::apply_update_mut(&mut self.screen, &mut update) {
            return Ok(None);
        }
        let screen: Snapshot = serde::Deserialize::deserialize(&self.screen.as_ref().unwrap().1)?;
        let mut terminal = Terminal::new(screen.size, |_| {});
        screen.install(
            &mut terminal,
            screen.lines.len().saturating_sub(screen.size.rows as usize),
        )?;
        Ok(Some(Projection {
            terminal,
            info: update.info,
            history: update.history,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{session::SessionId, terminal::Size};
    use alacritty_terminal::{
        grid::Dimensions,
        index::{Column, Line},
    };

    fn update(terminal: &mut Terminal, sequence: u64) -> Update {
        Update {
            info: SessionInfo {
                id: SessionId::new(),
                profile: serde_json::Value::Null,
                title: "prepared screen".into(),
                directory: Some("C:\\".into()),
                status: "Running".into(),
                process_id: None,
                output_bytes: 0,
                detached: false,
                created_at: 0,
                detached_at: None,
                last_activity_at: 0,
            },
            sequence,
            base: None,
            screen: serde_json::to_value(Snapshot::capture_complete(
                terminal, sequence, 100, false,
            ))
            .unwrap(),
            rows: Vec::new(),
            history: vec!["echo kept".into()],
        }
    }

    #[test]
    fn prepared_screens_apply_ordered_deltas_and_recover_from_missing_bases() {
        let mut terminal =
            Terminal::new(Size { cols: 12, rows: 3 }, |_| panic!("Unexpected reply"));
        terminal.feed_silent(b"first");
        let mut decoder = Decoder::default();
        let full = update(&mut terminal, 1);
        assert!(decoder.prepare(full.clone()).unwrap().is_some());
        terminal.feed_silent(b"\rsecond\x1b[6n");
        let mut delta = update(&mut terminal, 2);
        delta.base = Some(1);
        delta.rows = vec![(0, delta.screen["lines"][0].clone())];
        delta.screen["lines"] = serde_json::Value::Null;
        assert!(Decoder::default().prepare(delta.clone()).unwrap().is_none());
        let prepared = decoder.prepare(delta.clone()).unwrap().unwrap();
        assert_eq!(prepared.terminal.term.grid()[Line(0)][Column(0)].c, 's');
        assert_eq!(prepared.history, ["echo kept"]);
        assert_eq!(prepared.info.title, "prepared screen");
        assert!(decoder.prepare(delta).unwrap().is_none());
        // A reconnect/full refresh can restart sequence numbering.
        assert!(decoder.prepare(full).unwrap().is_some());
        terminal.resize(Size { cols: 6, rows: 4 });
        let resized = decoder.prepare(update(&mut terminal, 3)).unwrap().unwrap();
        assert_eq!(
            (
                resized.terminal.term.columns(),
                resized.terminal.term.screen_lines()
            ),
            (6, 4)
        );
        terminal.feed_silent(b"\x1b[?1049hALT");
        let alt = decoder.prepare(update(&mut terminal, 4)).unwrap().unwrap();
        assert!(
            alt.terminal
                .term
                .mode()
                .contains(alacritty_terminal::term::TermMode::ALT_SCREEN)
        );
    }

    #[test]
    fn malformed_screens_fail_before_reaching_the_window() {
        let mut terminal = Terminal::new(Size { cols: 12, rows: 3 }, |_| {});
        let mut invalid = update(&mut terminal, 1);
        invalid.screen["cursor"] = serde_json::json!([9000, 9000]);
        let mut decoder = Decoder::default();
        assert!(decoder.prepare(invalid).is_err());
        assert!(decoder.prepare(update(&mut terminal, 2)).unwrap().is_some());
    }
}
