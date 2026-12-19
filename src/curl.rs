//! Build curl arguments independently of a shell. Execution never interpolates user input.
pub mod response;
pub mod table;
#[cfg(test)]
mod table_tests;
pub mod variables;
use anyhow::{Result, bail, ensure};
use serde_json::Value;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CurlAction {
    Open,
    NewRequest,
    RequestMenu,
    SelectRequest(usize),
    CloseRequest(usize),
    Close,
    Tab(usize),
    Choose(usize, usize),
    DismissChoices,
    SaveUrlVariable,
    TableBulk(usize),
    TableToggle(usize, usize),
    TableDelete(usize, usize),
    HeaderSuggestion(usize, String),
    DismissHeaderSuggestions,
    NetworkInfo,
    DismissNetworkInfo,
    FormatJson(usize),
    Reveal,
    Stop,
    ResponseTab(bool),
    ResponsePreview,
    CopyResponse,
    DismissSuggestion,
    Cycle(usize),
    Browse,
    Preview,
    Copy,
    Run,
    Redirects,
}

/// Detect the command after common shell prompt separators, never substrings like `mycurl`.
pub fn suggests_builder(line: &str) -> bool {
    let command = line
        .rsplit(['>', '$', '#', '❯', '➜'])
        .next()
        .unwrap_or(line)
        .trim_start();
    matches!(command.split_whitespace().next(), Some("curl" | "curl.exe"))
}

#[derive(Debug)]
pub struct CurlResponse {
    pub info: Option<response::ResponseInfo>,
    pub summary: String,
    pub headers: String,
    pub body: String,
    pub success: bool,
}

pub fn execute(
    args: Vec<String>,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Result<CurlResponse> {
    use std::{
        io::Read,
        process::{Command, Stdio},
        sync::atomic::Ordering,
        time::{Duration, Instant},
    };
    fn capture(mut pipe: impl Read, limit: usize) -> std::io::Result<(Vec<u8>, bool)> {
        let mut result = Vec::new();
        let mut buffer = [0u8; 8192];
        let mut truncated = false;
        loop {
            let n = pipe.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            let keep = n.min(limit.saturating_sub(result.len()));
            result.extend_from_slice(&buffer[..keep]);
            truncated |= keep < n;
        }
        Ok((result, truncated))
    }
    let start = Instant::now();
    let marker = format!("\n__POCKET_METRICS_{}__\n", uuid::Uuid::new_v4());
    let mut command = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
    command
        .args(args)
        .args(["--write-out", &format!("%{{stderr}}{marker}%{{json}}\n")])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let mut child = command
        .spawn()
        .map_err(|e| anyhow::anyhow!("Could not start curl: {e}"))?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let output = std::thread::spawn(move || capture(stdout, 2 * 1024 * 1024));
    let errors = std::thread::spawn(move || capture(stderr, 1024 * 1024));
    let status = loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            break child.wait()?;
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let (output, truncated) = output
        .join()
        .map_err(|_| anyhow::anyhow!("Response reader stopped"))??;
    let (errors, _) = errors
        .join()
        .map_err(|_| anyhow::anyhow!("Error reader stopped"))??;
    let mut body = String::from_utf8_lossy(&output).into_owned();
    let mut headers = String::new();
    let mut http_status = String::new();
    while body.starts_with("HTTP/") {
        let Some(end) = body.find("\r\n\r\n") else {
            break;
        };
        let block = body[..end].to_string();
        http_status = block.lines().next().unwrap_or_default().to_string();
        headers.push_str(&block);
        headers.push_str("\n\n");
        body = body[end + 4..].to_string();
    }
    let bytes = body.len() as u64;
    let (metrics, errors) = response::split_metrics(&errors, &marker);
    if let Ok(value) = serde_json::from_str::<Value>(&body) {
        body = serde_json::to_string_pretty(&value)?;
    }
    if truncated {
        body.push_str("\n\n[Response display truncated at 2 MiB]");
    }
    if !errors.is_empty() {
        body.push_str(&format!("\n{errors}"));
    }
    let cancelled = cancel.load(Ordering::Relaxed);
    let info = response::ResponseInfo::capture(
        metrics.as_ref(),
        &http_status,
        start.elapsed().as_secs_f64() * 1000.0,
        bytes,
        if cancelled {
            Some("Cancelled")
        } else if !status.success() {
            Some("Request failed")
        } else {
            None
        },
    );
    Ok(CurlResponse {
        info: Some(info),
        summary: format!(
            "{}  •  {} ms  •  {} bytes",
            if cancelled {
                "Cancelled"
            } else if !http_status.is_empty() {
                &http_status
            } else if status.success() {
                "Completed"
            } else {
                "Request failed"
            },
            start.elapsed().as_millis(),
            bytes
        ),
        body,
        headers,
        success: status.success()
            && !cancelled
            && !http_status
                .split_whitespace()
                .nth(1)
                .and_then(|s| s.parse::<u16>().ok())
                .is_some_and(|code| code >= 400),
    })
}

pub const FIELDS: [(&str, &str); 13] = [
    ("HTTP method", "GET"),
    ("URL (http:// or https://)", ""),
    ("Authentication: none / bearer / basic", "none"),
    ("Bearer token", ""),
    ("Basic username", ""),
    ("Basic password", ""),
    (
        "Headers as JSON object (values may be arrays for repeated headers)",
        "{}",
    ),
    (
        "Body: none / json / raw / file / json-file / multipart",
        "none",
    ),
    (
        "Body text / JSON / multipart text fields as JSON object",
        "",
    ),
    ("File path (Browse file below; absolute path)", ""),
    ("Multipart file field name", "file"),
    ("Request timeout in seconds", "30"),
    (
        "Query parameters as JSON object (arrays repeat a parameter)",
        "{}",
    ),
];

pub fn choices(index: usize) -> &'static [&'static str] {
    match index {
        0 => &["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"],
        2 => &["none", "bearer", "basic"],
        7 => &["none", "json", "raw", "file", "json-file", "multipart"],
        _ => &[],
    }
}

