# Phase 5 acceptance record

Recorded on 2026-12-11, Windows, Rust MSVC. All processes, exports and destructive
fixtures used isolated test workspaces. Existing user workspaces were not cleared
or their processes terminated. Build target: `target/phase5-validation`.

## Automated failure and privacy matrix

| Scenario | Evidence / result |
|---|---|
| Invalid settings and failed settings replacement | Previous effective settings and recording retained; blocked `settings.pending` fixture passes |
| Per-session overrides | Independent host-side and worker-side recording exclusions; settings survive restart |
| Recording off, restart, recording on | Prior history retained; excluded interval absent; resume marker present |
| Private tab | Native UI creates/closes local private tab; host list/workspace/files exclude its identity and output |
| Output/command deletion and export | Plain/styled/structured export checked; individual/global commands deleted; later output and restart do not reintroduce deleted output |
| Closed archives | Listing/deletion checked; deletion of an active session rejected |
| Diagnostics export | Real-host report contains status and excludes an output sentinel |
| Storage exhaustion | Injected `StorageFull` during a partial journal write restores only the valid prefix; previous output retained |
| Quota exhaustion | Unsafe escape stream is stopped before exceeding the admitted byte budget; checkpoint retained |
| Global accounting | SQLite/WAL and command data counted; old commands trimmed while active metadata and newest commands survive |
| Corrupt database | Startup rejects and retains the original bytes |
| Newer database/checkpoint formats | Explicit error; original recovery files not overwritten |
| Corrupt snapshots and journal tails | Valid fallback/prefix restored with warning; damaged data retained |
| Interrupted checkpoint/export | Pending artifacts do not replace valid checkpoints or appear as completed exports |
| Missing executable/directory | Failure remains inspectable; directory fallback records the original location; deleted default directory does not prevent settings loading |
| Duplicate host / wrong protocol / missing handshake | Rejected; listener stays available; desktop error retains rejection details |
| External-client isolation | Actual pipe DACL allows only current user; impersonated token with user SID disabled cannot open pipe |
| Live process ownership | Detach/reconnect preserves original process; termination targets host-owned session IDs |
| Automatic cleanup | Only exited detached sessions move to recent recovery; live detached PID stays running |
| Workspace restoration disabled | Saved records stay dormant and discoverable; no old shell starts unattended |
| Host crash and disconnection | Durable recovery into a clearly fresh shell; no replay of historical commands |
| Excessive output and event/query bursts | Bounded queues, storage admission and host event-loop regression pass |

Token isolation follows Windows restricted-token access checks; it is not a claim
that a second real Windows account or a remote machine was exercised. See
[Microsoft's restricted-token documentation](https://learn.microsoft.com/en-us/windows/win32/secauthz/restricted-tokens).

## Native acceptance

Run each test in a separate process (winit owns one event loop per process):

```powershell
cargo test -p terminal --bin pocket-terminal --offline --target-dir target/phase5-validation native_host_views_release_gpu_and_reattach_the_original_shell -- --ignored --nocapture
cargo test -p terminal --bin pocket-terminal --offline --target-dir target/phase5-validation native_disk_workspace_restores_five_tabs_and_respects_explicit_close -- --ignored --nocapture
cargo test -p terminal --bin pocket-terminal --offline --target-dir target/phase5-validation native_tabs_route_inactive_output_and_preserve_shells -- --ignored --nocapture
cargo test -p terminal --bin pocket-terminal --offline --target-dir target/phase5-validation renders_fractional_scrollback_and_reuses_moved_rows -- --ignored --nocapture
```

The first test additionally edits per-session memory limits, changes font family,
weight, line spacing, theme, cursor blinking/style, opacity, tab title length,
default directory and window restoration; renders; exports history; verifies that
new/close actions and autosave do not block behind pending maintenance; checks deletion
confirmation; deletes stored output; and verifies the live shell still accepts
commands. It also releases/recreates the desktop GPU surface and preserves the
original host session. The other tests cover five-tab disk restoration, explicit
closure, inactive output routing and fractional scroll/render cache reuse.

## Product acceptance mapping

| Requirements section 23 | Recorded coverage |
|---|---|
| 1 / 3: multi-tab and explicit close | Five-tab native restore and explicit-close regression |
| 4 / 5: detached/live recovery | Real-host lifecycle tests and native PID-preserving reattach |
| 6 / 8: directory and commands | Supported shell integration tests, missing-path fallback and history recall tests |
| 7: retention | Line/byte/global/command retention tests and live per-session overrides |
| 9: crash recovery | Forced fixture/host termination, checkpoint fallback, fresh-shell separator |
| 10: performance | Actual 1/5/10/20-session measurements; see performance report |
| 11: security/privacy | ACL/token checks, private tabs, deletion, controlled process ownership |
| 2: physical Windows restart | Not executed by the agent; remains a manual device check |

## Device and methodology limits

- Actual Windows restart, sudden power loss and a physically full volume are not
  simulated by restarting a test process or injecting `StorageFull`. These remain
  separate manual checks using a disposable workspace/volume.
- Native checks allocate real GPU resources with a hidden surface. GPU counter
  samples are recorded, but visible-window GPU load, mixed-DPI devices, opacity
  compositor behavior and device removal/failed GPU initialization need manual
  hardware validation. No GPU-failure scenario is claimed to have been induced.
- Restricted-token denial tests the current-user ACL boundary. Another real
  account, remote Windows client and hostile concurrent filesystem replacement
  are outside this recorded run.
- Benchmark samples are single-run debug-build observations, with harness and
  memory-pressure effects. There are no invented release-build results or claimed
  resource targets. Large histories still consume substantial memory.
- Unlimited retention retains parser, decoded-checkpoint and transport safety
  bounds. Constant-memory paging of arbitrary old disk history is not delivered.

These limits distinguish implementation delivery from universal product or
hardware certification. The implementation plan's acceptance record includes
remaining limitations rather than treating passing functional tests as benchmarks.
