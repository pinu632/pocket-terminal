# Phase 5: settings and optimization

The Phase 5 implementation is delivered. Automated acceptance, native UI checks,
and reproducible measurements are recorded below. This is not a claim that every
hardware, power-loss or product-wide acceptance scenario has been certified.

## Controls

Open **Settings** from the new-tab dropdown, a tab menu, or **Ctrl+,**. Settings
opens in its own tab with a category sidebar, search across categories (**Ctrl+F**),
and Application / This session scopes. It does not create a shell or enter the saved
session workspace. Switch back to a terminal tab at any time; close Settings with
its close button or **Ctrl+Shift+W**. **Ctrl+Tab** includes the Settings tab.

Checkboxes toggle recording and startup options. Theme, cursor shape, font weight,
and default shell use named dropdown choices. Text and numeric values edit inline:
press Enter or click **OK** to apply, and Escape to cancel. Changes save automatically;
the footer reports saving and completion. Invalid values retain the previous
configuration. Maintenance runs on the host/storage worker and returns results
asynchronously; the window continues handling events. Autosave is deferred while
maintenance is pending; actions that could wait behind it ask the user to retry,
while tab switching and window controls remain available. Escape dismisses its panel,
but an already submitted operation can still commit.

**Appearance → Command color scheme** offers Aurora, Ocean, Ember, and Shell
default in a dropdown. Each preset shows a labeled grid of syntax-color swatches,
and the closed control shows the selected name and a compact palette. The palettes
have dark/high-contrast and light variants. The setting applies to newly opened
integrated PowerShell tabs with PSReadLine 2 or newer, including private tabs.
Commands, options, strings, variables, numbers, types/members, keywords, operators,
comments, and errors have distinct colors. Package names parsed as ordinary text
use the command/default color. Command output and Settings text
keep their own colors. Existing shells retain their input colors. CMD, WSL,
and custom PowerShell launch commands are unchanged. Build both binaries with
`cargo build --bins` before starting an updated host; an already running host
must be closed through the app to load the new shell integration.

| Section | Controls |
|---|---|
| General | Default shell and working directory; restore previous workspace; restore window size/position |
| Session persistence | Tab/window/pinned close preferences; checkpoint and metadata intervals; recently closed count; cleanup delay for exited detached sessions |
| History and storage | Memory and disk history limits; session/global byte budgets; command limit; archive age; closed archives; compression; unlimited history warning; usage and retention cleanup |
| Current session overrides | Memory/disk line limits, session bytes, command count, output/command recording, unlimited history; reset to global defaults |
| Appearance | Terminal dark/light/contrast themes; font family/weight/size; line spacing; padding; shell/underline/block/beam cursor; cursor blinking; window opacity; tab title length; existing per-tab colors |
| Privacy | Output and structured-command recording; private tabs; session/global and individual-command deletion |
| History management | Export session/all history; delete saved output, commands, or both; list/export/delete closed archives |
| Diagnostics | Host/protocol/client/session status; persistence warnings; storage path and byte usage; GPU adapter; export a diagnostic report |

Settings are validated and atomically saved before the effective configuration
changes. Session overrides persist by stable session ID and inherit unspecified
global fields. Resetting overrides restores inheritance. Default-directory changes
apply to new native tabs; explicit CLI profile selection and saved session
locations take precedence. Clearing the default restores the original profile
directory. A missing saved directory follows the existing recorded fallback.

Disabling workspace restoration makes saved sessions discoverable as detached,
restorable records without starting shells unattended. With a surviving host,
the desktop detaches existing tabs and opens a new workspace; their live processes
remain manageable. Restoring the window is independently configurable.

Automatic detached cleanup is disabled by default. When enabled, it moves only
**exited** detached sessions into recently closed recovery after the configured
delay. It never guesses that a live shell or development server is safe to kill.
A recently closed count of zero disables that recovery list. Eligible closed
records then follow archive retention.

## Privacy, deletion and export

Recording switches affect future data. Existing saved history remains until an
explicit deletion or retention cleanup. Output emitted while recording is off is
not copied back from the live screen when recording resumes. A gap marker resets
the recording parser; a full-screen program spanning a gap cannot be reconstructed
exactly. Structured-command recording does not hide commands echoed in output.

Private tabs use the desktop's local backend. They do not enter the host workspace,
session files, journals, snapshots, command tables or recently closed recovery.
They cannot detach and end when their tab or desktop closes. Application privacy
does not disable shell-native history, OS logs or files written by applications.

Deletion requires an explicit confirmation in the UI. Output deletion removes
saved snapshots, fallback snapshots, damaged journals and pending output files,
and resets the storage parser. Live screens and processes remain available; their
old contents are not subsequently copied into storage. Command deletion removes
database rows and generated recall files. The host also clears the corresponding
in-memory application command list. SQLite secure deletion, compaction and WAL
truncation reclaim application database history; this is not forensic secure erase
of an SSD, external backups, prior exports or shell-native history. Operational
workspace metadata remains necessary for active sessions.

