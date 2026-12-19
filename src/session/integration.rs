//! Metadata comes from prompt hooks, never from keyboard input or terminal titles.
use super::Profile;
use anyhow::Result;
use base64::{Engine, engine::general_purpose::STANDARD};
use portable_pty::CommandBuilder;
use std::path::{Path, PathBuf};

// PSReadLine applies these colors only while editing input and restores terminal
// attributes before running a command. Do not set Console.ForegroundColor here.
const COMMAND_COLOR_SCRIPT: &str = r#"
 if($env:POCKET_TERMINAL_COMMAND_COLORS -and (Get-Command Set-PSReadLineOption).Parameters.ContainsKey('Colors')) {
  try {
   $palette=ConvertFrom-Json $env:POCKET_TERMINAL_COMMAND_COLORS -ErrorAction Stop
   $inputColors=@{}
   foreach($kind in @('Default','Comment','Keyword','String','Operator','Variable','Command','Parameter','Type','Number','Member','ContinuationPrompt','Emphasis','Error')) {
    $hex=$palette.$kind
    if($hex -isnot [string] -or $hex -cnotmatch '^#[0-9A-Fa-f]{6}$') { throw 'Invalid command color' }
    $r=[Convert]::ToInt32($hex.Substring(1,2),16)
    $g=[Convert]::ToInt32($hex.Substring(3,2),16)
    $b=[Convert]::ToInt32($hex.Substring(5,2),16)
    $inputColors[$kind]=([char]27)+'[38;2;'+$r+';'+$g+';'+$b+'m'
   }
   Set-PSReadLineOption -Colors $inputColors
  } catch {
   # Keep shell defaults if an inherited palette is malformed.
  }
 }
"#;

