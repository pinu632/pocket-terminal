use alacritty_terminal::vte::ansi::{Color as AnsiColor, NamedColor};

pub const BACKGROUND: [u8; 3] = [18, 20, 27];
pub const FOREGROUND: [u8; 3] = [222, 226, 235];

pub fn resolve_color(color: AnsiColor) -> [u8; 3] {
    match color {
        AnsiColor::Spec(rgb) => [rgb.r, rgb.g, rgb.b],
        AnsiColor::Indexed(index) => palette_color(index as usize),
        AnsiColor::Named(color) => palette_color(color as usize),
    }
}

pub fn palette_color(index: usize) -> [u8; 3] {
    const ANSI: [[u8; 3]; 16] = [
        [24, 26, 33],
        [232, 108, 117],
        [152, 195, 121],
        [229, 192, 123],
        [97, 175, 239],
        [198, 120, 221],
        [86, 182, 194],
        [199, 205, 216],
        [92, 99, 112],
        [255, 130, 140],
        [181, 225, 147],
        [255, 218, 149],
        [130, 195, 255],
        [220, 156, 246],
        [116, 210, 220],
        [244, 246, 250],
    ];
    match index {
        0..=15 => ANSI[index],
        16..=231 => {
            let index = index - 16;
            let level = |value: usize| {
                if value == 0 {
                    0
                } else {
                    (55 + 40 * value) as u8
                }
            };
            [level(index / 36), level(index / 6 % 6), level(index % 6)]
        }
        232..=255 => [8 + 10 * (index - 232) as u8; 3],
        value if value == NamedColor::Background as usize => BACKGROUND,
        259..=266 => ANSI[index - 259].map(|value| (f32::from(value) * 0.66) as u8),
        _ => FOREGROUND,
    }
}
