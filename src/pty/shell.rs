use portable_pty::CommandBuilder;

#[derive(Clone, Copy)]
pub enum Shell {
    PowerShell,
    Cmd,
}
pub(super) fn shell_command(shell: Shell) -> CommandBuilder {
    #[cfg(windows)]
    {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let system32 = std::path::PathBuf::from(root).join("System32");
        match shell {
            Shell::PowerShell => {
                let mut command =
                    CommandBuilder::new(system32.join("WindowsPowerShell/v1.0/powershell.exe"));
                command.args(["-NoLogo", "-NoProfile"]);
                // Tests must not write to the user's PSReadLine history. The
                // sandbox also intentionally denies that application-data path.
                #[cfg(test)]
                command.args([
                    "-NoExit",
                    "-Command",
                    "Set-PSReadLineOption -HistorySaveStyle SaveNothing",
                ]);
                command
            }
            Shell::Cmd => {
                let mut command = CommandBuilder::new(system32.join("cmd.exe"));
                command.arg("/D");
                command
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = shell;
        CommandBuilder::new(std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into()))
    }
}
