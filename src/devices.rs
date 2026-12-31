use std::{process::{Command, Stdio}, time::{Duration, Instant}, sync::atomic::{AtomicU64, Ordering}};
use std::{collections::HashMap, sync::{Mutex, OnceLock}};

type Samples = HashMap<u32, (u64, u64)>;
static CPU_SAMPLES: OnceLock<Mutex<HashMap<String, (Instant, Samples)>>> = OnceLock::new();
static SYSTEM_SAMPLES: OnceLock<Mutex<HashMap<String, (u64, u64)>>> = OnceLock::new();
type AppMetadata = HashMap<String, (String, String)>;
static REMOTE_LABELS: OnceLock<Mutex<HashMap<String, (Instant, AppMetadata)>>> = OnceLock::new();
static REMOTE_CACHES: OnceLock<Mutex<HashMap<String, (Instant, String)>>> = OnceLock::new();
static REMOTE_PROCESSES: OnceLock<Mutex<HashMap<String, (Instant, String)>>> = OnceLock::new();

fn remote_labels(address: &str) -> AppMetadata {
    let labels = REMOTE_LABELS.get_or_init(Default::default);
    if let Some((time, data)) = labels.lock().unwrap().get(address) {
        if time.elapsed().as_secs() < 300 { return data.clone(); }
    }
    // The helper runs as shell on the remote device and only reads installed app metadata.
    let path = format!("/data/local/tmp/taskrust-labels-{}.jar", std::process::id());
    let result = (|| -> Result<String, String> {
        run(&["-s", address, "push", "/data/adb/modules/taskrust/bin/app-labels.jar", &path])?;
        run(&["-s", address, "shell", &format!("CLASSPATH={path} app_process /system/bin AppLabels --all")])
    })();
    let _ = run(&["-s", address, "shell", "rm", "-f", &path]);
    let mut data = HashMap::new();
    if let Ok(output) = result {
        for line in output.lines() {
            let mut fields = line.splitn(3, '\t');
            let pkg = fields.next().unwrap_or_default();
            let label = fields.next().unwrap_or_default();
            let icon = fields.next().unwrap_or_default();
            if crate::monitor::package_valid(pkg) && !label.is_empty() && icon.len() <= 65536 && icon.bytes().all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b)) {
                data.insert(pkg.to_owned(), (label.to_owned(), icon.to_owned()));
            }
        }
    }
    let mut cache = labels.lock().unwrap();
    if cache.len() >= 32 && !cache.contains_key(address) { cache.clear(); }
    cache.insert(address.to_owned(), (Instant::now(), data.clone()));
    data
}

fn metadata_json(labels: &AppMetadata, package: &str) -> (String, String) {
    labels.get(package).map(|(label, icon)| (crate::web::quote(label), if icon.is_empty() { "null".into() } else { crate::web::quote(icon) }))
        .unwrap_or_else(|| (crate::web::quote(package), "null".into()))
}

fn remote_caches(address: &str) -> Result<String, String> {
    let cache = REMOTE_CACHES.get_or_init(Default::default);
    if let Some((time, data)) = cache.lock().unwrap().get(address) {
        if time.elapsed().as_secs() < 60 { return Ok(data.clone()); }
    }
    let labels = remote_labels(address);
    let path = format!("/data/local/tmp/taskrust-cache-{}.jar", std::process::id());
    let result = (|| {
        run(&["-s", address, "push", "/data/adb/modules/taskrust/bin/remote-cache.jar", &path])?;
        run(&["-s", address, "shell", "chmod", "444", &path])?;
        run_with_timeout(&["-s", address, "shell",
            &format!("CLASSPATH={path} app_process /system/bin RemoteCache")], Duration::from_secs(90))
    })();
    let _ = run(&["-s", address, "shell", "rm", "-f", &path]);
    let output = result?;
    let mut items = Vec::new();
    let mut valid = 0;
    for line in output.lines() {
        let Some((pkg, bytes)) = line.split_once('\t') else { continue };
        if !crate::monitor::package_valid(pkg) { continue; }
        let Ok(size) = bytes.trim().parse::<u64>() else { continue };
        valid += 1;
        if size == 0 { continue; }
        let (label, icon) = metadata_json(&labels, pkg);
        items.push(format!("{{\"package\":{},\"label\":{label},\"icon\":{icon},\"cache\":{size}}}", crate::web::quote(pkg)));
    }
    if valid == 0 { return Err("Cache statistics unavailable; device denied access or helper failed".into()); }
    let result = format!("[{}]", items.join(","));
    let mut cache = cache.lock().unwrap();
    if cache.len() >= 32 && !cache.contains_key(address) { cache.clear(); }
    cache.insert(address.to_owned(), (Instant::now(), result.clone()));
    Ok(result)
}

