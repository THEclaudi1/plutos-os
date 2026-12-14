//! Pikko OS migration assistant: one window, five steps. The page is served
//! from inside the program over the `pikko` scheme (nothing is loaded from
//! the network and the page may not fetch anything); everything that touches
//! the PC is a `WinCall` handled in Rust.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod bridge;
mod bundle;
mod host;
mod net;
mod probe;
mod ps;
mod real;

use bridge::{Envelope, Session};
use host::{Host, Progress};
use real::RealHost;
use std::borrow::Cow;
use std::sync::{Arc, Mutex};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use wry::WebViewBuilder;
use wry::http::{Request, Response};

/// Windows serves custom schemes as `http://<scheme>.localhost`.
#[cfg(windows)]
const ORIGIN: &str = "http://pikko.localhost/";
#[cfg(not(windows))]
const ORIGIN: &str = "pikko://localhost/";

/// Everything the page may load, and nothing else. The policy keeps the page
/// from any network request of its own.
const CSP: &str = "default-src 'self'; connect-src 'none'";

const ASSETS: &[(&str, &[u8], &str)] = &[
    ("index.html", include_bytes!("../../ui/index.html"), "text/html; charset=utf-8"),
    ("app.js", include_bytes!("../../ui/app.js"), "text/javascript; charset=utf-8"),
    ("bridge.js", include_bytes!("../../ui/bridge.js"), "text/javascript; charset=utf-8"),
    ("style.css", include_bytes!("../../ui/style.css"), "text/css; charset=utf-8"),
    ("tokens.css", include_bytes!("../../ui/tokens.css"), "text/css; charset=utf-8"),
    ("base.css", include_bytes!("../../ui/base.css"), "text/css; charset=utf-8"),
    ("hc.css", include_bytes!("../../ui/hc.css"), "text/css; charset=utf-8"),
];

enum UserEvent {
    Script(String),
}

fn serve(req: &Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let path = req.uri().path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    let (status, body, mime): (u16, Cow<'static, [u8]>, &str) = match ASSETS.iter().find(|a| a.0 == path) {
        Some((_, bytes, mime)) => (200, Cow::Borrowed(*bytes), *mime),
        None => (404, Cow::Borrowed(&b"not found"[..]), "text/plain"),
    };
    Response::builder()
        .status(status)
        .header("Content-Type", mime)
        .header("Content-Security-Policy", CSP)
        .header("Cache-Control", "no-store")
        .body(body)
        .unwrap()
}

fn main() {
    let host = Arc::new(RealHost::new());
    let session = Arc::new(Mutex::new(Session::default()));

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let window = WindowBuilder::new()
        .with_title("Plutos OS: move to Plutos")
        .with_inner_size(LogicalSize::new(960.0, 700.0))
        .with_min_inner_size(LogicalSize::new(720.0, 560.0))
        .build(&event_loop)
        .expect("window");

    let ipc_proxy = proxy.clone();
    let built = WebViewBuilder::new()
        .with_custom_protocol("pikko".into(), |_id, req| serve(&req))
        .with_url(format!("{ORIGIN}index.html"))
        // Only our own page, and only from our own origin, may call the host.
        .with_navigation_handler(|url| url.starts_with(ORIGIN))
        .with_new_window_req_handler(|_url, _features| wry::NewWindowResponse::Deny)
        .with_devtools(false)
        .with_ipc_handler(move |req: Request<String>| {
            if !req.uri().to_string().starts_with(ORIGIN) {
                return;
            }
            let body = req.into_body();
            let (host, session, proxy) = (host.clone(), session.clone(), ipc_proxy.clone());
            std::thread::spawn(move || dispatch(&body, &*host, &session, &proxy));
        })
        .build(&window);

    let webview = match built {
        Ok(w) => w,
        Err(_) => {
            webview2_missing();
            return;
        }
    };

    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(UserEvent::Script(js)) => {
                let _ = webview.evaluate_script(&js);
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => *flow = ControlFlow::Exit,
            _ => {}
        }
    });
}

/// Handles one message from the page on its own thread. Only one call runs
/// at a time (the session lock), so a disk is never touched twice at once.
fn dispatch(body: &str, host: &dyn Host, session: &Mutex<Session>, proxy: &tao::event_loop::EventLoopProxy<UserEvent>) {
    let send = |js: String| {
        let _ = proxy.send_event(UserEvent::Script(js));
    };
    let env: Envelope = match bridge::parse(body) {
        Ok(e) => e,
        Err(words) => {
            let id = serde_json::from_str::<serde_json::Value>(body).ok().and_then(|v| v.get("id")?.as_u64()).unwrap_or(0);
            send(format!("window.__pikkoReply({id},{})", serde_json::json!({"type":"Refused","words":words})));
            return;
        }
    };
    let id = env.id;
    let progress = |p: Progress| {
        if let Ok(json) = serde_json::to_string(&p) {
            send(format!("window.__pikkoProgress({id},{json})"));
        }
    };
    let reply = {
        let mut s = session.lock().unwrap_or_else(|e| e.into_inner());
        s.handle(env.call, host, &progress)
    };
    let json = serde_json::to_string(&reply).unwrap_or_else(|_| r#"{"type":"Refused","words":"Something went wrong."}"#.into());
    send(format!("window.__pikkoReply({id},{json})"));
}

const WEBVIEW2_WORDS: &str = "This assistant needs the Microsoft Edge WebView2 Runtime, and this PC does not have it. \
Please install it from Microsoft's download page named \"Microsoft Edge WebView2 Runtime\" (search for that name), then open this program again. \
Nothing was changed on your PC.";

#[cfg(windows)]
fn webview2_missing() {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_OK, MessageBoxW};
    use windows::core::HSTRING;
    unsafe {
        MessageBoxW(None, &HSTRING::from(WEBVIEW2_WORDS), &HSTRING::from("Plutos OS"), MB_OK | MB_ICONINFORMATION);
    }
}

#[cfg(not(windows))]
fn webview2_missing() {
    eprintln!("{WEBVIEW2_WORDS}");
}
