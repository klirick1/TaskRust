use std::process::Command;

const ADB: &str = "/data/adb/modules/taskrust/bin/adb";
const HOME: &str = "/data/adb/taskrust/adb";

fn run(args: &[&str]) -> Result<String, String> {
    std::fs::create_dir_all(HOME).map_err(|e| e.to_string())?;
    let output = Command::new(ADB).env("HOME", HOME).env("TMPDIR", HOME)
        .args(["-P", "15037"]).args(args).output().map_err(|e| e.to_string())?;
    if !output.status.success() { return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned()); }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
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
    let out = run(&args)?;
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