fn system_usage(address: &str) -> Result<String, String> {
    let data = run(&["-s", address, "shell", "cat /proc/meminfo; echo __TASKRUST_CPU__; head -n 1 /proc/stat"])?;
    let (mem, stat) = data.split_once("__TASKRUST_CPU__").ok_or("System counters unavailable")?;
    let memory = |key: &str| mem.lines().find_map(|l| l.strip_prefix(key)?.split_whitespace().next()?.parse::<u64>().ok());
    let total = memory("MemTotal:").filter(|v| *v > 0).ok_or("Memory unavailable")?;
    let available = memory("MemAvailable:").or_else(|| memory("MemFree:")).ok_or("Memory unavailable")?;
    let fields: Vec<u64> = stat.trim().strip_prefix("cpu ").unwrap_or_default().split_whitespace().take(8).filter_map(|v| v.parse().ok()).collect();
    let cpu = if fields.len() >= 4 {
        let total: u64 = fields.iter().sum();
        let idle = fields[3] + fields.get(4).copied().unwrap_or(0);
        let mut samples = SYSTEM_SAMPLES.get_or_init(Default::default).lock().unwrap();
        let result = samples.get(address).and_then(|(old_total, old_idle)| {
            let delta = total.checked_sub(*old_total)?;
            let idle_delta = idle.checked_sub(*old_idle)?;
            if delta == 0 || idle_delta > delta { return None; }
            Some(format!("{:.1}", 100.0 * (delta - idle_delta) as f64 / delta as f64))
        });
        if samples.len() >= 32 && !samples.contains_key(address) { samples.clear(); }
        samples.insert(address.to_owned(), (total, idle));
        result
    } else { None }.unwrap_or_else(|| "null".into());
    Ok(format!("{{\"total_kib\":{total},\"available_kib\":{},\"cpu\":{cpu}}}", available.min(total)))
}

fn stat_ticks(line: &str) -> Option<(u32, u64, u64)> {
    let pid = line.split_whitespace().next()?.parse().ok()?;
    let fields: Vec<_> = line.rsplit_once(')')?.1.split_whitespace().collect();
    Some((pid, fields.get(11)?.parse::<u64>().ok()?.checked_add(fields.get(12)?.parse().ok()?)?, fields.get(19)?.parse().ok()?))
}

