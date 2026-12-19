use alacritty_terminal::term::TermMode;
use winit::keyboard::{Key, ModifiersState, NamedKey};

#[derive(Debug, PartialEq, Eq)]
pub enum Shortcut {
    Copy,
    Paste,
    ClearSelection,
}

pub fn shortcut(key: &Key, modifiers: ModifiersState, selected: bool) -> Option<Shortcut> {
    if modifiers.alt_key() || modifiers.super_key() {
        return None;
    }
    if modifiers.control_key() {
        match key {
            Key::Character(value)
                if value.eq_ignore_ascii_case("c") && (selected || modifiers.shift_key()) =>
            {
                return Some(Shortcut::Copy);
            }
            Key::Character(value) if value.eq_ignore_ascii_case("v") => {
                return Some(Shortcut::Paste);
            }
            Key::Named(NamedKey::Insert) => return Some(Shortcut::Copy),
            _ => {}
        }
    }
    if modifiers.shift_key() && !modifiers.control_key() && *key == Key::Named(NamedKey::Insert) {
        return Some(Shortcut::Paste);
    }
    if modifiers.is_empty() && selected && *key == Key::Named(NamedKey::Escape) {
        return Some(Shortcut::ClearSelection);
    }
    None
}

/// Paste text, never clipboard control sequences. Preserve multiline text inside
/// bracketed paste, and use terminal Enter (CR) when the shell has not enabled it.
pub fn encode_paste(text: &str, mode: TermMode) -> Vec<u8> {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let clean: String = normalized
        .chars()
        .filter(|&character| !character.is_control() || character == '\n' || character == '\t')
        .collect();
    if clean.is_empty() {
        return Vec::new();
    }
    if mode.contains(TermMode::BRACKETED_PASTE) {
        format!("\x1b[200~{clean}\x1b[201~").into_bytes()
    } else {
        clean.replace('\n', "\r").into_bytes()
    }
}

