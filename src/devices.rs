use std::{process::{Command, Stdio}, time::{Duration, Instant}, sync::atomic::{AtomicU64, Ordering}};
use std::{collections::HashMap, sync::{Mutex, OnceLock}};

static JOBS: OnceLock<Mutex<HashMap<u64, (String, String)>>> = OnceLock::new();
static JOB_ID: AtomicU64 = AtomicU64::new(1);
static CACHE_DIAGNOSTIC: OnceLock<Mutex<String>> = OnceLock::new();
fn diagnostic() -> &'static Mutex<String> { CACHE_DIAGNOSTIC.get_or_init(Default::default) }
pub fn cache_diagnostic() -> String { diagnostic().lock().unwrap().clone() }
fn jobs() -> &'static Mutex<HashMap<u64, (String, String)>> { JOBS.get_or_init(Default::default) }

pub fn start_cache(address: &str, package: &str) -> Result<u64, String> {
    if !endpoint(address) || !crate::monitor::package_valid(package) { return Err("Invalid device or package".into()); }
    let key = format!("{address}/{package}");
    let id = JOB_ID.fetch_add(1, Ordering::Relaxed);
    {
        let mut jobs = jobs().lock().unwrap();
        if jobs.values().any(|(k, state)| k == &key && state == "Clearing") {
            return Err("Cache clearing already running".into());
        }
        if jobs.len() >= 128 { jobs.retain(|_, (_, state)| state == "Clearing"); }
        if jobs.len() >= 128 { return Err("Too many jobs".into()); }
        jobs.insert(id, (key.clone(), "Clearing".into()));
    }
    let address = address.to_owned(); let package = package.to_owned();
    std::thread::spawn(move || {
        let start = Instant::now();
        let result = manage("cache", &address, &package);
        let detail = match &result { Ok(out) => format!("Completed: {}", out.trim()), Err(e) => format!("Failed: {e}") };
        let detail: String = detail.chars().take(1200).collect();
        *diagnostic().lock().unwrap() = format!("Job {id} | {address} | {package} | {} ms | {detail}", start.elapsed().as_millis());
        let state = match result { Ok(_) => "Completed".into(), Err(e) => format!("Failed: {e}") };
        jobs().lock().unwrap().insert(id, (key, state));
    });
    Ok(id)
}

pub fn job_status(id: u64) -> Option<String> {
    jobs().lock().unwrap().get(&id).map(|(_, state)| state.clone())
}

const ADB: &str = "/data/adb/modules/taskrust/bin/adb";
const HOME: &str = "/data/adb/taskrust/adb";

fn run(args: &[&str]) -> Result<String, String> {
    run_with_timeout(args, Duration::from_secs(20))
}

fn run_with_timeout(args: &[&str], timeout: Duration) -> Result<String, String> {
    std::fs::create_dir_all(HOME).map_err(|e| e.to_string())?;
    // An ADB server may inherit stdout/stderr. Pipes would remain open after
    // the client exits, blocking output() indefinitely. Use private files.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let stdout = format!("{HOME}/out-{}-{id}", std::process::id());
    let stderr = format!("{HOME}/err-{}-{id}", std::process::id());
    use std::os::unix::fs::OpenOptionsExt;
    let create = |path: &str| std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path);
    let result = (|| -> Result<String, String> {
        let out = create(&stdout).map_err(|e| e.to_string())?;
        let err = create(&stderr).map_err(|e| e.to_string())?;
        let mut child = Command::new(ADB).env("HOME", HOME).env("TMPDIR", HOME)
            .args(["-P", "15037"]).args(args).stdin(Stdio::null())
            .stdout(out).stderr(err).spawn().map_err(|e| e.to_string())?;
        let start = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? { break status; }
            if start.elapsed() >= timeout {
                let _ = child.kill(); let _ = child.wait();
                return Err(format!("ADB command timed out | stdout={} | stderr={}", preview(&stdout), preview(&stderr)));
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let output = std::fs::read_to_string(&stdout).map_err(|e| e.to_string())?;
        if !status.success() {
            let error = std::fs::read_to_string(&stderr).unwrap_or_default();
            return Err(if error.trim().is_empty() { "ADB command failed".into() } else { error.trim().into() });
        }
        Ok(output)
    })();
    let _ = std::fs::remove_file(stdout); let _ = std::fs::remove_file(stderr);
    result
}

