# PocketTerminal — Persistent Native Windows Terminal

## 1. Project objective

Build a modern, lightweight, fully native, GPU-accelerated Windows terminal application called **PocketTerminal** using Rust.

The primary objective is to create a terminal that behaves like modern Windows Notepad, where the user's workspace, tabs and historical content are automatically preserved even after closing the application, restarting Windows or shutting down the computer.

The application should prioritize performance, reliability, low memory consumption, session persistence and developer productivity.

Do not use Electron, WebView2, Chromium, xterm.js or any browser-based rendering technologies.

## 2. Technology stack

Use the existing project implementation and the following technologies wherever applicable:

- Rust — core programming language.
- `winit` — native window management and operating system events.
- `wgpu` — GPU-accelerated rendering.
- `glyphon` — text rendering.
- `alacritty_terminal` — terminal emulation, ANSI escape sequence parsing, character grid, cursor management and scrollback.
- `portable-pty` — shell communication through Windows ConPTY.
- `serde` — serialization and deserialization.
- `rusqlite` — persistent metadata and application state.
- `tokio` — asynchronous operations and IPC where appropriate.
- Windows Named Pipes — communication between desktop UI and background session host.

Reuse the Alacritty terminal engine rather than implementing a custom ANSI/VT parser.

Inspect the existing codebase before making changes. Preserve working functionality and avoid unnecessarily rewriting existing modules.

## 3. Application architecture

Separate the application into two independent executables.

### 3.1 pocket-terminal.exe

The desktop application should be responsible for:

- Native window management.
- GPU rendering.
- Terminal tabs and split panes.
- Keyboard and mouse input.
- Text selection.
- Copy and paste.
- Settings and preferences.
- Workspace layout.
- Communication with the background session host.
- Rendering terminal state received from the host.

The desktop process should release its GPU and UI resources when closed.

### 3.2 pocket-terminal-host.exe

The background session host should be responsible for:

- Creating and managing shell processes.
- Maintaining PTY connections.
- Running Alacritty terminal engine instances.
- Managing terminal grids and scrollback buffers.
- Maintaining session metadata.
- Saving terminal history.
- Tracking working directories.
- Recording command history where shell integration supports it.
- Handling session attachment and detachment.
- Communicating with the desktop application through named pipes.
- Continuing selected terminal sessions after the desktop application closes.

The background host must operate independently of the desktop process.

Do not implement it as a privileged Windows Service unless there is a demonstrated requirement. Initially, run it as a normal background process under the current Windows user.

Automatically terminate the background host when there are no remaining live sessions or connected clients and all pending persistence operations have completed.

## 4. Multiple terminal tabs

Implement a complete multi-tab terminal interface.

Users should be able to:

- Create new terminal tabs.
- Open PowerShell, CMD, Git Bash, WSL and other configured shells.
- Switch between tabs.
- Rename tabs.
- Reorder tabs using drag and drop.
- Duplicate tabs.
- Pin and unpin tabs.
- Assign custom tab colours.
- Open a new tab in the current working directory.
- Close individual tabs.
- Close other tabs.
- Close tabs to the right.
- Restore recently closed tabs when recovery is available.
- Identify tabs with active or completed processes.

Each terminal tab must have a globally unique and persistent identifier.

Do not identify tabs using their position in the tab bar.

Each tab should maintain its own:

- Tab ID.
- Associated session ID.
- Display name.
- Shell profile.
- Current working directory.
- Initial working directory.
- Command history.
- Terminal screen state.
- Scrollback history.
- Cursor state.
- Environment configuration.
- Creation timestamp.
- Last activity timestamp.
- Pin status.
- Persistence preferences.
- Tab ordering.
- Session status.

Switching between tabs must not reset or recreate shell processes.

Inactive tabs must continue receiving terminal output without requiring continuous GPU rendering.

## 5. Automatic tab persistence

All open terminal tabs must be automatically persisted.

The user should not need to manually save a tab or workspace.

When the user closes PocketTerminal, restarts Windows, shuts down the PC or encounters an application crash, all previously open tabs should be recoverable from the latest durable checkpoint.

Restore:

- Number of open tabs.
- Tab ordering.
- Tab names.
- Tab colours.
- Pinned tabs.
- Previously selected tab.
- Shell profiles.
- Working directories.
- Historical terminal output.
- Scrollback history within configured limits.
- Command history.
- Font and appearance preferences.
- Split-pane layouts, when supported.
- Scroll position where possible.

