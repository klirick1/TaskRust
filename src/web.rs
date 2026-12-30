use std::{io::{Read, Write}, net::{TcpListener, TcpStream}, process::Command, sync::{Arc, Mutex}, time::{Duration, Instant}};
use crate::monitor::{self, Monitor};
use crate::lan::Lan;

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

#[derive(Default)]
struct ProcessSnapshot {
    body: Option<String>,
    requested: Option<Instant>,
    sampled: Option<Instant>,
}

fn handle(mut stream: TcpStream, monitor: Arc<Mutex<Monitor>>, system: Arc<Mutex<Monitor>>, processes: Arc<Mutex<ProcessSnapshot>>, lan: Arc<Mutex<Lan>>) -> std::io::Result<()> {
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
    let peer = stream.peer_addr()?;
    let local = peer.ip().is_loopback();
    let address = format!("{}:8767", stream.local_addr()?.ip());
    let host = header("Host").unwrap_or_default();
    let host_ok = if local { host == "127.0.0.1:8767" || host == "localhost:8767" }
        else { host == address && lan.lock().unwrap().enabled };
    let origin_ok = header("Origin").map_or(true, |o| o == format!("http://{host}"));
    let authorized = local || lan.lock().unwrap().authorized(header("Cookie").unwrap_or_default());
    let mut cookie = None;
    let (status, mime, body) = if !host_ok || !origin_ok {
        ("403 Forbidden", "text/plain", "Forbidden".into())
    } else if first == "GET /dashboard.css HTTP/1.1" {
        ("200 OK", "text/css; charset=utf-8", include_str!("../assets/dashboard.css").into())
    } else if !authorized && first == "GET / HTTP/1.1" {
        ("200 OK", "text/html; charset=utf-8", include_str!("../web/login.html").into())
    } else if !local && first == "POST /api/login HTTP/1.1" {
        match lan.lock().unwrap().login(peer.ip(), header("X-TaskRust-Pin").unwrap_or_default()) {
            Ok(token) => { cookie = Some(format!("taskrust_session={token}; HttpOnly; SameSite=Strict; Path=/; Max-Age=3600")); ("200 OK", "text/plain", "Authenticated".into()) }
            Err(e) => ("403 Forbidden", "text/plain", e.into()),
        }
    } else if !authorized {
        ("401 Unauthorized", "text/plain", "Login required".into())
    } else if first.starts_with("GET /api/devices?") {
        let query = first.split_whitespace().nth(1).unwrap_or_default().trim_start_matches("/api/devices?");
        let mut action = ""; let mut address = "";
        for pair in query.split('&') {
            if let Some((k,v)) = pair.split_once('=') {
                match k { "action" => action = v, "address" => address = v, _ => {} }
            }
        }
        let result = if matches!(action, "list" | "info" | "system" | "processes" | "caches") {
            crate::devices::request(action, address, "")
        } else { Err("Invalid read action".into()) };
        match result {
            Ok(body) => ("200 OK", if matches!(action, "info" | "system" | "caches" | "processes") { "application/json" } else { "text/plain" }, body),
            Err(e) => ("400 Bad Request", "text/plain", e),
        }
    } else if first.starts_with("POST /api/devices?") && header("X-TaskRust") == Some("1") {
        let query = first.split_whitespace().nth(1).unwrap_or_default().trim_start_matches("/api/devices?");
        let mut action = ""; let mut address = ""; let mut package = "";
        for pair in query.split('&') {
            if let Some((k,v)) = pair.split_once('=') {
                match k { "action" => action = v, "address" => address = v, "package" => package = v, _ => {} }
            }
        }
        let result = if matches!(action, "stop" | "info-app") {
            crate::devices::manage(action, address, package)
        } else { crate::devices::request(action, address, header("X-TaskRust-Pin").unwrap_or_default()) };
        match result { Ok(body) => ("200 OK", "text/plain", body), Err(e) => ("400 Bad Request", "text/plain", e) }
    } else if first.contains("/api/devices") {
        ("403 Forbidden", "text/plain", "Invalid device request".into())
    } else if local && first == "GET /api/lan HTTP/1.1" {
        ("200 OK", "application/json", format!("{{\"enabled\":{}}}", lan.lock().unwrap().enabled))
    } else if local && first.starts_with("POST /api/lan?") && header("X-TaskRust") == Some("1") {
        let query = first.split_whitespace().nth(1).unwrap_or_default().trim_start_matches("/api/lan?");
        let mut enabled = None;
        let pin = header("X-TaskRust-Pin").unwrap_or_default();
        for pair in query.split('&') { if let Some((k,v)) = pair.split_once('=') { if k == "enabled" { enabled = match v { "1" => Some(true), "0" => Some(false), _ => None }; } } }
        match enabled.ok_or_else(|| "Invalid enabled setting".to_owned()).and_then(|v| lan.lock().unwrap().configure(v, pin)) {
            Ok(()) => ("200 OK", "text/plain", "LAN settings saved".into()),
            Err(e) => ("400 Bad Request", "text/plain", e),
        }
    } else if !local && (first.starts_with("POST /api/lan") || first.starts_with("GET /api/lan")) {
        ("403 Forbidden", "text/plain", "Local access required".into())
    } else if first == "GET / HTTP/1.1" {
        ("200 OK", "text/html; charset=utf-8", include_str!("../web/index.html").into())
    } else if first == "GET /api/processes HTTP/1.1" {
        let mut snapshot = processes.lock().unwrap();
        snapshot.requested = Some(Instant::now());
        match (&snapshot.body, snapshot.sampled) {
            (Some(body), Some(t)) if t.elapsed() < Duration::from_secs(30) =>
                ("200 OK", "application/json", body.clone()),
            _ => ("503 Service Unavailable", "text/plain", "Process list is loading".into()),
        }
    } else if first == "GET /api/cache HTTP/1.1" {
        ("200 OK", "application/json", monitor.lock().unwrap().cache_list())
    } else if first == "GET /api/system HTTP/1.1" {
        ("200 OK", "application/json", system.lock().unwrap().system_usage())
    } else if first == "GET /api/version HTTP/1.1" {
        match std::fs::read_to_string("/data/adb/modules/taskrust/module.prop") {
            Ok(props) => {
                let value = |key: &str| props.lines().find_map(|l| l.strip_prefix(key));
                match (value("version="), value("versionCode=").and_then(|v| v.parse::<u32>().ok())) {
                    (Some(version), Some(code)) => ("200 OK", "application/json", format!("{{\"version\":{},\"versionCode\":{code}}}", quote(version))),
                    _ => ("500 Internal Server Error", "text/plain", "Invalid module metadata".into()),
                }
            }
            Err(_) => ("500 Internal Server Error", "text/plain", "Installed version unavailable".into()),
        }
    } else if first == "GET /api/capabilities HTTP/1.1" {
        ("200 OK", "application/json", format!("{{\"local\":{local}}}"))
    } else if first == "GET /api/update/check HTTP/1.1" {
        let result = Command::new("curl").args(["--fail", "--location", "--silent", "--proto", "=https",
            "--proto-redir", "=https", "--max-time", "15",
            "https://api.github.com/repos/klirick1/TaskRust/releases/latest"]).output();
        let tag = result.ok().filter(|o| o.status.success()).and_then(|o| {
            let json = String::from_utf8(o.stdout).ok()?;
            let rest = json.split_once("\"tag_name\"")?.1.split_once(':')?.1.trim_start();
            let tag = rest.strip_prefix('"')?.split_once('"')?.0;
            valid_version(tag).then(|| tag.to_owned())
        });
        match tag {
            Some(v) => ("200 OK", "text/plain", v),
            None => ("502 Bad Gateway", "text/plain", "Unable to check GitHub".into()),
        }
    } else if first == "GET /api/update/status HTTP/1.1" {
        ("200 OK", "text/plain", std::fs::read_to_string("/data/adb/taskrust/update-status").unwrap_or_else(|_| "Idle".into()))
    } else if first.starts_with("POST /api/update/install?") && header("X-TaskRust") == Some("1") {
        let version = first.split_whitespace().nth(1).unwrap_or_default().trim_start_matches("/api/update/install?");
        if !is_newer_than_installed(version) {
            ("400 Bad Request", "text/plain", "Version is invalid or not newer than installed".into())
        } else {
            let result = Command::new("sh").arg("/data/adb/modules/taskrust/web-update.sh")
                .arg(version).spawn();
            match result {
                Ok(_) => ("200 OK", "text/plain", "Update started".into()),
                Err(e) => ("500 Internal Server Error", "text/plain", e.to_string()),
            }
        }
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
            Ok(()) => {
                if action == "cache" { monitor.lock().unwrap().invalidate_cache(); }
                ("200 OK", "text/plain", "Success".into())
            }
            Err(e) => ("400 Bad Request", "text/plain", e),
        }
    } else { ("404 Not Found", "text/plain", "Not found".into()) };
    let cookie_header = cookie.map_or_else(String::new, |c| format!("Set-Cookie: {c}\r\n"));
    write!(stream, "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\n{cookie_header}Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nConnection: close\r\n\r\n{body}", body.len())
}

