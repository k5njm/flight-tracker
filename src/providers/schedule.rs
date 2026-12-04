use crate::airports;
use crate::config::AppConfig;
use crate::models::{AircraftInfo, EndpointInfo};
use chrono::{DateTime, NaiveDate, Utc};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::sync::Arc;
use tokio::sync::Mutex;

const CACHE_TTL_SECS: i64 = 600; // 10 minutes (protects RapidAPI 400-unit/mo free tier)

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct ScheduleResult {
    pub status: Option<String>,
    pub callsign: Option<String>,
    pub airline_name: Option<String>,
    pub departure: EndpointInfo,
    pub arrival: EndpointInfo,
    pub aircraft: AircraftInfo,
    pub total_legs: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AeroFlight {
    call_sign: Option<String>,
    status: Option<String>,
    departure: Option<AeroMovement>,
    arrival: Option<AeroMovement>,
    airline: Option<AeroAirline>,
    aircraft: Option<AeroAircraft>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AeroMovement {
    airport: Option<AeroAirport>,
    terminal: Option<String>,
    gate: Option<String>,
    runway: Option<String>,
    baggage_belt: Option<String>,
    scheduled_time: Option<AeroTime>,
    revised_time: Option<AeroTime>,
    predicted_time: Option<AeroTime>,
    runway_time: Option<AeroTime>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AeroAirport {
    icao: Option<String>,
    iata: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AeroTime {
    utc: Option<String>,
    local: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AeroAirline {
    name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AeroAircraft {
    reg: Option<String>,
    mode_s: Option<String>,
    model: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DiskCacheEntry {
    fetched_at_unix: i64,
    flights: Vec<AeroFlight>,
}

fn parse_utc(s: Option<&str>) -> Option<DateTime<Utc>> {
    let raw = s?.trim();
    if let Ok(dt) = DateTime::parse_from_rfc3339(raw) {
        return Some(dt.with_timezone(&Utc));
    }
    // AeroDataBox commonly formats UTC as "2026-12-04 22:15Z" (no seconds)
    let stripped = raw.trim_end_matches('Z').replace('T', " ");
    if let Ok(ndt) = chrono::NaiveDateTime::parse_from_str(&stripped, "%Y-%m-%d %H:%M") {
        return Some(ndt.and_utc());
    }
    if let Ok(ndt) = chrono::NaiveDateTime::parse_from_str(&stripped, "%Y-%m-%d %H:%M:%S") {
        return Some(ndt.and_utc());
    }
    None
}

fn format_local_hm(s: Option<&str>) -> Option<String> {
    let raw = s?.trim();
    let time_part = raw.split(['T', ' ']).nth(1)?;
    if time_part.len() >= 5 {
        Some(time_part[..5].to_string())
    } else {
        Some(time_part.to_string())
    }
}

fn convert_movement(m: Option<AeroMovement>) -> EndpointInfo {
    let Some(m) = m else {
        return EndpointInfo::default();
    };
    let ap_db = airports::db();
    let raw_code = m
        .airport
        .as_ref()
        .and_then(|a| a.iata.clone().or_else(|| a.icao.clone()));
    let airport = m.airport.as_ref().and_then(|a| {
        a.icao
            .as_deref()
            .and_then(|c| ap_db.lookup(c))
            .or_else(|| a.iata.as_deref().and_then(|c| ap_db.lookup(c)))
    });

    let sched_utc = parse_utc(m.scheduled_time.as_ref().and_then(|t| t.utc.as_deref()));
    let rev_utc = parse_utc(m.revised_time.as_ref().and_then(|t| t.utc.as_deref()));
    let rwy_utc = parse_utc(m.runway_time.as_ref().and_then(|t| t.utc.as_deref()));

    let delay_minutes = match (sched_utc, rev_utc) {
        (Some(s), Some(r)) => Some((r - s).num_minutes()),
        _ => None,
    };

    EndpointInfo {
        airport,
        raw_code,
        terminal: m.terminal.filter(|s| !s.is_empty()),
        gate: m.gate.filter(|s| !s.is_empty()),
        runway: m.runway.filter(|s| !s.is_empty()),
        baggage_belt: m.baggage_belt.filter(|s| !s.is_empty()),
        scheduled_local: format_local_hm(m.scheduled_time.as_ref().and_then(|t| t.local.as_deref())),
        estimated_local: format_local_hm(m.revised_time.as_ref().and_then(|t| t.local.as_deref())),
        predicted_local: format_local_hm(m.predicted_time.as_ref().and_then(|t| t.local.as_deref())),
        actual_local: format_local_hm(m.runway_time.as_ref().and_then(|t| t.local.as_deref())),
        delay_minutes,
        scheduled_utc: sched_utc,
        estimated_utc: rev_utc,
        actual_utc: rwy_utc,
    }
}

fn airport_matches_code(ap: Option<&AeroAirport>, code: &str) -> bool {
    let Some(ap) = ap else { return false };
    let c = code.trim().to_ascii_uppercase();
    ap.iata
        .as_deref()
        .map(|s| s.eq_ignore_ascii_case(&c))
        .unwrap_or(false)
        || ap
            .icao
            .as_deref()
            .map(|s| s.eq_ignore_ascii_case(&c))
            .unwrap_or(false)
}

fn pick_leg(
    flights: &[AeroFlight],
    origin_hint: Option<&str>,
    dest_hint: Option<&str>,
) -> Option<ScheduleResult> {
    if flights.is_empty() {
        return None;
    }
    let chosen = flights
        .iter()
        .find(|f| {
            let orig_ok = origin_hint
                .map(|o| airport_matches_code(f.departure.as_ref().and_then(|d| d.airport.as_ref()), o))
                .unwrap_or(true);
            let dest_ok = dest_hint
                .map(|d| airport_matches_code(f.arrival.as_ref().and_then(|a| a.airport.as_ref()), d))
                .unwrap_or(true);
            orig_ok && dest_ok
        })
        .unwrap_or(&flights[0])
        .clone();

    let aircraft = match chosen.aircraft {
        Some(a) => AircraftInfo {
            registration: a.reg.map(|s| s.trim().to_ascii_uppercase()),
            hex: a.mode_s.map(|s| s.trim().to_ascii_lowercase()),
            icao_type: None,
            model: a.model,
            manufacturer: None,
            operator: None,
        },
        None => AircraftInfo::default(),
    };

    Some(ScheduleResult {
        status: chosen.status,
        callsign: chosen.call_sign.map(|s| s.trim().to_ascii_uppercase()),
        airline_name: chosen.airline.and_then(|a| a.name),
        departure: convert_movement(chosen.departure),
        arrival: convert_movement(chosen.arrival),
        aircraft,
        total_legs: flights.len(),
    })
}

pub struct ScheduleClient {
    http: Client,
    api_key: Option<String>,
    host_mode: String,
    cache: Arc<Mutex<HashMap<String, DiskCacheEntry>>>,
}

impl ScheduleClient {
    pub fn new(http: Client, api_key: Option<String>, host_mode: Option<String>) -> Self {
        let initial = Self::load_disk_cache();
        Self {
            http,
            api_key,
            host_mode: host_mode.unwrap_or_else(|| "rapidapi".to_string()),
            cache: Arc::new(Mutex::new(initial)),
        }
    }

    pub fn is_configured(&self) -> bool {
        self.api_key.is_some()
    }

    fn cache_path() -> std::path::PathBuf {
        AppConfig::config_dir().join("schedule-cache.json")
    }

    fn load_disk_cache() -> HashMap<String, DiskCacheEntry> {
        fs::read_to_string(Self::cache_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    fn save_disk_cache(map: &HashMap<String, DiskCacheEntry>) {
        let dir = AppConfig::config_dir();
        let _ = fs::create_dir_all(&dir);
        if let Ok(json) = serde_json::to_string(map) {
            let _ = fs::write(Self::cache_path(), json);
        }
    }

    /// Query AeroDataBox for flight number + date (gives scheduled/revised/predicted times,
    /// terminals, gates, runway, baggage belt, and assigned tail).
    /// Cached on disk + in memory for 10 minutes so RapidAPI's free 400-unit/mo tier lasts.
    pub async fn fetch_flight(
        &self,
        flight_number: &str,
        date: NaiveDate,
        origin_hint: Option<&str>,
        dest_hint: Option<&str>,
    ) -> Option<ScheduleResult> {
        let key = self.api_key.as_deref()?;
        let num = flight_number.trim().to_ascii_uppercase();
        if num.is_empty() {
            return None;
        }
        let date_str = date.format("%Y-%m-%d").to_string();
        let cache_key = format!("{num}:{date_str}");
        let now = Utc::now().timestamp();

        {
            let guard = self.cache.lock().await;
            if let Some(entry) = guard.get(&cache_key) {
                if now - entry.fetched_at_unix < CACHE_TTL_SECS {
                    return pick_leg(&entry.flights, origin_hint, dest_hint);
                }
            }
        }

        let req = if self.host_mode.eq_ignore_ascii_case("apimarket") {
            let url = format!(
                "https://prod.api.market/api/v1/aedbx/aerodatabox/flights/number/{num}/{date_str}"
            );
            self.http.get(url).header("x-api-market-key", key)
        } else {
            let url = format!(
                "https://aerodatabox.p.rapidapi.com/flights/number/{num}/{date_str}"
            );
            self.http
                .get(url)
                .header("X-RapidAPI-Key", key)
                .header("X-RapidAPI-Host", "aerodatabox.p.rapidapi.com")
        };

        let flights = match req.send().await {
            Ok(resp) if resp.status().is_success() => {
                resp.json::<Vec<AeroFlight>>().await.unwrap_or_default()
            }
            _ => return None,
        };

        let result = pick_leg(&flights, origin_hint, dest_hint);

        let mut guard = self.cache.lock().await;
        // Prune stale entries older than 24h
        guard.retain(|_, v| now - v.fetched_at_unix < 86400);
        guard.insert(
            cache_key,
            DiskCacheEntry {
                fetched_at_unix: now,
                flights,
            },
        );
        Self::save_disk_cache(&guard);

        result
    }
}