A tab must remain part of the persistent workspace unless the user explicitly closes it.

Closing the main application window must not be interpreted as closing every individual tab.

Tabs explicitly closed by the user must not automatically reappear during normal application startup.

A separate recently closed tabs feature may allow optional recovery.

## 6. Tab closing behaviour

When the user clicks the close button on an individual tab that has a live shell session, display a confirmation dialog.

The dialog should display:

- Tab name.
- Shell type.
- Current working directory.
- Session status.
- Running foreground command, when reliably detectable.
- Child processes, when available.
- Whether the session is pinned.
- Whether terminating the session may interrupt running work.

Provide the following options.

### Option A — Keep session running

- Remove the tab from the visible workspace.
- Detach the UI from the session.
- Keep the shell and associated processes running.
- Continue collecting terminal output.
- Preserve the working directory and command history.
- Move the session to a dedicated detached sessions manager.
- Allow the user to reattach the session later.

A detached session must not automatically reappear as an open tab unless the user explicitly reattaches it.

### Option B — Terminate session

- Attempt graceful termination of the shell session.
- Terminate associated processes according to the configured process termination policy.
- Close the PTY connection.
- Release associated resources.
- Remove the tab from the active workspace.
- Optionally archive historical output according to retention settings.

Provide forced termination as a separate action if graceful termination fails.

Ensure that process termination affects only processes owned by the selected session. Do not terminate unrelated system processes.

### Option C — Cancel

- Keep the tab open.
- Make no changes to the session or its processes.

### Additional dialog preferences

Include a remember-my-preference option and configurable default behaviour for idle sessions, busy sessions and pinned sessions.

Do not silently terminate active work without following the user's configured preference.

## 7. Application window closing behaviour

Closing the main application window must preserve the entire workspace independently of whether live processes are preserved.

Provide three options:

### Keep sessions running in background

- Save workspace metadata.
- Save terminal state.
- Detach the desktop UI.
- Release GPU resources.
- Keep the background host and selected shell sessions running.

### Save workspace and terminate sessions

- Save tabs and terminal history.
- Save working directories.
- Save command history.
- Terminate shell processes.
- Shut down the background host after persistence is completed.
- Recreate fresh shell sessions when the application is reopened.

### Cancel

Keep the application open.

Provide configurable application-wide defaults:

- Always ask.
- Always preserve live sessions.
- Always save workspace and terminate sessions.
- Preserve only pinned sessions.

Regardless of the selected behaviour, open tab metadata and historical content must remain persisted.

## 8. Detached sessions manager

Create a dedicated interface for managing sessions running without an attached terminal tab.

The interface should display:

- Session name.
- Session ID.
- Shell type.
- Current working directory.
- Session creation time.
- Detached time.
- Last activity time.
- Running duration.
- Process status.
- Process ID, where available.
- Approximate resource consumption.
- Historical output size.

Available actions should include:

- Reattach session.
- View latest output.
- Rename session.
- Terminate session.
- Terminate all detached sessions.
- Inspect associated processes.

Display a system tray indicator when live sessions continue running in the background.

Users must always be able to discover and terminate background sessions.

## 9. Working directory persistence

Working directory persistence is a mandatory feature.

For example, if a user opens a terminal at:

`C:\Users\Developer`

And executes:

`cd D:\Projects\PocketTerminal`

The terminal's current working directory should be updated to:

`D:\Projects\PocketTerminal`

If the user shuts down the PC and later opens PocketTerminal, that tab should start in the last known working directory instead of the default home directory.

### Implementation requirements

Implement reliable shell-specific working directory tracking.

Prefer shell integration mechanisms such as:

- OSC 7 current working directory notifications where supported.
- PowerShell prompt integration.
- Bash and Zsh prompt hooks.
- Shell-specific directory change notifications.

Do not rely exclusively on parsing commands beginning with `cd`.

Working directories may also change through:

- `Set-Location`.
- `Push-Location`.
- `Pop-Location`.
- Shell scripts.
- Functions and aliases.
- Interactive shell utilities.
- Drive changes.
- Directory navigation shortcuts.

The application should maintain the most recently reported valid working directory for each session.

Update the persisted working directory whenever a reliable change notification is received.

Handle paths containing:

- Spaces.
- Unicode characters.
- Special characters.
- Different drive letters.
- Network paths.
- WSL/Linux paths.

