use std::{io::{Read, Write}, net::{TcpListener, TcpStream}, sync::{Arc, Mutex}, time::Duration};
use crate::monitor::{self, Monitor};

pub fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c <= '\u{1f}' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn handle(mut stream: TcpStream, monitor: Arc<Mutex<Monitor>>) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    let mut buf = [0u8; 8192];
    let mut n = 0;
    while n < buf.len() {
        let got = stream.read(&mut buf[n..])?;
        if got == 0 { return Ok(()); }
        n += got;
        if buf[..n].windows(4).any(|w| w == b"\r\n\r\n") { break; }
    }
    let request = String::from_utf8_lossy(&buf[..n]);
    let mut lines = request.lines();
    let first = lines.next().unwrap_or_default();
    let headers: Vec<_> = lines.take_while(|l| !l.is_empty()).collect();
    let header = |name: &str| headers.iter().filter_map(|l| l.split_once(':'))
        .find(|(k,_)| k.eq_ignore_ascii_case(name)).map(|(_,v)| v.trim());
    let host_ok = header("Host") == Some("127.0.0.1:8765") || header("Host") == Some("localhost:8765");
    let origin_ok = header("Origin").map_or(true, |o| o == "http://127.0.0.1:8765" || o == "http://localhost:8765");
    let (status, mime, body) = if !host_ok || !origin_ok {
        ("403 Forbidden", "text/plain", "Forbidden".into())
    } else if first == "GET / HTTP/1.1" {
        ("200 OK", "text/html; charset=utf-8", include_str!("../web/index.html").into())
    } else if first == "GET /dashboard.css HTTP/1.1" {
        ("200 OK", "text/css; charset=utf-8", include_str!("../assets/dashboard.css").into())
    } else if first == "GET /api/processes HTTP/1.1" {
        ("200 OK", "application/json", monitor.lock().unwrap().snapshot())
    } else if first == "GET /api/capabilities HTTP/1.1" {
        ("200 OK", "application/json", format!("{{\"cache\":{}}}", monitor::cache_supported()))
    } else if first.starts_with("POST /api/action?") && header("X-TaskRust") == Some("1") {
        let query = first.split_whitespace().nth(1).unwrap_or_default().trim_start_matches("/api/action?");
        let mut action = "";
        let mut package = "";
        for pair in query.split('&') {
            if let Some((k,v)) = pair.split_once('=') {
                match k { "action" => action = v, "package" => package = v, _ => {} }
            }
        }
        match monitor::action(action, package) {
            Ok(()) => ("200 OK", "text/plain", "Success".into()),
            Err(e) => ("400 Bad Request", "text/plain", e),
        }
    } else { ("404 Not Found", "text/plain", "Not found".into()) };
    write!(stream, "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n{body}", body.len())
}

pub fn serve() -> std::io::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:8765")?;
    let monitor = Arc::new(Mutex::new(Monitor::default()));
    for stream in listener.incoming().flatten() {
        let _ = handle(stream, Arc::clone(&monitor));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test] fn escapes_json() { assert_eq!(super::quote("a\"\n"), "\"a\\\"\\u000a\""); }
}
