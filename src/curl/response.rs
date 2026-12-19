use serde_json::Value;

#[derive(Debug)]
pub struct InfoGroup {
    pub title: &'static str,
    pub rows: Vec<(&'static str, String)>,
}
#[derive(Debug)]
pub struct ResponseInfo {
    pub status: String,
    pub elapsed_ms: f64,
    pub body_bytes: u64,
    pub groups: Vec<InfoGroup>,
}
pub fn size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.2} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}
pub fn split_metrics(stderr: &[u8], marker: &str) -> (Option<Value>, String) {
    // Windows curl writes CRLF even when the write-out template uses LF.
    let text = String::from_utf8_lossy(stderr).replace("\r\n", "\n");
    match text.rsplit_once(marker) {
        Some((errors, json)) => (
            serde_json::from_str(json.trim()).ok(),
            errors.trim().to_owned(),
        ),
        None => (None, text.trim().to_owned()),
    }
}
fn text(value: &Value, key: &str) -> String {
    match &value[key] {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    }
}
fn number(value: &Value, key: &str) -> Option<f64> {
    value[key]
        .as_f64()
        .or_else(|| value[key].as_str()?.parse().ok())
        .filter(|n| n.is_finite() && *n >= 0.0)
}
fn reported(text: String) -> String {
    if text.is_empty() {
        "Unavailable".into()
    } else {
        text
    }
}
fn address(value: &Value, side: &str) -> String {
    let ip = text(value, &format!("{side}_ip"));
    let port = number(value, &format!("{side}_port")).unwrap_or(0.0) as u64;
    if ip.is_empty() {
        "Unavailable".into()
    } else if port == 0 {
        ip
    } else if ip.contains(':') {
        format!("[{ip}]:{port}")
    } else {
        format!("{ip}:{port}")
    }
}
fn common_name(dn: &str) -> String {
    dn.split([',', '/', ';'])
        .find_map(|part| {
            let (key, value) = part.trim().split_once('=')?;
            key.trim()
                .eq_ignore_ascii_case("CN")
                .then(|| value.trim().trim_matches('"').to_owned())
        })
        .unwrap_or_else(|| dn.trim().to_owned())
}
fn certificate(certs: &str, labels: &[&str]) -> String {
    certs
        .lines()
        .find_map(|line| {
            labels
                .iter()
                .find_map(|label| line.trim().strip_prefix(label).map(str::trim))
        })
        .unwrap_or_default()
        .to_owned()
}
impl ResponseInfo {
    pub fn capture(
        metrics: Option<&Value>,
        http_status: &str,
        elapsed_ms: f64,
        bytes: u64,
        outcome: Option<&str>,
    ) -> Self {
        let data = metrics.unwrap_or(&Value::Null);
        let code = number(data, "response_code")
            .or_else(|| http_status.split_whitespace().nth(1)?.parse::<f64>().ok())
            .unwrap_or(0.0) as u16;
        let reason = http_status.splitn(3, ' ').nth(2).unwrap_or("").trim();
        let reason = if reason.is_empty() {
            match code {
                200 => "OK",
                201 => "Created",
                202 => "Accepted",
                204 => "No Content",
                301 => "Moved Permanently",
                302 => "Found",
                304 => "Not Modified",
                400 => "Bad Request",
                401 => "Unauthorized",
                403 => "Forbidden",
                404 => "Not Found",
                405 => "Method Not Allowed",
                409 => "Conflict",
                422 => "Unprocessable Content",
                429 => "Too Many Requests",
                500 => "Internal Server Error",
                502 => "Bad Gateway",
                503 => "Service Unavailable",
                _ => "",
            }
        } else {
            reason
        };
        let status = outcome.map(str::to_owned).unwrap_or_else(|| {
            if code > 0 {
                format!("{code} {reason}").trim().to_owned()
            } else {
                "Completed".into()
            }
        });
        let elapsed_ms = number(data, "time_total")
            .map(|time| time * 1000.0)
            .unwrap_or(elapsed_ms);
        let body_bytes = number(data, "size_download")
            .map(|n| n as u64)
            .unwrap_or(bytes);
        let host = {
            let host = text(data, "urle.host");
            if !host.is_empty() {
                host
            } else {
                text(data, "url_effective")
                    .split("://")
                    .nth(1)
                    .unwrap_or("")
                    .split(['/', '?', '#'])
                    .next()
                    .unwrap_or("")
                    .rsplit('@')
                    .next()
                    .unwrap_or("")
                    .to_owned()
            }
        };
        let secure = text(data, "scheme").eq_ignore_ascii_case("https")
            || text(data, "url_effective").starts_with("https://");
        let mut groups = vec![InfoGroup {
            title: "Connection",
            rows: vec![
                ("HTTP version", reported(text(data, "http_version"))),
                ("Host", reported(host)),
                ("Local address", address(data, "local")),
                ("Remote address", address(data, "remote")),
                (
                    "Redirects",
                    number(data, "num_redirects")
                        .map_or("Unavailable".into(), |n| format!("{n:.0}")),
                ),
            ],
        }];
        if let Some(proxy) = number(data, "proxy_used") {
            groups[0]
                .rows
                .push(("Proxy", if proxy > 0.0 { "Yes" } else { "No" }.into()));
        }
        if secure {
            let certs = text(data, "certs");
            let verification = match number(data, "ssl_verify_result") {
                Some(code) if code != 0.0 => format!("Failed ({code:.0})"),
                Some(_) if number(data, "time_appconnect").is_some_and(|n| n > 0.0) => {
                    "Verified".into()
                }
                _ => "Unavailable".into(),
            };
            groups.push(InfoGroup {
                title: "Security",
                rows: vec![
                    ("TLS protocol", reported(text(data, "tls_version"))),
                    ("Cipher", reported(text(data, "ssl_cipher"))),
                    ("Certificate check", verification),
                    (
                        "Certificate CN",
                        reported(common_name(&certificate(&certs, &["Subject:"]))),
                    ),
                    (
                        "Issuer CN",
                        reported(common_name(&certificate(&certs, &["Issuer:"]))),
                    ),
                    (
                        "Valid from",
                        reported(certificate(
                            &certs,
                            &["Start date:", "Startdate:", "Not Before:"],
                        )),
                    ),
                    (
                        "Valid until",
                        reported(certificate(
                            &certs,
                            &["Expire date:", "Expiredate:", "Not After:"],
                        )),
                    ),
                ],
            });
        }
        let mut timing = vec![];
        for (label, key) in [
            ("DNS lookup", "time_namelookup"),
            ("Connected at", "time_connect"),
            ("TLS ready at", "time_appconnect"),
            ("First byte at", "time_starttransfer"),
        ] {
            if let Some(seconds) = number(data, key)
                && (key != "time_appconnect" || secure)
            {
                timing.push((label, format!("{:.1} ms", seconds * 1000.0)));
            }
        }
        timing.push(("Total", format!("{elapsed_ms:.0} ms")));
        groups.push(InfoGroup {
            title: "Timing",
            rows: timing,
        });
        let mut transfer = vec![("Downloaded", size(body_bytes))];
        for (label, key) in [
            ("Uploaded", "size_upload"),
            ("Response headers", "size_header"),
        ] {
            if let Some(n) = number(data, key) {
                transfer.push((label, size(n as u64)));
            }
        }
        if let Some(speed) = number(data, "speed_download") {
            transfer.push(("Download speed", format!("{}/s", size(speed as u64))));
        }
        let content_type = text(data, "content_type");
        if !content_type.is_empty() {
            transfer.push(("Content type", content_type));
        }
        groups.push(InfoGroup {
            title: "Transfer",
            rows: transfer,
        });
        Self {
            status,
            elapsed_ms,
            body_bytes,
            groups,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_connection_certificates_sizes_and_cumulative_timing_without_inventing_tls() {
        let data = json!({"response_code":200,"http_version":"2","scheme":"HTTPS","url_effective":"https://user:secret@example.test/path?token=hidden","local_ip":"::1","local_port":1234,"remote_ip":"2001:db8::1","remote_port":443,"time_total":0.283,"time_appconnect":0.1,"time_namelookup":0.01,"time_connect":0.03,"time_starttransfer":0.2,"size_download":7946,"size_header":123,"size_upload":42,"speed_download":10000,"num_redirects":2,"ssl_verify_result":0,"certs":"Subject:CN = example.test, O = Example\nIssuer:C = US, CN = Test CA\nStart date:Jan 1 00:00:00 2026 GMT\nExpire date:Jan 1 00:00:00 2027 GMT\nSubject:CN=Intermediate\n"});
        let info = ResponseInfo::capture(Some(&data), "HTTP/2 200", 999.0, 100, None);
        assert_eq!(info.status, "200 OK");
        assert_eq!(info.elapsed_ms, 283.0);
        assert_eq!(info.body_bytes, 7946);
        let rows: Vec<_> = info.groups.iter().flat_map(|group| &group.rows).collect();
        for (label, value) in [
            ("Local address", "[::1]:1234"),
            ("Remote address", "[2001:db8::1]:443"),
            ("Host", "example.test"),
            ("Certificate CN", "example.test"),
            ("Issuer CN", "Test CA"),
            ("Certificate check", "Verified"),
            ("TLS protocol", "Unavailable"),
            ("Cipher", "Unavailable"),
        ] {
            assert!(
                rows.iter()
                    .any(|(key, text)| *key == label && text == value),
                "missing {label}: {value}"
            );
        }
        assert!(!format!("{info:?}").contains("secret"));
        assert!(!format!("{info:?}").contains("hidden"));
        assert_eq!(size(7946), "7.76 KB");
    }

    #[test]
    fn metrics_are_separate_from_body_and_errors_and_missing_data_is_safe() {
        let marker = "\n__metrics__\n";
        let (metrics, error) = split_metrics(
            b"curl: connection failed\r\n__metrics__\r\n{\"response_code\":0}\r\n",
            marker,
        );
        assert_eq!(error, "curl: connection failed");
        assert_eq!(metrics.unwrap()["response_code"], 0);
        let (metrics, error) = split_metrics(b"curl: timeout\n__metrics__\n{unfinished", marker);
        assert!(metrics.is_none());
        assert_eq!(error, "curl: timeout");
        let info = ResponseInfo::capture(None, "HTTP/1.1 404 Not Found", 13.0, 25, None);
        assert_eq!(info.status, "404 Not Found");
        assert_eq!(info.body_bytes, 25);
        let cancelled = ResponseInfo::capture(None, "", 10.0, 0, Some("Cancelled"));
        assert_eq!(cancelled.status, "Cancelled");
    }
}
