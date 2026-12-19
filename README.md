# PocketTerminal

A first native Windows terminal built with Rust, `winit`, `wgpu`, `glyphon`,
`alacritty_terminal`, and `portable-pty` (ConPTY).

The [product requirements](docs/requirements.md) define the target application.
The [implementation plan](docs/implementation-plan.md) maps the existing prototype,
architectural conflicts, and phased acceptance criteria.

## Run

Requires Windows 10 version 1809 or newer, a Rust MSVC toolchain, and the Visual
Studio C++ build tools. The first build downloads and compiles the dependencies.

```powershell
cargo build --bins
cargo run
```

After source updates, build **both** executables again: `cargo run` only builds the
desktop. A host kept alive by background sessions continues using its original
code. Open it from the tray and finish its sessions before upgrading. To try a new
build while keeping that work running, use a separate build and workspace:

```powershell
cargo build --bins --target-dir target/phase5-validation
cargo run --target-dir target/phase5-validation -- --data-dir target/phase5-workspace
```

This opens Windows PowerShell without loading a user profile. To use Command
Prompt instead:

```powershell
cargo run -- --cmd
```

Try `dir`, `cd ..`, `echo hello`, `whoami`, `hostname`, `cls`, or `ping localhost`.
Arrow keys navigate command history and move the cursor; Tab completes commands
through the shell; Ctrl+C interrupts a command. The mouse wheel scrolls terminal
history with animated pixel movement, including fractional touchpad deltas.
Typing returns immediately to the live prompt. `exit` leaves that tab open with
its output and an exited indicator. Closing a live tab or the window asks before
choosing a lifecycle action. Keep sessions running releases the desktop while the
normal-user host retains the original shells. Save and ask shells to exit preserves
workspace history for recovery with fresh shells. Explicitly closed tabs stay closed.

## Tabs and shell profiles

The API Client opens in a docked pane on the right. The terminal and its shell
resize to the remaining width. Drag the vertical divider to adjust both panes;
click either pane to direct keyboard input there. Terminal selection, scrolling,
and tab switching remain available while the API editor stays open. Closing the
API pane restores the full terminal width. Windows narrower than 680 logical
pixels show the API pane at full width so its controls remain usable.

Click **+** for a new tab using the default profile, or **▾** to choose PowerShell,
CMD, Git Bash or WSL. Git Bash and WSL must already be installed.

The shell picker slides down on opening and is a compact rounded list with vector shell icons and names;
the default profile is bold. Hover or use arrows/Home/End to select a profile,
press Enter to open it, and use Esc or click outside to dismiss. Long lists remain
scrollable in short windows.

Each tab has an independent shell, Alacritty engine, scrollback and selection. Switching tabs keeps
shells running, and inactive tabs receive output with an unread indicator.
The tab status symbols mean starting (◌), running shell (●), exited (■), or error (!);
they do not claim to detect whether a foreground command is busy.