fn processes(address: &str) -> Result<String, String> {
    let snapshots = REMOTE_PROCESSES.get_or_init(Default::default);
    if let Some((sampled, body)) = snapshots.lock().unwrap().get(address) {
        if sampled.elapsed() < Duration::from_secs(2) { return Ok(body.clone()); }
    }
    let labels = remote_labels(address);
    // Read all counters in one shell session to avoid one ADB call per PID.
    let script = "getconf CLK_TCK; grep '^cpu[0-9]' /proc/stat | wc -l; ps -A -o PID,RSS,NAME; echo __TASKRUST_STAT__; for p in /proc/[0-9]*; do IFS= read -r line < \"$p/stat\" 2>/dev/null && echo \"$line\"; done; true";
    let data = run(&["-s", address, "shell", script])?;
    let (head, stats) = data.split_once("__TASKRUST_STAT__").ok_or("Process counters unavailable")?;
    let mut lines = head.lines();
    let hz = lines.next().and_then(|s| s.trim().parse::<f64>().ok()).filter(|v| *v > 0.0);
    let cores = lines.next().and_then(|s| s.trim().parse::<usize>().ok()).filter(|v| *v > 0).unwrap_or(1) as f64;
    let header = lines.next().unwrap_or_default();
    if !header.contains("PID") { return Err("Process list unavailable".into()); }
    let next: Samples = stats.lines().filter_map(stat_ticks).map(|(pid, ticks, start)| (pid, (ticks, start))).collect();
    let now = Instant::now();
    let mut samples = CPU_SAMPLES.get_or_init(Default::default).lock().unwrap();
    let previous = samples.get(address);
    let elapsed = previous.map(|(t, _)| now.duration_since(*t).as_secs_f64()).unwrap_or(0.0);
    let mut rows = Vec::new();
    for line in lines {
        let mut parts = line.split_whitespace();
        let Some(pid) = parts.next().and_then(|s| s.parse::<u32>().ok()) else { continue };
        let Some(rss) = parts.next().and_then(|s| s.parse::<u64>().ok()) else { continue };
        let name = parts.collect::<Vec<_>>().join(" ");
        let cpu = hz.and_then(|hz| {
            if elapsed <= 0.0 { return None; }
            let (_, old) = previous?;
            let (ticks, start) = next.get(&pid)?;
            let (before, old_start) = old.get(&pid)?;
            if start != old_start || ticks < before { return None; }
            Some(format!("{:.1}", (ticks - before) as f64 / hz / elapsed * 100.0 / cores))
        }).unwrap_or_else(|| "null".into());
        let (label, icon) = metadata_json(&labels, name.split(':').next().unwrap_or_default());
        rows.push(format!("{{\"pid\":{pid},\"rss\":{},\"name\":{},\"label\":{label},\"icon\":{icon},\"cpu\":{cpu}}}", rss.saturating_mul(1024), crate::web::quote(&name)));
    }
    if samples.len() >= 32 && !samples.contains_key(address) { samples.clear(); }
    samples.insert(address.to_owned(), (now, next));
    let body = format!("[{}]", rows.join(","));
    let mut cache = snapshots.lock().unwrap();
    if cache.len() >= 32 && !cache.contains_key(address) { cache.clear(); }
    cache.insert(address.to_owned(), (Instant::now(), body.clone()));
    Ok(body)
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
                return Err("ADB command timed out".into());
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
        "system" => system_usage(address),
        "info" => {
            let model = run(&["-s", address, "shell", "getprop", "ro.product.model"])?;
            let mem = run(&["-s", address, "shell", "cat", "/proc/meminfo"])?;
            let value = |key: &str| mem.lines().find_map(|l| l.strip_prefix(key)?.split_whitespace().next()?.parse::<u64>().ok());
            Ok(format!("{{\"model\":{},\"total_kib\":{},\"available_kib\":{}}}",
                crate::web::quote(model.trim()), value("MemTotal:").unwrap_or(0), value("MemAvailable:").unwrap_or(0)))
        }
        "processes" => processes(address),
        "caches" => remote_caches(address),
        "stop" => Err("Package required".into()),
        _ => Err("Invalid action".into()),
    }
}

pub fn manage(action: &str, address: &str, package: &str) -> Result<String, String> {
    if !endpoint(address) || !crate::monitor::package_valid(package) { return Err("Invalid device or package".into()); }
    if action == "info-app" {
        return run(&["-s", address, "shell", "am", "start", "-a",
            "android.settings.APPLICATION_DETAILS_SETTINGS", "-d", &format!("package:{package}")]);
    }
    if action == "cache" {
        // Some Android builds print valid help but return 255.
        let help = run(&["-s", address, "shell", "cmd package help 2>&1; true"])?;
        if !help.contains("--cache-only") { return Err("Cache-only operation unsupported".into()); }
        let result = run_with_timeout(&["-s", address, "shell", "pm", "clear", "--user", "0", "--cache-only", package], Duration::from_secs(30));
        if let Some(cache) = REMOTE_CACHES.get() { cache.lock().unwrap().remove(address); }
        let out = result?;
        if out.trim() != "Success" { return Err(format!("Cache clear failed: {}", out.trim())); }
        return Ok(out);
    }
    let args = match action {
        "stop" => vec!["-s", address, "shell", "am", "force-stop", "--user", "0", package],
        _ => return Err("Invalid action".into()),
    };
    let out = run(&args)?;
    if let Some(cache) = REMOTE_PROCESSES.get() { cache.lock().unwrap().remove(address); }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #[test] fn parses_stat_with_parentheses() {
        let mut fields = vec!["0"; 20]; fields[0] = "S"; fields[11] = "12"; fields[12] = "3"; fields[19] = "42";
        assert_eq!(super::stat_ticks(&format!("123 (my ) app) {}", fields.join(" "))), Some((123, 15, 42)));
        assert_eq!(super::stat_ticks("invalid"), None);
    }
    #[test] fn validates_endpoints() {
        assert!(super::endpoint("192.168.18.45:33601"));
        assert!(!super::endpoint("192.168.18.45:1;id"));
        assert!(!super::endpoint("localhost:1234"));
    }
}
