use super::*;
use alacritty_terminal::{
    Term,
    event::{Event, EventListener},
    term::Config,
    vte::ansi::Processor,
};
use std::time::{Duration, Instant};

struct Replies(mpsc::Sender<String>);
impl EventListener for Replies {
    fn send_event(&self, event: Event) {
        if let Event::PtyWrite(text) = event {
            let _ = self.0.send(text);
        }
    }
}
#[test]
fn windows_shells_execute_commands_and_exit() {
    for shell in [Shell::PowerShell, Shell::Cmd] {
        let (sender, receiver) = mpsc::channel();
        let pty = Pty::spawn(
            shell,
            Size {
                cols: 100,
                rows: 30,
            },
            move |event| {
                let _ = sender.send(event);
            },
        )
        .unwrap();
        pty.resize(Size { cols: 90, rows: 25 });
        // Split the marker so input echo cannot satisfy the assertion.
        let command = match shell {
            Shell::PowerShell => {
                "1..500 | ForEach-Object { Write-Output ('POCKET_ROW_' + $_) }; Write-Output ('POCKET_' + 'PTY_OK'); exit\r"
            }
            Shell::Cmd => {
                "for /L %i in (1,1,500) do @echo POCKET_ROW_%i\r\nset POCKET=POCKET_\r\necho %POCKET%PTY_OK\r\nexit\r\n"
            }
        };
        let (replies, response) = mpsc::channel();
        let mut term = Term::new(
            Config::default(),
            &Size { cols: 90, rows: 25 },
            Replies(replies),
        );
        let mut parser: Processor = Processor::new();
        let mut command_sent = false;
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut output = Vec::new();
        loop {
            match receiver
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|error| {
                    panic!(
                        "shell timed out: {error}; output: {:?}",
                        String::from_utf8_lossy(&output)
                    )
                }) {
                PtyEvent::Output(bytes) => {
                    parser.advance(&mut term, &bytes);
                    output.extend(bytes);
                    for reply in response.try_iter() {
                        pty.write(reply.into_bytes());
                    }
                    if !command_sent && output.contains(&b'>') {
                        // Exercise the same key encoder as the UI, including named Space.
                        let mut input = Vec::new();
                        for character in command.chars().filter(|&character| character != '\n') {
                            use winit::keyboard::{Key, ModifiersState, NamedKey};
                            let text = character.to_string();
                            let key = match character {
                                ' ' => Key::Named(NamedKey::Space),
                                '\r' => Key::Named(NamedKey::Enter),
                                _ => Key::Character(text.clone().into()),
                            };
                            input.extend(
                                crate::input::keyboard::encode(
                                    &key,
                                    Some(&text),
                                    ModifiersState::empty(),
                                    *term.mode(),
                                )
                                .unwrap(),
                            );
                        }
                        pty.write(input);
                        command_sent = true;
                    }
                }
                PtyEvent::Closed => break,
                PtyEvent::Error(error) | PtyEvent::Warning(error) => panic!("{error}"),
            }
        }
        assert!(
            String::from_utf8_lossy(&output).contains("POCKET_PTY_OK"),
            "{}",
            String::from_utf8_lossy(&output)
        );
        use alacritty_terminal::grid::Dimensions;
        let history = term.bounds_to_string(
            alacritty_terminal::index::Point::new(
                term.topmost_line(),
                alacritty_terminal::index::Column(0),
            ),
            alacritty_terminal::index::Point::new(term.bottommost_line(), term.last_column()),
        );
        let lines: std::collections::HashSet<_> = history.lines().map(str::trim_end).collect();
        for index in 1..=500 {
            assert!(
                lines.contains(format!("POCKET_ROW_{index}").as_str()),
                "Missing output row {index}; history lines: {}; raw marker: {}; first history: {:?}; first raw: {:?}",
                lines.len(),
                String::from_utf8_lossy(&output).contains(&format!("POCKET_ROW_{index}")),
                history.chars().take(700).collect::<String>(),
                String::from_utf8_lossy(&output)
                    .chars()
                    .take(1000)
                    .collect::<String>()
            );
        }
    }
}