pub enum Report {
    Directory(String),
    Command(String),
}
pub struct Integration {
    token: String,
    pending: Vec<u8>,
    wsl: bool,
}
impl Integration {
    pub fn new(wsl: bool) -> Self {
        Self {
            token: uuid::Uuid::new_v4().simple().to_string(),
            pending: Vec::new(),
            wsl,
        }
    }
    pub fn command(
        &self,
        profile: &Profile,
        history_file: Option<&Path>,
    ) -> Result<CommandBuilder> {
        let name = Path::new(&profile.executable)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        let mut profile = profile.clone();
        let basic_ps = matches!(name.as_str(), "powershell" | "pwsh")
            && profile
                .args
                .iter()
                .all(|arg| matches!(arg.to_ascii_lowercase().as_str(), "-nologo" | "-noprofile"));
        if basic_ps {
            let history = STANDARD.encode(
                history_file
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            );
            // Values are Base64/hex; no user commands or paths are interpolated as executable code.
            let script = format!(
                r#"
$global:PocketLastHistory = 0
function global:PocketEmit([string]$kind,[string]$value) {{
 $b=[Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($value))
 [Console]::Write(([char]27)+']9001;{token};'+$kind+';'+$b+([char]7))
}}
if (Get-Module -ListAvailable PSReadLine) {{
 Import-Module PSReadLine
 Set-PSReadLineOption -HistorySaveStyle SaveNothing
 {command_color_script}
 $historyPath=[Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{history}'))
 if($historyPath -and [IO.File]::Exists($historyPath)) {{
  $old=ConvertFrom-Json ([IO.File]::ReadAllText($historyPath,[Text.Encoding]::UTF8))
  $global:MaximumHistoryCount=[Math]::Max(10000,@($old).Count)
  foreach($line in $old) {{
   [pscustomobject]@{{CommandLine=[string]$line;ExecutionStatus='Completed';StartExecutionTime=[datetime]::UtcNow;EndExecutionTime=[datetime]::UtcNow}} | Add-History
  }}
  $global:PocketLastHistory=(Get-History -Count 1).Id
 }}
}}
function global:prompt {{
 $last=Get-History -Count 1
 if($last -and $last.Id -gt $global:PocketLastHistory) {{
  PocketEmit 'C' $last.CommandLine
  $global:PocketLastHistory=$last.Id
 }}
 if($executionContext.SessionState.Path.CurrentLocation.Provider.Name -eq 'FileSystem') {{
  PocketEmit 'B' $executionContext.SessionState.Path.CurrentLocation.ProviderPath
 }}
 'PS '+$executionContext.SessionState.Path.CurrentLocation+'> '
}}
"#,
                token = self.token,
                command_color_script = COMMAND_COLOR_SCRIPT,
            );
            let encoded = STANDARD.encode(
                script
                    .encode_utf16()
                    .flat_map(u16::to_le_bytes)
                    .collect::<Vec<_>>(),
            );
            profile
                .args
                .extend(["-NoExit".into(), "-EncodedCommand".into(), encoded]);
        } else if name == "cmd"
            && profile
                .args
                .iter()
                .all(|arg| arg.eq_ignore_ascii_case("/D"))
        {
            profile.environment.insert(
                "PROMPT".into(),
                format!("$E]9001;{};D;$P$E\\$P$G", self.token),
            );
        }
        profile.command()
    }
    /// Hold only OSC strings and a possible ESC prefix. All other bytes pass unchanged.
    pub fn feed(&mut self, bytes: &[u8]) -> (Vec<u8>, Vec<Report>) {
        let mut clean = Vec::with_capacity(bytes.len());
        let mut reports = Vec::new();
        for &byte in bytes {
            if self.pending.is_empty() {
                if byte == 27 {
                    self.pending.push(byte);
                } else {
                    clean.push(byte);
                }
                continue;
            }
            if self.pending.len() == 1 && byte != b']' {
                clean.push(27);
                self.pending.clear();
                if byte == 27 {
                    self.pending.push(byte);
                } else {
                    clean.push(byte);
                }
                continue;
            }
            self.pending.push(byte);
            let end = if byte == 7 {
                Some(1)
            } else if self.pending.ends_with(b"\x1b\\") {
                Some(2)
            } else {
                None
            };
            if let Some(end) = end {
                let payload = &self.pending[2..self.pending.len() - end];
                let text = String::from_utf8_lossy(payload);
                let custom = text.starts_with("9001;");
                if custom {
                    let mut parts = text.splitn(4, ';');
                    parts.next();
                    if parts.next() == Some(self.token.as_str()) {
                        let kind = parts.next().unwrap_or_default();
                        let value = parts.next().unwrap_or_default();
                        let decoded = if kind == "D" {
                            Some(value.to_owned())
                        } else {
                            STANDARD
                                .decode(value)
                                .ok()
                                .and_then(|b| String::from_utf8(b).ok())
                        };
                        if let Some(value) = decoded.filter(|v| {
                            !v.contains(['\0', '\x1b', '\x07', '\r', '\n']) || kind == "C"
                        }) {
                            if matches!(kind, "B" | "D") && valid_directory(&value, self.wsl) {
                                reports.push(Report::Directory(value));
                            } else if kind == "C" && !sensitive(&value) && !value.trim().is_empty()
                            {
                                reports.push(Report::Command(value));
                            }
                        }
                    }
                } else {
                    if let Some(uri) = text.strip_prefix("7;")
                        && let Some(path) = osc_directory(uri, self.wsl)
                    {
                        reports.push(Report::Directory(path));
                    }
                    clean.extend_from_slice(&self.pending);
                }
                self.pending.clear();
            } else if self.pending.len() > 64 * 1024 {
                // Oversized OSC metadata is discarded, never persisted as command history.
                self.pending.clear();
            }
        }
        (clean, reports)
    }
}
fn valid_directory(path: &str, wsl: bool) -> bool {
    !path.is_empty()
        && path.len() < 32_768
        && !path.contains(['\0', '\x1b', '\x07', '\r', '\n'])
        && if wsl {
            path.starts_with('/')
        } else {
            Path::new(path).is_absolute() && Path::new(path).is_dir()
        }
}
fn osc_directory(uri: &str, wsl: bool) -> Option<String> {
    let rest = uri.strip_prefix("file://")?;
    let (host, path) = rest.split_once('/')?;
    let local = std::env::var("COMPUTERNAME").unwrap_or_default();
    if !host.is_empty()
        && !host.eq_ignore_ascii_case("localhost")
        && !host.eq_ignore_ascii_case(&local)
    {
        return None;
    }
    let path = format!("/{path}");
    let mut decoded = Vec::new();
    let mut bytes = path.as_bytes().iter().copied();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let a = char::from(bytes.next()?).to_digit(16)?;
            let b = char::from(bytes.next()?).to_digit(16)?;
            decoded.push((a * 16 + b) as u8);
        } else {
            decoded.push(b);
        }
    }
    let mut path = String::from_utf8(decoded).ok()?;
    if !wsl && path.as_bytes().get(2) == Some(&b':') {
        path.remove(0);
    }
    valid_directory(&path, wsl).then_some(path)
}
fn sensitive(command: &str) -> bool {
    let lower = command.to_ascii_lowercase();
    [
        "password",
        "passwd",
        "secret",
        "token",
        "api_key",
        "apikey",
        "authorization:",
        "private key",
    ]
    .iter()
    .any(|word| lower.contains(word))
}
/// Keep the lost path separately. A later reliable prompt report can replace the current path.
pub fn restore_directory(profile: &mut Profile, saved: Option<&str>) -> Option<String> {
    let requested = saved.or(profile.directory.as_deref())?.to_owned();
    if profile.wsl {
        profile.directory = Some(requested);
        return None;
    }
    let path = PathBuf::from(&requested);
    if path.is_dir() {
        profile.directory = Some(requested);
        return None;
    }
    let parent = path
        .ancestors()
        .skip(1)
        .find(|p| !p.as_os_str().is_empty() && p.is_dir())
        .map(Path::to_path_buf)
        .or_else(|| {
            std::env::var_os("USERPROFILE")
                .map(PathBuf::from)
                .filter(|p| p.is_dir())
        })
        .or_else(|| std::env::current_dir().ok());
    profile.directory = parent.map(|p| p.to_string_lossy().into_owned());
    Some(requested)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fragmented_reports_are_removed_and_untrusted_commands_ignored() {
        let mut integration = Integration::new(true);
        let report = format!(
            "\x1b]9001;{};B;{}\x1b\\",
            integration.token,
            STANDARD.encode("/home/user/a b/é")
        );
        let mut output = Vec::new();
        let mut reports = Vec::new();
        for byte in report.as_bytes() {
            let (clean, found) = integration.feed(&[*byte]);
            output.extend(clean);
            reports.extend(found);
        }
        assert!(output.is_empty());
        assert!(matches!(&reports[0],Report::Directory(path) if path=="/home/user/a b/é"));
        assert!(
            integration
                .feed(b"\x1b]9001;wrong;C;ZWNobyBoaQ==\x07")
                .1
                .is_empty()
        );
        assert_eq!(integration.feed(b"\x1b[31mred").0, b"\x1b[31mred");
        assert!(osc_directory("file://evil/home/user", true).is_none());
        assert_eq!(
            osc_directory("file://localhost/home/a%20b", true).unwrap(),
            "/home/a b"
        );
        assert!(sensitive("$token='value'"));
    }
}
