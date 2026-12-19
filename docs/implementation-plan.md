# PocketTerminal implementation plan

The [requirements](requirements.md) are the product baseline. Preserve the working
native terminal while implementing the six phases below. A working prototype is
not evidence that workspace recovery or live session persistence is implemented.

## Existing implementation

| Area | Current behavior | Remaining work |
|---|---|---|
| Native window | One `winit` window, saved placement, maximize state and close preferences | Physical-device validation |
| Rendering | Shared GPU device, host snapshot/row projections, tabs and control overlays | Measured performance |
| Terminal engine | Host-owned Alacritty grids, versioned snapshots, journal replay and silent UI projections | Broader full-screen validation |
| Shells | Configurable profiles; PowerShell directory/history and CMD directory integration | Automatic Git Bash/WSL hooks and installed-shell validation |
| Input | Terminal key sequences, selection, copy/paste, bracketed paste | Configurable shortcuts, IME composition and terminal mouse reporting |
| Scrolling | Fractional animated scrollback and row reuse | Device testing and performance measurements |
| Concurrency | Startup, PTY I/O, resize and storage workers; bounded input/output and per-launch routing | Performance measurement |
| Sessions | Independent live host, stable IDs, detach/reattach and disk recovery | Broader shell/child-tree acceptance |
| Persistence | SQLite metadata/history, files, checksums, recovery and basic retention | OS restart validation, historical paging and broader storage controls |

The existing input, scroll, renderer, PTY and terminal modules are reusable.
Existing tests cover key encoding, parsing, scrolling, basic shell execution and
a separately invoked GPU scrolling test. The requirements' eleven acceptance
scenarios have not yet been satisfied; resource targets need measured results.

## Architectural conflicts and decisions

1. **Live ownership.** Phase 4 moves persistent PTYs, engines and storage to the
   independent host. `Running` owns silent projections and UI resources. The local
   backend remains for temporary/private launches and isolated regression tests.
   Explicit close policies distinguish detachment, graceful exit and force.
2. **Shell exit is session-specific.** Phase 2 keeps exited tabs and their screens
   inspectable. Explicit tab closure and window closure are separate operations,
   and pending events for closed tabs or an empty workspace are ignored.
3. **UI-independent engine events.** Phase 2 replaced the engine's
   `EventLoopProxy<AppEvent>` dependency with an event sink. `session` has no
   window or GPU dependencies; the app adapter attaches the stable session ID.
4. **Renderer adapter.** The renderer consumes `Term`, materialized silently from
   host snapshots and sequenced changed rows. The host is authoritative; the UI
   projection never parses live PTY output or emits terminal query replies.
   Input translation reads host-supplied modes; selection and scrolling stay local.
5. **Event traffic.** Shared byte/message permits cover PTY output through storage
   and desktop dispatch. Input, startup input, requests and host events are bounded.
   Engine callbacks are collected on the host thread rather than synchronously
   sent back through its own bounded queue; burst tests cover that deadlock risk.
6. **Native lifecycle operations.** A dedicated worker now owns the PTY master
   and performs resizing and pseudoconsole teardown off the UI thread, while the
   output reader continues draining. Pending resize requests coalesce to the latest
   size. Preserve this separation when moving lifecycle operations into the host.
   A separate startup lock serializes ConPTY creation and shell spawn because
   console Ctrl+C inheritance is process-wide.
7. **Shell metadata support.** PowerShell and CMD now report supported metadata.
   Profiles identify the shell and path namespace. Track directories and commands using validated shell integration,
   not keystrokes, title strings or guessed `cd` commands. Unsupported metadata
   stays unknown. Native Windows and WSL paths require different restoration.
8. **Storage separation.** Use SQLite for metadata and indexes; use buffered
   files for bulk output. Do not create a database row for each character or PTY
   chunk. This supersedes the earlier informal description of SQLite logs.
9. **Restore safety.** Persist a versioned representation based on public engine
   APIs or controlled replay. Record ordering and terminal resizes. Replay must
   not send terminal query replies, clipboard actions or historical commands to a
   new live shell. A fresh process must be visibly distinguished from a reattached
   process; saved PIDs are not process identities.
10. **Recovery and privacy are storage design inputs.** Build private-session
    exclusions, schema versions, checksums, crash recovery and retention hooks
    when storage is introduced. Later phases add controls and broader failure
    testing rather than retrofitting these guarantees.

## Target ownership

Use a modular Cargo workspace, introduced incrementally:

| Component | Responsibility |
|---|---|
| `pocket-terminal` binary | Windows, tabs, panes, selection, settings, input and shared GPU resources |
| `pocket-terminal-host` binary | Shells, PTYs, Alacritty engines, session lifecycle, persistence and IPC server |
| Shared protocol crate | Typed IDs, versioned messages, framing limits and sequence numbers; no GPU dependencies |
| Session core crate | Shell profiles, engine adapter, lifecycle rules, render model and integration events |
| Storage crate | SQLite migrations, metadata, journals, checkpoints, retention and recovery |

