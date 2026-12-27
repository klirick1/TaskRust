use std::{collections::HashMap, fs, process::Command, time::Instant};

#[derive(Default)]
pub struct Monitor {
    previous: HashMap<u32, (u64, u64)>,
    sampled: Option<Instant>,
    apps: std::collections::HashSet<String>,
    app_sampled: Option<Instant>,
    cache_sizes: HashMap<String, Option<u64>>,
    cache_sampled: Option<Instant>,
    labels: HashMap<String, String>,
    icons: HashMap<String, String>,
    labels_sampled: Option<Instant>,
}

fn user_apps() -> std::collections::HashSet<String> {
    Command::new("cmd").args(["package", "list", "packages", "-3", "--user", "0"]).output().ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).lines()
            .filter_map(|l| l.strip_prefix("package:"))
            .filter(|p| package_valid(p)).map(str::to_owned).collect())
        .unwrap_or_default()
}

fn cache_bytes(path: &std::path::Path) -> Option<u64> {
    let meta = fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() { return Some(0); }
    if meta.is_file() { return Some(meta.len()); }
    if !meta.is_dir() { return Some(0); }
    let mut total = 0u64;
    for entry in fs::read_dir(path).ok()? {
        total = total.saturating_add(cache_bytes(&entry.ok()?.path())?);
    }
    Some(total)
}

pub fn package_valid(s: &str) -> bool {
    s.len() <= 255 && s.contains('.') && s.split('.').all(|p| {
        !p.is_empty() && p.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
    })
}

fn stat(text: &str) -> Option<(u64, u64)> {
    let fields: Vec<_> = text.rsplit_once(") ")?.1.split_whitespace().collect();
    let ticks = fields.get(11)?.parse::<u64>().ok()? + fields.get(12)?.parse::<u64>().ok()?;
    let start = fields.get(19)?.parse().ok()?;
    Some((ticks, start))
}