fn pairs(text: &str, label: &str) -> Result<Vec<(String, String)>> {
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    let value: Value = serde_json::from_str(text).map_err(|e| anyhow::anyhow!("{label}: {e}"))?;
    let object = value
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("{label} must be a JSON object"))?;
    let mut pairs = Vec::new();
    for (key, value) in object {
        let values = value
            .as_array()
            .map_or_else(|| vec![value], |a| a.iter().collect());
        for value in values {
            ensure!(
                !value.is_object() && !value.is_array(),
                "{label}: values must be scalars or arrays of scalars"
            );
            pairs.push((
                key.clone(),
                value
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| value.to_string()),
            ));
        }
    }
    Ok(pairs)
}

fn encode(value: &str) -> String {
    value
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

pub fn arguments(fields: &[String], redirects: bool) -> Result<Vec<String>> {
    ensure!(fields.len() == FIELDS.len(), "Incomplete request form");
    ensure!(
        fields.iter().all(|f| !f.contains('\0')),
        "Fields cannot contain NUL characters"
    );
    let method = fields[0].trim().to_ascii_uppercase();
    ensure!(
        !method.is_empty() && method.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-'),
        "Invalid HTTP method"
    );
    let mut url = fields[1].trim().to_string();
    let authority = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .ok_or_else(|| anyhow::anyhow!("URL must start with http:// or https://"))?;
    ensure!(
        !authority
            .split(['/', '?', '#'])
            .next()
            .unwrap_or("")
            .is_empty()
            && !url.chars().any(char::is_whitespace),
        "URL requires a host and cannot contain whitespace"
    );
    let fragment = url.find('#').map(|i| url.split_off(i)).unwrap_or_default();
    for (key, value) in pairs(&fields[12], "Query parameters")? {
        url.push(if url.contains('?') { '&' } else { '?' });
        url.push_str(&format!("{}={}", encode(&key), encode(&value)));
    }
    url.push_str(&fragment);
    let timeout: u32 = fields[11]
        .trim()
        .parse()
        .map_err(|_| anyhow::anyhow!("Timeout must be a positive whole number"))?;
    ensure!(timeout > 0, "Timeout must be greater than zero");
    let mut args: Vec<String> = [
        "--disable",
        "--globoff",
        "--silent",
        "--show-error",
        "--include",
        "--proto",
        "=http,https",
        "--proto-redir",
        "=http,https",
        "--max-time",
        &timeout.to_string(),
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    if method == "HEAD" {
        args.push("--head".into());
    } else {
        args.extend(["--request".into(), method.clone()]);
    }
    if redirects {
        args.push("--location".into());
    }
    match fields[2].trim().to_ascii_lowercase().as_str() {
        "none" => {}
        "bearer" => {
            ensure!(
                !fields[3].trim().is_empty() && !fields[3].contains(['\r', '\n']),
                "Enter a bearer token without newlines"
            );
            args.extend([
                "--header".into(),
                format!("Authorization: Bearer {}", fields[3]),
            ]);
        }
        "basic" => {
            ensure!(
                !fields[4].is_empty() && !fields[4].contains(':'),
                "Basic username is required and cannot contain a colon"
            );
            args.extend([
                "--basic".into(),
                "--user".into(),
                format!("{}:{}", fields[4], fields[5]),
            ]);
        }
        _ => bail!("Choose none, bearer or basic authentication"),
    }
    let mut content_type = false;
    for (name, value) in pairs(&fields[6], "Headers")? {
        ensure!(
            !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)),
            "Invalid header name: {name}"
        );
        ensure!(
            !value.contains(['\r', '\n']),
            "Header values cannot contain newlines"
        );
        content_type |= name.eq_ignore_ascii_case("content-type");
        args.extend([
            "--header".into(),
            if value.is_empty() {
                format!("{name};")
            } else {
                format!("{name}: {value}")
            },
        ]);
    }
    let body = fields[7].trim().to_ascii_lowercase();
    ensure!(
        method != "HEAD" || body == "none",
        "HEAD requests cannot have a body"
    );
    let json = matches!(body.as_str(), "json" | "json-file");
    if json && !content_type {
        args.extend(["--header".into(), "Content-Type: application/json".into()]);
    }
    match body.as_str() {
        "none" => {}
        "json" | "raw" => {
            let data = if json {
                serde_json::to_string(
                    &serde_json::from_str::<Value>(&fields[8])
                        .map_err(|e| anyhow::anyhow!("JSON body: {e}"))?,
                )?
            } else {
                fields[8].clone()
            };
            // --data-raw keeps a leading @ literal instead of reading a file.
            args.extend(["--data-raw".into(), data]);
        }
        "file" | "json-file" | "multipart" => {
            let path = Path::new(&fields[9]);
            ensure!(
                path.is_absolute() && path.is_file(),
                "Select an existing file using an absolute path"
            );
            if body == "json-file" {
                let file = std::fs::File::open(path)?;
                serde_json::from_reader::<_, Value>(file)
                    .map_err(|e| anyhow::anyhow!("JSON file: {e}"))?;
            }
            if body == "multipart" {
                ensure!(
                    !content_type,
                    "Remove Content-Type for multipart; curl supplies the boundary"
                );
                let name = &fields[10];
                ensure!(
                    !name.is_empty() && !name.contains(['=', '\r', '\n']),
                    "Invalid multipart file field name"
                );
                for (key, value) in pairs(&fields[8], "Multipart text fields")? {
                    ensure!(
                        !key.is_empty() && !key.contains(['=', '\r', '\n']),
                        "Invalid multipart text field name"
                    );
                    args.extend(["--form-string".into(), format!("{key}={value}")]);
                }
                let escaped = fields[9].replace('\\', "\\\\").replace('"', "\\\"");
                args.extend(["--form".into(), format!("{name}=@\"{escaped}\"")]);
            } else {
                args.extend(["--data-binary".into(), format!("@{}", fields[9])]);
            }
        }
        _ => bail!("Choose none, json, raw, file, json-file or multipart body"),
    }
    args.extend(["--url".into(), url]);
    Ok(args)
}

