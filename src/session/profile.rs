use anyhow::{Context, Result, ensure};
use portable_pty::CommandBuilder;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub name: String,
    pub executable: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub environment: BTreeMap<String, String>,
    /// Initial directory only. Never inferred from typed commands or shell titles.
    #[serde(default)]
    pub directory: Option<String>,
    #[serde(default)]
    pub wsl: bool,
    #[serde(default)]
    pub private: bool,
}

impl Profile {
    pub fn command(&self) -> Result<CommandBuilder> {
        ensure!(
            !self.executable.trim().is_empty(),
            "Profile executable is empty"
        );
        let mut command = CommandBuilder::new(&self.executable);
        if let Some(directory) = &self.directory {
            if self.wsl {
                // --cd must precede any --exec/command arguments.
                command.args(["--cd", directory]);
            } else {
                ensure!(
                    Path::new(directory).is_dir(),
                    "Starting directory does not exist: {directory}"
                );
                command.cwd(shell_directory(directory));
            }
        }
        command.args(&self.args);
        for (key, value) in &self.environment {
            command.env(key, value);
        }
        Ok(command)
    }
}

fn shell_directory(directory: &str) -> &str {
    // canonicalize() adds the extended-length prefix on Windows. PowerShell
    // retains it, and batch launchers such as mvn.cmd then make CMD reject the
    // local directory as a UNC path. Keep device and real UNC paths intact.
    #[cfg(windows)]
    if matches!(
        Path::new(directory).components().next(),
        Some(std::path::Component::Prefix(prefix))
            if matches!(prefix.kind(), std::path::Prefix::VerbatimDisk(_))
    ) {
        return &directory[4..];
    }
    directory
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profiles {
    #[serde(skip)]
    pub selected_by_cli: bool,
    pub default: String,
    pub profiles: Vec<Profile>,
}

impl Profiles {
    pub fn load(path: Option<&Path>) -> Result<Self> {
        let profiles = if let Some(path) = path {
            serde_json::from_slice::<Self>(
                &std::fs::read(path)
                    .with_context(|| format!("Reading profiles: {}", path.display()))?,
            )?
        } else {
            Self::default()
        };
        ensure!(
            !profiles.profiles.is_empty(),
            "At least one shell profile is required"
        );
        for (index, profile) in profiles.profiles.iter().enumerate() {
            ensure!(
                !profile.name.trim().is_empty() && !profile.executable.trim().is_empty(),
                "Each profile needs a name and executable"
            );
            ensure!(
                !profiles.profiles[..index]
                    .iter()
                    .any(|other| other.name == profile.name),
                "Duplicate profile name: {}",
                profile.name
            );
        }
        ensure!(
            profiles.profiles.iter().any(|p| p.name == profiles.default),
            "Default shell profile not found: {}",
            profiles.default
        );
        Ok(profiles)
    }

    pub fn selected(&self) -> Profile {
        self.profiles
            .iter()
            .find(|p| p.name == self.default)
            .unwrap()
            .clone()
    }
}

impl Default for Profiles {
    fn default() -> Self {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
        let system32 = Path::new(&root).join("System32");
        let directory = std::env::current_dir()
            .ok()
            .map(|p| p.to_string_lossy().into_owned());
        let make = |name: &str, executable: String, args: &[&str], wsl: bool| Profile {
            name: name.into(),
            executable,
            args: args.iter().map(|s| (*s).into()).collect(),
            directory: if wsl { None } else { directory.clone() },
            wsl,
            environment: BTreeMap::new(),
            private: false,
        };
        let powershell = make(
            "PowerShell",
            system32
                .join("WindowsPowerShell/v1.0/powershell.exe")
                .to_string_lossy()
                .into_owned(),
            &["-NoLogo", "-NoProfile"],
            false,
        );
        let cmd = make(
            "CMD",
            system32.join("cmd.exe").to_string_lossy().into_owned(),
            &["/D"],
            false,
        );
        let git = std::env::var("ProgramFiles").unwrap_or_else(|_| "C:\\Program Files".into());
        let mut bash = make(
            "Git Bash",
            Path::new(&git)
                .join("Git/bin/bash.exe")
                .to_string_lossy()
                .into_owned(),
            &["--login", "-i"],
            false,
        );
        // Git for Windows' login profile otherwise changes to HOME on startup.
        bash.environment.insert("CHERE_INVOKING".into(), "1".into());
        let wsl = make(
            "WSL",
            system32.join("wsl.exe").to_string_lossy().into_owned(),
            &[],
            true,
        );
        Self {
            selected_by_cli: false,
            default: "PowerShell".into(),
            profiles: vec![powershell, cmd, bash, wsl],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    #[test]
    fn shell_directory_preserves_non_drive_paths() {
        for path in [
            r"C:\My Projects",
            r"\\server\share\project",
            r"\\?\UNC\server\share\project",
            r"\\?\Volume{123}\project",
        ] {
            assert_eq!(shell_directory(path), path);
        }
        assert_eq!(shell_directory(r"\\?\C:\My Projects"), r"C:\My Projects");
    }

    #[cfg(windows)]
    #[test]
    fn canonical_directory_supports_powershell_batch_launchers() {
        let directory = std::env::current_dir().unwrap().canonicalize().unwrap();
        let mut profile = Profiles::default().selected();
        profile.directory = Some(directory.to_str().unwrap().to_owned());
        let command = profile.command().unwrap();
        let cwd = command.get_cwd().unwrap();
        let output = std::process::Command::new(&profile.executable)
            .args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "cmd.exe /d /c cd",
            ])
            .current_dir(cwd)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        assert_eq!(
            String::from_utf8(output.stdout).unwrap().trim(),
            shell_directory(directory.to_str().unwrap())
        );
    }

    #[test]
    fn profiles_roundtrip_and_preserve_literal_arguments() {
        let mut profiles = Profiles::default();
        profiles.profiles[0]
            .args
            .push("a path with spaces; $(literal)".into());
        let restored: Profiles =
            serde_json::from_str(&serde_json::to_string(&profiles).unwrap()).unwrap();
        assert_eq!(restored.profiles[0].args, profiles.profiles[0].args);
        let mut invalid = restored.profiles[0].clone();
        invalid.directory = Some("Z:\\pocket-terminal-missing-directory".into());
        assert!(invalid.command().is_err());
        invalid.wsl = true;
        invalid.directory = Some("/home/user/a b".into());
        let command = invalid.command().unwrap();
        assert_eq!(command.get_argv()[1], "--cd");
        assert_eq!(command.get_argv()[2], "/home/user/a b");
    }
}
