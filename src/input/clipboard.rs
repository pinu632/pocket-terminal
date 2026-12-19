use alacritty_terminal::{Term, event::EventListener};
use anyhow::{Context, Result};

/// Keep OS access lazy: a busy or unavailable clipboard must not prevent startup.
#[derive(Default)]
pub struct SystemClipboard {
    clipboard: Option<arboard::Clipboard>,
}

pub trait TextClipboard {
    fn read(&mut self) -> Result<String>;
    fn write(&mut self, text: String) -> Result<()>;
}

impl SystemClipboard {
    fn get(&mut self) -> Result<&mut arboard::Clipboard> {
        if self.clipboard.is_none() {
            self.clipboard = Some(arboard::Clipboard::new().context("Cannot open clipboard")?);
        }
        Ok(self.clipboard.as_mut().unwrap())
    }
}

impl TextClipboard for SystemClipboard {
    fn read(&mut self) -> Result<String> {
        self.get()?.get_text().context("Cannot read clipboard text")
    }
    fn write(&mut self, text: String) -> Result<()> {
        self.get()?
            .set_text(text)
            .context("Cannot copy terminal selection")
    }
}

pub fn copy_selection<T: EventListener>(
    term: &Term<T>,
    clipboard: &mut impl TextClipboard,
) -> Result<()> {
    if let Some(text) = term.selection_to_string().filter(|text| !text.is_empty()) {
        clipboard.write(text)?;
    }
    Ok(())
}

pub fn read_paste(
    clipboard: &mut impl TextClipboard,
    mode: alacritty_terminal::term::TermMode,
) -> Result<Vec<u8>> {
    Ok(crate::input::keyboard::encode_paste(
        &clipboard.read()?,
        mode,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::Size;
    use alacritty_terminal::{
        event::VoidListener,
        index::{Column, Line, Point, Side},
        selection::{Selection, SelectionType},
        term::Config,
        vte::ansi::Processor,
    };

    struct Unavailable;
    impl TextClipboard for Unavailable {
        fn read(&mut self) -> Result<String> {
            anyhow::bail!("clipboard busy")
        }
        fn write(&mut self, _: String) -> Result<()> {
            anyhow::bail!("clipboard busy")
        }
    }

    #[test]
    fn clipboard_failure_preserves_selection_and_terminal() {
        let mut term = Term::new(Config::default(), &Size { cols: 20, rows: 3 }, VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, b"keep my work");
        let mut selection = Selection::new(
            SelectionType::Simple,
            Point::new(Line(0), Column(0)),
            Side::Left,
        );
        selection.update(Point::new(Line(0), Column(11)), Side::Right);
        term.selection = Some(selection);
        assert!(copy_selection(&term, &mut Unavailable).is_err());
        assert_eq!(term.selection_to_string().as_deref(), Some("keep my work"));
        assert!(Unavailable.read().is_err());
        assert!(
            read_paste(
                &mut Unavailable,
                alacritty_terminal::term::TermMode::empty()
            )
            .is_err()
        );
        term.selection = None;
        // Copy without a selection neither touches the clipboard nor sends Ctrl+C.
        copy_selection(&term, &mut Unavailable).unwrap();
    }

    #[test]
    fn selected_unicode_round_trips_through_paste() {
        struct MemoryClipboard(String);
        impl TextClipboard for MemoryClipboard {
            fn read(&mut self) -> Result<String> {
                Ok(self.0.clone())
            }
            fn write(&mut self, text: String) -> Result<()> {
                self.0 = text;
                Ok(())
            }
        }
        let mut term = Term::new(Config::default(), &Size { cols: 20, rows: 3 }, VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, "café 中\r\nnext".as_bytes());
        let mut selection = Selection::new(
            SelectionType::Simple,
            Point::new(Line(0), Column(0)),
            Side::Left,
        );
        selection.update(Point::new(Line(1), Column(3)), Side::Right);
        term.selection = Some(selection);
        let mut clipboard = MemoryClipboard(String::new());
        copy_selection(&term, &mut clipboard).unwrap();
        assert_eq!(clipboard.0, "café 中\nnext");
        assert_eq!(
            read_paste(
                &mut clipboard,
                alacritty_terminal::term::TermMode::BRACKETED_PASTE
            )
            .unwrap(),
            "\x1b[200~café 中\nnext\x1b[201~".as_bytes()
        );
    }
}
