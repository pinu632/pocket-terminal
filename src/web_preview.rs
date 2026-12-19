//! Render the captured response, without replaying its HTTP request.
use anyhow::{Result, ensure};

pub fn is_html(headers: &str, body: &str) -> bool {
    // curl includes every redirect's headers. Only the final response determines its type.
    let final_headers = headers.trim().rsplit("\n\n").next().unwrap_or(headers);
    if let Some(content_type) = final_headers.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim()
            .eq_ignore_ascii_case("content-type")
            .then_some(value.trim())
    }) {
        return matches!(
            content_type
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
                .as_str(),
            "text/html" | "application/xhtml+xml"
        );
    }
    let body = body.trim_start_matches('\u{feff}').trim_start();
    ["<!doctype html", "<html", "<head", "<body"]
        .iter()
        .any(|prefix| {
            body.get(..prefix.len())
                .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
        })
}

fn escape_attribute(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '"' => escaped.push_str("&quot;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            _ => escaped.push(ch),
        }
    }
    escaped
}

pub fn document(body: &str, request_url: &str, headers: &str) -> Result<String> {
    ensure!(
        body.len() < 2 * 1024 * 1024,
        "This response is too large for webpage preview. Use Body to view its source."
    );
    let mut base = url::Url::parse(request_url)?;
    ensure!(
        matches!(base.scheme(), "http" | "https"),
        "Preview requires an HTTP or HTTPS URL"
    );
    let blocks: Vec<_> = headers.trim().split("\n\n").collect();
    // Resolve relative assets against the destination after redirects.
    for block in blocks.iter().take(blocks.len().saturating_sub(1)) {
        if let Some(location) = block.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.trim()
                .eq_ignore_ascii_case("location")
                .then_some(value.trim())
        }) {
            let next = base.join(location)?;
            ensure!(
                matches!(next.scheme(), "http" | "https"),
                "Unsupported redirect in preview"
            );
            base = next;
        }
    }
    let _ = base.set_username("");
    let _ = base.set_password(None);
    base.set_fragment(None);
    let content = format!(
        "<!doctype html><meta charset=\"utf-8\"><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src http: https: data:; style-src http: https: 'unsafe-inline'; font-src http: https: data:; script-src 'none'; frame-src 'none'; object-src 'none'; connect-src 'none'; form-action 'none'\"><meta name=\"referrer\" content=\"no-referrer\"><base href=\"{}\">{}",
        escape_attribute(base.as_str()),
        body
    );
    // A sandbox also prevents forms, popups, downloads and navigation of the parent.
    let html = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><style>html,body{{margin:0;width:100%;height:100%;overflow:hidden;background:white}}iframe{{display:block;width:100%;height:100%;border:0}}</style></head><body><iframe title=\"Response preview\" sandbox referrerpolicy=\"no-referrer\" srcdoc=\"{}\"></iframe></body></html>",
        escape_attribute(&content)
    );
    Ok(html)
}

#[cfg(windows)]
#[derive(Default)]
pub struct WebPreview {
    view: Option<wry::WebView>,
    document: std::sync::Arc<std::sync::Mutex<String>>,
    loaded: Option<(uuid::Uuid, u64)>,
    failed: Option<(uuid::Uuid, u64)>,
    bounds: Option<crate::ui::chrome::Rect>,
    visible: bool,
}

#[cfg(windows)]
impl WebPreview {
    pub fn focus_parent(&self) {
        if self.visible
            && let Some(view) = &self.view
        {
            let _ = view.focus_parent();
        }
    }

    pub fn hide(&mut self) {
        if self.visible {
            if let Some(view) = &self.view {
                let _ = view.set_visible(false);
                let _ = view.focus_parent();
            }
            self.visible = false;
        }
    }

    pub fn show(
        &mut self,
        window: &winit::window::Window,
        key: (uuid::Uuid, u64),
        bounds: crate::ui::chrome::Rect,
        body: &str,
        url: &str,
        headers: &str,
    ) -> Result<()> {
        if self.failed == Some(key) {
            return Ok(());
        }
        let result = self.show_inner(window, key, bounds, body, url, headers);
        if result.is_err() {
            self.hide();
            self.failed = Some(key);
        }
        result
    }

