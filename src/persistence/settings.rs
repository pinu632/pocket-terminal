use crate::session::SessionId;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SessionOverrides {
    pub memory_lines: Option<usize>,
    pub persistent_lines: Option<usize>,
    pub session_bytes: Option<u64>,
    pub command_entries: Option<usize>,
    pub persist_output: Option<bool>,
    pub persist_commands: Option<bool>,
    pub unlimited_history: Option<bool>,
}

#[cfg(test)]
mod command_color_tests {
    use super::*;

    #[test]
    fn command_color_round_trips_and_clears_stale_profile_values() {
        let defaults = Settings::default();
        let json = serde_json::to_value(&defaults).unwrap();
        assert!(json.get("command_text_color").is_none());
        assert_eq!(
            serde_json::from_value::<Settings>(json)
                .unwrap()
                .command_text_color,
            None
        );
        let settings = Settings {
            command_color_scheme: Some("aurora".into()),
            ..defaults.clone()
        };
        let settings: Settings =
            serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert_eq!(settings.command_color_scheme.as_deref(), Some("aurora"));
        let mut profile = crate::session::Profiles::default().selected();
        settings.configure_command_color(&mut profile);
        assert_eq!(
            profile
                .environment
                .get("POCKET_TERMINAL_COMMAND_COLORS")
                .unwrap(),
            &crate::session::command_colors::find("aurora")
                .unwrap()
                .shell_colors(false)
        );
        defaults.configure_command_color(&mut profile);
        assert!(
            !profile
                .environment
                .contains_key("POCKET_TERMINAL_COMMAND_COLORS")
        );
        for scheme in crate::session::command_colors::SCHEMES {
            for light in [false, true] {
                let tokens: std::collections::BTreeMap<String, String> =
                    serde_json::from_str(&scheme.shell_colors(light)).unwrap();
                assert_eq!(tokens.len(), 14);
                assert_ne!(tokens["Command"], tokens["Parameter"]);
                assert_ne!(tokens["String"], tokens["Type"]);
                assert_eq!(tokens["Type"], tokens["Member"]);
            }
        }
        let legacy: Settings =
            serde_json::from_str(r#"{"command_text_color":[168,216,255]}"#).unwrap();
        legacy.configure_command_color(&mut profile);
        assert!(
            !profile
                .environment
                .contains_key("POCKET_TERMINAL_COMMAND_COLOR")
        );
        let invalid = Settings {
            command_color_scheme: Some("unknown".into()),
            ..defaults
        };
        assert!(invalid.validate().is_err());
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub low_memory_mode: bool,
    pub save_logs: bool,
    pub discovery: crate::workspace::discovery::DiscoveryOptions,
    pub default_directory: Option<String>,
    pub restore_workspace: bool,
    pub restore_window: bool,
    pub recent_limit: usize,
    pub idle_detached_seconds: u64,
    pub font_family: String,
    pub font_weight: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command_text_color: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command_color_scheme: Option<String>,
    pub theme: u8,
    pub cursor_style: u8,
    pub cursor_blink: bool,
    pub opacity_percent: u8,
    pub tab_title_length: u16,
    pub sessions: HashMap<SessionId, SessionOverrides>,
    pub unlimited_history: bool,
    pub compress_output: bool,
    pub line_height_percent: u16,
    pub padding: u16,
    pub memory_lines: usize,
    pub persistent_lines: usize,
    pub session_bytes: u64,
    pub global_bytes: u64,
    pub command_entries: usize,
    pub archive_days: u64,
    pub checkpoint_seconds: u64,
    pub metadata_debounce_ms: u64,
    pub persist_output: bool,
    pub persist_commands: bool,
    pub archive_closed: bool,
    pub default_profile: Option<String>,
    pub font_size: u16,
    pub close_preferences: pocket_terminal_protocol::ClosePreferences,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            low_memory_mode: false,
            save_logs: true,
            discovery: Default::default(),
            default_directory: None,
            restore_workspace: true,
            restore_window: true,
            recent_limit: 32,
            idle_detached_seconds: 0,
            font_family: "monospace".into(),
            font_weight: 400,
            command_text_color: None,
            command_color_scheme: None,
            theme: 0,
            cursor_style: 1,
            cursor_blink: false,
            opacity_percent: 100,
            tab_title_length: 128,
            sessions: HashMap::new(),
            unlimited_history: false,
            compress_output: true,
            line_height_percent: 138,
            padding: 10,
            memory_lines: 10_000,
            persistent_lines: 100_000,
            session_bytes: 50 * 1024 * 1024,
            global_bytes: 1024 * 1024 * 1024,
            command_entries: 10_000,
            archive_days: 7,
            checkpoint_seconds: 30,
            metadata_debounce_ms: 500,
            persist_output: true,
            persist_commands: true,
            archive_closed: true,
            default_profile: None,
            font_size: 16,
            close_preferences: Default::default(),
        }
    }
}
impl Settings {
    /// Configure only shell input editing; terminal output colors stay independent.
    pub fn configure_command_color(&self, profile: &mut crate::session::Profile) {
        const KEY: &str = "POCKET_TERMINAL_COMMAND_COLORS";
        profile.environment.remove("POCKET_TERMINAL_COMMAND_COLOR");
        if let Some(scheme) = self
            .command_color_scheme
            .as_deref()
            .and_then(crate::session::command_colors::find)
        {
            profile
                .environment
                .insert(KEY.into(), scheme.shell_colors(self.theme == 1));
        } else {
            profile.environment.remove(KEY);
        }
    }
    pub fn for_session(&self, id: SessionId) -> Self {
        let mut result = self.clone();
        result.sessions.clear();
        if let Some(s) = self.sessions.get(&id) {
            if let Some(v) = s.memory_lines {
                result.memory_lines = v;
            }
            if let Some(v) = s.persistent_lines {
                result.persistent_lines = v;
            }
            if let Some(v) = s.session_bytes {
                result.session_bytes = v;
            }
            if let Some(v) = s.command_entries {
                result.command_entries = v;
            }
            if let Some(v) = s.persist_output {
                result.persist_output = v;
            }
            if let Some(v) = s.persist_commands {
                result.persist_commands = v;
            }
            if let Some(v) = s.unlimited_history {
                result.unlimited_history = v;
            }
        }
        // Global switches take precedence over session overrides without changing them.
        if result.low_memory_mode {
            result.memory_lines = result.memory_lines.min(1_000);
            result.persistent_lines = result.persistent_lines.min(2_000);
            result.command_entries = result.command_entries.min(1_000);
            result.unlimited_history = false;
        }
        if !result.save_logs {
            result.persist_output = false;
            result.persist_commands = false;
        }
        result
    }
    pub fn history_lines(&self) -> usize {
        // Alacritty indexes rows with i32; decoded checkpoints have a separate safety bound.
        if self.low_memory_mode {
            self.persistent_lines.min(2_000)
        } else if self.unlimited_history {
            i32::MAX as usize / 2
        } else {
            self.persistent_lines
        }
    }
    pub fn foreground(&self) -> [u8; 3] {
        match self.theme {
            1 => [32, 34, 40],
            2 => [255, 255, 255],
            _ => crate::terminal::palette::FOREGROUND,
        }
    }
    pub fn background(&self) -> [u8; 3] {
        match self.theme {
            1 => [246, 246, 246],
            2 => [0, 0, 0],
            _ => crate::terminal::palette::BACKGROUND,
        }
    }
    pub fn palette_color(&self, index: usize) -> [u8; 3] {
        use alacritty_terminal::vte::ansi::NamedColor;
        if index == NamedColor::Foreground as usize {
            self.foreground()
        } else if index == NamedColor::Background as usize {
            self.background()
        } else {
            crate::terminal::palette::palette_color(index)
        }
    }
    pub fn load(root: &Path) -> Result<Self> {
        let path = root.join("settings.json");
        let settings: Self = if path.exists() {
            serde_json::from_slice(&std::fs::read(path)?)?
        } else {
            let settings = Self::default();
            use std::io::Write;
            let pending = root.join("settings.pending");
            let mut file = std::fs::File::create(&pending)?;
            file.write_all(&serde_json::to_vec_pretty(&settings)?)?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(pending, &path)?;
            settings
        };
        settings.validate()?;
        Ok(settings)
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (1..=32).contains(&self.discovery.depth),
            "Discovery depth must be between 1 and 32"
        );
        ensure!(
            self.discovery.excluded.len() <= 256,
            "Too many excluded directory names"
        );
        ensure!(
            self.command_color_scheme
                .as_deref()
                .is_none_or(|key| crate::session::command_colors::find(key).is_some()),
            "Unknown command color scheme"
        );
        ensure!(
            !self.font_family.trim().is_empty() && self.font_family.len() <= 128,
            "Font family needs 1-128 bytes"
        );
        ensure!(
            (100..=900).contains(&self.font_weight) && self.theme <= 2 && self.cursor_style <= 3,
            "Invalid font weight, theme or cursor style"
        );
        ensure!(
            (30..=100).contains(&self.opacity_percent)
                && (8..=128).contains(&self.tab_title_length),
            "Opacity must be 30-100 percent; tab titles 8-128 characters"
        );
        ensure!(
            self.recent_limit <= 1000 && self.idle_detached_seconds <= 31_536_000,
            "Recovery or idle cleanup limit exceeds supported bounds"
        );
        if let Some(directory) = &self.default_directory {
            ensure!(
                !directory.trim().is_empty()
                    && directory.len() <= 32768
                    && !directory.contains('\0'),
                "Invalid default working directory"
            );
        }

