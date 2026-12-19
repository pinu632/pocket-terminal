use super::chrome::{Icon, Rect, Scene};

#[cfg(test)]
mod project_tests {
    use super::ProjectIcon;

    #[test]
    fn detected_types_choose_specific_frameworks_and_ignore_folder_names() {
        let pick = |types: &[&str]| {
            ProjectIcon::for_types(&types.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>())
        };
        assert_eq!(pick(&["Node.js", "Angular"]), Some(ProjectIcon::Angular));
        assert_eq!(
            pick(&["Java / Maven", "Spring Boot"]),
            Some(ProjectIcon::Spring)
        );
        assert_eq!(pick(&["Python", "Docker"]), Some(ProjectIcon::Python));
        assert_eq!(pick(&["Docker Compose"]), Some(ProjectIcon::Docker));
        assert_eq!(pick(&["Rust"]), Some(ProjectIcon::Rust));
        assert_eq!(pick(&[]), None);
        assert_eq!(pick(&["Go shopping"]), None);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub(crate) enum ProjectIcon {
    Maven = (ShellIcon::ALL.len() + ActionIcon::ALL.len()) as u16,
    Node,
    Angular,
    Rust,
    Gradle,
    Flutter,
    Go,
    Python,
    Docker,
    Spring,
    DotNet,
}

impl ProjectIcon {
    pub const ALL: [Self; 11] = [
        Self::Maven,
        Self::Node,
        Self::Angular,
        Self::Rust,
        Self::Gradle,
        Self::Flutter,
        Self::Go,
        Self::Python,
        Self::Docker,
        Self::Spring,
        Self::DotNet,
    ];

    pub fn for_types(types: &[String]) -> Option<Self> {
        // Prefer the framework when its underlying platform is also detected.
        [
            ("Spring Boot", Self::Spring),
            ("Angular", Self::Angular),
            ("Java / Maven", Self::Maven),
            ("Node.js", Self::Node),
            ("Rust", Self::Rust),
            ("Gradle / Android", Self::Gradle),
            ("Flutter", Self::Flutter),
            ("Go", Self::Go),
            ("Python", Self::Python),
            (".NET", Self::DotNet),
            ("Docker Compose", Self::Docker),
            ("Docker", Self::Docker),
        ]
        .into_iter()
        .find_map(|(label, icon)| types.iter().any(|t| t == label).then_some(icon))
    }

    pub fn svg(self) -> &'static [u8] {
        match self {
            Self::Maven => include_bytes!("../../assets/devicon/maven.svg"),
            Self::Node => include_bytes!("../../assets/devicon/nodejs.svg"),
            Self::Angular => include_bytes!("../../assets/devicon/angular.svg"),
            Self::Rust => include_bytes!("../../assets/devicon/rust.svg"),
            Self::Gradle => include_bytes!("../../assets/devicon/gradle.svg"),
            Self::Flutter => include_bytes!("../../assets/devicon/flutter.svg"),
            Self::Go => include_bytes!("../../assets/devicon/go.svg"),
            Self::Python => include_bytes!("../../assets/devicon/python.svg"),
            Self::Docker => include_bytes!("../../assets/devicon/docker.svg"),
            Self::Spring => include_bytes!("../../assets/devicon/spring.svg"),
            Self::DotNet => include_bytes!("../../assets/devicon/dotnetcore.svg"),
        }
    }

    pub fn uses_mask(id: u16) -> bool {
        // These silhouettes need the theme foreground to stay visible in dark mode.
        id == Self::Rust as u16 || id == Self::Gradle as u16
    }

    pub fn draw_in(self, scene: &mut Scene, bounds: Rect) {
        scene.icons.push(Icon {
            id: self as u16,
            bounds,
            clip: None,
            color: Self::uses_mask(self as u16).then_some(scene.colors.text),
        });
    }
}

#[derive(Clone, Copy)]
#[repr(u16)]
pub(crate) enum ActionIcon {
    Plus = ShellIcon::ALL.len() as u16,
    Pin,
    Pencil,
    Palette,
    Left,
    Right,
    Info,
    Folder,
    Copy,
    History,
    Close,
    CloseTabs,
    ChevronDown,
    Checkmark,
    Gear,
    Sliders,
    Appearance,
    Sessions,
    Database,
    Privacy,
    Diagnostics,
    Search,
    Application,
    Reset,
    Download,
    Trash,
    SettingsFolder,
    TabClose,
    TabLeft,
    TabRight,
    TabDown,
    TabUp,
    TabPlus,
}

impl ActionIcon {
    pub const ALL: [Self; 33] = [
        Self::Plus,
        Self::Pin,
        Self::Pencil,
        Self::Palette,
        Self::Left,
        Self::Right,
        Self::Info,
        Self::Folder,
        Self::Copy,
        Self::History,
        Self::Close,
        Self::CloseTabs,
        Self::ChevronDown,
        Self::Checkmark,
        Self::Gear,
        Self::Sliders,
        Self::Appearance,
        Self::Sessions,
        Self::Database,
        Self::Privacy,
        Self::Diagnostics,
        Self::Search,
        Self::Application,
        Self::Reset,
        Self::Download,
        Self::Trash,
        Self::SettingsFolder,
        Self::TabClose,
        Self::TabLeft,
        Self::TabRight,
        Self::TabDown,
        Self::TabUp,
        Self::TabPlus,
    ];