    fn show_inner(
        &mut self,
        window: &winit::window::Window,
        key: (uuid::Uuid, u64),
        bounds: crate::ui::chrome::Rect,
        body: &str,
        url: &str,
        headers: &str,
    ) -> Result<()> {
        let rect = wry::Rect {
            position: wry::dpi::PhysicalPosition::new(
                bounds.x.round() as i32,
                bounds.y.round() as i32,
            )
            .into(),
            size: wry::dpi::PhysicalSize::new(
                bounds.width.round().max(1.0) as u32,
                bounds.height.round().max(1.0) as u32,
            )
            .into(),
        };
        if self.loaded != Some(key) {
            let html = document(body, url, headers)?;
            *self.document.lock().unwrap() = html;
            if let Some(view) = &self.view {
                view.reload()?;
            } else {
                use wry::WebViewBuilderExtWindows;
                let mut context = wry::WebContext::new(Some(
                    std::env::temp_dir().join("pocket-terminal-web-preview"),
                ));
                let document = self.document.clone();
                self.view = Some(
                    wry::WebViewBuilder::new_with_web_context(&mut context)
                        .with_custom_protocol("pocket-preview".into(), move |_, request| {
                            let found = request.uri().path() == "/response";
                            wry::http::Response::builder()
                                .status(if found { 200 } else { 404 })
                                .header("Content-Type", "text/html; charset=utf-8")
                                .header("Cache-Control", "no-store")
                                .body(if found {
                                    document.lock().unwrap().clone().into_bytes().into()
                                } else {
                                    Vec::new().into()
                                })
                                .unwrap()
                        })
                        .with_url("pocket-preview://localhost/response")
                        .with_bounds(rect)
                        .with_visible(false)
                        .with_focused(false)
                        .with_incognito(true)
                        .with_javascript_disabled()
                        .with_general_autofill_enabled(false)
                        .with_autoplay(false)
                        .with_devtools(false)
                        .with_browser_accelerator_keys(false)
                        .with_default_context_menus(false)
                        .with_navigation_handler(|url| {
                            matches!(
                                url.as_str(),
                                "about:blank"
                                    | "about:srcdoc"
                                    | "http://pocket-preview.localhost/response"
                                    | "pocket-preview://localhost/response"
                            )
                        })
                        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
                        .with_download_started_handler(|_, _| false)
                        .with_permission_handler(|_| wry::PermissionResponse::Deny)
                        .build_as_child(window)?,
                );
            }
            self.loaded = Some(key);
            self.failed = None;
        }
        let view = self.view.as_ref().unwrap();
        if self.bounds != Some(bounds) {
            view.set_bounds(rect)?;
            self.bounds = Some(bounds);
        }
        if !self.visible {
            view.set_visible(true)?;
            self.visible = true;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_html_using_final_headers_or_document() {
        assert!(is_html(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\n\n",
            "<h1>Hello</h1>"
        ));
        assert!(!is_html(
            "Content-Type: text/html\n\nContent-Type: application/json\n\n",
            "{}"
        ));
        assert!(is_html("", " \n<!DOCTYPE HTML><html></html>"));
        assert!(!is_html("Content-Type: application/json", "\"<html>\""));
    }

    #[test]
    fn preview_preserves_html_and_resolves_redirects_without_credentials() {
        let body = "<h1>Hello</h1><img src=\"picture.png\"><script>alert(1)</script>";
        let html = document(body, "https://user:secret@example.test/start", "HTTP/1.1 302 Found\r\nLocation: /pages/view\n\nHTTP/1.1 200 OK\r\nContent-Type: text/html\n\n").unwrap();
        assert!(html.contains("https://example.test/pages/view"));
        assert!(!html.contains("secret"));
        assert!(html.contains("sandbox referrerpolicy"));
        assert!(html.contains("script-src 'none'"));
        assert!(html.contains("&lt;h1&gt;Hello&lt;/h1&gt;"));
        assert!(!html.contains("<script>"));
        assert!(document("hi", "file:///C:/test.html", "").is_err());
        assert!(document(&"x".repeat(2 * 1024 * 1024), "https://example.test", "").is_err());
    }
}

#[cfg(all(test, windows))]
#[path = "web_preview_tests.rs"]
mod native_tests;
