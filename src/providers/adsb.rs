use crate::config::AppConfig;
use crate::models::{AircraftInfo, Telemetry};
use crate::sources::{home_adsb_url, local_adsb_candidates};
use reqwest::Client;
use serde::Deserialize;
use serde_json::Value;
use std::fs;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct AdsbMatch {
    pub callsign: Option<String>,
    pub aircraft: AircraftInfo,
    pub telemetry: Telemetry,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AdsbAircraft {
    #[serde(alias = "icao24")]
    pub hex: Option<String>,
    #[serde(alias = "callsign")]
    pub flight: Option<String>,
    #[serde(alias = "registration")]
    pub r: Option<String>,
    pub t: Option<String>,
    pub desc: Option<String>,
    #[serde(alias = "altitude")]
    pub alt_baro: Option<Value>,
    pub alt_geom: Option<f64>,
    pub nav_altitude_mcp: Option<f64>,
    #[serde(alias = "groundspeed")]
    pub gs: Option<f64>,
    pub tas: Option<f64>,
    pub mach: Option<f64>,
    #[serde(alias = "heading")]
    pub track: Option<f64>,
    #[serde(alias = "vertical_rate")]
    pub baro_rate: Option<f64>,
    pub geom_rate: Option<f64>,
    #[serde(alias = "latitude")]
    pub lat: Option<f64>,
    #[serde(alias = "longitude")]
    pub lon: Option<f64>,
    pub squawk: Option<String>,
    pub oat: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct AdsbV2Response {
    #[serde(default)]
    ac: Vec<AdsbAircraft>,
    #[serde(default)]
    aircraft: Vec<AdsbAircraft>,
}

fn parse_aircraft_list(raw: &str) -> Option<Vec<AdsbAircraft>> {
    // Standard readsb / dump1090 / adsb.lol object: {"ac": [...]} or {"aircraft": [...]}
    if let Ok(obj) = serde_json::from_str::<AdsbV2Response>(raw) {
        if !obj.ac.is_empty() {
            return Some(obj.ac);
        }
        if !obj.aircraft.is_empty() {
            return Some(obj.aircraft);
        }
        // Valid empty aircraft.json object (0 aircraft currently in range)
        if raw.contains("\"aircraft\"") || raw.contains("\"ac\"") {
            return Some(Vec::new());
        }
    }
    // jet1090 / rs1090 raw JSON array: [...]
    if let Ok(arr) = serde_json::from_str::<Vec<AdsbAircraft>>(raw) {
        return Some(arr);
    }
    None
}

fn parse_alt_baro(v: &Option<Value>) -> (Option<i32>, bool) {
    match v {
        Some(Value::Number(n)) => (n.as_i64().map(|x| x as i32), false),
        Some(Value::String(s)) if s.eq_ignore_ascii_case("ground") => (Some(0), true),
        Some(Value::String(s)) => (s.trim().parse::<i32>().ok(), false),
        _ => (None, false),
    }
}

impl AdsbAircraft {
    pub fn into_match(self, source: &str) -> AdsbMatch {
        let (alt_baro_ft, on_ground) = parse_alt_baro(&self.alt_baro);
        let callsign = self
            .flight
            .map(|s| s.trim().to_ascii_uppercase())
            .filter(|s| !s.is_empty());
        let reg = self
            .r
            .map(|s| s.trim().to_ascii_uppercase())
            .filter(|s| !s.is_empty());
        let hex = self
            .hex
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty());
        let icao_type = self
            .t
            .map(|s| s.trim().to_ascii_uppercase())
            .filter(|s| !s.is_empty());

        let aircraft = AircraftInfo {
            registration: reg,
            hex,
            icao_type,
            model: self.desc,
            manufacturer: None,
            operator: None,
        };

        let telemetry = Telemetry {
            lat: self.lat,
            lon: self.lon,
            alt_baro_ft,
            alt_geom_ft: self.alt_geom.map(|v| v.round() as i32),
            nav_alt_mcp_ft: self.nav_altitude_mcp.map(|v| v.round() as i32),
            ground_speed_kts: self.gs,
            true_airspeed_kts: self.tas,
            mach: self.mach,
            track_deg: self.track,
            vertical_rate_fpm: self.baro_rate.or(self.geom_rate).map(|v| v.round() as i32),
            squawk: self.squawk,
            on_ground,
            outside_temp_c: self.oat,
            source: source.to_string(),
            ..Default::default()
        };

        AdsbMatch {
            callsign,
            aircraft,
            telemetry,
        }
    }
}

/// Snapshot of a local or home receiver's full `aircraft.json` table for instant in-memory matching.
#[derive(Debug, Clone)]
pub struct FeedSnapshot {
    pub source_label: String,
    pub endpoint: String,
    pub aircraft: Vec<AdsbAircraft>,
}

impl FeedSnapshot {
    pub fn find_callsign(&self, callsign: &str) -> Option<AdsbMatch> {
        let cs = callsign.trim().to_ascii_uppercase();
        self.aircraft
            .iter()
            .find(|a| {
                a.flight
                    .as_deref()
                    .map(|f| f.trim().eq_ignore_ascii_case(&cs))
                    .unwrap_or(false)
            })
            .cloned()
            .map(|a| a.into_match(&self.source_label))
    }

    pub fn find_registration(&self, reg: &str) -> Option<AdsbMatch> {
        let reg = reg.trim().to_ascii_uppercase();
        self.aircraft
            .iter()
            .find(|a| {
                a.r.as_deref()
                    .map(|r| r.trim().eq_ignore_ascii_case(&reg))
                    .unwrap_or(false)
            })
            .cloned()
            .map(|a| a.into_match(&self.source_label))
    }

    pub fn find_hex(&self, hex: &str) -> Option<AdsbMatch> {
        let hex = hex.trim().to_ascii_lowercase();
        self.aircraft
            .iter()
            .find(|a| {
                a.hex
                    .as_deref()
                    .map(|h| h.trim().eq_ignore_ascii_case(&hex))
                    .unwrap_or(false)
            })
            .cloned()
            .map(|a| a.into_match(&self.source_label))
    }
}

pub struct AdsbClient {
    http: Client,
    fast_http: Client,
    local_files: Vec<String>,
    local_urls: Vec<String>,
    home_url: String,
}

impl AdsbClient {
    pub fn new(http: Client, cfg: &AppConfig) -> Self {
        let fast_http = Client::builder()
            .timeout(Duration::from_millis(900))
            .connect_timeout(Duration::from_millis(600))
            .build()
            .unwrap_or_else(|_| http.clone());
        let (local_files, local_urls) = local_adsb_candidates(cfg);
        Self {
            http,
            fast_http,
            local_files,
            local_urls,
            home_url: home_adsb_url(cfg),
        }
    }

    pub fn home_url(&self) -> &str {
        &self.home_url
    }

    /// Probe local device ADS-B receiver (file paths + localhost readsb/dump1090/jet1090).
    pub async fn fetch_local_feed(&self) -> Option<FeedSnapshot> {
        for path in &self.local_files {
            if let Ok(raw) = fs::read_to_string(path) {
                if let Some(aircraft) = parse_aircraft_list(&raw) {
                    return Some(FeedSnapshot {
                        source_label: "local-sdr".to_string(),
                        endpoint: path.clone(),
                        aircraft,
                    });
                }
            }
        }
        for url in &self.local_urls {
            if let Ok(resp) = self.fast_http.get(url).send().await {
                if resp.status().is_success() {
                    if let Ok(raw) = resp.text().await {
                        if let Some(aircraft) = parse_aircraft_list(&raw) {
                            return Some(FeedSnapshot {
                                source_label: "local-sdr".to_string(),
                                endpoint: url.clone(),
                                aircraft,
                            });
                        }
                    }
                }
            }
        }
        None
    }

    /// Probe home ADS-B receiver over Tailscale (e.g. `http://nucbox:8080/data/aircraft.json`).
    pub async fn fetch_home_feed(&self) -> Option<FeedSnapshot> {
        let resp = self.fast_http.get(&self.home_url).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let raw = resp.text().await.ok()?;
        let aircraft = parse_aircraft_list(&raw)?;
        Some(FeedSnapshot {
            source_label: "home-adsb".to_string(),
            endpoint: self.home_url.clone(),
            aircraft,
        })
    }

    /// Quick public internet ADS-B health check (used only when no query call was made yet).
    pub async fn check_internet_reachable(&self) -> bool {
        self.fast_http
            .get("https://api.adsb.lol/v2/squawk/7700")
            .send()
            .await
            .map(|r| r.status().is_success())
            .unwrap_or(false)
    }

    /// Query public internet ADS-B (`adsb.lol` -> `airplanes.live`) by ICAO callsign.
    pub async fn public_by_callsign(&self, callsign: &str) -> (Option<AdsbMatch>, bool) {
        let cs = callsign.trim().to_ascii_uppercase();
        if cs.is_empty() {
            return (None, false);
        }
        let (m, ok) = self
            .query_v2(&format!("https://api.adsb.lol/v2/callsign/{cs}"), "adsb.lol")
            .await;
        if m.is_some() {
            return (m, true);
        }
        let (m2, ok2) = self
            .query_v2(
                &format!("https://api.airplanes.live/v2/callsign/{cs}"),
                "airplanes.live",
            )
            .await;
        (m2, ok || ok2)
    }

    /// Query public internet ADS-B by tail registration.
    pub async fn public_by_registration(&self, reg: &str) -> (Option<AdsbMatch>, bool) {
        let reg = reg.trim().to_ascii_uppercase();
        if reg.is_empty() {
            return (None, false);
        }
        let (m, ok) = self
            .query_v2(&format!("https://api.adsb.lol/v2/reg/{reg}"), "adsb.lol")
            .await;
        if m.is_some() {
            return (m, true);
        }
        let (m2, ok2) = self
            .query_v2(
                &format!("https://api.airplanes.live/v2/reg/{reg}"),
                "airplanes.live",
            )
            .await;
        (m2, ok || ok2)
    }

    /// Query public internet ADS-B by Mode-S hex.
    pub async fn public_by_hex(&self, hex: &str) -> (Option<AdsbMatch>, bool) {
        let hex = hex.trim().to_ascii_lowercase();
        if hex.is_empty() {
            return (None, false);
        }
        let (m, ok) = self
            .query_v2(&format!("https://api.adsb.lol/v2/hex/{hex}"), "adsb.lol")
            .await;
        if m.is_some() {
            return (m, true);
        }
        let (m2, ok2) = self
            .query_v2(
                &format!("https://api.airplanes.live/v2/hex/{hex}"),
                "airplanes.live",
            )
            .await;
        (m2, ok || ok2)
    }

    async fn query_v2(&self, url: &str, source: &str) -> (Option<AdsbMatch>, bool) {
        let Ok(resp) = self.http.get(url).send().await else {
            return (None, false);
        };
        if !resp.status().is_success() {
            return (None, false);
        }
        let Ok(parsed) = resp.json::<AdsbV2Response>().await else {
            return (None, true);
        };
        let ac = parsed
            .ac
            .into_iter()
            .next()
            .or_else(|| parsed.aircraft.into_iter().next());
        (ac.map(|a| a.into_match(source)), true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_adsb_lol_payload_with_type_field() {
        let raw = r#"{
            "ac": [{
                "hex": "ac4f6f",
                "type": "adsb_icao",
                "flight": "SWA457  ",
                "r": "N8922Q",
                "t": "B38M",
                "alt_baro": 36000,
                "alt_geom": 36550,
                "gs": 408.4,
                "track": 256.41,
                "baro_rate": 0,
                "squawk": "2637",
                "nav_altitude_mcp": 36000,
                "lat": 40.378830,
                "lon": -101.759583
            }]
        }"#;
        let list = parse_aircraft_list(raw).expect("must parse adsb.lol payload");
        assert_eq!(list.len(), 1);
        let m = list[0].clone().into_match("adsb.lol");
        assert_eq!(m.callsign.as_deref(), Some("SWA457"));
        assert_eq!(m.aircraft.registration.as_deref(), Some("N8922Q"));
        assert_eq!(m.aircraft.icao_type.as_deref(), Some("B38M"));
        assert_eq!(m.telemetry.alt_baro_ft, Some(36000));
    }
}
