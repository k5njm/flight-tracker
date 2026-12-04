use crate::models::{InflightWifiState, Telemetry};
use reqwest::Client;
use serde::Deserialize;
use serde_json::Value;
use std::time::Duration;

/// Southwest Airlines onboard Wi-Fi endpoint (`http://getconnected.southwestwifi.com/current.json`).
const SOUTHWEST_ENDPOINTS: &[&str] = &[
    "http://getconnected.southwestwifi.com/current.json",
    "https://getconnected.southwestwifi.com/current.json",
];

/// Panasonic Avionics onboard moving-map endpoint (United, Lufthansa, ANA, Virgin, etc.).
const PANASONIC_ENDPOINTS: &[&str] = &[
    "https://services.inflightpanasonic.aero/inflight/services/flightdata/v2/flightdata",
    "https://services.inflightpanasonic.aero/inflight/services/flightdata/v1/flightdata",
];

/// American Airlines Viasat captive portal endpoint (stubbed parser, probes fast).
const AA_VIASAT_ENDPOINT: &str = "https://www.aainflight.com/api/v1/connectivity/viasat/flight";

#[derive(Debug, Deserialize)]
struct SouthwestCurrent {
    pcent_flt_complete: Option<Value>,
    #[serde(rename = "altVal")]
    alt_val: Option<Value>,
    #[serde(rename = "gspdVal")]
    gspd_val: Option<Value>,
    lat: Option<Value>,
    lon: Option<Value>,
    dtzone: Option<String>,
    within_us: Option<bool>,
    etad: Option<String>,
    ttgc: Option<String>,
    dist_remain: Option<Value>,
    actime24: Option<String>,
    satcomm_status: Option<SouthwestSatcom>,
}