/// Translate window key events into the VT sequences expected by ConPTY.
pub fn encode(
    key: &Key,
    text: Option<&str>,
    modifiers: ModifiersState,
    mode: TermMode,
) -> Option<Vec<u8>> {
    let control = modifiers.control_key();
    let shift = modifiers.shift_key();
    let alt = modifiers.alt_key();
    // Windows AltGr may report Ctrl+Alt; preserve its composed text.
    if control
        && !alt
        && let Key::Character(character) = key
    {
        let character = character.chars().next()?.to_ascii_uppercase();
        let byte = match character {
            'A'..='Z' => character as u8 - b'A' + 1,
            ' ' | '@' | '2' => 0,
            '[' => 27,
            '\\' => 28,
            ']' => 29,
            '^' | '6' => 30,
            '_' | '-' => 31,
            '?' => 127,
            _ => return None,
        };
        return Some(vec![byte]);
    }
    let modifier = 1 + u8::from(shift) + 2 * u8::from(alt) + 4 * u8::from(control);
    let sequence = match key {
        Key::Named(NamedKey::Space) => {
            if control && !alt {
                "\0".into()
            } else if alt && !control {
                "\x1b ".into()
            } else {
                " ".into()
            }
        }
        Key::Named(NamedKey::Enter) => "\r".into(),
        Key::Named(NamedKey::Backspace) => "\x7f".into(),
        Key::Named(NamedKey::Tab) if shift => "\x1b[Z".into(),
        Key::Named(NamedKey::Tab) => "\t".into(),
        Key::Named(NamedKey::Escape) => "\x1b".into(),
        Key::Named(
            named @ (NamedKey::ArrowUp
            | NamedKey::ArrowDown
            | NamedKey::ArrowRight
            | NamedKey::ArrowLeft
            | NamedKey::Home
            | NamedKey::End),
        ) => {
            let suffix = match named {
                NamedKey::ArrowUp => 'A',
                NamedKey::ArrowDown => 'B',
                NamedKey::ArrowRight => 'C',
                NamedKey::ArrowLeft => 'D',
                NamedKey::Home => 'H',
                _ => 'F',
            };
            if modifier > 1 {
                format!("\x1b[1;{modifier}{suffix}")
            } else if mode.contains(TermMode::APP_CURSOR) {
                format!("\x1bO{suffix}")
            } else {
                format!("\x1b[{suffix}")
            }
        }
        Key::Named(
            named @ (NamedKey::Insert
            | NamedKey::Delete
            | NamedKey::PageUp
            | NamedKey::PageDown
            | NamedKey::F5
            | NamedKey::F6
            | NamedKey::F7
            | NamedKey::F8
            | NamedKey::F9
            | NamedKey::F10
            | NamedKey::F11
            | NamedKey::F12),
        ) => {
            let number = match named {
                NamedKey::Insert => 2,
                NamedKey::Delete => 3,
                NamedKey::PageUp => 5,
                NamedKey::PageDown => 6,
                NamedKey::F5 => 15,
                NamedKey::F6 => 17,
                NamedKey::F7 => 18,
                NamedKey::F8 => 19,
                NamedKey::F9 => 20,
                NamedKey::F10 => 21,
                NamedKey::F11 => 23,
                _ => 24,
            };
            if modifier > 1 {
                format!("\x1b[{number};{modifier}~")
            } else {
                format!("\x1b[{number}~")
            }
        }
        Key::Named(named @ (NamedKey::F1 | NamedKey::F2 | NamedKey::F3 | NamedKey::F4)) => {
            let suffix = match named {
                NamedKey::F1 => 'P',
                NamedKey::F2 => 'Q',
                NamedKey::F3 => 'R',
                _ => 'S',
            };
            if modifier > 1 {
                format!("\x1b[1;{modifier}{suffix}")
            } else {
                format!("\x1bO{suffix}")
            }
        }
        Key::Character(value) => {
            let text = text.unwrap_or(value.as_str());
            if alt && !control {
                format!("\x1b{text}")
            } else {
                text.to_owned()
            }
        }
        _ => return None,
    };
    Some(sequence.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shortcuts_keep_copy_separate_from_interrupt_and_altgr() {
        let c = Key::Character("c".into());
        assert_eq!(shortcut(&c, ModifiersState::CONTROL, false), None);
        assert_eq!(
            shortcut(&c, ModifiersState::CONTROL, true),
            Some(Shortcut::Copy)
        );
        assert_eq!(
            shortcut(&c, ModifiersState::CONTROL | ModifiersState::SHIFT, false),
            Some(Shortcut::Copy)
        );
        assert_eq!(
            shortcut(
                &Key::Character("V".into()),
                ModifiersState::CONTROL | ModifiersState::SHIFT,
                true
            ),
            Some(Shortcut::Paste)
        );
        assert_eq!(
            shortcut(&Key::Named(NamedKey::Insert), ModifiersState::SHIFT, false),
            Some(Shortcut::Paste)
        );
        assert_eq!(
            shortcut(&Key::Named(NamedKey::Escape), ModifiersState::empty(), true),
            Some(Shortcut::ClearSelection)
        );
        assert_eq!(
            shortcut(&c, ModifiersState::CONTROL | ModifiersState::ALT, true),
            None
        );
    }

    #[test]
    fn paste_handles_unicode_multiline_and_embedded_terminal_controls() {
        let text = "hello 中\r\nnext\rlast\n\tend\x00\x03\x1b[201~";
        assert_eq!(
            encode_paste(text, TermMode::BRACKETED_PASTE),
            "\x1b[200~hello 中\nnext\nlast\n\tend[201~\x1b[201~".as_bytes()
        );
        assert_eq!(
            encode_paste("one\r\ntwo\nthree\rfour", TermMode::empty()),
            b"one\rtwo\rthree\rfour"
        );
        assert!(encode_paste("\x00\x1b\x03", TermMode::BRACKETED_PASTE).is_empty());
    }
    #[test]
    fn preserves_spaces_and_space_modifiers() {
        for text in [None, Some(" ")] {
            for modifiers in [ModifiersState::empty(), ModifiersState::SHIFT] {
                assert_eq!(
                    encode(
                        &Key::Named(NamedKey::Space),
                        text,
                        modifiers,
                        TermMode::empty()
                    ),
                    Some(vec![b' '])
                );
            }
        }
        assert_eq!(
            encode(
                &Key::Character(" ".into()),
                Some(" "),
                ModifiersState::empty(),
                TermMode::empty()
            ),
            Some(vec![b' '])
        );
        assert_eq!(
            encode(
                &Key::Named(NamedKey::Space),
                None,
                ModifiersState::CONTROL,
                TermMode::empty()
            ),
            Some(vec![0])
        );
        assert_eq!(
            encode(
                &Key::Named(NamedKey::Space),
                None,
                ModifiersState::ALT,
                TermMode::empty()
            ),
            Some(b"\x1b ".to_vec())
        );
    }
    #[test]
    fn encodes_shell_editing_and_interrupts() {
        let plain = ModifiersState::empty();
        assert_eq!(
            encode(
                &Key::Named(NamedKey::Enter),
                Some("\r"),
                plain,
                TermMode::empty()
            ),
            Some(b"\r".to_vec())
        );
        assert_eq!(
            encode(
                &Key::Character("c".into()),
                Some("c"),
                ModifiersState::CONTROL,
                TermMode::empty()
            ),
            Some(vec![3])
        );
        assert_eq!(
            encode(
                &Key::Named(NamedKey::ArrowUp),
                None,
                plain,
                TermMode::APP_CURSOR
            ),
            Some(b"\x1bOA".to_vec())
        );
        assert_eq!(
            encode(
                &Key::Named(NamedKey::ArrowLeft),
                None,
                ModifiersState::CONTROL,
                TermMode::empty()
            ),
            Some(b"\x1b[1;5D".to_vec())
        );
        assert_eq!(
            encode(
                &Key::Character("€".into()),
                Some("€"),
                ModifiersState::CONTROL | ModifiersState::ALT,
                TermMode::empty()
            ),
            Some("€".as_bytes().to_vec())
        );
    }
}