    pub fn svg(self) -> &'static [u8] {
        match self {
            Self::Plus => include_bytes!("../../assets/plus.svg"),
            Self::Pin => include_bytes!("../../assets/pin.svg"),
            Self::Pencil => include_bytes!("../../assets/pencil.svg"),
            Self::Palette => include_bytes!("../../assets/palette.svg"),
            Self::Left => include_bytes!("../../assets/arrow-left.svg"),
            Self::Right => include_bytes!("../../assets/arrow-right.svg"),
            Self::Info => include_bytes!("../../assets/info.svg"),
            Self::Folder => include_bytes!("../../assets/folder.svg"),
            Self::Copy => include_bytes!("../../assets/copy.svg"),
            Self::History => include_bytes!("../../assets/history.svg"),
            Self::Close => include_bytes!("../../assets/close.svg"),
            Self::CloseTabs => include_bytes!("../../assets/close-tabs.svg"),
            Self::ChevronDown => include_bytes!("../../assets/downward-chevron-svgrepo-com.svg"),
            Self::Checkmark => include_bytes!("../../assets/checkmark-svgrepo-com.svg"),
            Self::Gear => include_bytes!("../../assets/gear-svgrepo-com.svg"),
            Self::Sliders => include_bytes!("../../assets/sliders-svgrepo-com.svg"),
            Self::Appearance => include_bytes!("../../assets/pallete-svgrepo-com.svg"),
            Self::Sessions => include_bytes!("../../assets/terminal-svgrepo-com (1).svg"),
            Self::Database => include_bytes!("../../assets/database-svgrepo-com.svg"),
            Self::Privacy => include_bytes!("../../assets/privacy-svgrepo-com.svg"),
            Self::Diagnostics => include_bytes!("../../assets/pulse-svgrepo-com.svg"),
            Self::Search => include_bytes!("../../assets/magnifying-glass-backup-svgrepo-com.svg"),
            Self::Application => include_bytes!("../../assets/apps-svgrepo-com.svg"),
            Self::Reset => include_bytes!("../../assets/counter-clockwise-clock-svgrepo-com.svg"),
            Self::Download => include_bytes!("../../assets/download-svgrepo-com.svg"),
            Self::Trash => include_bytes!("../../assets/trash-svgrepo-com.svg"),
            Self::SettingsFolder => include_bytes!("../../assets/folder-svgrepo-com.svg"),
            Self::TabClose => include_bytes!("../../assets/tab-controls/close.svg"),
            Self::TabLeft => include_bytes!("../../assets/tab-controls/left.svg"),
            Self::TabRight => include_bytes!("../../assets/tab-controls/right.svg"),
            Self::TabDown => include_bytes!("../../assets/tab-controls/down.svg"),
            Self::TabUp => include_bytes!("../../assets/tab-controls/up.svg"),
            Self::TabPlus => include_bytes!("../../assets/tab-controls/plus.svg"),
        }
    }

