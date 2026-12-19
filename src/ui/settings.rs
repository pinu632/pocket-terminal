use crate::persistence::Settings;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Section {
    General,
    Persistence,
    Storage,
    Appearance,
    Privacy,
    Diagnostics,
    History,
}
impl Section {
    pub fn icon(self) -> super::icons::ActionIcon {
        use super::icons::ActionIcon;
        match self {
            Self::General => ActionIcon::Sliders,
            Self::Appearance => ActionIcon::Appearance,
            Self::Persistence => ActionIcon::Sessions,
            Self::Storage => ActionIcon::Database,
            Self::Privacy => ActionIcon::Privacy,
            Self::History => ActionIcon::History,
            Self::Diagnostics => ActionIcon::Diagnostics,
        }
    }
    pub const ALL: [Self; 7] = [
        Self::General,
        Self::Appearance,
        Self::Persistence,
        Self::Storage,
        Self::Privacy,
        Self::History,
        Self::Diagnostics,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Appearance => "Appearance",
            Self::Persistence => "Sessions",
            Self::Storage => "History & storage",
            Self::Privacy => "Privacy",
            Self::History => "Manage history",
            Self::Diagnostics => "Diagnostics",
        }
    }
    pub fn description(self) -> &'static str {
        match self {
            Self::General => "Choose how your terminal starts and where new shells open.",
            Self::Appearance => "Make your terminal feel at home. Changes apply automatically.",
            Self::Persistence => "Control workspace recovery and background session behavior.",
            Self::Storage => "Set the history and storage limits that work for you.",
            Self::Privacy => "Choose what PocketTerminal records for future sessions.",
            Self::History => "Export or remove saved history. Deletion asks for confirmation.",
            Self::Diagnostics => "Inspect your host, graphics adapter, and local storage.",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Field {
    MemoryLines,
    PersistentLines,
    SessionMiB,
    GlobalMiB,
    CommandEntries,
    ArchiveDays,
    CheckpointSeconds,
    DebounceMs,
    FontSize,
    FontFamily,
    FontWeight,
    CommandColorScheme,
    Theme,
    CursorStyle,
    Opacity,
    TabTitleLength,
    DefaultDirectory,
    RecentLimit,
    IdleDetachedSeconds,
    LineHeight,
    Padding,
}
impl Field {
    pub fn label(self) -> &'static str {
        match self {
            Self::MemoryLines => "In-memory history lines",
            Self::PersistentLines => "Saved history lines",
            Self::SessionMiB => "Session history limit (MiB)",
            Self::GlobalMiB => "Global history limit (MiB)",
            Self::CommandEntries => "Saved command limit",
            Self::ArchiveDays => "Closed archive retention (days)",
            Self::CheckpointSeconds => "Checkpoint interval (seconds)",
            Self::DebounceMs => "Metadata autosave interval (ms)",
            Self::FontSize => "Font size (8-48)",
            Self::FontFamily => "Font family (monospace or installed name)",
            Self::FontWeight => "Font weight",
            Self::CommandColorScheme => "Command color scheme",
            Self::Theme => "Color theme",
            Self::CursorStyle => "Cursor shape",
            Self::Opacity => "Window opacity (30-100 percent)",
            Self::TabTitleLength => "Tab title length (8-128)",
            Self::DefaultDirectory => "Default working directory (blank uses profile)",
            Self::RecentLimit => "Recently closed recovery count (0 disables)",
            Self::IdleDetachedSeconds => {
                "Clean exited detached sessions after seconds (0 disables)"
            }
            Self::LineHeight => "Line height (100-250 percent)",
            Self::Padding => "Terminal padding (0-64)",
        }
    }
    pub fn value(self, s: &Settings) -> u64 {
        match self {
            Self::MemoryLines => s.memory_lines as u64,
            Self::PersistentLines => s.persistent_lines as u64,
            Self::SessionMiB => s.session_bytes / 1_048_576,
            Self::GlobalMiB => s.global_bytes / 1_048_576,
            Self::CommandEntries => s.command_entries as u64,
            Self::ArchiveDays => s.archive_days,
            Self::CheckpointSeconds => s.checkpoint_seconds,
            Self::DebounceMs => s.metadata_debounce_ms,
            Self::FontSize => s.font_size as u64,
            Self::FontFamily | Self::DefaultDirectory | Self::CommandColorScheme => 0,
            Self::FontWeight => s.font_weight as u64,
            Self::Theme => s.theme as u64,
            Self::CursorStyle => s.cursor_style as u64,
            Self::Opacity => s.opacity_percent as u64,
            Self::TabTitleLength => s.tab_title_length as u64,
            Self::RecentLimit => s.recent_limit as u64,
            Self::IdleDetachedSeconds => s.idle_detached_seconds,
            Self::LineHeight => s.line_height_percent as u64,
            Self::Padding => s.padding as u64,
        }
    }
    pub fn text(self, s: &Settings) -> String {
        match self {
            Self::CommandColorScheme => s
                .command_color_scheme
                .clone()
                .unwrap_or_else(|| "shell".into()),
            Self::FontFamily => s.font_family.clone(),
            Self::DefaultDirectory => s.default_directory.clone().unwrap_or_default(),
            _ => self.value(s).to_string(),
        }
    }
    pub fn apply(self, s: &mut Settings, value: &str) -> anyhow::Result<()> {
        if self == Self::CommandColorScheme {
            anyhow::ensure!(
                value == "shell" || crate::session::command_colors::find(value).is_some(),
                "Choose a listed command color scheme"
            );
            s.command_color_scheme = (value != "shell").then(|| value.into());
            s.command_text_color = None;
            return s.validate();
        }
        if self == Self::FontFamily {
            s.font_family = value.trim().into();
            return s.validate();
        }
        if self == Self::DefaultDirectory {
            s.default_directory = if value.trim().is_empty() {
                None
            } else {
                Some(value.trim().into())
            };
            return s.validate();
        }

        let number: u64 = value
            .parse()
            .map_err(|_| anyhow::anyhow!("Enter a whole non-negative number"))?;
        match self {
            Self::MemoryLines => s.memory_lines = number.try_into()?,
            Self::PersistentLines => s.persistent_lines = number.try_into()?,
            Self::SessionMiB => {
                s.session_bytes = number
                    .checked_mul(1_048_576)
                    .ok_or_else(|| anyhow::anyhow!("Storage limit is too large"))?
            }
            Self::GlobalMiB => {
                s.global_bytes = number
                    .checked_mul(1_048_576)
                    .ok_or_else(|| anyhow::anyhow!("Storage limit is too large"))?
            }
            Self::CommandEntries => s.command_entries = number.try_into()?,
            Self::ArchiveDays => s.archive_days = number,
            Self::CheckpointSeconds => s.checkpoint_seconds = number,
            Self::DebounceMs => s.metadata_debounce_ms = number,
            Self::FontSize => s.font_size = number.try_into()?,
            Self::FontFamily | Self::DefaultDirectory | Self::CommandColorScheme => unreachable!(),
            Self::FontWeight => s.font_weight = number.try_into()?,
            Self::Theme => s.theme = number.try_into()?,
            Self::CursorStyle => s.cursor_style = number.try_into()?,
            Self::Opacity => s.opacity_percent = number.try_into()?,
            Self::TabTitleLength => s.tab_title_length = number.try_into()?,
            Self::RecentLimit => s.recent_limit = number.try_into()?,
            Self::IdleDetachedSeconds => s.idle_detached_seconds = number,
            Self::LineHeight => s.line_height_percent = number.try_into()?,
            Self::Padding => s.padding = number.try_into()?,
        }
        s.validate()
    }
    pub fn choices(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::CommandColorScheme => &[
                ("Shell default", "shell"),
                ("Aurora", "aurora"),
                ("Ocean", "ocean"),
                ("Ember", "ember"),
            ],
            Self::Theme => &[("Dark", "0"), ("Light", "1"), ("High contrast", "2")],
            Self::CursorStyle => &[
                ("Follow shell", "0"),
                ("Underline", "1"),
                ("Block", "2"),
                ("Bar", "3"),
            ],
            Self::FontWeight => &[
                ("Thin", "100"),
                ("Extra light", "200"),
                ("Light", "300"),
                ("Regular", "400"),
                ("Medium", "500"),
                ("Semibold", "600"),
                ("Bold", "700"),
                ("Extra bold", "800"),
                ("Black", "900"),
            ],
            _ => &[],
        }
    }
    pub fn display(self, s: &Settings) -> String {
        let value = self.text(s);
        self.choices()
            .iter()
            .find(|(_, key)| *key == value)
            .map(|(label, _)| (*label).into())
            .unwrap_or(value)
    }
    pub fn description(self) -> &'static str {
        match self {
            Self::Theme => "Select the colors used for terminal text and its background.",
            Self::CursorStyle => "Use the shell's cursor or choose a consistent shape.",
            Self::FontFamily => "Enter an installed font name, such as Cascadia Mono or Consolas.",
            Self::FontSize => "Terminal text size in pixels, from 8 to 48.",
            Self::FontWeight => "Choose the thickness of terminal text.",
            Self::CommandColorScheme => {
                "Syntax colors for new PowerShell tabs. Preview each palette in the dropdown."
            }
            Self::DefaultDirectory => {
                "Leave empty to use the starting directory of each shell profile."
            }
            Self::MemoryLines => {
                "Configured scrollback per session. Low-memory mode caps this at 1,000 lines."
            }
            Self::PersistentLines => {
                "Configured saved scrollback per session. Low-memory mode caps this at 2,000 lines."
            }
            Self::SessionMiB => "Storage budget for one session, in mebibytes.",
            Self::GlobalMiB => "Storage budget shared by saved sessions, in mebibytes.",
            Self::CommandEntries => {
                "Configured command limit per session. Low-memory mode caps this at 1,000 entries."
            }
            Self::ArchiveDays => "How long eligible closed archives remain on disk.",
            Self::CheckpointSeconds => "Time between durable output checkpoints.",
            Self::DebounceMs => "Delay before saving changes to workspace metadata.",
            Self::Opacity => "Window opacity as a percentage. Minimum: 30. Maximum: 100.",
            Self::TabTitleLength => "Maximum number of characters shown in a tab title.",
            Self::RecentLimit => {
                "Number of recently closed tabs available for recovery. Zero disables recovery."
            }
            Self::IdleDetachedSeconds => {
                "Clean up exited detached sessions after this delay. Zero disables cleanup."
            }
            Self::LineHeight => "Line spacing as a percentage of the font size.",
            Self::Padding => "Space around terminal content, in pixels.",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Toggle {
    LowMemory,
    SaveLogs,
    Output,
    Commands,
    Archive,
    Unlimited,
    Compression,
    RestoreWorkspace,
    RestoreWindow,
    CursorBlink,
}
