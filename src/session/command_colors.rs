//! Shared syntax palettes for shell input and the Settings previews.
pub const ROLES: [&str; 10] = [
    "Commands",
    "Options",
    "Strings",
    "Variables",
    "Numbers",
    "Types",
    "Keywords",
    "Operators",
    "Comments",
    "Errors",
];
const TOKENS: [(&str, usize); 14] = [
    ("Default", 0),
    ("Command", 0),
    ("Parameter", 1),
    ("String", 2),
    ("Variable", 3),
    ("Number", 4),
    ("Type", 5),
    ("Member", 5),
    ("Keyword", 6),
    ("Operator", 7),
    ("ContinuationPrompt", 7),
    ("Comment", 8),
    ("Emphasis", 6),
    ("Error", 9),
];

pub struct Scheme {
    pub key: &'static str,
    pub name: &'static str,
    dark: [u32; 10],
    light: [u32; 10],
}

pub const SCHEMES: [Scheme; 3] = [
    Scheme {
        key: "aurora",
        name: "Aurora",
        dark: [
            0x7DD3FC, 0xC4B5FD, 0x86EFAC, 0xF9A8D4, 0xFDBA74, 0xFDE68A, 0xD8B4FE, 0xCBD5E1,
            0x94A3B8, 0xFDA4AF,
        ],
        light: [
            0x0369A1, 0x6D28D9, 0x166534, 0x9D174D, 0x9A3412, 0x854D0E, 0x7E22CE, 0x334155,
            0x475569, 0xBE123C,
        ],
    },
    Scheme {
        key: "ocean",
        name: "Ocean",
        dark: [
            0x67E8F9, 0x93C5FD, 0x5EEAD4, 0xC4B5FD, 0xFDE68A, 0xA5B4FC, 0xF0ABFC, 0xBAE6FD,
            0x94A3B8, 0xFCA5A5,
        ],
        light: [
            0x0E7490, 0x1D4ED8, 0x0F766E, 0x6D28D9, 0x854D0E, 0x4338CA, 0xA21CAF, 0x075985,
            0x475569, 0xB91C1C,
        ],
    },
    Scheme {
        key: "ember",
        name: "Ember",
        dark: [
            0xFDBA74, 0xFDE68A, 0xBEF264, 0xF9A8D4, 0xC4B5FD, 0x7DD3FC, 0xFDA4AF, 0xFED7AA,
            0xA8A29E, 0xFCA5A5,
        ],
        light: [
            0x9A3412, 0x854D0E, 0x3F6212, 0x9D174D, 0x6D28D9, 0x0369A1, 0xBE123C, 0x7C2D12,
            0x57534E, 0xB91C1C,
        ],
    },
];

pub fn find(key: &str) -> Option<&'static Scheme> {
    SCHEMES.iter().find(|scheme| scheme.key == key)
}

impl Scheme {
    pub fn colors(&self, light: bool) -> [[u8; 3]; 10] {
        (if light { self.light } else { self.dark })
            .map(|rgb| [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8])
    }

    pub fn shell_colors(&self, light: bool) -> String {
        let colors = self.colors(light);
        let entries: std::collections::BTreeMap<_, _> = TOKENS
            .iter()
            .map(|&(token, role)| {
                let [r, g, b] = colors[role];
                (token, format!("#{r:02X}{g:02X}{b:02X}"))
            })
            .collect();
        serde_json::to_string(&entries).expect("static color strings serialize")
    }
}
