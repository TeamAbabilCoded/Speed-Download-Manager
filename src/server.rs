// Local bridge for the browser extension. Listens only on 127.0.0.1.
// Web pages cannot use it: every request needs the custom X-SDM-Client header
// (which forces a CORS preflight that we never approve) and any Origin header
// must belong to a browser extension.

use crate::engine::ReqHeaders;
use serde::Deserialize;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::Duration;

pub const PORT: u16 = 47321;

pub struct BrowserAdd {
    pub url: String,
    pub file_name: Option<String>,
    pub size: Option<u64>,
    pub headers: ReqHeaders,
}

pub enum UiEvent {
    Add(BrowserAdd),
    Show,
}

#[derive(Deserialize)]
struct AddBody {
    url: String,
    #[serde(default)]
    filename: Option<String>,
    #[serde(default)]
    referrer: Option<String>,
    #[serde(default)]
    cookies: Option<String>,
    #[serde(default, rename = "userAgent")]
    user_agent: Option<String>,
    #[serde(default, rename = "fileSize")]
    file_size: Option<f64>,
}

fn json_resp(code: u16, body: String, origin: Option<&str>) -> tiny_http::Response<std::io::Cursor<Vec<u8>>> {
    let mut r = tiny_http::Response::from_string(body)
        .with_status_code(code)
        .with_header(tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).unwrap());
    if let Some(o) = origin {
        if let Ok(h) = tiny_http::Header::from_bytes(&b"Access-Control-Allow-Origin"[..], o.as_bytes()) {
            r = r.with_header(h);
        }
    }
    r
}

/// Returns false when the port is already in use.
pub fn start(
    tx: Sender<UiEvent>,
    ctx: eframe::egui::Context,
    exts: Arc<dyn Fn() -> Vec<String> + Send + Sync>,
) -> bool {
    let server = match tiny_http::Server::http(("127.0.0.1", PORT)) {
        Ok(s) => s,
        Err(_) => return false,
    };
    std::thread::spawn(move || {
        for mut req in server.incoming_requests() {
            let mut origin: Option<String> = None;
            let mut has_client = false;
            for h in req.headers() {
                if h.field.equiv("Origin") {
                    origin = Some(h.value.as_str().to_string());
                }
                if h.field.equiv("X-SDM-Client") {
                    has_client = true;
                }
            }
            let origin_ok = match &origin {
                None => true,
                Some(o) => {
                    o.starts_with("chrome-extension://")
                        || o.starts_with("moz-extension://")
                        || o.starts_with("extension://")
                }
            };
            if !origin_ok || !has_client || *req.method() == tiny_http::Method::Options {
                let _ = req.respond(json_resp(403, "{\"ok\":false}".into(), None));
                continue;
            }
            let o = origin.as_deref();
            let path = req.url().split('?').next().unwrap_or("").to_string();
            match (req.method().clone(), path.as_str()) {
                (tiny_http::Method::Get, "/ping") => {
                    let body = serde_json::json!({
                        "app": "SpeedDownloadManager",
                        "version": env!("CARGO_PKG_VERSION"),
                        "exts": exts(),
                    });
                    let _ = req.respond(json_resp(200, body.to_string(), o));
                }
                (tiny_http::Method::Post, "/add") => {
                    let mut body = String::new();
                    let _ = req.as_reader().take(1_000_000).read_to_string(&mut body);
                    match serde_json::from_str::<AddBody>(&body) {
                        Ok(b) if b.url.starts_with("http://") || b.url.starts_with("https://") => {
                            let ev = BrowserAdd {
                                url: b.url,
                                file_name: b.filename.filter(|s| !s.trim().is_empty()),
                                size: b.file_size.filter(|v| *v > 0.0).map(|v| v as u64),
                                headers: ReqHeaders {
                                    referer: b.referrer.filter(|s| !s.is_empty()),
                                    cookie: b.cookies.filter(|s| !s.is_empty()),
                                    user_agent: b.user_agent.filter(|s| !s.is_empty()),
                                },
                            };
                            let _ = tx.send(UiEvent::Add(ev));
                            ctx.request_repaint();
                            let _ = req.respond(json_resp(200, "{\"ok\":true}".into(), o));
                        }
                        _ => {
                            let _ = req.respond(json_resp(400, "{\"ok\":false}".into(), o));
                        }
                    }
                }
                (tiny_http::Method::Post, "/show") => {
                    let _ = tx.send(UiEvent::Show);
                    ctx.request_repaint();
                    let _ = req.respond(json_resp(200, "{\"ok\":true}".into(), o));
                }
                _ => {
                    let _ = req.respond(json_resp(404, "{\"ok\":false}".into(), o));
                }
            }
        }
    });
    true
}

fn raw_call(method: &str, path: &str) -> Option<String> {
    let mut s = TcpStream::connect_timeout(&([127, 0, 0, 1], PORT).into(), Duration::from_millis(400)).ok()?;
    s.set_read_timeout(Some(Duration::from_millis(800))).ok();
    let req = format!(
        "{} {} HTTP/1.1\r\nHost: 127.0.0.1\r\nX-SDM-Client: app\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        method, path
    );
    s.write_all(req.as_bytes()).ok()?;
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    Some(out)
}

/// Single instance: if another copy is running, ask it to show itself.
pub fn already_running() -> bool {
    match raw_call("GET", "/ping") {
        Some(r) if r.contains("SpeedDownloadManager") => {
            let _ = raw_call("POST", "/show");
            true
        }
        _ => false,
    }
}
