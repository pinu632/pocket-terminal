# Explorer and project workflows

PocketTerminal uses its existing native Winit/WGPU UI, background session host, user-protected named pipes and SQLite/journal persistence for these features. No browser or webview is used.

## Explorer integration

The installer's **Windows integration** task is selected by default and can be unchecked. It adds **Open with Pocket Terminal** and **Open child folders with Pocket Terminal** to folder, folder-background and drive context menus. Each command uses the installed application icon. Entries are per user (`HKCU\Software\Classes`), require no administrator access, and are removed by the uninstaller. Windows 11 may show traditional registry verbs under **Show more options**.

Commands quote both executable and directory paths. The path's `\.` suffix prevents a drive's trailing backslash from consuming its closing quote during Windows argument parsing. The application resolves the path before connecting to the desktop.

A separate activation endpoint reuses the host's current-user-only pipe transport and framed protocol. It claims ownership before connecting to the host. A subsequent launch forwards its request to the existing window, which restores/focuses and opens the requested tab or selection dialog. Each `--data-dir` has its own desktop and session host. `--private` and `--no-persistence` create independent temporary windows.

Build **both** binaries together (`cargo build --bins`, or `cargo build --bins --release`). Protocol version 4 adds directory-checked broadcast requests. Finish or detach work in an older running host before upgrading; incompatible hosts are rejected without overwriting their recovery data. A separate `--data-dir` can be used while older sessions remain running.

## Child directories

`--open-children PATH` discovers immediate child directories on a background worker. `--recursive N` enables bounded discovery to depth N (1–32); `--exclude NAME,NAME` adds excluded directory names. Hidden/system directories, symbolic links and Windows reparse points are skipped. Defaults exclude `.git`, `node_modules`, `target`, `build`, `dist` and `.gradle`.

The selection dialog offers search, project filtering, checkboxes, select/deselect all, selected count, shell profile selection, depth/exclusion editing and optional workspace creation. Nothing is selected initially. Confirmation is disabled with no selection. More than ten selected directories requires a second explicit click after a resource warning. Matching live tabs with the same path and profile are reused. New tabs use directory names. Tab creation is paced between event-loop turns; Escape cancels pending tabs and retains tabs already opened.

Depth/exclusion changes in the dialog use the existing settings persistence. Explorer activations use saved exclusions. Discovery is bounded to 20,000 directories and reports inaccessible folders rather than freezing the interface. Discovery cancellation and stale-result IDs prevent a dismissed scan from reopening its popup.

Project recognition checks regular files: Maven (`pom.xml`, with a bounded content check for Spring Boot), Node.js (`package.json`), Angular (`angular.json`), Rust (`Cargo.toml`), Gradle/Android (`build.gradle` or `build.gradle.kts`), Flutter (`pubspec.yaml`), Go (`go.mod`), Python (`pyproject.toml`), Docker (`Dockerfile`), Compose (`compose.yaml`), and .NET (`*.csproj`, `*.sln`). Multiple detected types are shown together, with compact native project badges.

Tab moves, shell-driven directory reports and tab titles continue to use the existing session architecture. A selected shell must support the supplied directory format; Windows Explorer paths should be used with a compatible profile.

## Named workspaces

Save current tabs from **Workspaces**, or check **Save selection as workspace** when opening children. Workspaces have unique names, favorites, last-opened timestamps, rename, duplicate, delete and switch actions. The selector sorts favorites first, then recently opened workspaces.

Saved layouts retain tab IDs, session IDs, names, order, colors, pins and active tab. Session metadata retains shell profile, working directory and scroll position; the existing host/journal/checkpoint system owns command history and scrollback. Private sessions remain excluded from durable storage. Old layouts without named-workspace fields still deserialize with empty defaults; no database schema replacement is needed.

Switching changes the visible layout and keeps session views/transports alive. It does not send exit or termination commands. Duplicating a workspace creates another saved layout referencing the same sessions. Deleting a saved layout retains its currently running sessions. Closing a tab remains an explicit lifecycle action, so a session shared with another layout may subsequently appear exited there. Closing the window preserves inactive workspace sessions; the existing close policy controls visible sessions.

Optional startup commands are configured per workspace. **Preview startup command** switches to that workspace and opens the broadcast dialog with the command prefilled. Users select targets and confirm execution. Startup commands are never run merely by loading saved metadata or recovering history.

## Broadcast

Broadcast starts with no tabs selected. Each target shows its title and captured working directory. Enter a single command line, choose targets, click **Preview**, review the full wrapped command and checked paths, then click **Confirm & send**. The preview locks target selection and command editing. Escape cancels the dialog.

The application verifies that targets are still visible/running and that their directories match the preview. The persistent host checks the expected directory again immediately before accepting each command. Unrelated, exited or changed targets are skipped. Each selected tab reports accepted/failed/cancelled status. Acceptance means input was sent to the shell; actual command output and completion remain in that terminal. Temporary local sessions report queued input.

**Cancel pending** stops sends that have not started. Commands already sent continue running; interrupt an individual command with Ctrl+C in its tab. Input requests are not retried automatically.

## Dialog controls and verification

Dialogs share native panels, buttons, checkboxes, text wrapping and a scrollable checkbox list. They follow the current theme, use bounded layouts and preserve modal keyboard input. Tab/Shift+Tab move focus, Space/Enter activate focused controls, and Escape dismisses. Text fields support paste and Ctrl+A replacement. On short windows, scroll the dialog body to reach fields and targets; the primary/secondary footer remains visible. Long information/error cards support scrolling and Page Up/Page Down.

Automated checks:

```powershell
cargo fmt --all --check
cargo test --workspace --no-fail-fast
cargo build --bins --release
# Run native GPU/event-loop tests separately, in individual processes:
cargo test --bin pocket-terminal native_project_selection_opens_workspace_and_broadcasts -- --ignored --test-threads=1
cargo test --bin pocket-terminal native_tabs_route_inactive_output_and_preserve_shells -- --ignored --test-threads=1
cargo test --bin pocket-terminal native_disk_workspace_restores_five_tabs_and_respects_explicit_close -- --ignored --test-threads=1
cargo test --bin pocket-terminal native_host_views_release_gpu_and_reattach_the_original_shell -- --ignored --test-threads=1
```

Tests cover directory depth/exclusions/cancellation/project detection, CLI validation, named layouts and legacy metadata, inactive-session database recovery, private filtering, desktop activation forwarding/version rejection, directory-checked host broadcasts, preview gating, small-window layouts and multiple DPI scales. Existing PTY, history recovery and live host tests remain in the workspace suite.

For an installed release, run `cargo build --release --bins`, then compile `installer.iss` with Inno Setup (`ISCC.exe installer.iss`). The installer version must match `[package].version` in `Cargo.toml`. The installer includes the license for bundled Devicon artwork under `licenses/devicon-MIT.txt`. Install in a test Windows account with integration selected, verify both verbs for a folder, its background and a drive (including Unicode/space-containing paths), verify repeated activations reuse one window, and verify uninstall removes all six owned verb keys. Repeat installation with integration unselected. This final shell/installer check requires Inno Setup and an actual installed build; compiling Rust alone does not verify Explorer registration.