fn valid_version(s: &str) -> bool {
    s.len() <= 24 && s.strip_prefix('v').map_or(false, |v| {
        v.split('.').count() == 3 && v.split('.').all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit()))
    })
}

fn version_parts(s: &str) -> Option<[u32; 3]> {
    if !valid_version(s) { return None; }
    let mut parts = s[1..].split('.').map(str::parse::<u32>);
    Some([parts.next()?.ok()?, parts.next()?.ok()?, parts.next()?.ok()?])
}

fn is_newer_than_installed(candidate: &str) -> bool {
    let installed = std::fs::read_to_string("/data/adb/modules/taskrust/module.prop").ok()
        .and_then(|p| p.lines().find_map(|l| l.strip_prefix("version=").and_then(version_parts)));
    matches!((version_parts(candidate), installed), (Some(a), Some(b)) if a > b)
}

pub fn serve() -> std::io::Result<()> {
    let listener = TcpListener::bind("0.0.0.0:8767")?;
    let monitor = Arc::new(Mutex::new(Monitor::default()));
    let system = Arc::new(Mutex::new(Monitor::default()));
    let processes = Arc::new(Mutex::new(ProcessSnapshot {
        requested: Some(Instant::now()), ..Default::default()
    }));
    let worker_monitor = Arc::clone(&monitor);
    let worker_processes = Arc::clone(&processes);
    std::thread::spawn(move || loop {
        let active = worker_processes.lock().unwrap().requested
            .map_or(false, |t| t.elapsed() < Duration::from_secs(30));
        if active {
            let body = worker_monitor.lock().unwrap().snapshot();
            let mut state = worker_processes.lock().unwrap();
            state.body = Some(body);
            state.sampled = Some(Instant::now());
        }
        std::thread::sleep(Duration::from_secs(3));
    });
    let lan = Arc::new(Mutex::new(Lan::load()));
    for stream in listener.incoming().flatten() {
        let (monitor, system, processes, lan) = (Arc::clone(&monitor), Arc::clone(&system), Arc::clone(&processes), Arc::clone(&lan));
        std::thread::spawn(move || { let _ = handle(stream, monitor, system, processes, lan); });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test] fn compares_version_components() {
        assert!(super::version_parts("v0.1.10") > super::version_parts("v0.1.9"));
        assert!(super::version_parts("v0.1.bad").is_none());
    }
    #[test] fn escapes_json() { assert_eq!(super::quote("a\"\n"), "\"a\\\"\\u000a\""); }
}
