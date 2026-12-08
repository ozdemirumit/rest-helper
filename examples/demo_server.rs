//! Kimlik doğrulama denemeleri için küçük bir yerel test sunucusu.
//!
//! Çalıştırma: `cargo run --example demo_server` → http://127.0.0.1:8088
//!
//! Uç noktalar:
//!   GET  /public              → herkese açık
//!   POST /login               → JSON ya da form: username=admin, password=secret → {"access_token": ...}
//!   GET  /me                  → Authorization: Bearer <token> gerekir
//!   GET  /basic               → Basic admin:secret gerekir
//!   GET  /apikey              → X-API-Key: demo-key-123 başlığı ya da ?api_key=demo-key-123
//!   *    /echo                → isteği (yöntem, başlıklar, gövde) geri döndürür
#![allow(dead_code)]

use tiny_http::{Header, Response, Server};

pub const USER: &str = "admin";
pub const PASS: &str = "secret";
pub const TOKEN: &str = "demo-token-7f3a9c";
pub const API_KEY: &str = "demo-key-123";

fn json(status: u16, body: serde_json::Value) -> Response<std::io::Cursor<Vec<u8>>> {
    Response::from_string(body.to_string())
        .with_status_code(status)
        .with_header(Header::from_bytes("Content-Type", "application/json").unwrap())
}

fn header<'a>(req: &'a tiny_http::Request, name: &str) -> Option<&'a str> {
    req.headers()
        .iter()
        .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str())
}

fn handle(mut req: tiny_http::Request) {
    let mut body = String::new();
    let _ = req.as_reader().read_to_string(&mut body);
    let url = req.url().to_owned();
    let (path, query) = url.split_once('?').unwrap_or((&url, ""));
    let unauthorized = || json(401, serde_json::json!({"error": "unauthorized"}));

    let resp = match path {
        "/public" => json(200, serde_json::json!({"message": "herkese açık uç nokta"})),
        "/login" => {
            let ct = header(&req, "Content-Type").unwrap_or("");
            let (u, p) = if ct.contains("json") {
                let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
                (
                    v["username"].as_str().unwrap_or("").to_owned(),
                    v["password"].as_str().unwrap_or("").to_owned(),
                )
            } else {
                let mut u = String::new();
                let mut p = String::new();
                for pair in body.split('&') {
                    if let Some((k, v)) = pair.split_once('=') {
                        let v = urlencoding::decode(v)
                            .map(|s| s.into_owned())
                            .unwrap_or_default();
                        match k {
                            "username" => u = v,
                            "password" => p = v,
                            _ => {}
                        }
                    }
                }
                (u, p)
            };
            if u == USER && p == PASS {
                json(
                    200,
                    serde_json::json!({"access_token": TOKEN, "token_type": "Bearer", "expires_in": 3600}),
                )
            } else {
                json(401, serde_json::json!({"error": "invalid_credentials"}))
            }
        }
        "/me" => match header(&req, "Authorization") {
            Some(v) if v == format!("Bearer {TOKEN}") => {
                json(200, serde_json::json!({"user": USER, "role": "admin"}))
            }
            _ => unauthorized(),
        },
        "/basic" => {
            use base64::Engine as _;
            let expected = format!(
                "Basic {}",
                base64::engine::general_purpose::STANDARD.encode(format!("{USER}:{PASS}"))
            );
            if header(&req, "Authorization") == Some(expected.as_str()) {
                json(200, serde_json::json!({"user": USER, "auth": "basic"}))
            } else {
                unauthorized().with_header(
                    Header::from_bytes("WWW-Authenticate", "Basic realm=\"demo\"").unwrap(),
                )
            }
        }
        "/apikey" => {
            let ok = header(&req, "X-API-Key") == Some(API_KEY)
                || query
                    .split('&')
                    .any(|kv| kv == format!("api_key={API_KEY}"));
            if ok {
                json(200, serde_json::json!({"auth": "api-key"}))
            } else {
                json(403, serde_json::json!({"error": "forbidden"}))
            }
        }
        "/echo" => {
            let headers: serde_json::Map<String, serde_json::Value> = req
                .headers()
                .iter()
                .map(|h| (h.field.as_str().to_string(), h.value.as_str().into()))
                .collect();
            json(
                200,
                serde_json::json!({
                    "method": req.method().as_str(),
                    "url": url,
                    "headers": headers,
                    "body": body,
                }),
            )
        }
        _ => json(404, serde_json::json!({"error": "not found"})),
    };
    let _ = req.respond(resp);
}

/// Sunucuyu arka planda başlatır, `http://adres` döndürür.
pub fn spawn(addr: &str) -> String {
    let server = Server::http(addr).expect("sunucu başlatılamadı");
    let base = format!("http://{}", server.server_addr().to_ip().unwrap());
    std::thread::spawn(move || {
        for req in server.incoming_requests() {
            handle(req);
        }
    });
    base
}

fn main() {
    let base = spawn("127.0.0.1:8088");
    println!("Demo sunucu: {base}");
    println!("  Kullanıcı: {USER} / Parola: {PASS}");
    println!("  POST {base}/login  →  token: {TOKEN}");
    println!(
        "  GET  {base}/me (Bearer), {base}/basic (Basic), {base}/apikey (X-API-Key: {API_KEY})"
    );
    loop {
        std::thread::park();
    }
}