The tab bar includes minimize, maximize/restore and close controls in place of the
native title bar. Its height is 40 logical pixels, and the active tab shares the
terminal background color. Restored windows request native rounded corners;
older Windows versions use a rounded window region. Maximized windows stay square.
The native preference follows [Windows' corner policy](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/ui/apply-rounded-corners),
which can suppress rounding in snapped windows and remote/virtual environments.
Drag empty space in the bar to move the window, double-click it
to maximize/restore, and drag the window edges to resize. The window buttons stay
fixed on the right; overflowing tabs scroll in the remaining space using the
wheel, horizontal touchpad gestures or arrow buttons. Closing the window uses the
same session termination confirmation as before.

Right-click a tab, or press Shift+F10, for rename, duplicate, pin/unpin, color,
new-tab-in-directory, reorder and batch-close actions. Drag a tab to reorder it.
Pinned tabs stay at the left and are excluded from close-others/close-right.
Click × or middle-click a tab to close it. Use the bar's arrows or wheel to reach
overflowing tabs. Menus support arrows, wheel, Enter and Esc, including short windows.

| Shortcut | Action |
|---|---|
| Ctrl+Shift+T | New tab |
| Ctrl+Tab / Ctrl+Shift+Tab | Next / previous tab |
| Alt+1…8 / Alt+9 | Tab by position / last tab |
| Ctrl+Shift+W | Close current tab |
| Ctrl+Shift+R | Rename current tab (empty name restores the shell title) |
| Ctrl+Shift+D | Duplicate into a fresh shell |
| Ctrl+Shift+P | Choose a shell profile |
| Ctrl+Shift+Left / Right | Reorder current tab within its pinned group |

Duplication copies the profile and last reported working directory into a new session. It
does not copy shell variables, running programs or replay commands. The directory
action accepts an explicit path. PowerShell and CMD report working directories.
For WSL, enter a Linux path. Native directories are validated before launching;
Git Bash login scripts can override the requested directory.

Custom profiles are loaded from a JSON file:

```powershell
cargo run -- --profiles config/profiles.example.json
cargo run -- --profiles config/profiles.example.json --profile "Custom PowerShell"
```

Edit [the example](config/profiles.example.json) for installed executables and
directories. Profiles contain a unique `name`, `executable`, an `args` array,
optional `environment` map and `directory`. Set `wsl: true` only for `wsl.exe`;
its directory uses `--cd` instead of a Windows process directory. Arguments are
passed individually without shell string interpolation. Files are read at launch;
profile editing has no effect on already running shells. Launch errors stay local
to the affected tab; its menu's session details show the error.

## API testing with curl

Open **Ctrl+Shift+U**, choose **API Client** in the dropdown beside **+**, or use
**API Client** in a tab's right-click menu. Typing `curl` also slides in a compact
API Client suggestion; click it or press **F2** to open the builder.
The API Client slides in from the right. Use the method dropdown and URL row, then
configure **Params**, **Authorization**, **Headers**, **Body**, and **Settings**.
Authorization supports bearer tokens and Basic credentials, with a show/hide action.
Body supports JSON, raw text, files, validated JSON files and multipart uploads;
**Choose file** opens the Windows file picker.

**Params** and **Headers** use compact Key / Value / Notes rows. Start typing in
the empty last row to add an entry, uncheck a row to exclude it, or use its trash
button to delete it. Header names autocomplete; value suggestions follow the
chosen name (for example, Content-Type suggests JSON and other media types).
Use **Up/Down** and **Enter** to choose, or **Escape** to dismiss suggestions.
Custom names and values remain editable. **Bulk Edit** opens the JSON editor;
**Rows** switches back. Repeated keys become JSON arrays. Disabled rows and notes
restore with each request tab. Tables show up to 256 rows; larger maps remain
editable in Bulk Edit.

Use **+** or **Ctrl+T** to add a request tab, **×** or **Ctrl+W** to close one,
and **Ctrl+PageUp/PageDown** or the dropdown beside **+** to switch requests. Up to 16 tabs keep
independent fields, undo history, responses and running requests. The request tabs have
separate surfaces, rounded top corners, thin edges and a contrasting active tab,
with colored method labels and visible close buttons. Dots show draft
(orange), running (blue), successful (green) or failed (red) status. Switching tabs
does not cancel a request. Drafts, active tab, redirects, pane split and shared
variables restore after restarting. They autosave to `api-client.json` in the
application data directory (or `--data-dir`), including entered credentials in
plain text. `--no-persistence` keeps API tabs in memory only. Responses and running
requests are never restored or replayed after a restart.

URL placeholders such as `[base_url]` are colored. Click a placeholder to add or
edit its value in a dropdown, then choose **Save** or press **Enter**. Changes
update the shared Variables JSON; **Escape** or **Cancel** discards the edit.
Values accept text or a JSON scalar (quote numeric text to keep it a string).
Shift-click keeps normal URL text selection available.

The **Variables** section accepts a shared JSON object, for example
`{"base_url":"https://jsonplaceholder.typicode.com","user_id":1}`.
Enter `[base_url]/posts` in the URL. Placeholders also work in authentication,
headers, query parameters, bodies, timeout and file paths. In a JSON body,
`{"userId":[user_id],"title":"example"}` inserts a number; inside a string,
`"Hello [name]"` inserts escaped text. Variables can reference other variables;
missing names and cycles stop sending with an error. Use `[[name]]` for literal
brackets in text or JSON strings. JSON arrays such as `[true]` remain arrays.

Headers, query parameters and multipart text fields accept JSON objects, for example
`{"Accept":"application/json","X-Tag":["one","two"]}`. Arrays repeat a key.
Inputs support mouse placement/drag selection, arrows, Ctrl+arrows, Home/End,
Ctrl+Home/End, Shift selection, Ctrl+A to select all, Ctrl+C/X/V, Ctrl+Z to undo,
and Ctrl+Y or Ctrl+Shift+Z to redo. Tab/Shift+Tab navigates controls; Enter adds
JSON/body line breaks. Large editors and responses draw only visible rows and
cache wrapped text. JSON is parsed before sending.
Use **Format** or **Ctrl+Shift+F** in a JSON editor to indent and format its
contents. This works for JSON bodies, multipart text fields, Variables, and
Params/Headers in Bulk Edit. Formatting supports undo; invalid JSON stays intact
and reports its line and column.

**Send** runs curl in the background and displays response body and headers in the
sheet. JSON responses are formatted automatically. A compact status badge, elapsed
time and downloaded size appear below. Click the internet icon for connection
details: HTTP version, host, local/remote addresses and ports, redirects, proxy use,
certificate subject/issuer and validity dates, timing and transfer statistics.
The panel scrolls with the wheel or arrow/PageUp/PageDown keys; Escape closes it.
Details come from curl's write-out metadata for the same request. Fields curl does
not report (including negotiated TLS/cipher on some builds) show **Unavailable**.
**Stop** cancels a running request. Closing the sheet also cancels it.
Drag the divider above **Response** to adjust its height. Both panes have minimum
heights; resizing is disabled in short windows where both would not fit.
Response content stays in memory. Response display is limited to 2 MiB.
Curl must be installed on PATH. Redirects are optional; timeout defaults to 30 seconds.

For HTML responses, select **Preview** beside Body and Headers to render the captured
page inside the resizable response pane. Windows uses Microsoft Edge WebView2 Runtime.
The preview loads on demand and reuses its browser when switching tabs. Scripts,
forms, popups and downloads are disabled. Images, fonts and CSS can load from the
web; relative URLs use the request URL and followed redirects. Request authentication
and custom headers are not forwarded to these asset requests. Pages that depend on
JavaScript may appear incomplete. Body always keeps the response source available.

**Code** previews the curl command and **Copy** copies Bash syntax for Git Bash or
WSL (adapt local file paths for WSL). Both include entered credentials.
When a shell prompt contains `curl` or `curl.exe`, a nonblocking suggestion offers
the API Client: click it or press **F2**, or keep typing to run curl normally.
Dismiss with Escape or ×. Existing shell input is preserved. Escape, × or a click
outside the sheet closes it.

## Selection and clipboard

Drag with the left mouse button to select text. Double-click selects a word;
triple-click selects a line. Hold Alt while starting a drag for a rectangular
selection. Drag above or below the terminal to extend selection through history,
or use the wheel while holding the selection. Unicode and soft-wrapped text use
Alacritty's selection and text extraction rules.

| Shortcut | Action |
|---|---|
| Ctrl+Shift+C or Ctrl+Insert | Copy selected text |
| Ctrl+C | Copy when text is selected; otherwise interrupt the shell command |
| Ctrl+Shift+V, Ctrl+V or Shift+Insert | Paste clipboard text |
| Esc with a selection | Clear selection without sending Escape to the shell |

Typing or pasting clears the selection and returns to the live prompt. Window
resizing clears the selection. Copying without selected text leaves the clipboard
untouched. Clipboard failures leave the terminal running and display a message in
the window title; try the operation again after the clipboard becomes available.

Paste supports shell-enabled bracketed paste and normalizes line endings. Terminal
control characters in clipboard text are stripped. Without bracketed paste,
multiline paste sends Enter between lines and the shell may execute those lines.
Shell programs cannot automatically read or overwrite the system clipboard via
OSC 52 in this version.

## Settings and privacy

Press **Ctrl+,** or choose **Settings** from the new-tab dropdown or a tab menu.
Settings opens in its own tab with searchable categories, inline editors,
checkboxes, and named dropdown choices. Settings include default
shell/directory and startup behavior, close preferences, global/per-session
retention and privacy controls, themes and font/cursor/layout options, history
export/deletion, archive management, measured storage usage and host diagnostics. Choose **New private tab** to start a tab that
stays local to this window and is excluded from application storage. Private tabs
cannot detach; shell and OS logging remain outside application privacy controls.
See [Phase 5 settings](docs/phase5.md), [acceptance evidence](docs/phase5-acceptance.md),
and [resource measurements](docs/phase5-performance.md) for behavior and limits.

## Current scope

Phases 1–4 provide one window with independent terminal tabs, ANSI colors, cursor movement,
scrollback, selection, native clipboard access, and terminal resizing that follows
the window and its display scale. IME composition and mouse reporting to terminal
applications are not implemented. Full-screen applications can receive keyboard
input, while mouse dragging remains local text selection.

SQLite metadata, checksummed output journals, compressed visual checkpoints,
window placement and supported command history are saved automatically under
`%LOCALAPPDATA%\PocketTerminal` by the background host. Live sessions reattach;
recovery after host failure shows a fresh-shell separator and never automatically
executes saved commands. PowerShell supports saved recall and
directory reporting; CMD supports directory reporting. Other shells need compatible
OSC 7 reports for directory updates. The tab menu includes Detached sessions, Recently closed tabs, and Close
preferences. The host tray icon opens the desktop to manage background work.
See [live sessions](docs/live-sessions.md) for lifecycle and IPC details.

Use `--data-dir PATH` for isolated storage, `--no-persistence` for a temporary
workspace, or `--private` for private tabs without application storage. Profiles
also accept `"private": true`. Use Settings for live changes; manual edits to
`settings.json` load when the host restarts. [The example](config/settings.example.json)
lists supported settings. The tab menu includes captured command history; choosing a command
inserts it without pressing Enter.

See [disk recovery](docs/persistence.md) for formats, shell support, retention,
privacy, durability, verification, and remaining limits. Windows restart and
power-loss testing remain manual; older disk-history paging and advanced history
management remain future work.

## Code

Shell icons use the SVGs in `assets/`: `powershell.svg`, `cmd.svg`, `git.svg`,
`linux.svg` and `terminal.svg`. They are bundled into the executable, rendered by
`resvg` and cached in the shared `glyphon` atlas at the display's physical size.
`terminal.svg` also supplies the native application icon. Rebuild after replacing
an asset; its original SVG artwork and metadata are preserved.

```text
src/
  main.rs                       Desktop entry point (pocket-terminal.exe)
  host_main.rs                  Background host entry point
  remote.rs                     Bounded desktop IPC client and reconnect
  host/                         Named-pipe server, lifecycle requests and tray
  app/
    mod.rs                      Window lifecycle and event routing
    events.rs                   Application event types
    state.rs                    Session views, rendering and event dispatch
    actions.rs                  Tab operations and close confirmation
    live.rs                     Host lifecycle and detached/recent-session menus
    live_tests.rs               Explicit native host UI/GPU regression
    persistence.rs              Recovery events, autosave and asynchronous closing
    input.rs                    Window input routing and tab shortcuts
    tests.rs                    Explicit native multi-tab integration test
  session/
    mod.rs                      UI-independent session backend, IDs and lifecycle
    profile.rs                  Configurable shell profiles and launch validation
    integration.rs              Prompt hooks, directory reports and command metadata
    flow.rs                     Shared output byte/message permits
    tests.rs                    Concurrent shell isolation and launch failures
  workspace/
    mod.rs                      Serializable tab IDs, order, pinning and selection
  persistence/
    mod.rs                      Storage messages and durable workspace models
    database.rs                 SQLite migrations, metadata and command history
    worker.rs                   Background journals, checkpoints, recovery and cleanup
    snapshot.rs                 Versioned visual terminal state
    rows.rs                     Styled text-run checkpoint encoding
    journal.rs                  Sequenced and checksummed output records
    settings.rs                 Retention and persistence defaults
    tests.rs                    Recovery, failure, retention and crash fixtures
  ui/
    mod.rs                      UI module exports
    chrome.rs                   GPU-independent control scenes
    caption.rs                  Embedded window controls, dragging and resize hit testing
    icons.rs                    Shell icon selection and bundled asset mapping
    menu.rs                     Shell picker and tab-action menu layout and navigation
    tabs.rs                     Tab bar, menus, edit and confirmation overlays
    tests.rs                    Crowded tabs, scaling, menu and edit checks
  terminal/
    mod.rs                      Terminal module exports
    engine.rs                   Alacritty engine and incremental parsing
    boundary.rs                 VTE checkpoint-boundary tracking
    size.rs                     Shared terminal dimensions
    palette.rs                  Shared ANSI palette and terminal query colors
  pty/
    mod.rs                      PTY module exports
    process.rs                  Shell process and asynchronous I/O ownership
    shell.rs                    PowerShell and CMD test launch fixtures
    resize.rs                   Coalesced resize queue
    tests/
      process.rs                Shell execution and output tests
      shell.rs                  Editing, resize and Ctrl+C integration tests
  input/
    mod.rs                      Input module exports
    keyboard.rs                 Shortcuts, key encoding and paste encoding
    clipboard.rs                Native text clipboard access
    selection.rs                Selection gestures and hit testing
    scroll.rs                   Smooth scrolling and history anchoring
  rendering/
    mod.rs                      Rendering module exports
    renderer.rs                 GPU rendering and text layout caching
    chrome.rs                   Alpha-blended UI shapes and edge coverage
    icons.rs                    SVG parsing, rasterization and application icon
    palette.rs                  Re-export of the shared terminal palette
    shaders/
      rectangles.wgsl           Cell background and cursor shader
      chrome.wgsl               Antialiased UI geometry shader
    tests.rs                    GPU and layout regression tests
  platform/
    mod.rs                      Conditional platform modules
    windows/
      mod.rs                    Windows adapter modules
      window.rs                 Native dark fallback background
      console.rs                Native console Ctrl+C initialization
      corners.rs                Native window rounding and legacy clipping fallback
```

Each folder exposes its supported types through `mod.rs`. Small unit tests stay
beside their implementation; larger PTY and renderer suites have separate test
files. This remains one Cargo package; the independent host and shared crates
will be introduced in their planned implementation phases.

Shell bytes go into the terminal engine before rendering. Commands execute in
the attached shell, so working directories, environment changes, and command
history behave like a normal interactive shell.

## Checks

```powershell
cargo fmt --check
cargo clippy --offline --all-targets -- -D warnings
cargo test --offline
```

Tests cover selection, Unicode, clipboard error handling, bracketed paste,
fractional scrolling, and incremental parsing. Windows integration tests exercise
real command editing, Ctrl+C recovery, resizing, exit, and 500 output lines from
each shell. They disable PSReadLine history saving to avoid modifying user history.
Additional checks cover concurrent CMD session isolation, early input during
asynchronous startup, local launch errors, UUID serialization, pin/reorder/close
behavior, crowded tabs and edit input.

Run the GPU regression test explicitly on a Windows desktop:

```powershell
cargo test --offline renders_fractional_scrollback -- --ignored
cargo test --offline native_tabs_route_inactive -- --ignored
cargo test --offline native_disk_workspace -- --ignored
```

Run these commands separately: each creates its own native event loop. They
exercise selection highlighting, clearing, partial-row clipping, scrolling
layout reuse, native resizing, maximize/restore, shared tab rendering, inactive
output, retained shell variables and selection, duplication and confirmed closure.
Physical-device smoothness and native clipboard interoperability
still benefit from interactive checks on the user's desktop; automated clipboard
tests use an isolated in-memory backend and do not replace the user's clipboard.

## Explorer, projects, workspaces and broadcast

Use the header's shell/menu dropdown (or a tab's context menu) to open **Workspaces**, **Open child directories**, or **Broadcast command**. See [the feature guide](docs/projects-and-workspaces.md) for behavior, persistence details and release checks.

```powershell
cargo build --bins
.\target\debug\pocket-terminal.exe --directory "C:\Projects\API"
.\target\debug\pocket-terminal.exe --open-children "C:\Projects"
.\target\debug\pocket-terminal.exe --open-children "C:\Projects" --recursive 3 --exclude cache,vendor
```

