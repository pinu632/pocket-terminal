//! Explicit, reproducible native measurement. Never runs as part of ordinary tests.
use super::*;
use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Line},
};
use pocket_terminal_protocol::{Request, Response};
use serde_json::{Value, json};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::{
    process::{Child, Command, Stdio},
    time::Duration,
};
use winit::platform::windows::EventLoopBuilderExtWindows;

fn process_sample(pid: u32) -> Value {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, FILETIME},
        System::{
            ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX},
            Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ},
        },
    };
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, pid);
        assert!(!handle.is_null(), "Cannot measure process {pid}");
        let mut memory: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        memory.cb = std::mem::size_of_val(&memory) as u32;
        assert_ne!(
            GetProcessMemoryInfo(
                handle,
                (&mut memory as *mut PROCESS_MEMORY_COUNTERS_EX).cast(),
                memory.cb
            ),
            0
        );
        let mut times: [FILETIME; 4] = std::mem::zeroed();
        assert_ne!(
            GetProcessTimes(
                handle,
                &mut times[0],
                &mut times[1],
                &mut times[2],
                &mut times[3]
            ),
            0
        );
        let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
        CloseHandle(handle);
        json!({"pid":pid,"working_set_bytes":memory.WorkingSetSize,"private_bytes":memory.PrivateUsage,"cpu_ms":(ticks(times[2])+ticks(times[3])) as f64 / 10_000.0})
    }
}
fn samples(host: u32, shells: &[u32]) -> Value {
    json!({"desktop":process_sample(std::process::id()),"host":process_sample(host),"shells":shells.iter().map(|id| process_sample(*id)).collect::<Vec<_>>()})
}
fn cpu_percent(before: &Value, after: &Value, elapsed: f64) -> Value {
    let cpu = |v: &Value| v["cpu_ms"].as_f64().unwrap();
    let delta = |key: &str| (cpu(&after[key]) - cpu(&before[key])) / (elapsed * 10.0);
    let shell_cpu = |v: &Value| v["shells"].as_array().unwrap().iter().map(cpu).sum::<f64>();
    json!({"desktop":delta("desktop"),"host":delta("host"),"shells":(shell_cpu(after)-shell_cpu(before))/(elapsed*10.0)})
}
fn has_marker(view: &state::ViewSession, marker: &str) -> bool {
    let term = &view.session.terminal.term;
    (-(term.history_size().min(20) as i32)..term.screen_lines() as i32).any(|line| {
        (0..term.columns())
            .map(|col| term.grid()[Line(line)][Column(col)].c)
            .collect::<String>()
            .trim()
            == marker
    })
}
fn gpu_probe() -> Child {
    // PDH is sampled while the event loop keeps receiving and rendering output.
    let script = format!(
        r#"$ErrorActionPreference='Stop'; try {{ $s=Get-Counter '\GPU Engine(*)\Utilization Percentage' -SampleInterval 1 -MaxSamples 2; $v=@($s.CounterSamples | Where-Object {{ $_.InstanceName -like 'pid_{}_*' }}); if ($v.Count -eq 0) {{ @{{percent=$null;reason='No GPU engine counter for hidden desktop'}} | ConvertTo-Json -Compress }} else {{ @{{percent=($v | Measure-Object CookedValue -Sum).Sum / 2; method='Sum of per-process engine percentages, mean of two samples'}} | ConvertTo-Json -Compress }} }} catch {{ @{{percent=$null;reason=$_.Exception.Message}} | ConvertTo-Json -Compress }}"#,
        std::process::id()
    );
    Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(0x08000000)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}
