use crate::airports;
use crate::models::{AircraftInfo, EndpointInfo};
use chrono::{DateTime, NaiveDate, Utc};
use reqwest::Client;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct ScheduleResult {
    pub status: Option<String>,
    pub callsign: Option<String>,
    pub airline_name: Option<String>,
    pub departure: EndpointInfo,
    pub arrival: EndpointInfo,
    pub aircraft: AircraftInfo,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AeroFlight {
    call_sign: Option<String>,
    status: Option<String>,
    departure: Option<AeroMovement>,
    arrival: Option<AeroMovement>,
    airline: Option<AeroAirline>,
    aircraft: Option<AeroAircraft>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AeroMovement {
    airport: Option<AeroAirport>,
    terminal: Option<String>,
    gate: Option<String>,
    baggage_belt: Option<String>,
    scheduled_time: Option<AeroTime>,
    revised_time: Option<AeroTime>,
    predicted_time: Option<AeroTime>,
    runway_time: Option<AeroTime>,
}

#[derive(Debug, Deserialize)]
struct AeroAirport {
    icao: Option<String>,
    iata: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AeroTime {
    utc: Option<String>,
    local: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AeroAirline {
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AeroAircraft {
    reg: Option<String>,
    mode_s: Option<String>,
    model: Option<String>,
}

fn parse_utc(s: Option<&str>) -> Option<DateTime<Utc>> {
    let raw = s?.trim();
    // AeroDataBox sometimes formats UTC as "2026-12-04 15:30Z" instead of RFC3339 "T"
    let normalized = raw.replace(' ', "T");
    DateTime::parse_from_rfc3339(&normalized)
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}

fn format_local_hm(s: Option<&str>) -> Option<String> {
    let raw = s?.trim();
    // e.g. "2026-12-04 08:30-07:00" or "2026-12-04T08:30:00-07:00" -> "08:30"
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

    let est = m.revised_time.as_ref().or(m.predicted_time.as_ref());

    EndpointInfo {
        airport,
        raw_code,
        terminal: m.terminal.filter(|s| !s.is_empty()),
        gate: m.gate.filter(|s| !s.is_empty()),
        baggage_belt: m.baggage_belt.filter(|s| !s.is_empty()),
        scheduled_local: format_local_hm(m.scheduled_time.as_ref().and_then(|t| t.local.as_deref())),
        estimated_local: format_local_hm(est.and_then(|t| t.local.as_deref())),
        actual_local: format_local_hm(m.runway_time.as_ref().and_then(|t| t.local.as_deref())),
        scheduled_utc: parse_utc(m.scheduled_time.as_ref().and_then(|t| t.utc.as_deref())),
        estimated_utc: parse_utc(est.and_then(|t| t.utc.as_deref())),
        actual_utc: parse_utc(m.runway_time.as_ref().and_then(|t| t.utc.as_deref())),
    }
}

pub struct ScheduleClient {
    http: Client,
    api_key: Option<String>,
    host_mode: String,
    cache: Arc<Mutex<HashMap<String, (Instant, Option<ScheduleResult>)>>>,
}

impl ScheduleClient {
    pub fn new(http: Client, api_key: Option<String>, host_mode: Option<String>) -> Self {
        Self {
            http,
            api_key,
            host_mode: host_mode.unwrap_or_else(|| "rapidapi".to_string()),
            cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn is_configured(&self) -> bool {
        self.api_key.is_some()
    }

    /// Query AeroDataBox for flight number + date (gives gates, terminals, schedule, and assigned tail).
    /// Cached for 5 minutes so low-quota free tiers (400 units/mo) aren't burned by 15s ADS-B refreshes.
    pub async fn fetch_flight(&self, flight_number: &str, date: NaiveDate) -> Option<ScheduleResult> {
        let key = self.api_key.as_deref()?;
        let num = flight_number.trim().to_ascii_uppercase();
        if num.is_empty() {
            return None;
        }
        let date_str = date.format("%Y-%m-%d").to_string();
        let cache_key = format!("{num}:{date_str}");

        {
            let guard = self.cache.lock().await;
            if let Some((ts, cached)) = guard.get(&cache_key) {
                if ts.elapsed() < Duration::from_secs(300) {
                    return cached.clone();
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

        let result = match req.send().await {
            Ok(resp) if resp.status().is_success() => {
                resp.json::<Vec<AeroFlight>>()
                    .await
                    .ok()
                    .and_then(|flights| flights.into_iter().next())
                    .map(|f| {
                        let aircraft = match f.aircraft {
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
                        ScheduleResult {
                            status: f.status,
                            callsign: f.call_sign.map(|s| s.trim().to_ascii_uppercase()),
                            airline_name: f.airline.and_then(|a| a.name),
                            departure: convert_movement(f.departure),
                            arrival: convert_movement(f.arrival),
                            aircraft,
                        }
                    })
            }
            _ => None,
        };

        let mut guard = self.cache.lock().await;
        guard.insert(cache_key, (Instant::now(), result.clone()));
        result
    }
}
