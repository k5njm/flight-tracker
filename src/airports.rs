use crate::models::AirportRef;
use std::collections::HashMap;
use std::sync::OnceLock;

const AIRPORTS_TSV: &str = include_str!("../data/airports.tsv");

pub struct AirportDb {
    by_icao: HashMap<String, AirportRef>,
    by_iata: HashMap<String, AirportRef>,
}

static DB: OnceLock<AirportDb> = OnceLock::new();

pub fn db() -> &'static AirportDb {
    DB.get_or_init(AirportDb::load)
}

impl AirportDb {
    fn load() -> Self {
        let mut by_icao: HashMap<String, AirportRef> = HashMap::with_capacity(8192);
        let mut by_iata: HashMap<String, AirportRef> = HashMap::with_capacity(8192);

        for line in AIRPORTS_TSV.lines() {
            let mut cols = line.split('\t');
            let Some(icao) = cols.next() else { continue };
            let Some(iata) = cols.next() else { continue };
            let Some(name) = cols.next() else { continue };
            let Some(city) = cols.next() else { continue };
            let Some(country) = cols.next() else { continue };
            let Some(lat_s) = cols.next() else { continue };
            let Some(lon_s) = cols.next() else { continue };
            let elev_ft = cols.next().and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
            let tz = cols.next().unwrap_or("").to_string();

            let Ok(lat) = lat_s.parse::<f64>() else { continue };
            let Ok(lon) = lon_s.parse::<f64>() else { continue };

            let ap = AirportRef {
                icao: icao.to_string(),
                iata: iata.to_string(),
                name: name.to_string(),
                city: city.to_string(),
                country: country.to_string(),
                lat,
                lon,
                elevation_ft: elev_ft,
                tz,
            };

            if !icao.is_empty() {
                by_icao.insert(icao.to_ascii_uppercase(), ap.clone());
            }
            if !iata.is_empty() {
                // Prefer standard 4-char ICAO entries (e.g. KDEN, KDAL) over smaller heliports on collision
                let key = iata.to_ascii_uppercase();
                let replace = match by_iata.get(&key) {
                    None => true,
                    Some(existing) => existing.icao.len() != 4 && ap.icao.len() == 4,
                };
                if replace {
                    by_iata.insert(key, ap);
                }
            }
        }

        Self { by_icao, by_iata }
    }

    pub fn lookup(&self, code: &str) -> Option<AirportRef> {
        let upper = code.trim().to_ascii_uppercase();
        if upper.is_empty() {
            return None;
        }
        self.by_icao
            .get(&upper)
            .or_else(|| self.by_iata.get(&upper))
            .cloned()
    }

    #[allow(dead_code)]
    pub fn nearest(&self, lat: f64, lon: f64, max_nm: f64) -> Option<(AirportRef, f64)> {
        let mut best: Option<(&AirportRef, f64)> = None;
        for ap in self.by_iata.values() {
            let d = haversine_nm(lat, lon, ap.lat, ap.lon);
            if d <= max_nm {
                if best.is_none_or(|(_, bd)| d < bd) {
                    best = Some((ap, d));
                }
            }
        }
        best.map(|(ap, d)| (ap.clone(), d))
    }
}

/// Great-circle distance in nautical miles.
pub fn haversine_nm(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    const EARTH_RADIUS_NM: f64 = 3440.065;
    let d_lat = (lat2 - lat1).to_radians();
    let d_lon = (lon2 - lon1).to_radians();
    let a = (d_lat / 2.0).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (d_lon / 2.0).sin().powi(2);
    let c = 2.0 * a.sqrt().atan2((1.0 - a).sqrt());
    EARTH_RADIUS_NM * c
}

/// Initial bearing in degrees (0..360) from point 1 to point 2.
pub fn bearing_deg(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let phi1 = lat1.to_radians();
    let phi2 = lat2.to_radians();
    let d_lam = (lon2 - lon1).to_radians();
    let y = d_lam.sin() * phi2.cos();
    let x = phi1.cos() * phi2.sin() - phi1.sin() * phi2.cos() * d_lam.cos();
    (y.atan2(x).to_degrees() + 360.0) % 360.0
}

/// Interpolate points along the great-circle path between (lat1, lon1) and (lat2, lon2).
/// Returns `(lon, lat)` pairs for Canvas plotting.
pub fn great_circle_points(lat1: f64, lon1: f64, lat2: f64, lon2: f64, steps: usize) -> Vec<(f64, f64)> {
    let steps = steps.max(2);
    let phi1 = lat1.to_radians();
    let lam1 = lon1.to_radians();
    let phi2 = lat2.to_radians();
    let lam2 = lon2.to_radians();

    let x1 = phi1.cos() * lam1.cos();
    let y1 = phi1.cos() * lam1.sin();
    let z1 = phi1.sin();

    let x2 = phi2.cos() * lam2.cos();
    let y2 = phi2.cos() * lam2.sin();
    let z2 = phi2.sin();

    let dot = (x1 * x2 + y1 * y2 + z1 * z2).clamp(-1.0, 1.0);
    let omega = dot.acos();

    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let f = i as f64 / steps as f64;
        let (x, y, z) = if omega.abs() < 1e-6 {
            (x1 + f * (x2 - x1), y1 + f * (y2 - y1), z1 + f * (z2 - z1))
        } else {
            let sin_o = omega.sin();
            let a = ((1.0 - f) * omega).sin() / sin_o;
            let b = (f * omega).sin() / sin_o;
            (a * x1 + b * x2, a * y1 + b * y2, a * z1 + b * z2)
        };
        let lat = z.atan2((x * x + y * y).sqrt()).to_degrees();
        let lon = y.atan2(x).to_degrees();
        pts.push((lon, lat));
    }
    pts
}

pub fn compass_cardinal(deg: f64) -> &'static str {
    const DIRS: [&str; 16] = [
        "N", "NNE", "NE", "ENE", "E", "ESE", "SE", "SSE", "S", "SSW", "SW", "WSW", "W", "WNW",
        "NW", "NNW",
    ];
    let idx = (((deg % 360.0) + 360.0) % 360.0 / 22.5).round() as usize % 16;
    DIRS[idx]
}