Treat native Windows paths and WSL paths differently when restoring shell sessions.

### Missing directory handling

If the previously saved directory no longer exists:

1. Attempt to use the nearest existing parent directory when appropriate.
2. Otherwise, use the configured shell default directory.
3. Notify the user that the original directory could not be restored.

Never silently overwrite the stored path with an unrelated directory without recording the fallback.

## 10. Command history persistence

Maintain independent command history for every terminal session.

When shell integration supports it, record:

- Executed command.
- Session ID.
- Working directory at execution time.
- Execution timestamp.
- Completion timestamp.
- Exit code.
- Execution duration.

Exit codes and completion times should remain unknown when they cannot be reliably obtained.

Support:

- Up and down arrow command navigation through shell-native history integration.
- Searchable command history.
- Reverse history search.
- Command history filtering by tab.
- Global command history search.
- Copying previously executed commands.
- Reinserting previous commands into the active command line.
- Clearing individual commands.
- Clearing session history.
- Clearing global history.
- Exporting command history.

Integrate with shell-native mechanisms such as PSReadLine or Bash history where appropriate.

Avoid recording duplicate commands when both native shell history and application-level history are available.

Do not simply treat all keyboard input as command history. Interactive applications, passwords, text editors and hidden input must not be recorded as executed shell commands.

Commands containing credentials, tokens or other sensitive information should be excluded or redacted where reliably identifiable.

Provide an option to disable command history recording.

Historical commands must never be automatically executed after restarting the application.

## 11. Terminal output persistence

Preserve terminal output independently for every session.

The restored content should retain, wherever technically possible:

- Text.
- ANSI colours.
- Background colours.
- Bold formatting.
- Italic formatting.
- Underline formatting.
- Line wrapping.
- Character positions.
- Unicode characters.
- Historical command output.
- Scrollback content.
- Relevant terminal screen state.

Do not implement persistence as plain text alone.

Plain-text logs may be maintained for searching and exporting, but visual terminal restoration requires additional state.

Use a combination of:

- Structured terminal snapshots.
- Incremental output journals.
- Scrollback storage.
- Terminal metadata.
- Versioned persistence formats.

Reuse Alacritty's public APIs where practical.

Do not assume that Alacritty's complete internal terminal state can be directly serialized. Implement a versioned persistence representation or a controlled replay mechanism as required.

Avoid depending unnecessarily on private implementation details of the Alacritty engine.

## 12. Configurable data retention

Users must be able to control how much terminal data is preserved.

Separate in-memory scrollback limits from persistent disk storage limits.

### Suggested default configuration

| Setting | Suggested default |
|---|---|
| In-memory scrollback | 10,000 lines per session |
| Persistent scrollback | 100,000 lines per session |
| Maximum persisted output | 50 MB per session |
| Global history storage limit | 1 GB |
| Command history | 10,000 commands per session |
| Active tab history retention | Until explicitly closed, subject to configured limits |
| Closed session archive retention | 7 days |
| Snapshot checkpoint interval | 30 seconds |
| Metadata autosave debounce | 500 milliseconds |

These are initial configurable defaults, not hardcoded architectural restrictions.

### Retention configuration options

Allow users to configure:

- Maximum in-memory scrollback lines.
- Maximum persisted scrollback lines.
- Maximum storage per session.
- Maximum global storage.
- Maximum command history entries.
- Maximum archive age.
- Unlimited persistent history, with a disk-space warning.
- Whether closed sessions are archived.
- Whether private sessions are persisted.
- Whether terminal output is compressed.

Provide per-session overrides where appropriate.

When configured limits are reached:

- Remove the oldest eligible historical records first.
- Never remove the current visible screen.
- Never terminate an active process merely because its history limit is reached.
- Never remove active tab metadata as part of history cleanup.
- Preserve recent output.
- Clearly indicate when older history has been truncated.

Retention limits should apply predictably even when multiple limits are configured simultaneously.

## 13. Persistence strategy

Use SQLite for structured metadata and filesystem-based storage for potentially large terminal output.

Do not store every terminal character or output event as an individual SQLite row.

Suggested storage structure:

```
PocketTerminal/
├── pocket-terminal.db
├── settings.json
├── sessions/
│   ├── session-uuid-1/
│   │   ├── snapshot.bin
│   │   ├── output.journal
│   │   └── history/
│   └── session-uuid-2/
├── archives/
├── logs/
└── cache/
```