/// POSIX quoting is explicit in the UI; users can paste this into Bash or WSL.
pub fn command(args: &[String]) -> String {
    std::iter::once("curl".to_string())
        .chain(
            args.iter()
                .map(|s| format!("'{}'", s.replace('\'', "'\"'\"'"))),
        )
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn suggestion_matches_commands_and_background_requests_can_be_cancelled() {
        assert!(suggests_builder("PS C:\\work> curl"));
        assert!(suggests_builder("me@host:~$ curl.exe https://example.test"));
        assert!(!suggests_builder("PS C:\\work> echo curl"));
        assert!(!suggests_builder("mycurl"));
        let mut f = fields();
        f[1] = "http://127.0.0.1:9".into();
        let response = execute(
            arguments(&f, false).unwrap(),
            std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
        )
        .unwrap();
        assert!(!response.success);
        assert!(response.summary.contains("Cancelled"));
    }
    fn fields() -> Vec<String> {
        let mut f: Vec<_> = FIELDS.iter().map(|(_, v)| v.to_string()).collect();
        f[1] = "https://example.test/api#response".into();
        f
    }
    #[test]
    fn parses_json_and_encodes_repeated_queries_without_shell_interpolation() {
        let mut f = fields();
        f[0] = "POST".into();
        f[7] = "json".into();
        f[8] = "{\n\"name\": \"O'Reilly $(echo x)\"\n}".into();
        f[12] = r#"{"q":["a b","&c"]}"#.into();
        let a = arguments(&f, false).unwrap();
        assert_eq!(
            a.last().unwrap(),
            "https://example.test/api?q=a%20b&q=%26c#response"
        );
        assert!(a.contains(&r#"{"name":"O'Reilly $(echo x)"}"#.into()));
        assert!(command(&a).contains("'\"'\"'"));
        f[8] = "{bad}".into();
        assert!(arguments(&f, false).is_err());
    }
    #[test]
    fn rejects_header_injection_bad_urls_and_missing_files() {
        let mut f = fields();
        f[6] = r#"{"X-Test":"ok\r\nInjected: yes"}"#.into();
        assert!(arguments(&f, false).is_err());
        f[6] = "{}".into();
        f[1] = "file:///secret".into();
        assert!(arguments(&f, false).is_err());
        f[1] = "https://example.test".into();
        f[7] = "file".into();
        assert!(arguments(&f, false).is_err());
    }
    #[test]
    fn raw_at_is_literal_and_head_uses_head_option() {
        let mut f = fields();
        f[7] = "raw".into();
        f[8] = "@secret.txt".into();
        assert!(
            arguments(&f, false)
                .unwrap()
                .windows(2)
                .any(|w| w == ["--data-raw", "@secret.txt"])
        );
        f[0] = "HEAD".into();
        assert!(arguments(&f, false).is_err());
        f[7] = "none".into();
        assert!(arguments(&f, false).unwrap().contains(&"--head".into()));
    }

    #[test]
    fn sends_json_auth_and_multipart_to_a_local_http_server() {
        use std::{
            io::{Read, Write},
            net::TcpListener,
            time::{Duration, Instant},
        };
        let path = std::env::temp_dir().join(format!("curl upload {}.json", uuid::Uuid::new_v4()));
        std::fs::write(&path, br#"{"upload":true}"#).unwrap();
        for multipart in [false, true] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let mut f = fields();
            f[0] = "POST".into();
            f[1] = format!("http://{}/test", listener.local_addr().unwrap());
            f[2] = "bearer".into();
            f[3] = "test-token".into();
            f[6] = r#"{"X-Test":["first","second"]}"#.into();
            f[7] = if multipart { "multipart" } else { "json" }.into();
            f[8] = r#"{"message":"O'Reilly $(literal)"}"#.into();
            f[9] = path.to_string_lossy().into_owned();
            let args = arguments(&f, false).unwrap();
            let server = std::thread::spawn(move || {
                let deadline = Instant::now() + Duration::from_secs(10);
                let mut stream = loop {
                    match listener.accept() {
                        Ok((stream, _)) => break stream,
                        Err(e)
                            if e.kind() == std::io::ErrorKind::WouldBlock
                                && Instant::now() < deadline =>
                        {
                            std::thread::sleep(Duration::from_millis(10))
                        }
                        Err(e) => panic!("curl did not connect: {e}"),
                    }
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut request = Vec::new();
                loop {
                    let mut buf = [0; 4096];
                    let n = stream.read(&mut buf).unwrap();
                    assert!(n > 0);
                    request.extend_from_slice(&buf[..n]);
                    if let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                        let headers = String::from_utf8_lossy(&request[..end]);
                        let len: usize = headers
                            .lines()
                            .find_map(|line| {
                                line.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|s| s.trim().parse().unwrap())
                            })
                            .unwrap();
                        if request.len() >= end + 4 + len {
                            break;
                        }
                    }
                }
                stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}").unwrap();
                String::from_utf8(request).unwrap()
            });
            let mut args = args;
            args.extend(["--noproxy".into(), "*".into()]);
            let response = execute(
                args,
                std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            )
            .unwrap();
            let request = server.join().unwrap();
            assert!(response.success, "{}", response.body);
            assert!(response.summary.contains("200 OK"));
            let info = response.info.as_ref().unwrap();
            assert_eq!(info.status, "200 OK");
            assert_eq!(info.body_bytes, 11);
            assert!(
                info.groups
                    .iter()
                    .flat_map(|group| &group.rows)
                    .any(|(label, value)| *label == "Remote address"
                        && value.starts_with("127.0.0.1:"))
            );
            assert!(!response.body.contains("__POCKET_METRICS_"));
            assert_eq!(response.body, "{\n  \"ok\": true\n}");
            assert!(response.headers.contains("Content-Type: application/json"));
            let lower = request.to_ascii_lowercase();
            assert!(lower.contains("authorization: bearer test-token"));
            assert!(lower.contains("x-test: first") && lower.contains("x-test: second"));
            assert!(request.contains("O'Reilly $(literal)"));
            if multipart {
                assert!(lower.contains("multipart/form-data; boundary="));
                assert!(request.contains(r#"{"upload":true}"#));
                assert!(request.contains("name=\"file\""));
            } else {
                assert!(lower.contains("content-type: application/json"));
            }
        }
        std::fs::write(&path, b"invalid json").unwrap();
        let mut f = fields();
        f[7] = "json-file".into();
        f[9] = path.to_string_lossy().into_owned();
        assert!(arguments(&f, false).is_err());
        std::fs::remove_file(path).unwrap();
    }
}
