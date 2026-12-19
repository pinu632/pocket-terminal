//! Cached, tolerant JSON coloring. Offsets always refer to the original UTF-8 text.
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ColorSpan {
    pub range: Range<usize>,
    pub color: [u8; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Object,
    Array,
    Key,
    String,
    Number,
    Boolean,
    Null,
    Punctuation,
}

impl Kind {
    fn color(self, light: bool) -> [u8; 3] {
        let colors = if light {
            [
                [151, 91, 0],
                [130, 55, 171],
                [0, 92, 155],
                [28, 113, 60],
                [171, 72, 18],
                [64, 69, 185],
                [163, 52, 98],
                [95, 105, 120],
            ]
        } else {
            [
                [245, 200, 105],
                [205, 151, 245],
                [105, 193, 250],
                [151, 211, 144],
                [245, 171, 112],
                [148, 165, 255],
                [235, 142, 180],
                [164, 175, 193],
            ]
        };
        colors[self as usize]
    }
}

#[derive(Default)]
pub struct JsonSyntax {
    key: Option<(usize, usize, u64, bool)>,
    tokens: Vec<(Range<usize>, Kind)>,
}

impl JsonSyntax {
    pub fn has_tokens(&self) -> bool {
        !self.tokens.is_empty()
    }
    pub fn update(&mut self, text: &str, revision: u64, valid_only: bool) {
        let key = (text.as_ptr() as usize, text.len(), revision, valid_only);
        if self.key == Some(key) {
            return;
        }
        self.key = Some(key);
        self.tokens.clear();
        if valid_only && serde_json::from_str::<serde_json::Value>(text).is_err() {
            return;
        }
        let bytes = text.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let start = i;
            let kind = match bytes[i] {
                b'{' | b'}' => Kind::Object,
                b'[' | b']' => Kind::Array,
                b':' | b',' => Kind::Punctuation,
                b'"' => {
                    i += 1;
                    while i < bytes.len() {
                        match bytes[i] {
                            b'\\' => {
                                i = (i + 2).min(bytes.len());
                            }
                            b'"' => {
                                i += 1;
                                break;
                            }
                            _ => i += 1,
                        }
                    }
                    let next = bytes[i..].iter().find(|b| !b.is_ascii_whitespace());
                    let kind = if next == Some(&b':') {
                        Kind::Key
                    } else {
                        Kind::String
                    };
                    self.tokens.push((start..i, kind));
                    continue;
                }
                b'-' | b'0'..=b'9' => {
                    i += 1;
                    while i < bytes.len()
                        && matches!(bytes[i], b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-')
                    {
                        i += 1;
                    }
                    self.tokens.push((start..i, Kind::Number));
                    continue;
                }
                b't' | b'f' | b'n' => {
                    while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    let kind = match &text[start..i] {
                        "true" | "false" => Some(Kind::Boolean),
                        "null" => Some(Kind::Null),
                        _ => None,
                    };
                    if let Some(kind) = kind {
                        self.tokens.push((start..i, kind));
                    }
                    continue;
                }
                _ => {
                    i += 1;
                    continue;
                }
            };
            i += 1;
            self.tokens.push((start..i, kind));
        }
    }

    pub fn spans(&self, visible: Range<usize>, light: bool) -> Vec<ColorSpan> {
        let first = self
            .tokens
            .partition_point(|(range, _)| range.end <= visible.start);
        self.tokens[first..]
            .iter()
            .take_while(|(range, _)| range.start < visible.end)
            .map(|(range, kind)| ColorSpan {
                range: range.start.max(visible.start) - visible.start
                    ..range.end.min(visible.end) - visible.start,
                color: kind.color(light),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_nested_json_and_escaped_unicode_strings() {
        let text = r#"{"key" : ["hello \" [] {} \u1234", -1.25e+2, true, false, null]}"#;
        let mut syntax = JsonSyntax::default();
        syntax.update(text, 0, true);
        let kinds: Vec<_> = syntax.tokens.iter().map(|(_, kind)| *kind).collect();
        assert!(kinds.contains(&Kind::Key));
        for kind in [
            Kind::Object,
            Kind::Array,
            Kind::String,
            Kind::Number,
            Kind::Boolean,
            Kind::Null,
        ] {
            assert!(kinds.contains(&kind));
        }
        let start = text.find("hello").unwrap();
        let spans = syntax.spans(start..start + 5, false);
        assert_eq!(
            spans,
            vec![ColorSpan {
                range: 0..5,
                color: Kind::String.color(false)
            }]
        );
        let ptr = syntax.tokens.as_ptr();
        syntax.update(text, 0, true);
        assert_eq!(syntax.tokens.as_ptr(), ptr);
    }

    #[test]
    fn tolerates_incomplete_input_and_leaves_non_json_responses_plain() {
        let mut syntax = JsonSyntax::default();
        syntax.update("{\"key\": \"unfinished", 0, false);
        assert_eq!(syntax.tokens.last().unwrap().1, Kind::String);
        syntax.update("<html>error 500</html>", 1, true);
        assert!(syntax.tokens.is_empty());
        syntax.update("true", 2, true);
        assert_eq!(syntax.tokens[0].1, Kind::Boolean);
    }
}