Use the appropriate Windows application data directory, preferably under LocalAppData.

Use buffered writes, append-only journals and periodic checkpoints.

Implement:

- Atomic file replacement.
- SQLite transactions.
- Write-ahead logging where appropriate.
- Schema migrations.
- Versioned snapshots.
- Crash recovery.
- Journal recovery.
- Corrupted snapshot detection.
- Graceful fallback to previous valid checkpoints.

Avoid writing to disk for every character received from a shell.

Persist significant metadata changes promptly and debounce high-frequency updates.

Do not rely exclusively on application shutdown callbacks because crashes, forced termination and power failures may prevent them from executing.

Document the expected durability guarantees and potential loss window following an unexpected power failure.

## 14. Suggested database schema

### Workspaces

- `id`
- `name`
- `active_tab_id`
- `layout_json`
- `created_at`
- `updated_at`
- `last_opened_at`

### Tabs

- `id`
- `workspace_id`
- `session_id`
- `title`
- `custom_title`
- `tab_order`
- `colour`
- `is_pinned`
- `is_open`
- `scroll_position`
- `created_at`
- `updated_at`
- `closed_at`

### Sessions

- `id`
- `shell_profile_id`
- `initial_working_directory`
- `current_working_directory`
- `status`
- `persistence_mode`
- `process_id`
- `host_instance_id`
- `created_at`
- `last_activity_at`
- `detached_at`
- `terminated_at`
- `exit_code`

### Command history

- `id`
- `session_id`
- `command`
- `working_directory`
- `executed_at`
- `completed_at`
- `exit_code`
- `duration_ms`

### Terminal snapshots

- `id`
- `session_id`
- `snapshot_path`
- `format_version`
- `journal_offset`
- `rows`
- `columns`
- `size_bytes`
- `checksum`
- `created_at`

### Shell profiles

- `id`
- `name`
- `executable_path`
- `arguments_json`
- `default_working_directory`
- `environment_json`
- `icon`
- `is_default`
- `created_at`
- `updated_at`

### Retention policies

- `id`
- `session_id`, nullable for global defaults
- `max_memory_lines`
- `max_persistent_lines`
- `max_storage_bytes`
- `max_command_entries`
- `archive_retention_days`
- `persist_output`
- `persist_commands`

Use foreign keys, indexes and appropriate constraints.

Do not persist process IDs as proof that a process is still alive. Windows may reuse process IDs. Validate process identity and host ownership before performing any process operation.

## 15. Session lifecycle management

Implement explicit session states:

- `CREATED`
- `STARTING`
- `RUNNING`
- `DETACHED`
- `TERMINATING`
- `TERMINATED`
- `EXITED`
- `FAILED`
- `RESTORABLE`
- `RESTORING`

Keep tab lifecycle and shell process lifecycle separate.

A tab may remain in the workspace even when its previous shell process has exited.

A detached session may remain running even when no visible tab references it.

A terminated session may have historical output available for restoration.

Avoid conflating these different states.

## 16. Behaviour after PC shutdown or restart

Live processes cannot generally survive a complete operating system shutdown.

Do not attempt to represent a newly created shell as the original live process.

On application startup:

1. Load persisted workspace metadata.
2. Reconstruct all previously open tabs.
3. Restore historical terminal output.
4. Check whether the previous background host is still available.
5. Reattach to existing live sessions when possible.
6. Otherwise, create fresh shell sessions using saved shell profiles.
7. Start each shell in its last known working directory.
8. Restore supported command history.
9. Display a subtle session restoration indicator.
10. Continue accepting user input.

For restored historical output, display a clear separator such as:

`Previous session restored — New shell started`

Do not automatically execute previously running commands.

Do not display old process IDs or old application status as if they were currently active.

Optionally allow users to configure explicitly approved startup commands for specific project workspaces.

## 17. IPC communication

Use Windows Named Pipes for communication between the desktop and background host.

Support bidirectional asynchronous communication.

Define shared protocol structures in a dedicated Rust crate.

Client messages should support:

- Create session.
- Attach session.
- Detach session.
- Terminate session.
- List sessions.
- Send keyboard input.
- Resize terminal.
- Request terminal snapshot.
- Request historical output.
- Update retention policy.
- Update session metadata.
- Request process information.

Host messages should support:

- Session created.
- Session attached.
- Session detached.
- Terminal snapshot.
- Incremental terminal update.
- Working directory changed.
- Command started.
- Command completed.
- Session exited.
- Session status changed.
- History truncated.
- Persistence failure.
- Error notification.

Use length-prefixed message framing.

Implement protocol versioning, bounded message sizes, connection recovery and sequence numbers for terminal updates.

When reconnecting, ensure that terminal updates are neither missed nor applied twice.

Restrict named pipe access to the current Windows user and reject unintended remote connections.

Do not expose an unauthenticated shell-control interface.

## 18. Performance and resource optimization

PocketTerminal should remain lightweight even with multiple active tabs.

Requirements:

- Never perform blocking PTY reads on the UI thread.
- Do not continuously redraw the terminal when there are no visual changes.
- Render only visible terminal rows.
- Use Alacritty's damage tracking capabilities where appropriate.
- Batch terminal updates.
- Maintain bounded output queues.
- Apply backpressure when output producers exceed processing capacity.
- Avoid unnecessary memory allocations and buffer copies.
- Do not create a separate GPU device for each tab.
- Reuse shared glyph caches and rendering resources.
- Do not continuously render inactive tabs.
- Release desktop GPU resources when the UI closes.
- Keep disk operations asynchronous or off the rendering thread.
- Compress older output chunks where beneficial.
- Use lazy loading for historical scrollback.
- Avoid loading the entire history into memory during startup.
- Avoid busy polling in the background host.

Ensure that rendering optimizations do not cause loss of terminal output.

Test performance with multiple concurrent sessions and high-volume output.

## 19. Settings interface

Implement a dedicated settings interface with the following sections:

### General

- Default shell.
- Default working directory.
- Startup behaviour.
- Restore previous workspace.
- Restore previous window size.
- Background session behaviour.

### Session persistence

- Behaviour when closing a tab.
- Behaviour when closing the application.
- Preserve pinned sessions.
- Automatically clean up eligible idle detached sessions.
- Recently closed tab recovery.
- Session snapshot interval.

### History and storage

- In-memory scrollback limit.
- Persistent scrollback limit.
- Per-session storage limit.
- Global storage limit.
- Command history limit.
- Archive retention duration.
- Current disk usage.
- Clear historical output.
- Clear command history.
- Delete archived sessions.

### Appearance

- Themes.
- Font family.
- Font size.
- Font weight.
- Cursor style.
- Cursor blinking.
- Terminal opacity.
- Line spacing.
- Tab appearance.

### Privacy

- Enable or disable output persistence.
- Enable or disable command history.
- Private terminal sessions.
- Delete session data.
- Clear all stored application history.

### Advanced

- Rendering preferences.
- Performance diagnostics.
- Background host status.
- IPC diagnostics.
- Storage location.
- Export diagnostic logs.

## 20. Private terminal sessions

Allow users to create a private terminal session.

For private sessions:

- Do not persist terminal output.
- Do not persist command history.
- Do not persist terminal snapshots.
- Do not persist sensitive session-specific environment data.
- Do not restore the tab after application restart.
- Exclude the session from recently closed history.

Private sessions should terminate when explicitly closed by default.

Clearly indicate that application-level privacy does not automatically disable shell-native history, operating system logging or logs produced by executed applications.

## 21. Developer productivity features

Design the architecture so that the following features can be added incrementally:

- Named project workspaces.
- Multiple saved workspace layouts.
- Split panes.
- Global command search.
- Search across terminal output.
- Command bookmarks.
- Custom keyboard shortcuts.
- One-click project startup.
- Process and port monitoring.
- Session export.
- Terminal output export.
- Favourite commands.
- Shell profile management.
- Command execution duration indicators.
- Command exit status indicators.
- Notifications for completed long-running commands.

Keep these features modular. Do not allow optional productivity features to compromise core terminal reliability.

## 22. Error handling and recovery

Handle the following scenarios gracefully:

- Desktop application crashes.
- Background host crashes.
- Unexpected PC shutdown.
- Power failure.
- Corrupted snapshots.
- Database corruption.
- Insufficient disk space.
- Missing shell executable.
- Deleted working directory.
- Named pipe disconnection.
- Shell process exits unexpectedly.
- Duplicate background host instances.
- Failed GPU initialization.
- Unsupported terminal escape sequences.
- Excessive terminal output.
- Incompatible snapshot format after application updates.

Never silently delete recoverable user data.

If persistence fails, display a warning and retain existing valid backups where possible.