The shared protocol and session core are workspace crates. Storage remains a
module in the core crate, shared by the host and local test backend. Do not add a placeholder host or a shell-control pipe
before its lifecycle and access restrictions work.

Tab IDs and session IDs are separate persistent UUIDs. Window closure, explicit
tab closure, shell exit and session detachment are separate operations. Inactive
sessions continue processing output without continuous GPU rendering.

## Phase 1 Core terminal

Implemented: native window and renderer, PowerShell/CMD, input/output, smooth
scrolling, selection highlighting, native text clipboard, bracketed paste, resize,
and Ctrl+C initialization. See the README for gestures, shortcuts and known input
limitations. Automated checks include real-shell editing, cancellation and output
collection, plus an explicitly invoked GPU selection/scrolling regression test.
Physical-device interaction and external clipboard interoperability are not fully
established by those automated checks.

Finish selection and clipboard support using native clipboard access and the
engine's selection APIs where suitable. Add Ctrl+Shift+C and Ctrl+Shift+V, handle
bracketed paste, and distinguish copying a selection from interrupting a command.
Keep the existing PowerShell/CMD, resize and smooth scrolling paths working.

Validate Unicode, wrapped and scrolled selections, clipboard failure, shell
editing, cancellation, resize, fractional wheel input and sustained output. The
current renderer test does not establish subjective smoothness on every device.

Exit condition: a usable single-session terminal with selection, copy/paste and
documented input limitations, with checks passing after each change.

## Phase 2 Multi tab support

Implemented locally: independent session ownership and routing, separate UUID
types with serde round-trip checks, asynchronous shell startup, configurable JSON
profiles, shared GPU resources, a tab bar with overflow navigation, retained
scrollback/selection, shell exit inspection, and inactive-output indicators.
Tab actions include create/switch, drag or keyboard reorder, rename, duplicate,
pin/unpin, color, explicit-directory launch and batch-close with confirmation.
Pinned tabs form a protected group at the left and are excluded from batch-close.

Duplicate starts a fresh shell with its profile and initial directory. The
directory dialog accepts a native or WSL path explicitly; automatic use of the
shell's current directory awaits reliable reporting in Phase 3. Profiles for Git
Bash/WSL require installed shells and have not been integration-tested here.
No workspace is written to disk, and detach, live reattach and closed-tab recovery
remain unavailable until later phases, as explained in the session-details UI.

Validation: concurrent real CMD sessions, local failed launch, early startup
input, serialized identities, tab ordering/pinning, DPI-aware crowded tab controls,
and a separately invoked native GPU/event-loop test for inactive output, shell
variable retention, selection/scroll retention, duplication, menus and confirmed
batch/final closure. Phase 1 shell and scrolling/resize checks continue to pass.

Extract session ownership and UI-independent events first. Introduce typed IDs,
tab and session models, configurable shell profiles and independent session event
routing. Create, switch, reorder and explicitly close tabs without recreating
other shells. Use one GPU device and shared glyph resources across tabs.

Add rename, duplicate, pin, color, new-tab-in-directory and batch-close operations
around those models. Define duplication as a new session with copied profile and
directory, without automatically replaying commands. Mark unavailable live-host
actions clearly until Phase 4 supplies them.

Exit condition: independent sessions survive tab switching, inactive tabs receive
output, exiting a shell leaves its tab inspectable, and tab identities survive
serialization independent of display order. Persistence is completed in Phase 3.

## Phase 3 Disk persistence

Implemented core disk recovery: SQLite migrations/transactions and checkpoint
indexing, persistent open-workspace records, window placement, native PowerShell
and CMD directory reports, supported PowerShell command capture/recall, buffered
sequenced journals, styled compressed checkpoints, checksum/previous-generation
recovery, retention defaults, private-session exclusions and asynchronous save
on close. Stable saved identities are separate from per-launch event generations.

Verification includes a separate native five-tab close/reopen test, explicit
closure, a real PowerShell history/directory test, isolated forced-writer
termination, corrupt checkpoints, incomplete journal tails, failed writes,
alternate screens, split UTF-8/escapes and history retention. Actual Windows
restart/power-loss verification remains manual. See [persistence details](persistence.md)
for supported shell profiles and durability semantics. Automatic Git Bash/WSL
hooks, WSL missing-directory fallback and paging arbitrary older disk history into
the UI remain limitations. Phase 5 adds storage accounting, unlimited/per-session
retention controls, history deletion/export and archive management; see its
current acceptance and measurement records below.

Build on Phase 2's `serde` models and introduce `rusqlite`, migrations, foreign keys and transactions. Use
LocalAppData for the database, settings, per-session files, archives and logs.
Preserve open-tab records separately from process state and explicitly closed tabs.

Implement reliable directory reporting and supported command-history integration.
Validate reporting against shell profiles and path namespaces. Restore a missing
directory through a recorded fallback; do not replace its saved value silently.

