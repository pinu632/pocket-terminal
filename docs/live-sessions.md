# Live sessions

Build both executables with `cargo build --bins`, then run `cargo run`. Keep
`pocket-terminal.exe` and `pocket-terminal-host.exe` together when distributing a build.
The host starts as the current user, without a service or elevated privileges.
`--data-dir PATH` isolates both the host and its storage. One editing desktop is
allowed per data directory. `--private` and `--no-persistence` use the original
local backend and do not preserve processes after desktop closure.

## Ownership and transport

The Cargo workspace contains the desktop/host binaries, `pocket-terminal-core`
(PTYs, engines, shell integration, storage), and `pocket-terminal-protocol`.
The core has no window or GPU dependencies. Existing source modules remain in
`src` and are compiled by the core crate, avoiding duplicated implementations.

Only the host owns live PTYs and terminal engines for persistent sessions. Its
storage worker owns SQLite, journals and checkpoints. The desktop materializes
host snapshots as a silent rendering/selection projection; it never parses live
PTY output or generates query replies from that projection. Terminal modes and
cursor style travel with the screen. The renderer and GPU remain desktop-owned.

The local Windows byte pipe has a protected DACL granting access only to the
current user SID, rejects remote clients, and disallows token impersonation by
the server. A held data-directory lock and first-instance pipe creation prevent
duplicate hosts. Process operations use host-owned child handles, never saved PIDs.

The protocol negotiates a version before accepting operations. Frames have a
32 MiB limit and input requests a 64 KiB limit. Host events, PTY output, startup
input, desktop requests and PTY input are bounded. Screen updates carry sequence
numbers: a client receives a full snapshot first, then changed rows against an
exact base. A missing base or reconnect causes a full snapshot. Lifecycle request
UUIDs have a bounded deduplication cache, and session creation also deduplicates
by stable session ID. Keyboard input is never replayed after a transport failure.
Blocking pipe and ConPTY calls run on dedicated workers; this implementation uses
blocking workers rather than introducing an asynchronous runtime.

## Lifecycle controls

Closing a live tab offers keep running, ask the shell to exit, force terminate,
and cancel. Keep running removes the tab and puts its session in Detached
sessions. Reattaching preserves the tab/session identities and original shell.
Detaching the final tab saves the empty workspace and closes the desktop.

Window closure offers keep running or save and ask shells to exit. Preferences
include always ask, preserve all, ask all to exit, or preserve pinned sessions.
Tab preferences also preserve a separate policy for pinned tabs. The confirmation
menu can remember a choice. These preferences live in host-owned `settings.json`.
Shell status does not imply reliable foreground-command or idle/busy detection.

Graceful termination sends an interrupt and an exit request to the selected PTY.
It is best effort and never silently escalates to force. If work does not stop,
its Terminating entry remains reachable through Detached sessions for explicit
force termination. Forced termination drops only the selected host-owned PTY.

The manager shows session identity, shell/profile, directory, status, owned PID
when available, age, detached time, last activity and observed output bytes.
Resource consumption is explicitly not sampled. The host tray icon opens or
activates the desktop. Recently closed tabs retain up to 32 recoverable records;
private sessions are excluded. Explicitly closed tabs never reopen automatically.

Desktop disconnection or crash leaves host-owned work alive. On host failure,
open workspace tabs recover into clearly marked fresh shells using the existing
durable recovery format. Detached and recently closed records remain available,
but are not restarted unattended. Attaching those records after host restart
explicitly starts a fresh shell with restored history. Historical commands are
never automatically executed.

The host stops when no live sessions and no connected desktops remain. The
five-second startup grace only applies before its first desktop connects;
closing the last window after terminating all sessions starts shutdown immediately.
An open desktop keeps the host available for new tabs, and detached live sessions
keep it running after the desktop closes. Shutdown attempts metadata and history
saves. A storage failure returns a failing process status and retains existing
recovery files without leaving an empty host running. A failed flush still
prevents an ordinary successful Close acknowledgement while a desktop is attached.

## Validation and remaining limits

`cargo test --workspace` includes real CMD host-process tests for reconnect,
background output, stable shell variables, duplicate creation, session isolation,
host failure, fresh-shell recovery, the actual pipe DACL, version rejection,
duplicate host startup, close preferences, graceful exit, recently closed recovery,
idle shutdown, and terminal-event bursts. These checks pass, as does Clippy with
warnings denied. All four explicit native checks pass: host desktop closure and
reattachment, inactive-tab routing, five-tab disk recovery, and GPU scrolling.
The native host test also verifies that the window/GPU surface releases its
window reference, shell variables survive reopening, and UI detach/reattach works.

Run native checks separately, for example:

```powershell
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p terminal --bin pocket-terminal native_host_views_release_gpu_and_reattach_the_original_shell -- --ignored
cargo test -p terminal --bin pocket-terminal native_tabs_route_inactive_output_and_preserve_shells -- --ignored
cargo test -p terminal --bin pocket-terminal native_disk_workspace_restores_five_tabs_and_respects_explicit_close -- --ignored
cargo test -p terminal --bin pocket-terminal renders_fractional_scrollback_and_reuses_moved_rows -- --ignored
```

Windows restart/power loss, different-user and remote-machine access attempts,
physical-device interaction, foreground child-tree behavior across all supported
shells, and resource/performance targets still need external/manual validation.
[Phase 5](phase5.md) adds storage/privacy controls and records actual performance
measurements and restricted-token ACL checks. Historical
paging and automatic Git Bash/WSL hooks retain the limitations documented for
Phase 3. The manager reports observed byte counts rather than disk-usage metrics.