struct OwnedHost(Child);
impl Drop for OwnedHost {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
#[ignore = "native CPU/RAM/GPU/storage measurement; run separately with --nocapture"]
fn phase5_resource_benchmark() {
    struct Harness {
        proxy: EventLoopProxy<AppEvent>,
        state: Option<Running>,
        host: Option<OwnedHost>,
        root: PathBuf,
        count: usize,
        phase: u8,
        phase_at: Instant,
        started: Instant,
        deadline: Instant,
        baseline: Value,
        row: Value,
        results: Vec<Value>,
        shells: Vec<u32>,
        gpu: Option<Child>,
        render: bool,
    }
    impl Harness {
        fn launch(&mut self, event_loop: &ActiveEventLoop, restore: bool) {
            let start = Instant::now();
            let (host, image) = crate::remote::Client::start(self.root.clone()).unwrap();
            let window = Arc::new(
                event_loop
                    .create_window(
                        Window::default_attributes()
                            .with_visible(false)
                            .with_inner_size(LogicalSize::new(1000, 650)),
                    )
                    .unwrap(),
            );
            let renderer = pollster::block_on(Renderer::new(window)).unwrap();
            let profiles = Profiles {
                default: "CMD".into(),
                ..Profiles::default()
            };
            let mut state = Running::with_backend(
                renderer,
                profiles,
                self.proxy.clone(),
                None,
                Some(host),
                image,
            )
            .unwrap();
            if !restore {
                while state.sessions.len() < self.count {
                    state.add(state.profiles.selected()).unwrap();
                }
                for view in state.sessions.values() {
                    view.session.write(b"@echo __BENCH_READY__\r".to_vec());
                }
            }
            self.row["gpu_adapter"] = json!(state.renderer.adapter_info);
            state.save_workspace(true).unwrap();
            state.render().unwrap();
            self.row["last_first_frame_ms"] = json!(start.elapsed().as_secs_f64() * 1000.0);
            self.phase_at = start;
            self.state = Some(state);
        }
        fn next_case(&mut self, event_loop: &ActiveEventLoop) {
            if self.count == 20 {
                event_loop.exit();
                return;
            }
            self.count = match self.count {
                0 => 1,
                1 => 5,
                5 => 10,
                10 => 20,
                _ => unreachable!(),
            };
            self.root = std::env::current_dir()
                .unwrap()
                .join("target")
                .join(format!("phase5-benchmark-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&self.root).unwrap();
            let current = std::env::current_exe().unwrap();
            let executable = current
                .ancestors()
                .map(|p| p.join("pocket-terminal-host.exe"))
                .find(|p| p.is_file())
                .unwrap();
            self.started = Instant::now();
            self.host = Some(OwnedHost(
                Command::new(executable)
                    .arg("--data-dir")
                    .arg(&self.root)
                    .creation_flags(0x08000000)
                    .spawn()
                    .unwrap(),
            ));
            self.row = json!({"sessions":self.count});
            self.launch(event_loop, false);
            self.phase = 0;
            self.deadline = Instant::now() + Duration::from_secs(240);
        }
    }
    impl ApplicationHandler<AppEvent> for Harness {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            self.next_case(event_loop);
        }
        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
            if matches!(event, WindowEvent::RedrawRequested) {
                self.render = true;
            }
        }
        fn user_event(&mut self, _: &ActiveEventLoop, event: AppEvent) {
            let Some(state) = &mut self.state else {
                return;
            };
            match event {
                AppEvent::CurlFile(..) | AppEvent::CurlResponse(..) => {}
                AppEvent::Launch(_) | AppEvent::Discovery(..) | AppEvent::Broadcast(..) => {
                    panic!("Unexpected desktop action in session test")
                }
                AppEvent::Session(id, generation, event) => {
                    state.receive_scoped(id, generation, event)
                }
                AppEvent::Output(id, generation, bytes, permit) => {
                    state.receive_output(id, generation, bytes, permit)
                }
                AppEvent::Maintenance(token, response) => state.maintenance_result(token, response),
                AppEvent::WorkspaceSaved(token, bytes, result) => {
                    state.workspace_saved(token, bytes, result)
                }
                AppEvent::Storage(_) => panic!("Host owns persistence"),
            }
            self.render = true;
        }
        fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
            assert!(
                Instant::now() < self.deadline,
                "Benchmark stalled: {} sessions phase {}",
                self.count,
                self.phase
            );
            let Some(state) = self.state.as_mut() else {
                return;
            };
            if self.render {
                state.render().unwrap();
                self.render = false;
            }
            let host_pid = self.host.as_ref().unwrap().0.id();
            match self.phase {
                0 if state
                    .sessions
                    .values()
                    .all(|v| has_marker(v, "__BENCH_READY__")) =>
                {
                    self.row["startup_first_frame_ms"] = self.row["last_first_frame_ms"].clone();
                    self.row["startup_ms"] = json!(self.started.elapsed().as_secs_f64() * 1000.0);
                    let Response::Sessions(sessions) =
                        state.host.as_ref().unwrap().request(Request::List).unwrap()
                    else {
                        panic!()
                    };
                    self.shells = sessions.iter().map(|s| s.process_id.unwrap()).collect();
                    self.baseline = samples(host_pid, &self.shells);
                    self.phase_at = Instant::now();
                    self.phase = 1;
                }
                1 if self.phase_at.elapsed() >= Duration::from_secs(3) => {
                    let after = samples(host_pid, &self.shells);
                    self.row["idle_cpu_percent_one_core"] = cpu_percent(
                        &self.baseline,
                        &after,
                        self.phase_at.elapsed().as_secs_f64(),
                    );
                    self.row["idle_processes"] = after;
                    self.baseline = samples(host_pid, &self.shells);
                    self.gpu = Some(gpu_probe());
                    self.phase_at = Instant::now();
                    for view in state.sessions.values() {
                        view.session.write(b"@for /L %i in (1,1,5000) do @echo 0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\r@echo __BENCH_DONE__\r".to_vec());
                    }
                    self.phase = 2;
                }
                2 if state
                    .sessions
                    .values()
                    .all(|v| has_marker(v, "__BENCH_DONE__")) =>
                {
                    let seconds = self.phase_at.elapsed().as_secs_f64();
                    let after = samples(host_pid, &self.shells);
                    self.row["output_seconds"] = json!(seconds);
                    self.row["payload_bytes"] = json!(self.count * 5000 * 66);
                    self.row["payload_bytes_per_second"] =
                        json!((self.count * 5000 * 66) as f64 / seconds);
                    self.row["active_cpu_percent_one_core"] =
                        cpu_percent(&self.baseline, &after, seconds);
                    self.row["active_processes"] = after;
                    let gpu = self.gpu.take().unwrap().wait_with_output().unwrap();
                    self.row["gpu"] = serde_json::from_slice(&gpu.stdout).unwrap_or_else(
                        |_| json!({"percent":null,"reason":String::from_utf8_lossy(&gpu.stderr)}),
                    );
                    self.row["storage"] = match state
                        .host
                        .as_ref()
                        .unwrap()
                        .request(Request::StorageUsage)
                        .unwrap()
                    {
                        Response::StorageUsage(usage) => serde_json::to_value(usage).unwrap(),
                        other => panic!("{other:?}"),
                    };
                    state.save_workspace(true).unwrap();
                    let ids = state.sessions.keys().copied().collect();
                    state
                        .host
                        .as_ref()
                        .unwrap()
                        .request(Request::Close { preserve: ids })
                        .unwrap();
                    self.state.take();
                    // Allow the previous editing lease to drain before timing reconnect.
                    std::thread::sleep(Duration::from_millis(100));
                    self.launch(event_loop, true);
                    self.phase = 3;
                }
                3 if state.sessions.len() == self.count
                    && state
                        .sessions
                        .values()
                        .all(|v| has_marker(v, "__BENCH_DONE__")) =>
                {
                    self.row["live_first_frame_ms"] = self.row["last_first_frame_ms"].clone();
                    self.row["live_restore_ms"] =
                        json!(self.phase_at.elapsed().as_secs_f64() * 1000.0);
                    let Response::Sessions(sessions) =
                        state.host.as_ref().unwrap().request(Request::List).unwrap()
                    else {
                        panic!()
                    };
                    let mut pids: Vec<_> = sessions.iter().map(|s| s.process_id.unwrap()).collect();
                    pids.sort();
                    let mut previous = self.shells.clone();
                    previous.sort();
                    assert_eq!(pids, previous);
                    for id in state.sessions.keys() {
                        state
                            .host
                            .as_ref()
                            .unwrap()
                            .request(Request::Terminate {
                                id: *id,
                                force: true,
                            })
                            .unwrap();
                    }
                    state
                        .host
                        .as_ref()
                        .unwrap()
                        .request(Request::Close {
                            preserve: Vec::new(),
                        })
                        .unwrap();
                    self.state.take();
                    let mut host = self.host.take().unwrap();
                    let executable = std::env::current_exe()
                        .unwrap()
                        .ancestors()
                        .map(|p| p.join("pocket-terminal-host.exe"))
                        .find(|p| p.is_file())
                        .unwrap();
                    let _ = host.0.kill();
                    let _ = host.0.wait();
                    let started = Instant::now();
                    self.host = Some(OwnedHost(
                        Command::new(executable)
                            .arg("--data-dir")
                            .arg(&self.root)
                            .creation_flags(0x08000000)
                            .spawn()
                            .unwrap(),
                    ));
                    self.launch(event_loop, true);
                    self.phase_at = started;
                    self.phase = 4;
                }
                4 if state.sessions.len() == self.count
                    && state.sessions.values().all(|view| {
                        view.session.status == crate::session::Status::Running
                            && has_marker(view, "__BENCH_DONE__")
                    }) =>
                {
                    self.row["disk_first_frame_ms"] = self.row["last_first_frame_ms"].clone();
                    self.row["disk_restore_ms"] =
                        json!(self.phase_at.elapsed().as_secs_f64() * 1000.0);
                    self.row["disk_restored_processes"] = samples(
                        host_pid,
                        &match state.host.as_ref().unwrap().request(Request::List).unwrap() {
                            Response::Sessions(sessions) => sessions
                                .iter()
                                .map(|s| s.process_id.unwrap())
                                .collect::<Vec<_>>(),
                            other => panic!("{other:?}"),
                        },
                    );
                    for id in state.sessions.keys() {
                        state
                            .host
                            .as_ref()
                            .unwrap()
                            .request(Request::Terminate {
                                id: *id,
                                force: true,
                            })
                            .unwrap();
                    }
                    state
                        .host
                        .as_ref()
                        .unwrap()
                        .request(Request::Close {
                            preserve: Vec::new(),
                        })
                        .unwrap();
                    self.state.take();
                    self.host.take();
                    self.results.push(self.row.take());
                    eprintln!(
                        "Measured {} sessions including live and disk restore",
                        self.count
                    );
                    self.next_case(event_loop);
                }
                _ => {}
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                Instant::now() + Duration::from_millis(16),
            ));
        }
    }
    let event_loop = EventLoop::<AppEvent>::with_user_event()
        .with_any_thread(true)
        .build()
        .unwrap();
    let mut harness = Harness {
        proxy: event_loop.create_proxy(),
        state: None,
        host: None,
        root: PathBuf::new(),
        count: 0,
        phase: 0,
        phase_at: Instant::now(),
        started: Instant::now(),
        deadline: Instant::now(),
        baseline: Value::Null,
        row: Value::Null,
        results: Vec::new(),
        shells: Vec::new(),
        gpu: None,
        render: false,
    };
    event_loop.run_app(&mut harness).unwrap();
    assert_eq!(harness.results.len(), 4);
    let hardware = Command::new("powershell.exe").args(["-NoProfile","-NonInteractive","-Command", r"@{cpu=(Get-ItemProperty 'HKLM:\HARDWARE\DESCRIPTION\System\CentralProcessor\0').ProcessorNameString; logical_processors=[Environment]::ProcessorCount; os=[Environment]::OSVersion.VersionString; available_ram_bytes=(Get-Counter '\Memory\Available Bytes').CounterSamples.CookedValue} | ConvertTo-Json -Compress"]).creation_flags(0x08000000).output().unwrap();
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetPhysicallyInstalledSystemMemory(total: *mut u64) -> i32;
    }
    let mut installed_kib = 0;
    let installed = unsafe { GetPhysicallyInstalledSystemMemory(&mut installed_kib) };
    let mut hardware: Value = serde_json::from_slice(&hardware.stdout).unwrap_or(json!({}));
    if installed != 0 {
        hardware["installed_ram_bytes"] = json!(installed_kib * 1024);
    }
    let compiler = Command::new("rustc").arg("--version").output().unwrap();
    let report = json!({"compiler":String::from_utf8_lossy(&compiler.stdout).trim(),"measured_at_unix_ms":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis(),"profile":if cfg!(debug_assertions) { "dev / unoptimized + debuginfo" } else { "release" }, "hardware":hardware,"workload":"CMD, 1000x650 logical pixel viewport with default font/layout, 5000 lines x 64 ASCII characters plus CRLF per session; one active hidden GPU surface; inactive sessions receive projections; 3-second idle sample", "method":"Windows working set/private bytes and GetProcessTimes. CPU percent is relative to one logical core. Desktop includes the native test harness. Shells are host-reported root shell PIDs; descendants/conhost excluded. GPU is sampled with Windows GPU Engine PDH counters during output; hidden surfaces may be unscheduled. Startup includes host, GPU and shells. Live restore reattaches sessions and verifies original PIDs. Disk restore starts a new owned host from flushed checkpoints, waits for fresh shells to be running and historical markers to appear; it is not an OS reboot. Single run, not a statistical performance guarantee.", "results":harness.results});
    std::fs::write(
        "docs/phase5-benchmark.json",
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .unwrap();
}