Implement buffered, sequenced output journals, versioned checkpoints, checksum
validation, previous-checkpoint fallback and recovery from incomplete journal tails.
Persist the state needed for styled output and resize-aware restoration. Keep
storage work off the UI thread and lazily load bounded historical data.

Implement retention defaults from requirements section 12 as configurable values,
with private-session exclusions at every write boundary. Preserve visible screens
and active-tab metadata during cleanup. Define and document flush, sync and
checkpoint behavior and the actual power-failure loss window before claiming
durability guarantees.

Exit condition: restore workspace order, selection, names, profiles, directories,
supported command history and styled output from durable state. Fresh shells start
with a restoration separator and never rerun historical commands. Test explicit
closure, missing directories, truncation, corrupted checkpoints, failed writes and
forced process termination. OS restart verification remains a separate test.

## Phase 4 Live session persistence

Implementation added: independent normal-user host, shared core/protocol crates,
current-user/local-only named pipes, bounded transport, sequenced snapshot/row
updates, reconnect, lifecycle deduplication, host-owned storage, attach/detach,
graceful/forced termination, close preferences, detached/recently closed menus,
and a host tray indicator. Unit/integration checks, Clippy with warnings denied,
and four separately invoked native UI/GPU regressions pass. Manual Windows,
external-client security and broader child-process acceptance remain; this does
not sign off every product acceptance scenario. See [live session details](live-sessions.md).


Move the session backend and persistence ownership into the independent normal-user
host. Add Tokio where asynchronous IPC benefits the implementation, retaining
blocking ConPTY operations on appropriate worker threads.

Implement the dedicated shared protocol crate with length-prefixed frames,
negotiated versions, bounded sizes, connection recovery and sequenced updates.
Define snapshot-plus-delta recovery and idempotent lifecycle requests so reconnects
neither miss output nor create duplicate sessions. Restrict pipe access to the
current Windows user, reject remote clients and handle duplicate host startup.

Add attach/detach, session-specific graceful termination and separate forced
termination, configurable tab/window close dialogs, recently closed recovery,
detached-session management and the tray indicator. Track process ownership using
live host-owned handles and identity, not stored PIDs. Stop the host when both
live-session and client counts are zero and pending persistence is durable.

Exit condition: UI closure/crash releases GPU resources while explicitly preserved
shells continue. Reopening reattaches without duplicate commands or processes.
Detached sessions are visible and controllable. Host failure restores durable
history into clearly identified fresh sessions.

## Phase 5 Settings and optimization

Implementation delivered: global/per-session retention and privacy settings,
private tabs, confirmed history deletion/export, archive management, compression,
unlimited-history warnings, startup/directory/window preferences, font/theme/cursor/
layout/opacity controls, host/GPU diagnostics and report export. Storage admission
accounts for SQLite/WAL, journals, snapshots, fallback and archive files; protected
recovery data causes a warning/pause rather than silent loss. Batched attachment,
active-first bounded projection batches and fewer full-history copies reduce
startup transport overhead. Actual 1/5/10/20-session measurements and a failure/
privacy acceptance record are included. Physical reboot, visible-device GPU and
constant-memory paging limitations are explicitly recorded, not claimed complete.
See [Phase 5 details](phase5.md), [acceptance](phase5-acceptance.md) and
[measurements](phase5-performance.md).


Expose general, persistence, storage, appearance, privacy and diagnostic settings,
including per-session overrides where appropriate. Add archive cleanup, storage
usage and private-session UI, history deletion and export controls.

Run the requirements' failure and privacy matrices, including disk exhaustion,
database corruption, incompatible formats, host duplication and process isolation.
Measure desktop, host and shell costs separately for 1, 5, 10 and 20 sessions.
Report hardware, build profile, workloads, CPU/RAM/GPU, throughput, startup and
restore latency, idle behavior and storage consumption. Do not invent targets or
equate a passing functional test with a performance benchmark.

Exit condition: the relevant acceptance scenarios in requirements section 23 are
executed with recorded results and remaining limitations.

## Phase 6 Advanced developer features

Add named workspaces, saved layouts, split panes, approved startup profiles,
advanced searches, bookmarks, process/port monitoring, exports, notifications and
an installer as independent features. Persist pane/layout identities without
changing session identity or replaying commands on ordinary restore.

Exit condition: each delivered feature has its own recovery and lifecycle tests;
optional features preserve core terminal reliability.

## Immediate next increment

The Phase 5 implementation and recorded automated/native measurements are ready
for review. Run the remaining physical Windows restart, visible-window/device and
external-account checks from the acceptance record on disposable workspaces.
Address measured large-history memory/reconnect costs and constant-memory paging
as follow-up optimization; do not turn the current debug measurements into a
release performance guarantee. Phase 6 features remain separately scoped.

Keep formatting, Clippy and relevant unit/integration checks green. Run the explicit
GPU test after rendering changes and perform device testing for interaction changes.
Make no persistence or process-survival claims until the matching acceptance tests
have been executed.