#[derive(Debug, Deserialize)]
struct SouthwestSatcom {
    commlink: Option<String>,
    linkparams: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PanasonicFlightData {
    td_id_fltdata_altitude: Option<Value>,
    td_id_fltdata_ground_speed: Option<Value>,
    td_id_fltdata_true_airspeed: Option<Value>,
    td_id_fltdata_heading: Option<Value>,
    td_id_fltdata_latitude: Option<Value>,
    td_id_fltdata_longitude: Option<Value>,
    td_id_fltdata_distance_from_origin: Option<Value>,
    td_id_fltdata_distance_to_destination: Option<Value>,
    td_id_fltdata_time_to_destination: Option<String>,
    td_id_fltdata_outside_air_temperature: Option<Value>,
}

fn val_as_f64(v: &Option<Value>) -> Option<f64> {
    match v {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.trim().replace(',', "").parse::<f64>().ok(),
        _ => None,
    }
}

fn val_as_i32(v: &Option<Value>) -> Option<i32> {
    val_as_f64(v).map(|x| x.round() as i32)
}

pub fn parse_southwest_json(raw: &str, endpoint: &str) -> Option<InflightWifiState> {
    let sw: SouthwestCurrent = serde_json::from_str(raw).ok()?;
    let alt = val_as_i32(&sw.alt_val);
    let lat = val_as_f64(&sw.lat);
    let lon = val_as_f64(&sw.lon);
    // Require at least one real telemetry signal so random captive portal HTML/JSON doesn't false-match
    if alt.is_none() && lat.is_none() && sw.pcent_flt_complete.is_none() {
        return None;
    }

    // Southwest `gspdVal` is reported in mph on many tails; treat as mph->kts or store directly
    // (Southwest portal displays mph; convert mph to kts so cockpit units stay consistent, ~0.868976)
    let gs_kts = val_as_f64(&sw.gspd_val).map(|mph| mph * 0.868976);
    // `dist_remain` on Southwest portal is statute miles -> nautical miles
    let dist_nm = val_as_f64(&sw.dist_remain).map(|mi| mi * 0.868976);
    let pct = val_as_f64(&sw.pcent_flt_complete);

    let eta = match (sw.etad, sw.dtzone) {
        (Some(t), Some(tz)) if !t.is_empty() => Some(format!("{t} {tz}")),
        (Some(t), None) if !t.is_empty() => Some(t),
        _ => None,
    };

    let satcom = sw.satcomm_status.map(|s| {
        match (s.commlink, s.linkparams) {
            (Some(c), Some(l)) => format!("{c} ({l})"),
            (Some(c), None) => c,
            _ => "active".to_string(),
        }
    });

    let telemetry = Telemetry {
        lat,
        lon,
        alt_baro_ft: alt,
        ground_speed_kts: gs_kts,
        dist_remaining_nm: dist_nm,
        percent_complete: pct,
        time_remaining_str: sw.ttgc.filter(|s| !s.is_empty()),
        eta_local_str: eta,
        on_ground: alt.is_some_and(|a| a < 200),
        source: "southwest-wifi".to_string(),
        ..Default::default()
    };

    Some(InflightWifiState {
        provider_name: "Southwest Inflight Wi-Fi".to_string(),
        carrier_hint: "Southwest Airlines".to_string(),
        endpoint: endpoint.to_string(),
        satcom_status: satcom,
        within_us: sw.within_us,
        local_aircraft_time: sw.actime24,
        telemetry,
    })
}

pub fn parse_panasonic_json(raw: &str, endpoint: &str) -> Option<InflightWifiState> {
    let p: PanasonicFlightData = serde_json::from_str(raw).ok()?;
    let alt = val_as_i32(&p.td_id_fltdata_altitude);
    let lat = val_as_f64(&p.td_id_fltdata_latitude);
    let lon = val_as_f64(&p.td_id_fltdata_longitude);
    if alt.is_none() && lat.is_none() {
        return None;
    }

    let dist_from = val_as_f64(&p.td_id_fltdata_distance_from_origin);
    let dist_to = val_as_f64(&p.td_id_fltdata_distance_to_destination);
    let pct = match (dist_from, dist_to) {
        (Some(f), Some(t)) if f + t > 1.0 => Some((f / (f + t)) * 100.0),
        _ => None,
    };

    let telemetry = Telemetry {
        lat,
        lon,
        alt_baro_ft: alt,
        ground_speed_kts: val_as_f64(&p.td_id_fltdata_ground_speed),
        true_airspeed_kts: val_as_f64(&p.td_id_fltdata_true_airspeed),
        track_deg: val_as_f64(&p.td_id_fltdata_heading),
        outside_temp_c: val_as_f64(&p.td_id_fltdata_outside_air_temperature),
        dist_flown_nm: dist_from,
        dist_remaining_nm: dist_to,
        percent_complete: pct,
        time_remaining_str: p.td_id_fltdata_time_to_destination,
        on_ground: alt.is_some_and(|a| a < 200),
        source: "panasonic-wifi".to_string(),
        ..Default::default()
    };

    Some(InflightWifiState {
        provider_name: "Panasonic Avionics IFE".to_string(),
        carrier_hint: "Onboard IFE".to_string(),
        endpoint: endpoint.to_string(),
        satcom_status: Some("onboard-ife".to_string()),
        within_us: None,
        local_aircraft_time: None,
        telemetry,
    })
}

pub struct InflightDetector {
    http: Client,
}

impl InflightDetector {
    pub fn new() -> Self {
        let http = Client::builder()
            .timeout(Duration::from_millis(900))
            .connect_timeout(Duration::from_millis(600))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self { http }
    }

    /// Fast concurrent probe across known airline onboard Wi-Fi JSON endpoints.
    /// Returns `Some(InflightWifiState)` if currently connected to an airplane portal.
    pub async fn probe(&self) -> Option<InflightWifiState> {
        let sw_fut = self.probe_southwest();
        let pana_fut = self.probe_panasonic();
        let aa_fut = self.probe_aa_viasat_stub();

        let (sw, pana, aa) = tokio::join!(sw_fut, pana_fut, aa_fut);
        sw.or(pana).or(aa)
    }

