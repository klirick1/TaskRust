use std::{collections::HashMap, fs, process::Command, time::Instant};

#[derive(Default)]
pub struct Monitor {
    previous: HashMap<u32, (u64, u64)>,
    sampled: Option<Instant>,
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
            format!("{{\"name\":{},\"rss\":{rss},\"cpu\":{cpu:.1},\"pid\":{pid}}}", crate::web::quote(name))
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