    pub fn is_tab_control(id: u16) -> bool {
        (Self::TabClose as u16..=Self::TabPlus as u16).contains(&id)
    }

    pub fn draw_tab_control(self, scene: &mut Scene, cx: f32, cy: f32, scale: f32, color: [u8; 3]) {
        self.draw_in(
            scene,
            Rect {
                x: (cx - 8.0) * scale,
                y: (cy - 8.0) * scale,
                width: 16.0 * scale,
                height: 16.0 * scale,
            },
            color,
        );
    }

    pub fn settings_action(action: &super::tabs::Action) -> Option<Self> {
        use super::tabs::Action;
        use pocket_terminal_protocol::HistoryOperation;
        match action {
            Action::SettingsSection(section) => Some(section.icon()),
            Action::RemoveOverrides => Some(Self::Reset),
            Action::ExportDiagnostics | Action::ManageHistory(_, HistoryOperation::Export, _) => {
                Some(Self::Download)
            }
            Action::DeleteArchive(..) | Action::ManageHistory(..) => Some(Self::Trash),
            Action::HostDiagnostics => Some(Self::Diagnostics),
            Action::ArchiveMenu(_) => Some(Self::History),
            Action::Archives => Some(Self::SettingsFolder),
            Action::StorageUsage => Some(Self::Database),
            Action::CleanupStorage => Some(Self::Trash),
            Action::PrivacyInfo => Some(Self::Info),
            _ => None,
        }
    }

    pub fn draw(self, scene: &mut Scene, x: f32, y: f32, scale: f32) {
        scene.icons.push(Icon {
            id: self as u16,
            clip: None,
            color: None,
            bounds: Rect {
                x,
                y,
                width: 20.0 * scale,
                height: 20.0 * scale,
            },
        });
    }
    pub fn draw_in(self, scene: &mut Scene, bounds: Rect, color: [u8; 3]) {
        scene.icons.push(Icon {
            id: self as u16,
            bounds,
            clip: None,
            color: Some(color),
        });
    }
}

#[derive(Clone, Copy)]
pub(crate) enum MenuIcon {
    Shell(ShellIcon),
    Action(ActionIcon),
    Api(ApiIcon),
}

impl MenuIcon {
    pub fn draw(self, scene: &mut Scene, x: f32, y: f32, scale: f32) {
        match self {
            Self::Shell(icon) => scene.icons.push(Icon {
                id: icon as u16,
                clip: None,
                color: None,
                bounds: Rect {
                    x,
                    y,
                    width: 20.0 * scale,
                    height: 20.0 * scale,
                },
            }),
            Self::Action(icon) => icon.draw(scene, x, y, scale),
            Self::Api(icon) => icon.draw_in(
                scene,
                Rect {
                    x,
                    y,
                    width: 20.0 * scale,
                    height: 20.0 * scale,
                },
                scene.colors.text,
            ),
        }
    }
}

#[derive(Clone, Copy)]
#[repr(u16)]
pub(crate) enum ShellIcon {
    PowerShell,
    Cmd,
    Bash,
    Wsl,
    Terminal,
}

impl ShellIcon {
    pub fn for_executable(executable: &str, wsl: bool) -> Self {
        let executable = executable.to_ascii_lowercase();
        if wsl {
            Self::Wsl
        } else if executable.contains("powershell") || executable.contains("pwsh") {
            Self::PowerShell
        } else if executable.ends_with("cmd.exe") {
            Self::Cmd
        } else if executable.contains("bash") {
            Self::Bash
        } else {
            Self::Terminal
        }
    }