        ensure!(
            (100..=250).contains(&self.line_height_percent) && self.padding <= 64,
            "Line height must be 100-250 percent; padding must be 0-64"
        );
        ensure!(self.sessions.len() <= 4096, "Too many session overrides");
        for id in self.sessions.keys() {
            self.for_session(*id).validate()?;
        }
        let settings = self;
        ensure!(
            settings.checkpoint_seconds > 0 && settings.metadata_debounce_ms > 0,
            "Persistence intervals must be positive"
        );
        ensure!(
            settings.memory_lines <= 1_000_000 && settings.persistent_lines <= 1_000_000,
            "Scrollback settings exceed the supported safety limit of 1,000,000 lines"
        );
        ensure!(
            settings.session_bytes >= 1024 * 1024
                && settings.global_bytes >= settings.session_bytes,
            "Storage limits need at least 1 MiB per session and a global limit at least as large"
        );
        ensure!(
            (8..=48).contains(&settings.font_size),
            "Font size must be between 8 and 48"
        );
        ensure!(
            settings.checkpoint_seconds <= 86_400 && settings.metadata_debounce_ms <= 60_000,
            "Persistence intervals exceed supported limits"
        );
        ensure!(
            settings.command_entries <= 1_000_000 && settings.archive_days <= 36_500,
            "History or archive limits exceed supported limits"
        );
        if let Some(profile) = &settings.default_profile {
            ensure!(
                !profile.trim().is_empty() && profile.len() <= 128,
                "Invalid default profile name"
            );
        }
        Ok(())
    }
    pub fn save(&self, root: &Path) -> Result<()> {
        use std::io::Write;
        self.validate()?;
        let pending = root.join("settings.pending");
        let mut file = std::fs::File::create(&pending)?;
        file.write_all(&serde_json::to_vec_pretty(self)?)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(pending, root.join("settings.json"))?;
        Ok(())
    }
}
