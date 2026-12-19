# Disk recovery (Phase 3)

The window owns live shells until Phase 4. Closing the window saves its open
workspace and stops those shells. Reopening creates fresh shells after loading
historical screens; it never resumes an old PID or executes saved commands.
Explicit tab closure removes the tab from the open workspace. Closed data is
retained as an archive for seven days by default; an archive browser comes later.

## Storage and settings

Settings > General includes **Low-memory mode**. It applies immediately to open
and new tabs, limiting UI scrollback to 1,000 lines, worker scrollback to 2,000
lines, and command history to 1,000 entries. It overrides unlimited
history while enabled. Turning it off restores configured limits but cannot
restore trimmed scrollback. These caps reduce terminal history memory; they do
not limit memory used by programs running inside the terminal.

Settings > Sessions and Settings > Privacy include **Save terminal logs**.
Turning it off disables future output and command recording for all sessions,
including sessions with recording overrides. Tab layouts and shell-reported
working directories continue to autosave and restore. Existing saved logs remain
until explicitly deleted from Manage history. Re-enabling the switch restores
the individual output and command recording preferences. The JSON keys are
`low_memory_mode` (default `false`) and `save_logs` (default `true`).

The default location is `%LOCALAPPDATA%\PocketTerminal`. Override it with
`--data-dir PATH`. `--no-persistence` opens a temporary workspace without reading
or modifying the saved one. `--private` also labels every new tab as private.
Individual profiles support `"private": true`; private sessions are excluded
from workspace metadata, environment persistence, journals, checkpoints, command
history, and archives. Shell-native history, OS logs and application logs are
outside this application's privacy boundary.

SQLite stores workspace/tab relationships, profile and directory metadata,
window placement, command records and a checkpoint index. Foreign keys, WAL,
FULL synchronous transactions and schema migrations are enabled. A data-directory
lock prevents two windows from modifying the same journals. A second window, an
invalid settings file or an unreadable database opens a temporary workspace with
a warning; existing data is preserved. Use a separate data directory for another
persistent window.

`settings.json` is created on first use. Edit it while the application is closed;
[settings.example.json](../config/settings.example.json) contains every supported
field. Defaults are 10,000 UI history lines, 100,000 disk history lines, 50 MiB
output per session, 1 GiB global output, 10,000 commands, seven-day archives,
30-second checkpoints and a 500 ms metadata autosave interval. Positive storage
limits have a 1 MiB minimum. The scrollback safety ceiling is one million lines;
checkpoint dimensions and decoded payloads also have validation limits.

Output lives under `sessions/<UUID>/`, with `snapshot.bin`,
`snapshot.previous.bin`, `output.journal`, and optional `history/recall.json`.
Explicitly closed sessions move to `archives/<UUID>/`. `logs/` and `cache/` are
reserved directories; raw input and environment variables are not diagnostic logs.

## Output recovery and durability

One background worker handles disk work. PTY events carry shared byte/message
permits through rendering and storage consumption, so slow storage throttles PTY
readers instead of blocking the UI or silently dropping output. Control messages
have a separate bounded capacity. Overflow or failed writes pause persistence and
show a warning. Existing valid recovery files remain available. A subsequent
window close explicitly offers closing with unsaved changes lost.

Journal records contain a length, sequence number and CRC32. Output is buffered
in 64 KiB writers, flushed and requested to sync once a second while the worker is
making progress. Resizes and fresh-shell boundaries are journaled in order.
An incomplete or corrupt tail is excluded and preserved in a timestamped damaged
journal before recording a clean continuation. Sequence gaps stop recovery rather
than applying updates at the wrong cursor position.

Version 1 visual checkpoints store public Alacritty cells as styled text runs,
including Unicode/combining characters, colors, backgrounds, flags, wrapping,
cursor/template, palette, main/alternate grids, relevant modes and scrolling
region. They are gzip compressed with a payload checksum. VTE tracks incomplete
UTF-8/control suffixes across checkpoint boundaries. Recovery validates the
current checkpoint, then falls back to the previous one. Journal compaction keeps
the suffix needed by the previous checkpoint. Writes sync a temporary file before
renaming it, and a known-corrupt checkpoint never replaces a valid backup.

The initial event-loop setup reads only workspace metadata. Session recovery is
performed sequentially on the worker, prioritizing the selected tab, and sends each UI a bounded recent history
window. The disk worker currently retains up to the configured persistent line
limit in its own Alacritty grids. Older disk history beyond the UI memory limit is
retained, but paging it into the UI and reducing worker memory are future work.
Checkpoints are visual recovery, not a serialized live terminal process: private
engine details such as arbitrary custom tab stops and all charset/keyboard stacks
are not captured. Fresh shells reset input/parser modes and show
`Previous session restored - New shell started`. A stopped full-screen program's
visible screen is retained alongside main-screen history, without restarting it.