    async fn probe_southwest(&self) -> Option<InflightWifiState> {
        for ep in SOUTHWEST_ENDPOINTS {
            if let Ok(resp) = self.http.get(*ep).send().await {
                if resp.status().is_success() {
                    if let Ok(text) = resp.text().await {
                        if let Some(state) = parse_southwest_json(&text, ep) {
                            return Some(state);
                        }
                    }
                }
            }
        }
        None
    }

    async fn probe_panasonic(&self) -> Option<InflightWifiState> {
        for ep in PANASONIC_ENDPOINTS {
            if let Ok(resp) = self.http.get(*ep).send().await {
                if resp.status().is_success() {
                    if let Ok(text) = resp.text().await {
                        if let Some(state) = parse_panasonic_json(&text, ep) {
                            return Some(state);
                        }
                    }
                }
            }
        }
        None
    }

    /// Stubbed American Airlines Viasat probe — ready to expand once captured live onboard.
    async fn probe_aa_viasat_stub(&self) -> Option<InflightWifiState> {
        let resp = self.http.get(AA_VIASAT_ENDPOINT).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let v: Value = resp.json().await.ok()?;
        let lat = v.pointer("/latitude").and_then(Value::as_f64);
        let lon = v.pointer("/longitude").and_then(Value::as_f64);
        let alt = v
            .pointer("/altitude")
            .and_then(Value::as_f64)
            .map(|a| a.round() as i32);
        if lat.is_none() && alt.is_none() {
            return None;
        }
        Some(InflightWifiState {
            provider_name: "AA Viasat Inflight Wi-Fi".to_string(),
            carrier_hint: "American Airlines".to_string(),
            endpoint: AA_VIASAT_ENDPOINT.to_string(),
            satcom_status: Some("viasat".to_string()),
            within_us: None,
            local_aircraft_time: None,
            telemetry: Telemetry {
                lat,
                lon,
                alt_baro_ft: alt,
                ground_speed_kts: v.pointer("/groundSpeed").and_then(Value::as_f64),
                source: "aa-viasat-wifi".to_string(),
                ..Default::default()
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_southwest_payload() {
        let sample = r#"{
            "sat_commlink_portal": {"status": "conn_ok", "time": "Sun Sep 24 22:02:19 2023"},
            "pcent_flt_complete": 33,
            "altVal": "35998",
            "lon": "-100.755",
            "satcomm_status": {"commlink": "active", "linkparams": "not-stale"},
            "dtzone": "PDT",
            "within_us": true,
            "etad": "06:19 PM",
            "lat": "40.201",
            "gspdVal": "487",
            "ttgc": "2h 25m",
            "dist_remain": "1167",
            "actime24": "15:54"
        }"#;
        let state = parse_southwest_json(sample, SOUTHWEST_ENDPOINTS[0]).expect("should parse");
        assert_eq!(state.telemetry.alt_baro_ft, Some(35998));
        assert_eq!(state.telemetry.percent_complete, Some(33.0));
        assert_eq!(state.telemetry.time_remaining_str.as_deref(), Some("2h 25m"));
        assert_eq!(state.telemetry.eta_local_str.as_deref(), Some("06:19 PM PDT"));
        assert_eq!(state.satcom_status.as_deref(), Some("active (not-stale)"));
    }

    #[test]
    fn parses_panasonic_payload() {
        let sample = r#"{
            "td_id_fltdata_altitude": "37000",
            "td_id_fltdata_ground_speed": 472,
            "td_id_fltdata_heading": 88,
            "td_id_fltdata_latitude": 39.85,
            "td_id_fltdata_longitude": -104.67,
            "td_id_fltdata_distance_from_origin": 400,
            "td_id_fltdata_distance_to_destination": 600,
            "td_id_fltdata_time_to_destination": "1h 15m",
            "td_id_fltdata_outside_air_temperature": -54
        }"#;
        let state = parse_panasonic_json(sample, PANASONIC_ENDPOINTS[0]).expect("should parse");
        assert_eq!(state.telemetry.alt_baro_ft, Some(37000));
        assert_eq!(state.telemetry.percent_complete, Some(40.0));
        assert_eq!(state.telemetry.outside_temp_c, Some(-54.0));
    }
}
