//! Download and upload speed for the `network_speed` widget, summed over physical adapters.

use std::time::Instant;

use masterhub_core::render::LiveData;

/// Widgets can be sampled more than once a second; shorter spans give noisy rates.
const MIN_SPAN: f64 = 0.5;

#[derive(Default)]
pub struct NetSpeed {
    prev: Option<(Instant, u64, u64)>,
    last: Option<LiveData>,
}

impl NetSpeed {
    pub fn sample(&mut self) -> Option<LiveData> {
        let (rx, tx) = totals()?;
        let now = Instant::now();
        let Some((at, prx, ptx)) = self.prev else {
            self.prev = Some((now, rx, tx));
            return None;
        };
        let secs = now.duration_since(at).as_secs_f64();
        if secs >= MIN_SPAN {
            self.prev = Some((now, rx, tx));
            let down = rx.saturating_sub(prx) as f64 / secs;
            let up = tx.saturating_sub(ptx) as f64 / secs;
            self.last = Some(LiveData::Text { text: format!("↓{}", rate(down)), caption: Some(format!("↑{}", rate(up))) });
        }
        self.last.clone()
    }
}

/// Bytes per second in at most four characters: `0K`, `850K`, `1.2M`, `45M`.
fn rate(bytes: f64) -> String {
    let k = bytes / 1000.0;
    if k < 999.5 {
        format!("{k:.0}K")
    } else if k < 9_950.0 {
        format!("{:.1}M", k / 1000.0)
    } else if k < 999_500.0 {
        format!("{:.0}M", k / 1000.0)
    } else {
        format!("{:.1}G", k / 1_000_000.0)
    }
}

/// Bytes received and sent since boot.
#[cfg(target_os = "linux")]
fn totals() -> Option<(u64, u64)> {
    let text = std::fs::read_to_string("/proc/net/dev").ok()?;
    Some(parse(&text, |name| std::path::Path::new("/sys/class/net").join(name).join("device").exists()))
}

#[cfg(any(target_os = "linux", test))]
fn parse(text: &str, physical: impl Fn(&str) -> bool) -> (u64, u64) {
    text.lines()
        .skip(2)
        .filter_map(|line| {
            let (name, rest) = line.split_once(':')?;
            if !physical(name.trim()) {
                return None;
            }
            let f: Vec<&str> = rest.split_whitespace().collect();
            Some((f.first()?.parse::<u64>().ok()?, f.get(8)?.parse::<u64>().ok()?))
        })
        .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
}

#[cfg(windows)]
fn totals() -> Option<(u64, u64)> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};

    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: on success `table` points to `NumEntries` rows until it is freed below.
    unsafe {
        if GetIfTable2(&mut table) != 0 || table.is_null() {
            return None;
        }
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        // Bit 0 is `HardwareInterface`: this skips loopback, VPNs and the filter layers that
        // would count the same bytes again.
        let sum = rows
            .iter()
            .filter(|r| r.InterfaceAndOperStatusFlags._bitfield & 1 != 0)
            .fold((0u64, 0u64), |a, r| (a.0 + r.InOctets, a.1 + r.OutOctets));
        FreeMibTable(table.cast());
        Some(sum)
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
fn totals() -> Option<(u64, u64)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_stay_short() {
        for (bytes, text) in [(0.0, "0K"), (850_000.0, "850K"), (999_700.0, "1.0M"), (45e6, "45M"), (1.25e9, "1.2G")] {
            assert_eq!(rate(bytes), text);
        }
    }

    #[test]
    fn sums_physical_adapters() {
        let text = "head\nhead\n lo: 5 0 0 0 0 0 0 0 5 0\n eth0: 10 0 0 0 0 0 0 0 20 0\n wlan0:1 0 0 0 0 0 0 0 2 0\n";
        assert_eq!(parse(text, |n| n != "lo"), (11, 22));
    }
}