Metadata changes are sampled at the configured interval; creation, explicit
closure and window closure enqueue an immediate save. A confirmed window close
waits asynchronously for the worker to save metadata and sync output/checkpoints
before dropping the UI and shells. Its cutoff is output already processed by the
UI when closing was confirmed; output emitted while shells stop is not guaranteed.

Under normal load the requested sync interval is one second for output and the
metadata interval is 500 ms. A forced termination can lose data still in PTY/UI/
storage queues or the writer buffer. These intervals are **not a guaranteed
power-failure bound**: storage stalls, pending checkpoints, OS caches and hardware
flush behavior can increase the loss window. A directory-entry durability
guarantee across sudden power loss is not claimed. Recovery tests forcefully kill
an isolated writer process after its sync interval; an actual Windows restart
and physical power interruption remain manual tests.

## Directory and command reporting

Basic PowerShell/`pwsh` profiles using only `-NoLogo` and/or `-NoProfile` receive a
prompt hook. It reports the filesystem provider path after every prompt and the
most recently completed shell-history command, using a per-launch token. CMD
profiles with only `/D` receive a directory-reporting prompt. Prompt titles and
typed keystrokes are never interpreted as directory changes or executed commands.
OSC 7 `file://` reports are also supported with percent-decoding and local-host
validation. Native Windows and WSL paths use different validation rules.

Customized launch scripts, Git Bash and WSL do not receive an automatic hook yet;
their configured directory remains the fallback unless they emit supported OSC 7
reports. CMD command capture is unsupported. WSL directories use `wsl --cd` and
are not tested as Windows filesystem paths; missing Linux directories currently
surface as shell startup failures rather than Windows parent-directory fallback.
Native missing directories use the nearest existing parent, then the user home or
application directory. The missing path remains recorded separately and a
restoration message identifies the fallback.

PowerShell recall is restored as history data through `Add-History`; PSReadLine
initializes its own history from that data with file saving disabled. This works
with the installed PSReadLine 2.0 as well as avoiding an oversized Windows command
line. See [PSReadLine initialization](https://github.com/PowerShell/PSReadLine/blob/v2.0.0/PSReadLine/ReadLine.cs)
and [history save behavior](https://learn.microsoft.com/en-us/powershell/module/psreadline/set-psreadlineoption).
Up/Down and Ctrl+R use shell-native recall/search. The tab menu also lists captured
commands; selection inserts a sanitized single line without submitting Enter.
Imported commands are not reported again as new commands. The database records
observation time; execution/completion timestamps, exit codes and durations stay
NULL because the prompt hook cannot reliably provide them.

Obvious credential-related command patterns are excluded from structured history.
This is a heuristic, not secret detection; terminal output may itself contain
sensitive data. Disable `persist_commands`, `persist_output`, or use a private
profile as appropriate. [Phase 5](phase5.md) adds history deletion/export;
global search remains a separate productivity feature.

## Retention and verification

The worker caps persisted lines and compacts large journals/checkpoints, removing
oldest screen history first and flagging truncation in recovered output. Current
visible rows and open-tab metadata survive cleanup. Closed archives expire first;
the global output budget can reclaim closed archives earlier and then trim active
history in creation order, oldest rows first. Phase 5 now counts SQLite/WAL,
commands, fallback files and quarantined damaged data as well as output. It adds
session overrides, unlimited-history warnings and disk-management controls.
Recording pauses if protected recovery data cannot fit; metadata and atomic
replacement files can still require additional temporary space. Explicit exports
are outside the history budget. See [Phase 5](phase5.md) for the current accounting,
privacy and safety bounds. Fully paged historical scrollback remains a limitation.

Automated checks cover transactions, private exclusions, explicit closure, native
missing-directory fallback, styled/Unicode output, wrapping, alternate screens,
partial UTF-8/escape sequences, checksum fallback, incomplete tails, failed writes,
history/line retention, concurrent writer rejection and forced writer termination.
The separate native test closes and reopens five real CMD tabs, checks their
metadata/output, then confirms an explicitly closed tab stays closed. PowerShell
testing verifies a large history is recalled only on user input and filesystem
directory reports handle spaces and Unicode. All storage fixtures live in `target/`.

```powershell
cargo test
cargo test native_disk_workspace -- --ignored --nocapture
cargo test native_tabs_route_inactive -- --ignored --nocapture
cargo test renders_fractional_scrollback -- --ignored
```

Run native event-loop tests individually. For manual restart testing, use an
isolated `--data-dir`, create tabs with distinct names and directories, generate
colored output, close/reopen, explicitly close one tab, and restart Windows.
Confirm order, selection, geometry, fresh-shell separator, directory fallback and
history recall without automatic execution. Live shell survival remains Phase 4.
