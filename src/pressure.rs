use std::{collections::VecDeque, fs, time::{Duration, Instant}};

#[derive(Default)]
pub struct Pressure {
    samples: VecDeque<(Instant, Counters)>,
}

#[derive(Default, Clone, Copy)]
struct Counters {
    direct: u64,
    stall: u64,
    swapout: u64,
    major: u64,
}

fn counters(text: &str) -> Option<Counters> {
    let mut c = Counters::default();
    let mut found = false;
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let (Some(key), Some(value)) = (fields.next(), fields.next().and_then(|v| v.parse::<u64>().ok())) else { continue };
        match key {
            k if k.starts_with("pgscan_direct_") && k != "pgscan_direct_throttle" => {
                c.direct = c.direct.saturating_add(value); found = true;
            }
            "allocstall" => c.stall = value,
            k if k.starts_with("allocstall_") => c.stall = c.stall.saturating_add(value),
            "pswpout" => { c.swapout = value; found = true; }
            "pgmajfault" => c.major = value,
            _ => {}
        }
    }
    found.then_some(c)
}

fn estimate(available_pct: f64, direct: f64, stalls: f64, swapout: f64) -> &'static str {
    if stalls > 0.0 || (available_pct < 10.0 && (direct > 0.0 || swapout > 0.0)) {
        "High"
    } else if direct > 0.0 || swapout > 0.0 || available_pct < 10.0 {
        "Moderate"
    } else { "Low" }
}

impl Pressure {
    pub fn sample(&mut self, total: u64, available: u64) -> String {
        let psi = fs::read_to_string("/proc/pressure/memory").ok().and_then(|s| {
            let line = s.lines().find(|l| l.starts_with("some "))?;
            line.split_whitespace().find_map(|v| v.strip_prefix("avg10=")?.parse::<f64>().ok())
                .filter(|v| v.is_finite() && (0.0..=100.0).contains(v))
        });
        if let Some(avg) = psi {
            let level = if avg >= 10.0 { "High" } else if avg >= 1.0 { "Moderate" } else { "Low" };
            return format!("{{\"level\":\"{level}\",\"source\":\"PSI\",\"avg10\":{avg:.2}}}");
        }
        let current = fs::read_to_string("/proc/vmstat").ok().and_then(|s| counters(&s));
        let now = Instant::now();
        let rates = current.and_then(|new| {
            if let Some((_, old)) = self.samples.back() {
                if new.direct < old.direct || new.stall < old.stall ||
                    new.swapout < old.swapout || new.major < old.major {
                    self.samples.clear();
                }
            }
            // Keep the sample immediately preceding the window as its baseline.
            while self.samples.len() > 1 &&
                now.duration_since(self.samples[1].0) >= Duration::from_secs(30) {
                self.samples.pop_front();
            }
            if self.samples.front().map_or(false, |(t, _)| now.duration_since(*t) > Duration::from_secs(60)) {
                self.samples.clear();
            }
            let baseline = self.samples.front().copied();
            // Bound memory even if multiple clients poll rapidly.
            if self.samples.back().map_or(true, |(t, _)| now.duration_since(*t) >= Duration::from_secs(2)) {
                self.samples.push_back((now, new));
            }
            while self.samples.len() > 32 { self.samples.pop_front(); }
            let (then, old) = baseline?;
            let elapsed = now.duration_since(then).as_secs_f64();
            if elapsed <= 0.0 { return None; }
            Some((new.direct.checked_sub(old.direct)? as f64 / elapsed,
                new.stall.checked_sub(old.stall)? as f64 / elapsed,
                new.swapout.checked_sub(old.swapout)? as f64 / elapsed,
                new.major.checked_sub(old.major)? as f64 / elapsed))
        });
        if current.is_none() { self.samples.clear(); }
        let (Some((direct, stalls, swapout, major)), true) = (rates, total > 0) else {
            return "{\"level\":null,\"source\":\"Estimated\"}".into();
        };
        let pct = 100.0 * available.min(total) as f64 / total as f64;
        let level = estimate(pct, direct, stalls, swapout);
        format!("{{\"level\":\"{level}\",\"source\":\"Estimated\",\"available_pct\":{pct:.1},\"direct_per_sec\":{direct:.1},\"stall_per_sec\":{stalls:.2},\"swapout_per_sec\":{swapout:.1},\"major_per_sec\":{major:.1}}}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn parses_zone_counters() {
        let c = counters("pgscan_direct_dma 12\npgscan_direct_normal 3\npgscan_direct_throttle 7\nallocstall 2\npswpout 9").unwrap();
        assert_eq!((c.direct, c.stall, c.swapout), (15, 2, 9));
        assert!(counters("unrelated 1").is_none());
    }
    #[test] fn estimates_pressure() {
        assert_eq!(estimate(25.0, 0.0, 0.0, 0.0), "Low");
        assert_eq!(estimate(25.0, 2.0, 0.0, 0.0), "Moderate");
        assert_eq!(estimate(8.0, 0.0, 0.0, 3.0), "High");
        assert_eq!(estimate(25.0, 0.0, 1.0, 0.0), "High");
    }
}
