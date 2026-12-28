use std::{collections::HashMap, fs, io::Read, net::IpAddr, time::{Duration, Instant}};

const CONFIG: &str = "/data/adb/taskrust/lan.conf";

#[derive(Default)]
pub struct Lan {
    pub enabled: bool,
    pin: String,
    sessions: HashMap<String, Instant>,
    failures: HashMap<IpAddr, (u8, Instant)>,
}

fn random_token() -> Option<String> {
    let mut bytes = [0u8; 32];
    fs::File::open("/dev/urandom").ok()?.read_exact(&mut bytes).ok()?;
    Some(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

pub fn valid_pin(pin: &str) -> bool { pin.len() == 6 && pin.bytes().all(|b| b.is_ascii_digit()) }

impl Lan {
    pub fn load() -> Self {
        let mut lan = Self::default();
        if let Ok(data) = fs::read_to_string(CONFIG) {
            let mut lines = data.lines();
            let enabled = lines.next() == Some("enabled=1");
            let pin = lines.next().and_then(|s| s.strip_prefix("pin=")).unwrap_or_default();
            if valid_pin(pin) { lan.pin = pin.into(); lan.enabled = enabled; }
        }
        lan
    }
    pub fn configure(&mut self, enabled: bool, pin: &str) -> Result<(), String> {
        let pin = if pin.is_empty() { self.pin.as_str() } else { pin };
        if !valid_pin(pin) { return Err("Set a 6-digit PIN first".into()); }
        let data = format!("enabled={}\npin={pin}\n", u8::from(enabled));
        fs::create_dir_all("/data/adb/taskrust").map_err(|e| e.to_string())?;
        let tmp = format!("{CONFIG}.tmp");
        use std::os::unix::fs::OpenOptionsExt;
        use std::io::Write;
        let mut file = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp).map_err(|e| e.to_string())?;
        let result = file.write_all(data.as_bytes()).and_then(|_| fs::rename(&tmp, CONFIG));
        if let Err(e) = result { let _ = fs::remove_file(&tmp); return Err(e.to_string()); }
        self.pin = pin.to_owned(); self.enabled = enabled;
        self.sessions.clear(); self.failures.clear();
        Ok(())
    }
    pub fn login(&mut self, ip: IpAddr, pin: &str) -> Result<String, &'static str> {
        if !self.enabled { return Err("LAN disabled"); }
        let now = Instant::now();
        self.failures.retain(|_, (_, t)| now.duration_since(*t) < Duration::from_secs(60));
        if self.failures.len() >= 256 && !self.failures.contains_key(&ip) { return Err("Too many attempts. Try again later."); }
        if self.failures.get(&ip).map_or(false, |(n,_)| *n >= 5) { return Err("Too many attempts. Try again in one minute."); }
        if !valid_pin(pin) || pin != self.pin {
            let entry = self.failures.entry(ip).or_insert((0, now)); entry.0 = entry.0.saturating_add(1);
            return Err("Incorrect PIN");
        }
        let token = random_token().ok_or("Cannot create session")?;
        self.failures.remove(&ip);
        self.sessions.retain(|_, t| now.duration_since(*t) < Duration::from_secs(3600));
        if self.sessions.len() >= 128 { return Err("Too many sessions"); }
        self.sessions.insert(token.clone(), now);
        Ok(token)
    }
    pub fn authorized(&self, cookie: &str) -> bool {
        self.enabled && cookie.split(';').filter_map(|s| s.trim().strip_prefix("taskrust_session="))
            .any(|token| self.sessions.get(token).map_or(false, |t| t.elapsed() < Duration::from_secs(3600)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn pin_validation() {
        assert!(valid_pin("012345"));
        for pin in ["", "12345", "1234567", "12a456"] { assert!(!valid_pin(pin)); }
    }
    #[test] fn login_requires_pin_and_limits_attempts() {
        let ip = "192.168.1.2".parse().unwrap();
        let mut lan = Lan { enabled: true, pin: "012345".into(), ..Lan::default() };
        for _ in 0..5 { assert!(lan.login(ip, "111111").is_err()); }
        assert!(lan.login(ip, "012345").is_err());
        assert!(!lan.authorized("taskrust_session=invalid"));
    }
}
