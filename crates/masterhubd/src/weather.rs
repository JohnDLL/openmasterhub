//! The `weather` widget: current conditions from Open-Meteo (no key needed). Requests run
//! off the controller thread and are cached.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use masterhub_core::render::LiveData;
use serde_json::Value;

const EVERY: Duration = Duration::from_secs(15 * 60);
const RETRY: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Entry {
    next: Option<Instant>,
    /// Degrees Celsius and the WMO weather code.
    now: Option<(f64, u64)>,
}

static PLACES: LazyLock<Mutex<HashMap<String, Entry>>> = LazyLock::new(Default::default);

pub fn live(location: &str, fahrenheit: bool) -> LiveData {
    let location = location.trim();
    if location.is_empty() {
        return text("?", "No location");
    }
    let mut places = PLACES.lock().unwrap();
    let e = places.entry(location.to_owned()).or_default();
    if e.next.is_none_or(|t| Instant::now() >= t) {
        // Pushed back again when the request ends; this stops a second request meanwhile.
        e.next = Some(Instant::now() + RETRY);
        let location = location.to_owned();
        thread::spawn(move || match fetch(&location) {
            Ok(now) => {
                if let Some(e) = PLACES.lock().unwrap().get_mut(&location) {
                    e.now = Some(now);
                    e.next = Some(Instant::now() + EVERY);
                }
            }
            Err(err) => log::warn!("weather for {location}: {err:#}"),
        });
    }
    match e.now {
        Some((celsius, code)) => {
            let t = if fahrenheit { celsius * 9.0 / 5.0 + 32.0 } else { celsius };
            text(&format!("{}°", t.round() as i64), describe(code))
        }
        None => text("…", "Weather"),
    }
}

fn text(t: &str, caption: &str) -> LiveData {
    LiveData::Text { text: t.to_owned(), caption: Some(caption.to_owned()) }
}

fn get(url: &str, query: &[(&str, &str)]) -> Result<Value> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(10))).build().into();
    let mut req = agent.get(url);
    for (k, v) in query {
        req = req.query(k, v);
    }
    Ok(req.call()?.body_mut().read_json()?)
}

fn coordinates(location: &str) -> Option<(f64, f64)> {
    let (a, b) = location.split_once(',')?;
    let (lat, lon) = (a.trim().parse::<f64>().ok()?, b.trim().parse::<f64>().ok()?);
    (lat.abs() <= 90.0 && lon.abs() <= 180.0).then_some((lat, lon))
}

fn fetch(location: &str) -> Result<(f64, u64)> {
    let (lat, lon) = match coordinates(location) {
        Some(c) => c,
        None => {
            let found = get("https://geocoding-api.open-meteo.com/v1/search", &[("name", location), ("count", "1")])?;
            let first = &found["results"][0];
            first["latitude"].as_f64().zip(first["longitude"].as_f64()).context("place not found; use a city name alone, or latitude,longitude")?
        }
    };
    let v = get(
        "https://api.open-meteo.com/v1/forecast",
        &[("latitude", &lat.to_string()), ("longitude", &lon.to_string()), ("current", "temperature_2m,weather_code")],
    )?;
    parse(&v)
}

fn parse(v: &Value) -> Result<(f64, u64)> {
    let c = &v["current"];
    c["temperature_2m"].as_f64().zip(c["weather_code"].as_u64()).context("no current conditions in the reply")
}

/// WMO weather interpretation codes, in words that fit a key.
fn describe(code: u64) -> &'static str {
    match code {
        0 => "Clear",
        1 | 2 => "Partly",
        3 => "Cloudy",
        45 | 48 => "Fog",
        51..=57 => "Drizzle",
        61..=67 | 80..=82 => "Rain",
        71..=77 | 85 | 86 => "Snow",
        95..=99 => "Storm",
        _ => "Weather",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_reply() {
        let v = serde_json::json!({ "current": { "temperature_2m": 4.5, "weather_code": 61 } });
        assert_eq!(parse(&v).unwrap(), (4.5, 61));
        assert_eq!(describe(61), "Rain");
    }

    #[test]
    fn coordinates_or_a_name() {
        assert_eq!(coordinates("40.7, -74.0"), Some((40.7, -74.0)));
        assert_eq!(coordinates("Paris, France"), None);
    }
}