Exports contain plain text, styled snapshot JSON and structured command JSON.
They are created under `DATA_DIR/exports/UUID.pending` and renamed to `UUID` only
after a completion manifest is written. Interrupted exports remain visibly pending;
they do not change the source history. Archive deletion refuses active records.
Diagnostic reports include host status, settings, paths, usage and warnings, but
do not query output, command tables or profile environment variables.

## Storage accounting and limits

History accounting includes all logical file bytes in **sessions**, **archives**,
and **SQLite plus its WAL/sidecars**. Storage usage separately shows exports, logs,
settings and other application files. Explicit exports and cache/settings files
are outside the history budget. Allocated filesystem space and compression at the
volume level are not the same as these logical lengths.

Output admission reserves the complete encoded journal record before appending.
Accounting is refreshed after registration, recovery, checkpointing and database
writes; it includes generated recall files and retained recovery files. Cleanup
reclaims disposable WAL bytes before removing eligible archives, old commands or
historical terminal rows. Fallback checkpoints rotate under the same retention
policy. Active workspace records and visible screens are protected. A journal
inside an unfinished escape sequence cannot be checkpointed safely.

If protected data or retained damaged files exhaust a budget, persistence pauses
with a warning instead of silently discarding them or growing output indefinitely.
The live terminal continues. Resolve the cause, increase limits or explicitly
delete history, then restart the host. Metadata commits and atomic replacement
files can require temporary space beyond the configured history limit; a budget
is not an operating-system disk reservation or a cap on every application file.

Unlimited history removes configured saved-line and session-byte limits; global
unlimited also removes the global history budget. It can exhaust disk or RAM.
Transport and decoded-checkpoint safety limits remain: 32 MiB IPC frames,
512 MiB decoded checkpoint bytes, and the checkpoint cell/row safety bounds.
Older disk history is not yet a fully paged, constant-memory database. These are
explicit architectural limits, not an infinite-storage guarantee.

Filesystem scans skip links/reparse points. Maintenance refuses linked session,
archive and export trees before deletion or replacement. All session paths are
constructed from validated UUIDs; clients cannot select an arbitrary export path.

## Startup and upgrading

The protocol is **version 3**. Build both executables from the same revision;
`cargo run` by itself rebuilds only the desktop. A rejected handshake reports the
actual host error and does not launch another host to replace its lease. Finish
existing sessions from their compatible desktop/tray before upgrading that host.
To test a new build while keeping existing work running:

```powershell
cargo build --bins --offline --target-dir target/phase5-validation
.\target\phase5-validation\debug\pocket-terminal.exe --data-dir .\target\phase5-manual
```

## Verification and measurements

The recorded regular suite contains **87 passing tests**: 47 core, 2 protocol,
29 desktop and 9 real-host integration tests. Settings tab checks cover search,
named choices, inline editing, popup text clipping, and small windows at multiple
DPI scales. Partially scrolled rows remain visible; text, shapes, SVG icons and
click targets are clipped at the content viewport rather than hiding whole rows.
Theme regression checks verify matching tab/content backgrounds,
Settings and menu colors, active-tab indicators, and readable text in all three
themes. The native host/UI test also verifies session overrides through the
inline editor without creating another shell. Four native UI/GPU regressions are
run separately, plus the explicit 1/5/10/20-session benchmark. Formatting and
Clippy with warnings denied are checked. See the
[acceptance record](phase5-acceptance.md) for coverage and device limits and the
[measurement report](phase5-performance.md) for measured values and methodology.

Typing and backspace use an 8 ms host polling wait for a short interval after
input; active output uses 16 ms and quiet sessions return to 40 ms. These are
transport wait intervals, not end-to-end latency guarantees. Output requests the
next redraw immediately, preempting a pending cursor-blink timer. Editing Settings
reshapes only changed labels. The native renderer regression verifies that typing
and erasing reshape one label while unchanged labels and moved text reuse buffers.

```powershell
cargo test --workspace --offline --target-dir target/phase5-validation
cargo clippy --workspace --all-targets --offline -- -D warnings
cargo fmt --all -- --check
cargo test -p terminal --bin pocket-terminal --offline --target-dir target/phase5-validation phase5_resource_benchmark -- --ignored --nocapture
```

The external-client ACL test creates and impersonates a restricted Windows token.
Run it under a normal user token; the Codex process sandbox cannot perform that
token operation. The test passed outside the sandbox without administrator host
privileges. Benchmark output is written to `docs/phase5-benchmark.json`.