impl Monitor {
    pub fn snapshot(&mut self) -> String {
        let now = Instant::now();
        if self.app_sampled.map_or(true, |t| t.elapsed().as_secs() >= 30) {
            self.apps = user_apps();
            self.app_sampled = Some(now);
        }
        if self.cache_sampled.map_or(true, |t| t.elapsed().as_secs() >= 60) {
            self.cache_sizes.clear();
            self.cache_sampled = Some(now);
        }
        if self.labels_sampled.map_or(true, |t| t.elapsed().as_secs() >= 300) {
            if let Ok(output) = Command::new("sh").args(["-c",
                "CLASSPATH=/data/adb/modules/taskrust/bin/app-labels.jar app_process /system/bin AppLabels"]).output() {
                if output.status.success() {
                    self.labels.clear();
                    self.icons.clear();
                    for line in String::from_utf8_lossy(&output.stdout).lines() {
                        let mut fields = line.splitn(3, '\t');
                        let pkg = fields.next().unwrap_or_default();
                        let label = fields.next().unwrap_or_default();
                        let icon = fields.next().unwrap_or_default();
                        if !package_valid(pkg) || label.is_empty() { continue; }
                        self.labels.insert(pkg.to_owned(), label.to_owned());
                        if !icon.is_empty() && icon.len() <= 65536 &&
                            icon.bytes().all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b)) {
                            self.icons.insert(pkg.to_owned(), icon.to_owned());
                        }
                    }
                }
            }
            self.labels_sampled = Some(now);
        }
        let elapsed = self.sampled.map(|t| now.duration_since(t).as_secs_f64()).unwrap_or(0.0);
        // Android arm64 uses 100 clock ticks per second and 4 KiB or 16 KiB pages.
        let page_size = std::process::Command::new("getconf").arg("PAGESIZE").output().ok()
            .and_then(|o| String::from_utf8(o.stdout).ok()).and_then(|s| s.trim().parse::<u64>().ok()).unwrap_or(4096);
        let hz = std::process::Command::new("getconf").arg("CLK_TCK").output().ok()
            .and_then(|o| String::from_utf8(o.stdout).ok()).and_then(|s| s.trim().parse::<f64>().ok()).filter(|v| *v > 0.0).unwrap_or(100.0);
        let mut next = HashMap::new();
        let mut rows: Vec<(String, u64, f64, u32)> = Vec::new();
        if let Ok(entries) = fs::read_dir("/proc") {
            for entry in entries.flatten() {
                let Some(pid) = entry.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
                let path = entry.path();
                let Some((ticks, start)) = fs::read_to_string(path.join("stat")).ok().and_then(|s| stat(&s)) else { continue };
                let Ok(cmd) = fs::read(path.join("cmdline")) else { continue };
                let name = String::from_utf8_lossy(cmd.split(|b| *b == 0).next().unwrap_or_default()).into_owned();
                if name.is_empty() { continue; }
                let pages = fs::read_to_string(path.join("statm")).ok().and_then(|s| s.split_whitespace().nth(1)?.parse::<u64>().ok()).unwrap_or(0);
                let cpu = self.previous.get(&pid).filter(|(_, st)| *st == start && elapsed > 0.0)
                    .map(|(old, _)| ticks.saturating_sub(*old) as f64 / hz / elapsed * 100.0).unwrap_or(0.0);
                next.insert(pid, (ticks, start));
                rows.push((name, pages.saturating_mul(page_size), cpu, pid));
            }
        }
        self.previous = next;
        self.sampled = Some(now);
        rows.sort_by(|a,b| b.1.cmp(&a.1));
        let items = rows.iter().map(|(name, rss, cpu, pid)| {
            let package = name.split(':').next().unwrap_or_default();
            let user_app = self.apps.contains(package);
            let label = self.labels.get(package).map(String::as_str).unwrap_or(name);
            let icon = self.icons.get(package).map_or_else(|| "null".into(), |v| crate::web::quote(v));
            let cache = if user_app {
                *self.cache_sizes.entry(package.to_owned()).or_insert_with(||
                    cache_bytes(&std::path::Path::new("/data/user/0").join(package).join("cache")))
            } else { None };
            let cache = cache.map_or_else(|| "null".into(), |v| v.to_string());
            format!("{{\"name\":{},\"label\":{},\"icon\":{icon},\"rss\":{rss},\"cpu\":{cpu:.1},\"pid\":{pid},\"user_app\":{user_app},\"cache\":{cache}}}", crate::web::quote(name), crate::web::quote(label))
        }).collect::<Vec<_>>().join(",");
        format!("[{items}]")
    }
}

pub fn cache_supported() -> bool {
    Command::new("cmd").args(["package", "help"]).output().ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).contains("--cache-only")).unwrap_or(false)
}

pub fn action(action: &str, package: &str) -> Result<(), String> {
    if !package_valid(package) { return Err("Invalid package".into()); }
    // Require an installed third-party package; never pass input to a shell.
    let list = Command::new("cmd").args(["package", "list", "packages", "-3", "--user", "0"]).output().map_err(|e| e.to_string())?;
    if !list.status.success() || !String::from_utf8_lossy(&list.stdout).lines().any(|l| l.strip_prefix("package:") == Some(package)) {
        return Err("Only installed user apps are supported".into());
    }
    let mut cmd = Command::new("am");
    match action {
        "stop" => { cmd.args(["force-stop", "--user", "0", package]); }
        "cache" if cache_supported() => { cmd = Command::new("cmd"); cmd.args(["package", "clear", "--user", "0", "--cache-only", package]); }
        _ => return Err("Action unsupported".into()),
    }
    let out = cmd.output().map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() || stdout.contains("Failure") || (action == "cache" && !stdout.contains("Success")) {
        return Err(format!("Android action failed: {} {}", stdout.trim(), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn validates_packages() {
        assert!(package_valid("com.example.app"));
        for s in ["", "android", "com.foo;id", "../foo", "com.foo bar", "com..foo"] { assert!(!package_valid(s)); }
    }
    #[test] fn parses_stat_with_spaces() {
        let mut fields = vec!["0"; 20]; fields[0] = "S"; fields[11] = "12"; fields[12] = "3"; fields[19] = "42";
        assert_eq!(stat(&format!("123 (my ) app) {}", fields.join(" "))), Some((15,42)));
    }
}
