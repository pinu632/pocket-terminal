# Phase 5 measured resource usage

Measured on 2026-12-11. These are actual **debug-build, single-run** observations,
not release targets or a claim of constant-memory history. Raw measurements:
[current JSON](phase5-benchmark.json) and [initial JSON](phase5-benchmark-before.json).

## Machine and workload

- CPU: AMD Ryzen 5 4600H with Radeon Graphics, 12 logical processors.
- Installed RAM: 8 GiB; available memory at the end of the run: 1.48 GiB.
- OS: Microsoft Windows NT 10.0.26300.0.
- Toolchain: rustc 1.100.0 (0ef1bc386 2026-11-09); dev / unoptimized + debuginfo.
- GPU: AdapterInfo { name: "AMD Radeon(TM) Graphics", vendor: 4098, device: 5686, device_type: IntegratedGpu, driver: "AMD proprietary driver", driver_info: "22.20.14", backend: Vulkan }.
- One hidden 1000 x 650 logical-pixel native GPU surface, shared by all tabs.
- CMD shells emit 5,000 lines of 64 ASCII characters plus CRLF each. A final
  marker must appear in every desktop projection. Inactive sessions receive
  output but are not separately rendered.
- Startup includes host, desktop GPU initialization and shell readiness. Live
  restoration recreates the desktop and verifies the original shell PIDs. Disk
  restoration starts a new test host from flushed checkpoints and waits for fresh
  shells and restored markers; it is not a Windows reboot.

## Timings and nominal output throughput

All-ready latency includes every session, not just the first displayed frame.
The first-frame timings are separately available in the raw JSON. Throughput uses
the known text payload and elapsed time until all projected markers arrive; ANSI,
integration and IPC bytes are excluded. It is an end-to-end observation, not a raw
PTY transport benchmark.

| Sessions | Startup ms | Live restore ms | Disk restore ms | Output seconds | Payload MiB/s |
|---:|---:|---:|---:|---:|---:|
| 1 | 2499 | 1998 | 1397 | 3.08 | 0.102 |
| 5 | 1002 | 4208 | 3938 | 5.95 | 0.265 |
| 10 | 1045 | 5186 | 6314 | 11.94 | 0.264 |
| 20 | 3068 | 11932 | 12775 | 23.45 | 0.268 |

## Process memory and CPU

Memory is the working-set sample at the end of output, not peak allocation. Shell
values sum only host-reported root shell processes, excluding descendants and
conhost. Working sets can share pages and must not be added as unique system RAM.
Private-byte samples and per-process identities are in the JSON. The desktop
includes the native benchmark harness and its allocator state from prior cases.

CPU is measured from Windows process CPU-time deltas. Percent is relative to
**one logical core** and can exceed 100 for multiple threads. Idle samples last
three seconds; active samples cover the output interval.

| Sessions | Desktop MiB | Host MiB | Root shells MiB | Idle CPU desktop/host/shells % | Active CPU desktop/host/shells % |
|---:|---:|---:|---:|---|---|
| 1 | 306.2 | 55.5 | 7.8 | 1.56 / 0.52 / 0.00 | 57.27 / 82.11 / 16.22 |
| 5 | 429.6 | 219.8 | 38.9 | 2.08 / 1.04 / 0.00 | 60.95 / 119.01 / 51.49 |
| 10 | 553.2 | 443.3 | 77.8 | 1.04 / 0.00 / 0.00 | 59.03 / 121.20 / 57.20 |
| 20 | 602.1 | 553.7 | 144.5 | 0.52 / 3.64 / 0.00 | 72.64 / 128.95 / 57.31 |

## GPU and storage

GPU uses the sum of process-specific GPU Engine PDH counter percentages, averaged
over the first two one-second samples during output. It is not a full-workload
or visible-window GPU utilization average; hidden surfaces can be unscheduled.
Storage is the logical on-disk sample at the end of output, before the explicit
close/checkpoint. Buffered bytes, later checkpoint compaction and temporary files
can change the final size.

| Sessions | Sampled GPU engine % | Session files MiB | SQLite/sidecars MiB | Total stored MiB |
|---:|---:|---:|---:|---:|
| 1 | 0.0000 | 1.15 | 0.14 | 1.29 |
| 5 | 0.0966 | 5.17 | 0.29 | 5.46 |
| 10 | 0.0748 | 10.57 | 0.53 | 11.10 |
| 20 | 0.0820 | 21.55 | 1.14 | 22.69 |

## Observed optimization and limits

The implementation removes full-history JSON copies at the desktop boundary,
groups create/attach/resize into one request, avoids no-op resize updates, pauses
projection delivery during initial view construction, prioritizes the active tab,
and bounds normal multi-session projection batches. The view can appear before
every inactive history finishes loading. A closing client stops reconnecting once
its last owner is dropped.

| Sessions | Initial live restore ms | Current live restore ms | Current live first frame ms |
|---:|---:|---:|---:|
| 1 | 1971 | 1998 | 1838 |
| 5 | 4457 | 4208 | 3052 |
| 10 | 7552 | 5186 | 2494 |
| 20 | 105059 | 11932 | 4282 |

The 20-session reconnect improves substantially in these runs. This is not a
controlled statistical A/B result: cold font/driver caches, available RAM, allocator
reuse, background activity and a small default-padding correction differ. The
initial harness also received an extra callback after its final exit and panicked
during that callback; all four baseline rows had already been collected. That
harness bug was fixed and the current full benchmark completes without it.

High-volume output remains CPU- and memory-intensive. The throughput comparison
does not show an across-the-board win; bounded delivery and recovery accounting
have costs. Older disk history is not fully paged and unlimited retention can
exhaust RAM/disk before practical user limits. Visible-window GPU measurements,
device removal, release builds, repeated statistical samples and broader shell/
child-process workloads remain separate validation work. No numerical resource
target is claimed to have been met.

## Reproduce

Build matching desktop/host binaries and run the native benchmark separately:

```powershell
cargo build --bins --offline --target-dir target/phase5-validation
cargo test -p terminal --bin pocket-terminal --offline --target-dir target/phase5-validation phase5_resource_benchmark -- --ignored --nocapture
```

The benchmark uses fresh UUID directories under `target`, terminates only its own
sessions/hosts, verifies original PIDs on live reattach, and writes the raw JSON.
It retains test files for inspection. Avoid other GPU tests and builds during a
comparison run; record power mode, other workload and repeat count before making
a performance guarantee.
