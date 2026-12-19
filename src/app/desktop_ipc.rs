//! Explorer activations share the host's current-user-only named-pipe transport.
use crate::workspace::launch::LaunchRequest;
use anyhow::{Result, ensure};
use pocket_terminal_protocol::{DesktopRequest, Response, read_frame, write_frame};
use std::{path::Path, time::Duration};

/// Claim the desktop endpoint before connecting to the session host. Concurrent
/// launches forward to this owner instead of competing for the host's lease.
pub fn claim(
    root: &Path,
    launch: &LaunchRequest,
    notify: impl Fn(LaunchRequest) -> Result<()> + Send + 'static,
) -> Result<bool> {
    std::fs::create_dir_all(root)?;
    let name = format!("{}-desktop", crate::host_pipe::name(root)?);
    let first = match crate::host_pipe::create(&name, true) {
        Ok(pipe) => pipe,
        Err(original) => {
            for _ in 0..40 {
                if let Ok(mut pipe) = crate::host_pipe::connect(&name) {
                    // Explorer grants foreground permission to the launching
                    // process. Transfer it to this pipe's desktop owner so its
                    // focus request can succeed under Windows foreground rules.
                    use std::os::windows::io::AsRawHandle;
                    unsafe {
                        let mut owner = 0;
                        if windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId(
                            pipe.as_raw_handle(),
                            &mut owner,
                        ) != 0
                        {
                            windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(
                                owner,
                            );
                        }
                    }
                    write_frame(
                        &mut pipe,
                        &DesktopRequest {
                            version: pocket_terminal_protocol::VERSION,
                            launch: serde_json::to_value(launch)?,
                        },
                    )?;
                    let response: Response = read_frame(&mut pipe)?;
                    ensure!(
                        matches!(response, Response::Ok),
                        "Existing window rejected activation: {response:?}"
                    );
                    return Ok(false);
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            return Err(original).context("The existing desktop is not accepting requests");
        }
    };
    std::thread::Builder::new()
        .name("pocket-desktop-activation".into())
        .spawn(move || {
            let mut pipe = first;
            loop {
                if crate::host_pipe::accept(&pipe).is_ok() {
                    let response = (|| -> Result<()> {
                        let request: DesktopRequest = read_frame(&mut pipe)?;
                        ensure!(
                            request.version == pocket_terminal_protocol::VERSION,
                            "Incompatible desktop protocol"
                        );
                        let launch: LaunchRequest = serde_json::from_value(request.launch)?;
                        ensure!(
                            (1..=32).contains(&launch.discovery.depth),
                            "Invalid discovery depth"
                        );
                        notify(launch)?;
                        Ok(())
                    })();
                    let _ = write_frame(
                        &mut pipe,
                        &match response {
                            Ok(()) => Response::Ok,
                            Err(e) => Response::Error(e.to_string()),
                        },
                    );
                }
                // Keep the owner handle until its replacement exists, preventing a
                // second desktop from claiming the name between requests.
                match crate::host_pipe::create(&name, false) {
                    Ok(next) => pipe = next,
                    Err(_) => break,
                }
            }
        })?;
    Ok(true)
}
use anyhow::Context;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn concurrent_launch_forwards_directory_and_rejects_incompatible_protocol() {
        let root = std::env::current_dir()
            .unwrap()
            .join("target")
            .join(format!("desktop-ipc-{}", uuid::Uuid::new_v4()));
        let (tx, rx) = std::sync::mpsc::channel();
        assert!(
            claim(&root, &LaunchRequest::default(), move |request| {
                tx.send(request)?;
                Ok(())
            })
            .unwrap()
        );
        let launch = LaunchRequest {
            directory: Some(Path::new("C:\\Projects with spaces\\नमस्ते").into()),
            children: true,
            ..Default::default()
        };
        assert!(!claim(&root, &launch, |_| panic!("Second launch must forward")).unwrap());
        let result = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(result.directory, launch.directory);
        assert!(result.children);
        let name = format!("{}-desktop", crate::host_pipe::name(&root).unwrap());
        let mut connection = None;
        for _ in 0..40 {
            if let Ok(pipe) = crate::host_pipe::connect(&name) {
                connection = Some(pipe);
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let mut pipe = connection.unwrap();
        write_frame(
            &mut pipe,
            &DesktopRequest {
                version: 0,
                launch: serde_json::json!({}),
            },
        )
        .unwrap();
        assert!(matches!(
            read_frame::<Response>(&mut pipe).unwrap(),
            Response::Error(_)
        ));
        drop(pipe);
        std::fs::remove_dir(&root).unwrap();
    }
}
