//! The `ping` widget: how long a TCP connection to a host takes (ICMP needs raw sockets).
//! Measurements run off the controller thread; a widget shows the last one.

use std::collections::HashMap;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{LazyLock, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use masterhub_core::render::LiveData;
use masterhub_proto::Rgb as Color;

const DEFAULT_HOST: &str = "1.1.1.1:443";
const EVERY: Duration = Duration::from_secs(2);
const TIMEOUT: Duration = Duration::from_secs(2);
const SLOW_MS: u128 = 150;
const RED: Color = Color::new(200, 30, 30);

#[derive(Default)]
struct Entry {
    started: Option<Instant>,
    busy: bool,
    /// `Some(None)`: unreachable.
    result: Option<Option<u128>>,
}

static HOSTS: LazyLock<Mutex<HashMap<String, Entry>>> = LazyLock::new(Default::default);

pub fn live(host: Option<&str>) -> LiveData {
    let host = host.map(str::trim).filter(|h| !h.is_empty());
    let target = address(host.unwrap_or(DEFAULT_HOST));
    let mut hosts = HOSTS.lock().unwrap();
    let e = hosts.entry(target.clone()).or_default();
    if !e.busy && e.started.is_none_or(|t| t.elapsed() >= EVERY) {
        e.busy = true;
        e.started = Some(Instant::now());
        thread::spawn(move || {
            let result = measure(&target);
            if let Some(e) = HOSTS.lock().unwrap().get_mut(&target) {
                e.busy = false;
                e.result = Some(result);
            }
        });
    }
    let (text, lit) = match e.result {
        None => ("…".to_owned(), None),
        Some(None) => ("Down".to_owned(), Some(RED)),
        Some(Some(ms)) => (format!("{ms}ms"), (ms >= SLOW_MS).then_some(RED)),
    };
    LiveData::Lamp { text, caption: Some(host.unwrap_or("Ping").to_owned()), lit }
}

/// Add the port when the host has none.
fn address(host: &str) -> String {
    let has_port = host.rsplit_once(':').is_some_and(|(h, p)| p.parse::<u16>().is_ok() && (!h.contains(':') || h.ends_with(']')));
    if has_port {
        host.to_owned()
    } else if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:443")
    } else {
        format!("{host}:443")
    }
}

/// Name lookup is left out of the time.
fn measure(target: &str) -> Option<u128> {
    let addr = target.to_socket_addrs().ok()?.next()?;
    let start = Instant::now();
    TcpStream::connect_timeout(&addr, TIMEOUT).ok()?;
    Some(start.elapsed().as_millis())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports() {
        for (given, want) in [("example.com", "example.com:443"), ("10.0.0.1:80", "10.0.0.1:80"), ("::1", "[::1]:443"), ("[::1]:80", "[::1]:80")] {
            assert_eq!(address(given), want);
        }
    }

    #[test]
    fn measures_a_local_listener() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        assert!(measure(&l.local_addr().unwrap().to_string()).is_some());
    }
}
