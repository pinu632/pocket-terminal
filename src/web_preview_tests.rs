use super::*;
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    platform::windows::EventLoopBuilderExtWindows,
    window::{Window, WindowId},
};

#[test]
#[ignore = "requires Windows desktop and WebView2; run separately"]
fn native_html_preview_loads_assets_resizes_and_reuses_the_captured_response() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}/assets/page", listener.local_addr().unwrap());
    let paths = Arc::new(Mutex::new(Vec::<String>::new()));
    let stop = Arc::new(AtomicBool::new(false));
    let server_paths = paths.clone();
    let server_stop = stop.clone();
    let server = std::thread::spawn(move || {
        let start = Instant::now();
        while !server_stop.load(Ordering::Relaxed) && start.elapsed() < Duration::from_secs(25) {
            if let Ok((mut stream, _)) = listener.accept() {
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut bytes = [0; 4096];
                let count = stream.read(&mut bytes).unwrap_or(0);
                let request = String::from_utf8_lossy(&bytes[..count]);
                let path = request.split_whitespace().nth(1).unwrap_or("").to_string();
                let (mime, body) = if path.ends_with(".css") {
                    ("text/css", "h1 { color: rgb(20, 120, 80); }")
                } else {
                    (
                        "image/svg+xml",
                        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\"><rect width=\"10\" height=\"10\" fill=\"red\"/></svg>",
                    )
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                server_paths.lock().unwrap().push(path);
            } else {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    });

    struct Test {
        preview: WebPreview,
        window: Option<Window>,
        proxy: EventLoopProxy<String>,
        paths: Arc<Mutex<Vec<String>>>,
        url: String,
        id: uuid::Uuid,
        start: Instant,
        pending: bool,
        next_query: Instant,
        phase: u8,
    }
    impl ApplicationHandler<String> for Test {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            let window = event_loop
                .create_window(
                    Window::default_attributes()
                        .with_visible(false)
                        .with_title("Webpage preview test"),
                )
                .unwrap();
            let bounds = crate::ui::chrome::Rect {
                x: 20.0,
                y: 60.0,
                width: 600.0,
                height: 300.0,
            };
            self.preview.show(&window, (self.id, 1), bounds,
                "<link rel=\"stylesheet\" href=\"site.css\"><h1>Captured response</h1><img src=\"logo.svg\"><script>new Image().src='/executed'</script>",
                &self.url, "Content-Type: text/html").unwrap();
            self.window = Some(window);
        }
        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
        fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
            assert!(
                self.start.elapsed() < Duration::from_secs(20),
                "Browser preview timed out; requests: {:?}",
                self.paths.lock().unwrap()
            );
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                Instant::now() + Duration::from_millis(100),
            ));
            if self.pending || Instant::now() < self.next_query {
                return;
            }
            let Some(view) = &self.preview.view else {
                return;
            };
            let proxy = self.proxy.clone();
            self.pending = true;
            self.next_query = Instant::now() + Duration::from_millis(100);
            view.evaluate_script_with_callback("(() => { const f = document.querySelector('iframe'); return f ? [f.srcdoc, f.getAttribute('sandbox'), f.getBoundingClientRect().width, f.getBoundingClientRect().height] : null; })()", move |value| { let _ = proxy.send_event(value); }).unwrap();
        }
        fn user_event(&mut self, event_loop: &ActiveEventLoop, value: String) {
            self.pending = false;
            if value.is_empty() {
                return;
            }
            let data: serde_json::Value = serde_json::from_str(&value).unwrap();
            let Some(source) = data[0].as_str() else {
                return;
            };
            assert_eq!(data[1], "", "The response must remain sandboxed");
            if self.phase == 0 {
                if !source.contains("Captured response") {
                    return;
                }
                let paths = self.paths.lock().unwrap().clone();
                if !paths.iter().any(|p| p == "/assets/site.css")
                    || !paths.iter().any(|p| p == "/assets/logo.svg")
                {
                    return;
                }
                assert!(
                    !paths
                        .iter()
                        .any(|p| p == "/assets/page" || p == "/executed")
                );
                let bounds = crate::ui::chrome::Rect {
                    x: 40.0,
                    y: 90.0,
                    width: 500.0,
                    height: 240.0,
                };
                let window = self.window.as_ref().unwrap();
                self.preview.hide();
                assert!(!self.preview.visible);
                self.preview
                    .show(
                        window,
                        (self.id, 1),
                        bounds,
                        "must not replace cached HTML",
                        &self.url,
                        "",
                    )
                    .unwrap();
                let actual = self.preview.view.as_ref().unwrap().bounds().unwrap();
                assert_eq!(
                    actual.position.to_physical::<i32>(1.0),
                    wry::dpi::PhysicalPosition::new(40, 90)
                );
                assert_eq!(
                    actual.size.to_physical::<u32>(1.0),
                    wry::dpi::PhysicalSize::new(500, 240)
                );
                self.preview
                    .show(
                        window,
                        (self.id, 2),
                        bounds,
                        "<h1>Updated response</h1>",
                        &self.url,
                        "",
                    )
                    .unwrap();
                self.phase = 1;
            } else if source.contains("Updated response") {
                let scale = self.window.as_ref().unwrap().scale_factor();
                assert!((data[2].as_f64().unwrap() - 500.0 / scale).abs() < 1.0);
                assert!((data[3].as_f64().unwrap() - 240.0 / scale).abs() < 1.0);
                self.preview = Default::default();
                self.window.take();
                event_loop.exit();
            }
        }
    }
    let mut builder = EventLoop::<String>::with_user_event();
    builder.with_any_thread(true);
    let event_loop = builder.build().unwrap();
    let mut test = Test {
        preview: Default::default(),
        window: None,
        proxy: event_loop.create_proxy(),
        paths,
        url,
        id: uuid::Uuid::new_v4(),
        start: Instant::now(),
        pending: false,
        next_query: Instant::now(),
        phase: 0,
    };
    event_loop.run_app(&mut test).unwrap();
    assert_eq!(test.phase, 1);
    stop.store(true, Ordering::Relaxed);
    server.join().unwrap();
}
