//! Dev only: serves the app's commands over local HTTP so the real frontend
//! can run in a headless browser (screenshots, UI checks). Not shipped.
//! POST http://127.0.0.1:1421/ {"cmd": "...", "args": {...}}

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;

fn main() {
    if let Some(code) = lfm_core::maybe_run_probe_child() {
        std::process::exit(code);
    }
    let l = TcpListener::bind("127.0.0.1:1421").expect("bind 127.0.0.1:1421");
    eprintln!("devbridge listening on 127.0.0.1:1421 (HOME={})", std::env::var("HOME").unwrap_or_default());
    for s in l.incoming().flatten() {
        let mut r = BufReader::new(s.try_clone().unwrap());
        let mut line = String::new();
        let _ = r.read_line(&mut line);
        let method = line.split_whitespace().next().unwrap_or("").to_string();
        let mut len = 0usize;
        loop {
            let mut h = String::new();
            if r.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
                break;
            }
            if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                len = v.trim().parse().unwrap_or(0);
            }
        }
        let mut body = vec![0; len];
        let _ = r.read_exact(&mut body);
        let out = if method == "OPTIONS" {
            String::new()
        } else {
            let req: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
            let cmd = req["cmd"].as_str().unwrap_or("").to_string();
            let res = tauri::async_runtime::block_on(lfm_app_lib::dispatch(&cmd, req["args"].clone()));
            eprintln!("{cmd} -> {}", if res.is_ok() { "ok" } else { "error" });
            match res {
                Ok(v) => serde_json::json!({ "ok": v }).to_string(),
                Err(e) => serde_json::json!({ "error": e }).to_string(),
            }
        };
        let mut s = s;
        let _ = write!(
            s,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Headers: content-type\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            out.len(),
            out
        );
    }
}
