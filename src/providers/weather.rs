use reqwest::Client;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct AirportMetar {
    pub icao: String,
    pub temp_c: Option<f64>,
    pub wind_dir_deg: Option<i32>,
    pub wind_speed_kt: Option<i32>,
    pub wind_gust_kt: Option<i32>,
    pub visibility: Option<String>,
    pub flight_category: Option<String>,
    pub raw_ob: Option<String>,
}

impl AirportMetar {
    pub fn summary_line(&self) -> String {
        let temp_s = self
            .temp_c
            .map(|c| {
                let f = c * 9.0 / 5.0 + 32.0;
                format!("{:.0}°F ({:.0}°C)", f, c)
            })
            .unwrap_or_else(|| "—".to_string());

        let wind_s = match (self.wind_dir_deg, self.wind_speed_kt, self.wind_gust_kt) {
            (_, Some(0), _) => "Calm".to_string(),
            (Some(d), Some(s), Some(g)) => format!("{d:03}°/{s}G{g}kt"),
            (Some(d), Some(s), None) => format!("{d:03}°/{s}kt"),
            (None, Some(s), Some(g)) => format!("VRB/{s}G{g}kt"),
            (None, Some(s), None) => format!("VRB/{s}kt"),
            _ => "—".to_string(),
        };

        let vis_s = self
            .visibility
            .as_deref()
            .map(|v| format!("Vis {v}SM"))
            .unwrap_or_default();

        format!("{temp_s} · Wind {wind_s} · {vis_s}")
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawMetar {
    icao_id: Option<String>,
    temp: Option<f64>,
    wdir: Option<Value>,
    wspd: Option<f64>,
    wgst: Option<f64>,
    visib: Option<Value>,
    flt_cat: Option<String>,
    raw_ob: Option<String>,
}

fn val_to_i32(v: &Option<Value>) -> Option<i32> {
    match v {
        Some(Value::Number(n)) => n.as_f64().map(|x| x.round() as i32),
        Some(Value::String(s)) => s.trim().parse::<i32>().ok(),
        _ => None,
    }
}

fn val_to_str(v: &Option<Value>) -> Option<String> {
    match v {
        Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

pub struct WeatherClient {
    http: Client,
    cache: Arc<Mutex<HashMap<String, (Instant, AirportMetar)>>>,
}

impl WeatherClient {
    pub fn new(http: Client) -> Self {
        Self {
            http,
            cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Fetch live NOAA aviationweather.gov METARs for ICAO codes (free, no key, cached 10 min).
    pub async fn fetch_metars(&self, icaos: &[String]) -> HashMap<String, AirportMetar> {
        let mut out = HashMap::new();
        let mut to_fetch = Vec::new();

        {
            let guard = self.cache.lock().await;
            for code in icaos {
                let u = code.trim().to_ascii_uppercase();
                if u.len() != 4 {
                    continue;
                }
                if let Some((ts, m)) = guard.get(&u) {
                    if ts.elapsed() < Duration::from_secs(600) {
                        out.insert(u, m.clone());
                        continue;
                    }
                }
                if !to_fetch.contains(&u) {
                    to_fetch.push(u);
                }
            }
        }

        if to_fetch.is_empty() {
            return out;
        }

        let ids = to_fetch.join(",");
        let url = format!("https://aviationweather.gov/api/data/metar?ids={ids}&format=json");
        let Ok(resp) = self
            .http
            .get(&url)
            .timeout(Duration::from_secs(5))
            .send()
            .await
        else {
            return out;
        };
        if !resp.status().is_success() {
            return out;
        }
        let Ok(raw_list) = resp.json::<Vec<RawMetar>>().await else {
            return out;
        };

        let mut guard = self.cache.lock().await;
        for r in raw_list {
            let Some(icao) = r.icao_id.map(|s| s.to_ascii_uppercase()) else {
                continue;
            };
            let m = AirportMetar {
                icao: icao.clone(),
                temp_c: r.temp,
                wind_dir_deg: val_to_i32(&r.wdir),
                wind_speed_kt: r.wspd.map(|x| x.round() as i32),
                wind_gust_kt: r.wgst.map(|x| x.round() as i32),
                visibility: val_to_str(&r.visib),
                flight_category: r.flt_cat.filter(|s| !s.is_empty()),
                raw_ob: r.raw_ob,
            };
            guard.insert(icao.clone(), (Instant::now(), m.clone()));
            out.insert(icao, m);
        }

        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_metar_summary() {
        let m = AirportMetar {
            icao: "KDAL".into(),
            temp_c: Some(20.6),
            wind_dir_deg: Some(200),
            wind_speed_kt: Some(5),
            wind_gust_kt: None,
            visibility: Some("10+".into()),
            flight_category: Some("VFR".into()),
            raw_ob: None,
        };
        assert_eq!(m.summary_line(), "69°F (21°C) · Wind 200°/5kt · Vis 10+SM");
    }
}