// Read only a small prefix for diagnostics, including when ADB is still waiting.
fn preview(path: &str) -> String {
    use std::io::Read;
    let mut bytes = Vec::new();
    if let Ok(file) = std::fs::File::open(path) { let _ = file.take(512).read_to_end(&mut bytes); }
    String::from_utf8_lossy(&bytes).chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim().to_owned()
}

fn endpoint(s: &str) -> bool {
    s.parse::<std::net::SocketAddr>().map_or(false, |a| a.is_ipv4() && a.port() != 0 && !a.ip().is_unspecified())
}

pub fn request(action: &str, address: &str, pin: &str) -> Result<String, String> {
    if !matches!(action, "list") && !endpoint(address) { return Err("Invalid IPv4 address or port".into()); }
    match action {
        "list" => run(&["devices", "-l"]),
        "pair" if crate::lan::valid_pin(pin) => run(&["pair", address, pin]),
        "connect" => run(&["connect", address]),
        "disconnect" => run(&["disconnect", address]),
        "info" => {
            let model = run(&["-s", address, "shell", "getprop", "ro.product.model"])?;
            let mem = run(&["-s", address, "shell", "cat", "/proc/meminfo"])?;
            let value = |key: &str| mem.lines().find_map(|l| l.strip_prefix(key)?.split_whitespace().next()?.parse::<u64>().ok());
            Ok(format!("{{\"model\":{},\"total_kib\":{},\"available_kib\":{}}}",
                crate::web::quote(model.trim()), value("MemTotal:").unwrap_or(0), value("MemAvailable:").unwrap_or(0)))
        }
        "processes" => run(&["-s", address, "shell", "ps", "-A", "-o", "PID,RSS,NAME"]),
        "caches" => {
            let data = run(&["-s", address, "shell", "dumpsys", "diskstats"])?;
            let line = |key: &str| data.lines().find_map(|l| l.strip_prefix(key)).unwrap_or_default();
            let packages: Vec<_> = line("Package Names: [").trim_end_matches(']').split(',')
                .map(|s| s.trim().trim_matches('"')).collect();
            let sizes: Vec<_> = line("Cache Sizes: [").trim_end_matches(']').split(',')
                .map(|s| s.trim().parse::<u64>().ok()).collect();
            if packages.len() != sizes.len() || packages.is_empty() { return Err("Cache statistics unavailable".into()); }
            let items: Vec<_> = packages.iter().zip(sizes).filter_map(|(pkg, size)| {
                let size = size.filter(|n| *n > 0)?;
                if !crate::monitor::package_valid(pkg) { return None; }
                Some(format!("{{\"package\":{},\"cache\":{size}}}", crate::web::quote(pkg)))
            }).collect();
            Ok(format!("[{}]", items.join(",")))
        }
        "stop" | "cache" => Err("Package required".into()),
        _ => Err("Invalid action".into()),
    }
}

pub fn manage(action: &str, address: &str, package: &str) -> Result<String, String> {
    if !endpoint(address) || !crate::monitor::package_valid(package) { return Err("Invalid device or package".into()); }
    let args = match action {
        "stop" => vec!["-s", address, "shell", "am", "force-stop", "--user", "0", package],
        "cache" => vec!["-s", address, "shell", "cmd", "package", "clear", "--user", "0", "--cache-only", package],
        _ => return Err("Invalid action".into()),
    };
    let out = if action == "cache" {
        run_with_timeout(&args, Duration::from_secs(120)).map_err(|e| {
            if e.starts_with("ADB command timed out") { format!("ADB timed out; cache result unknown | {e}") } else { e }
        })?
    } else { run(&args)? };
    if action == "cache" && !out.contains("Success") { return Err(out); }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #[test] fn validates_endpoints() {
        assert!(super::endpoint("192.168.18.45:33601"));
        assert!(!super::endpoint("192.168.18.45:1;id"));
        assert!(!super::endpoint("localhost:1234"));
    }
}
