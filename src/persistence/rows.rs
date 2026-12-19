//! Store a text run once per shared style, rather than repeating attributes for every character.
use alacritty_terminal::term::cell::Cell;
use serde::{Deserialize, Deserializer, Serializer, ser::SerializeSeq};

pub(super) fn serialize<S: Serializer>(
    rows: &[Vec<Cell>],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let mut sequence = serializer.serialize_seq(Some(rows.len()))?;
    for row in rows {
        let mut runs: Vec<(String, Cell)> = Vec::new();
        for cell in row {
            let mut style = cell.clone();
            style.c = ' ';
            if let Some((text, previous)) = runs.last_mut()
                && *previous == style
            {
                text.push(cell.c);
            } else {
                runs.push((cell.c.to_string(), style));
            }
        }
        sequence.serialize_element(&runs)?;
    }
    sequence.end()
}
pub(super) fn deserialize<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<Vec<Cell>>, D::Error> {
    let rows = Vec::<Vec<(String, Cell)>>::deserialize(deserializer)?;
    if rows.len() > 1_002_000 {
        return Err(serde::de::Error::custom("Too many checkpoint rows"));
    }
    let mut cells = 0usize;
    rows.into_iter()
        .map(|runs| {
            let width: usize = runs.iter().map(|(text, _)| text.chars().count()).sum();
            cells += width;
            if width > 4000 || cells > 32_000_000 {
                return Err(serde::de::Error::custom(
                    "Checkpoint exceeds cell safety limit",
                ));
            }
            Ok(runs
                .into_iter()
                .flat_map(|(text, style)| {
                    text.chars()
                        .map(|c| Cell { c, ..style.clone() })
                        .collect::<Vec<_>>()
                })
                .collect())
        })
        .collect()
}
