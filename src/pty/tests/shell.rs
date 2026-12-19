//! Exercise editing and cancellation through real Windows shells and ConPTY.
use crate::{
    pty::{Pty, PtyEvent, Shell},
    terminal::Size,
};
use alacritty_terminal::{
    Term,
    event::{Event, EventListener},
    grid::Dimensions,
    index::{Column, Point},
    term::{Config, TermMode},
    vte::ansi::Processor,
};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use winit::keyboard::{Key, ModifiersState, NamedKey};

struct Replies(mpsc::Sender<String>);
impl EventListener for Replies {
    fn send_event(&self, event: Event) {
        if let Event::PtyWrite(text) = event {
            let _ = self.0.send(text);
        }
    }
}

struct Harness {
    pty: Pty,
    events: mpsc::Receiver<PtyEvent>,
    replies: mpsc::Receiver<String>,
    term: Term<Replies>,
    parser: Processor,
}

impl Harness {
    fn new(shell: Shell) -> Self {
        let size = Size {
            cols: 100,
            rows: 30,
        };
        let (sender, events) = mpsc::channel();
        let pty = Pty::spawn(shell, size, move |event| {
            let _ = sender.send(event);
        })
        .unwrap();
        let (sender, replies) = mpsc::channel();
        let mut harness = Self {
            pty,
            events,
            replies,
            term: Term::new(Config::default(), &size, Replies(sender)),
            parser: Processor::new(),
        };
        harness.until(|text| text.trim_end().ends_with('>'));
        harness
    }

    fn screen(&self) -> String {
        self.term.bounds_to_string(
            Point::new(self.term.topmost_line(), Column(0)),
            Point::new(self.term.bottommost_line(), self.term.last_column()),
        )
    }

    fn until(&mut self, condition: impl Fn(&str) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let text = self.screen();
            if condition(&text) {
                return;
            }
            match self
                .events
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|error| panic!("Shell timed out: {error}; screen: {text:?}"))
            {
                PtyEvent::Output(bytes) => {
                    self.parser.advance(&mut self.term, &bytes);
                    for reply in self.replies.try_iter() {
                        self.pty.write(reply.into_bytes());
                    }
                }
                event => panic!("Shell stopped unexpectedly: {event:?}"),
            }
        }
    }

    fn type_text(&self, text: &str) {
        let mut bytes = Vec::new();
        for character in text.chars() {
            let value = character.to_string();
            let key = match character {
                '\r' => Key::Named(NamedKey::Enter),
                ' ' => Key::Named(NamedKey::Space),
                '\x7f' => Key::Named(NamedKey::Backspace),
                _ => Key::Character(value.clone().into()),
            };
            bytes.extend(
                crate::input::keyboard::encode(
                    &key,
                    Some(&value),
                    ModifiersState::empty(),
                    *self.term.mode(),
                )
                .unwrap(),
            );
        }
        self.pty.write(bytes);
    }
}

#[test]
fn shells_edit_resize_and_recover_after_ctrl_c() {
    for shell in [Shell::PowerShell, Shell::Cmd] {
        let mut harness = Harness::new(shell);
        harness.type_text("echo WRONG\x7f\x7f\x7f\x7f\x7fPOCKET_EDIT_OK\r");
        harness.until(|text| {
            text.lines().any(|line| line.trim_end() == "POCKET_EDIT_OK")
                && text.trim_end().ends_with('>')
        });
        harness.type_text("ping -t 127.0.0.1\r");
        harness.until(|text| text.contains("TTL="));
        let size = Size { cols: 80, rows: 25 };
        harness.pty.resize(size);
        harness.term.resize(size);
        let bytes = crate::input::keyboard::encode(
            &Key::Character("c".into()),
            None,
            ModifiersState::CONTROL,
            TermMode::empty(),
        )
        .unwrap();
        assert_eq!(bytes, vec![3]);
        harness.pty.write(bytes);
        harness.until(|text| text.trim_end().ends_with('>'));
        harness.type_text("echo POCKET_RECOVERED\r");
        harness.until(|text| {
            text.lines()
                .any(|line| line.trim_end() == "POCKET_RECOVERED")
                && text.trim_end().ends_with('>')
        });
    }
}
