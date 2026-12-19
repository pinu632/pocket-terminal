#define AppName "PocketTerminal"
; Keep this version aligned with [package].version in Cargo.toml.
#define AppVersion "0.1.0"
#define AppPublisher "Pinu Adarsh"
#define AppExeName "pocket-terminal.exe"
#define HostExeName "pocket-terminal-host.exe"

[Setup]
AppId=PocketTerminal
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher={#AppPublisher}

DefaultDirName={localappdata}\Programs\PocketTerminal
DefaultGroupName={#AppName}

PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible

OutputDir=dist
OutputBaseFilename=PocketTerminal-Setup-x64

SetupIconFile=assets\icon.ico
UninstallDisplayIcon={app}\assets\icon.ico

Compression=lzma2
SolidCompression=yes
WizardStyle=modern

CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "explorer"; Description: "Add Open with Pocket Terminal to Explorer context menus"; GroupDescription: "Windows integration:"
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Additional shortcuts:"

[Files]
; Main terminal executable
Source: "target\release\{#AppExeName}"; DestDir: "{app}"; Flags: ignoreversion

; Background session host
Source: "target\release\{#HostExeName}"; DestDir: "{app}"; Flags: ignoreversion

; Application icon
Source: "assets\icon.ico"; DestDir: "{app}\assets"; Flags: ignoreversion

; License for Devicon artwork embedded in the terminal executable.
Source: "assets\devicon\LICENSE"; DestDir: "{app}\licenses"; DestName: "devicon-MIT.txt"; Flags: ignoreversion

[Icons]
; Start menu shortcut
Name: "{group}\{#AppName}"; Filename: "{app}\{#AppExeName}"; IconFilename: "{app}\assets\icon.ico"; WorkingDir: "{app}"

; Desktop shortcut
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExeName}"; IconFilename: "{app}\assets\icon.ico"; Tasks: desktopicon; WorkingDir: "{app}"

; Uninstall shortcut
Name: "{group}\Uninstall {#AppName}"; Filename: "{uninstallexe}"

[Run]
Filename: "{app}\{#AppExeName}"; Description: "Launch PocketTerminal"; Flags: nowait postinstall skipifsilent
[Registry]
; Per-user integration; Inno Setup removes each owned verb on uninstall.
Root: HKCU; Subkey: "Software\Classes\Directory\shell\PocketTerminal"; ValueType: string; ValueName: ""; ValueData: "Open with Pocket Terminal"; Tasks: explorer; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Directory\shell\PocketTerminal"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\assets\icon.ico"; Tasks: explorer
Root: HKCU; Subkey: "Software\Classes\Directory\shell\PocketTerminal\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExeName}"" --directory ""%1\."""; Tasks: explorer
Root: HKCU; Subkey: "Software\Classes\Directory\shell\PocketTerminalChildren"; ValueType: string; ValueName: ""; ValueData: "Open child folders with Pocket Terminal"; Tasks: explorer; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Directory\shell\PocketTerminalChildren"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\assets\icon.ico"; Tasks: explorer
Root: HKCU; Subkey: "Software\Classes\Directory\shell\PocketTerminalChildren\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExeName}"" --open-children ""%1\."""; Tasks: explorer
Root: HKCU; Subkey: "Software\Classes\Directory\Background\shell\PocketTerminal"; ValueType: string; ValueName: ""; ValueData: "Open with Pocket Terminal"; Tasks: explorer; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Directory\Background\shell\PocketTerminal"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\assets\icon.ico"; Tasks: explorer
Root: HKCU; Subkey: "Software\Classes\Directory\Background\shell\PocketTerminal\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExeName}"" --directory ""%V\."""; Tasks: explorer
Root: HKCU; Subkey: "Software\Classes\Directory\Background\shell\PocketTerminalChildren"; ValueType: string; ValueName: ""; ValueData: "Open child folders with Pocket Terminal"; Tasks: explorer; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Directory\Background\shell\PocketTerminalChildren"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\assets\icon.ico"; Tasks: explorer
Root: HKCU; Subkey: "Software\Classes\Directory\Background\shell\PocketTerminalChildren\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExeName}"" --open-children ""%V\."""; Tasks: explorer
Root: HKCU; Subkey: "Software\Classes\Drive\shell\PocketTerminal"; ValueType: string; ValueName: ""; ValueData: "Open with Pocket Terminal"; Tasks: explorer; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Drive\shell\PocketTerminal"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\assets\icon.ico"; Tasks: explorer
Root: HKCU; Subkey: "Software\Classes\Drive\shell\PocketTerminal\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExeName}"" --directory ""%1\."""; Tasks: explorer
Root: HKCU; Subkey: "Software\Classes\Drive\shell\PocketTerminalChildren"; ValueType: string; ValueName: ""; ValueData: "Open child folders with Pocket Terminal"; Tasks: explorer; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Drive\shell\PocketTerminalChildren"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\assets\icon.ico"; Tasks: explorer
Root: HKCU; Subkey: "Software\Classes\Drive\shell\PocketTerminalChildren\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExeName}"" --open-children ""%1\."""; Tasks: explorer

; Remove owned verbs when integration is deselected during an upgrade.
Root: HKCU; Subkey: "Software\Classes\Directory\shell\PocketTerminal"; Tasks: not explorer; Flags: deletekey
Root: HKCU; Subkey: "Software\Classes\Directory\shell\PocketTerminalChildren"; Tasks: not explorer; Flags: deletekey
Root: HKCU; Subkey: "Software\Classes\Directory\Background\shell\PocketTerminal"; Tasks: not explorer; Flags: deletekey
Root: HKCU; Subkey: "Software\Classes\Directory\Background\shell\PocketTerminalChildren"; Tasks: not explorer; Flags: deletekey
Root: HKCU; Subkey: "Software\Classes\Drive\shell\PocketTerminal"; Tasks: not explorer; Flags: deletekey
Root: HKCU; Subkey: "Software\Classes\Drive\shell\PocketTerminalChildren"; Tasks: not explorer; Flags: deletekey