    pub const ALL: [Self; 5] = [
        Self::PowerShell,
        Self::Cmd,
        Self::Bash,
        Self::Wsl,
        Self::Terminal,
    ];

    pub fn svg(self) -> &'static [u8] {
        match self {
            Self::PowerShell => include_bytes!("../../assets/powershell.svg"),
            Self::Cmd => include_bytes!("../../assets/cmd.svg"),
            Self::Bash => include_bytes!("../../assets/git.svg"),
            Self::Wsl => include_bytes!("../../assets/linux.svg"),
            Self::Terminal => include_bytes!("../../assets/terminal.svg"),
        }
    }

    pub fn draw(self, scene: &mut Scene, x: f32, y: f32, scale: f32) {
        scene.icons.push(Icon {
            id: self as u16,
            color: None,
            clip: None,
            bounds: Rect {
                x,
                y: y - scale,
                width: 18.0 * scale,
                height: 18.0 * scale,
            },
        });
    }
}

#[derive(Clone, Copy)]
#[repr(u16)]
pub(crate) enum ApiIcon {
    Send = (ShellIcon::ALL.len() + ActionIcon::ALL.len() + ProjectIcon::ALL.len()) as u16,
    Stop,
    Panel,
    List,
    Key,
    Folder,
    Eye,
    EyeOff,
    Copy,
    Code,
    Success,
    Error,
    Chevron,
    Close,
    Braces,
    Internet,
    Api,
}
impl ApiIcon {
    pub const ALL: [Self; 17] = [
        Self::Send,
        Self::Stop,
        Self::Panel,
        Self::List,
        Self::Key,
        Self::Folder,
        Self::Eye,
        Self::EyeOff,
        Self::Copy,
        Self::Code,
        Self::Success,
        Self::Error,
        Self::Chevron,
        Self::Close,
        Self::Braces,
        Self::Internet,
        Self::Api,
    ];
    pub fn svg(self) -> &'static [u8] {
        match self {
            Self::Send => include_bytes!("../../assets/new_icons/send-svgrepo-com.svg"),
            Self::Stop => include_bytes!("../../assets/new_icons/square-shape-svgrepo-com.svg"),
            Self::Panel => {
                include_bytes!("../../assets/new_icons/open-panel-right-svgrepo-com.svg")
            }
            Self::List => include_bytes!("../../assets/new_icons/list-svgrepo-com.svg"),
            Self::Key => include_bytes!("../../assets/new_icons/key-svgrepo-com.svg"),
            Self::Folder => {
                include_bytes!("../../assets/new_icons/folder-open-svgrepo-com (1).svg")
            }
            Self::Eye => include_bytes!("../../assets/new_icons/eye-open-svgrepo-com.svg"),
            Self::EyeOff => include_bytes!("../../assets/new_icons/eye-invisible-svgrepo-com.svg"),
            Self::Copy => include_bytes!("../../assets/new_icons/copy-svgrepo-com (1).svg"),
            Self::Code => include_bytes!("../../assets/new_icons/code-svgrepo-com.svg"),
            Self::Success => include_bytes!("../../assets/new_icons/circle-check-svgrepo-com.svg"),
            Self::Error => include_bytes!("../../assets/new_icons/circle-alert-svgrepo-com.svg"),
            Self::Chevron => include_bytes!("../../assets/new_icons/chevron-down-svgrepo-com.svg"),
            Self::Close => include_bytes!("../../assets/new_icons/cancel-svgrepo-com (1).svg"),
            Self::Braces => include_bytes!("../../assets/new_icons/braces-svgrepo-com.svg"),
            Self::Internet => include_bytes!("../../assets/internet-svgrepo-com.svg"),
            Self::Api => include_bytes!("../../assets/api-svgrepo-com.svg"),
        }
    }
    pub fn draw_in(self, scene: &mut Scene, bounds: Rect, color: [u8; 3]) {
        scene.icons.push(Icon {
            id: self as u16,
            bounds,
            color: Some(color),
            clip: None,
        });
    }
}