## 23. Testing and acceptance criteria

The implementation must satisfy the following tests:

### Test 1 — Multiple tab persistence

Create five terminal tabs with different shells, names and working directories.

Close and reopen PocketTerminal.

All five tabs must be restored in the original order.

### Test 2 — PC restart persistence

Execute commands in multiple tabs, change working directories and restart Windows.

Verify that tabs, historical output, working directories and command history are restored within configured retention limits.

### Test 3 — Explicit tab closure

Close a tab and choose terminate session.

Restart PocketTerminal.

The explicitly closed tab must not automatically reappear.

### Test 4 — Detached session recovery

Start a long-running development server.

Close its tab and choose keep session running.

Verify that the server continues running and can be reattached through the detached sessions manager.

### Test 5 — Live session reconnection

Start a Spring Boot or Node.js development server.

Close PocketTerminal while preserving live sessions.

Reopen PocketTerminal.

Verify that the original server process remains alive and terminal output continues without starting a duplicate server.

### Test 6 — Working directory restoration

Navigate to another directory using various supported shell commands.

Restart the application and operating system.

Verify that the shell starts in the last reliably reported working directory.

### Test 7 — History retention

Configure a small terminal history limit and generate more output than the configured limit.

Verify that old history is removed, recent output is retained and the active shell remains functional.

### Test 8 — Command history

Execute multiple commands, restart the application and verify that historical commands remain searchable and can be recalled without automatic execution.

### Test 9 — Crash recovery

Forcefully terminate the desktop application.

Reopen it and verify that live sessions remain available when the host survives.

Also test background host failure and recovery from the latest valid durable checkpoint.

### Test 10 — Performance

Test with 1, 5, 10 and 20 terminal sessions.

Measure:

- Desktop RAM usage.
- Background host RAM usage.
- Shell process RAM usage.
- Idle CPU consumption.
- Active CPU consumption.
- GPU usage.
- Startup time.
- Session restoration time.
- High-volume output throughput.
- Disk storage consumption.

Report measured results rather than inventing performance figures.

### Test 11 — Security and privacy

Verify named pipe access restrictions, private session behaviour, history deletion and safe process termination.

## 24. Implementation order

Implement the requirements incrementally:

**Phase 1 — Core terminal**

- Native window.
- GPU renderer.
- Alacritty terminal integration.
- PowerShell and CMD connectivity.
- Keyboard input.
- Terminal output.
- Scrolling.
- Copy and paste.
- Resize handling.

**Phase 2 — Multi-tab support**

- Multiple independent terminal sessions.
- Tab creation and closure.
- Tab switching.
- Tab reordering.
- Persistent tab identifiers.

**Phase 3 — Disk persistence**

- SQLite database.
- Workspace restoration.
- Working directory tracking.
- Command history.
- Terminal snapshots.
- Output journals.
- Retention policies.

**Phase 4 — Live session persistence**

- Independent background host.
- Named pipe communication.
- Session attachment and detachment.
- Detached sessions manager.
- Tab closure confirmation.
- Application closure preferences.

**Phase 5 — Settings and optimization**

- Configurable retention.
- Privacy controls.
- Resource management.
- Crash recovery.
- Performance benchmarking.
- Storage management.

**Phase 6 — Advanced developer features**

- Project workspaces.
- Split panes.
- Startup command profiles.
- Advanced history search.
- Process monitoring.
- Windows installer.

## 25. Coding guidelines

- Maintain a modular Cargo workspace.
- Separate rendering, terminal emulation, process management, persistence and IPC.
- Avoid excessively large source files.
- Use idiomatic Rust.
- Use structured error handling.
- Minimize unnecessary unsafe Rust.
- Document any required unsafe code.
- Avoid unnecessary dependencies.
- Use proper synchronization primitives.
- Avoid holding locks during blocking I/O.
- Implement unit tests and integration tests.
- Document architectural decisions.
- Keep the application functional after every implementation phase.

Before implementation, inspect the existing codebase, identify reusable modules, document any architectural conflicts and create a phased implementation plan.

Implement working functionality rather than placeholder methods, simulated session states or hardcoded UI data.

The fundamental principle of PocketTerminal is:

**The workspace persists independently of the application window, and live processes persist independently of visible terminal tabs, subject to explicit user choices.**

Never lose recoverable user work, never automatically rerun historical commands and never keep resource-consuming background processes alive without providing visibility and control.