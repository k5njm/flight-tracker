use crate::airlines::parse_flight_query;
use crate::airports::{self, bearing_deg, great_circle_points, haversine_nm};
use crate::models::{
    AircraftInfo, EndpointInfo, FlightPhase, FlightSnapshot, InboundState, InflightWifiState,
    LegSummary, Telemetry,
};
use chrono::{Duration, Local, Utc};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DemoScenario {
    /// In-flight on Southwest Wi-Fi (PHX -> DAL), advancing in real time
    InflightSouthwestWifi,
    /// Pre-flight at LAS gate C9 (WN 53 -> DAL), tracking live inbound SWA457 from DSM!
    PreflightInbound,
}

pub fn build_demo_snapshot(scenario: DemoScenario, tick: u64) -> FlightSnapshot {
    let ap_db = airports::db();
    let today = Local::now().date_naive();
    let now = Utc::now();

    match scenario {
        DemoScenario::InflightSouthwestWifi => {
            let phx = ap_db.lookup("KPHX").unwrap();
            let dal = ap_db.lookup("KDAL").unwrap();
            let pts = great_circle_points(phx.lat, phx.lon, dal.lat, dal.lon, 100);
            let idx = (52 + (tick as usize % 36)).min(95);
            let (lon, lat) = pts[idx];
            let (nlon, nlat) = pts[(idx + 1).min(100)];
            let track = bearing_deg(lat, lon, nlat, nlon);

            let total = haversine_nm(phx.lat, phx.lon, dal.lat, dal.lon);
            let rem = haversine_nm(lat, lon, dal.lat, dal.lon);
            let flown = (total - rem).max(0.0);
            let pct = (flown / total * 100.0).clamp(0.0, 100.0);

            // Simulate cruise transitioning to descent past 72%
            let (alt, vr, phase) = if pct > 75.0 {
                let d_alt = (37000.0 - (pct - 75.0) * 1100.0).max(8500.0) as i32;
                (d_alt, -1650, FlightPhase::Descending)
            } else {
                (37000 + ((tick % 3) as i32 - 1) * 25, 0, FlightPhase::Cruising)
            };
            let gs = 468.0 + ((tick % 5) as f64 - 2.0) * 1.8;
            let mins = ((rem / gs) * 60.0).round() as i64;
            let ttgc = format!("{}h {:02}m", mins / 60, mins % 60);

            let trail = pts[..=idx].to_vec();
            let alt_hist: Vec<u64> = (0..=idx.min(48))
                .map(|i| {
                    if i < 10 {
                        (3500 + i * 3350) as u64
                    } else if i > 38 {
                        (37000usize.saturating_sub((i - 38) * 1800)) as u64
                    } else {
                        37000
                    }
                })
                .collect();

            let telemetry = Telemetry {
                lat: Some(lat),
                lon: Some(lon),
                alt_baro_ft: Some(alt),
                alt_geom_ft: Some(alt + 425),
                nav_alt_mcp_ft: Some(if pct > 75.0 { 11000 } else { 37000 }),
                ground_speed_kts: Some(gs),
                true_airspeed_kts: Some(442.0),
                mach: Some(0.785),
                track_deg: Some(track),
                vertical_rate_fpm: Some(vr),
                squawk: Some("2602".to_string()),
                on_ground: false,
                outside_temp_c: Some(-52.0),
                dist_remaining_nm: Some(rem),
                dist_flown_nm: Some(flown),
                percent_complete: Some(pct),
                time_remaining_str: Some(ttgc),
                eta_local_str: Some("03:42 PM CST".to_string()),
                source: "southwest-wifi".to_string(),
            };

            let wifi = InflightWifiState {
                provider_name: "Southwest Inflight Wi-Fi".to_string(),
                carrier_hint: "Southwest Airlines".to_string(),
                endpoint: "http://getconnected.southwestwifi.com/current.json".to_string(),
                satcom_status: Some("active (not-stale)".to_string()),
                within_us: Some(true),
                local_aircraft_time: Some("14:38".to_string()),
                telemetry: telemetry.clone(),
            };

            FlightSnapshot {
                query: parse_flight_query("WN 490", today, Some("N8632A".to_string())),
                phase,
                status_text: "On Time · In Flight (Onboard Wi-Fi Local Telemetry)".to_string(),
                airline_name: Some("Southwest Airlines".to_string()),
                departure: EndpointInfo {
                    airport: Some(phx),
                    raw_code: Some("PHX".to_string()),
                    terminal: Some("4".to_string()),
                    gate: Some("C14".to_string()),
                    baggage_belt: None,
                    scheduled_local: Some("12:15".to_string()),
                    estimated_local: Some("12:18".to_string()),
                    actual_local: Some("12:19".to_string()),
                    ..Default::default()
                },
                arrival: EndpointInfo {
                    airport: Some(dal),
                    raw_code: Some("DAL".to_string()),
                    terminal: Some("Main".to_string()),
                    gate: Some("12".to_string()),
                    baggage_belt: Some("3".to_string()),
                    scheduled_local: Some("15:45".to_string()),
                    estimated_local: Some("15:42".to_string()),
                    actual_local: None,
                    ..Default::default()
                },
                aircraft: AircraftInfo {
                    registration: Some("N8632A".to_string()),
                    hex: Some("abdc9b".to_string()),
                    icao_type: Some("B738".to_string()),
                    model: Some("Boeing 737-8H4 (WL)".to_string()),
                    manufacturer: Some("Boeing".to_string()),
                    operator: Some("Southwest Airlines".to_string()),
                },
                telemetry: Some(telemetry),
                inbound: Some(InboundState {
                    callsign: "SWA270".to_string(),
                    origin: ap_db.lookup("KBWI"),
                    destination: ap_db.lookup("KPHX"),
                    telemetry: None,
                    distance_to_dest_nm: None,
                    eta_minutes: None,
                    progress_pct: None,
                }),
                recent_legs: vec![
                    LegSummary {
                        callsign: "SWA490".to_string(),
                        departure_icao: Some("KPHX".into()),
                        departure_iata: Some("PHX".into()),
                        arrival_icao: Some("KDAL".into()),
                        arrival_iata: Some("DAL".into()),
                        first_seen: now - Duration::minutes(75),
                        last_seen: now,
                        is_current: true,
                        is_inbound: false,
                    },
                    LegSummary {
                        callsign: "SWA270".to_string(),
                        departure_icao: Some("KBWI".into()),
                        departure_iata: Some("BWI".into()),
                        arrival_icao: Some("KPHX".into()),
                        arrival_iata: Some("PHX".into()),
                        first_seen: now - Duration::hours(6),
                        last_seen: now - Duration::minutes(125),
                        is_current: false,
                        is_inbound: true,
                    },
                    LegSummary {
                        callsign: "SWA2241".to_string(),
                        departure_icao: Some("KDEN".into()),
                        departure_iata: Some("DEN".into()),
                        arrival_icao: Some("KBWI".into()),
                        arrival_iata: Some("BWI".into()),
                        first_seen: now - Duration::hours(11),
                        last_seen: now - Duration::hours(7),
                        is_current: false,
                        is_inbound: false,
                    },
                ],
                inflight_wifi: Some(wifi),
                active_sources: vec![
                    "DEMO".into(),
                    "Southwest Inflight Wi-Fi".into(),
                    "adsb.lol".into(),
                    "OpenSky".into(),
                ],
                source_statuses: Vec::new(),
                faa_alerts: Vec::new(),
                faa_checked: true,
                departure_metar: None,
                arrival_metar: None,
                warnings: Vec::new(),
                opensky_credits_remaining: Some(3970),
                last_updated: now,
                trail,
                altitude_history: alt_hist,
                is_demo: true,
            }
        }

        DemoScenario::PreflightInbound => {
            let mdw = ap_db.lookup("KMDW").unwrap();
            let den = ap_db.lookup("KDEN").unwrap();
            let sfo = ap_db.lookup("KSFO").unwrap();

            let inb_pts = great_circle_points(mdw.lat, mdw.lon, den.lat, den.lon, 80);
            let idx = (58 + (tick as usize % 20)).min(78);
            let (lon, lat) = inb_pts[idx];
            let (nlon, nlat) = inb_pts[(idx + 1).min(80)];
            let track = bearing_deg(lat, lon, nlat, nlon);
            let rem = haversine_nm(lat, lon, den.lat, den.lon);
            let gs = 412.0;
            let eta_min = ((rem / gs) * 60.0).round() as i64;

            let inb_tel = Telemetry {
                lat: Some(lat),
                lon: Some(lon),
                alt_baro_ft: Some((28000.0 - (idx - 58) as f64 * 900.0).max(9500.0) as i32),
                ground_speed_kts: Some(gs),
                track_deg: Some(track),
                vertical_rate_fpm: Some(-1450),
                squawk: Some("3412".to_string()),
                dist_remaining_nm: Some(rem),
                source: "adsb.lol (inbound)".to_string(),
                ..Default::default()
            };

            FlightSnapshot {
                query: parse_flight_query("WN 1420", today, Some("N8712L".to_string())),
                phase: FlightPhase::InboundEnRoute,
                status_text: format!(
                    "Pre-Flight · Inbound SWA884 descending into DEN ({:.0} nm out · ETA {}m)",
                    rem, eta_min
                ),
                airline_name: Some("Southwest Airlines".to_string()),
                departure: EndpointInfo {
                    airport: Some(den.clone()),
                    raw_code: Some("DEN".to_string()),
                    terminal: Some("C".to_string()),
                    gate: Some("C38".to_string()),
                    scheduled_local: Some("16:40".to_string()),
                    estimated_local: Some("16:45".to_string()),
                    ..Default::default()
                },
                arrival: EndpointInfo {
                    airport: Some(sfo),
                    raw_code: Some("SFO".to_string()),
                    terminal: Some("1".to_string()),
                    gate: Some("B18".to_string()),
                    scheduled_local: Some("18:25".to_string()),
                    estimated_local: Some("18:28".to_string()),
                    ..Default::default()
                },
                aircraft: AircraftInfo {
                    registration: Some("N8712L".to_string()),
                    hex: Some("ac011a".to_string()),
                    icao_type: Some("B38M".to_string()),
                    model: Some("Boeing 737 MAX 8".to_string()),
                    manufacturer: Some("Boeing".to_string()),
                    operator: Some("Southwest Airlines".to_string()),
                },
                telemetry: None,
                inbound: Some(InboundState {
                    callsign: "SWA884".to_string(),
                    origin: Some(mdw),
                    destination: Some(den),
                    telemetry: Some(inb_tel),
                    distance_to_dest_nm: Some(rem),
                    eta_minutes: Some(eta_min),
                    progress_pct: Some(72.0),
                }),
                recent_legs: vec![
                    LegSummary {
                        callsign: "SWA884".to_string(),
                        departure_icao: Some("KMDW".into()),
                        departure_iata: Some("MDW".into()),
                        arrival_icao: Some("KDEN".into()),
                        arrival_iata: Some("DEN".into()),
                        first_seen: now - Duration::minutes(115),
                        last_seen: now,
                        is_current: false,
                        is_inbound: true,
                    },
                    LegSummary {
                        callsign: "SWA511".to_string(),
                        departure_icao: Some("KMCO".into()),
                        departure_iata: Some("MCO".into()),
                        arrival_icao: Some("KMDW".into()),
                        arrival_iata: Some("MDW".into()),
                        first_seen: now - Duration::hours(6),
                        last_seen: now - Duration::hours(3),
                        is_current: false,
                        is_inbound: false,
                    },
                ],
                inflight_wifi: None,
                active_sources: vec![
                    "DEMO".into(),
                    "AeroDataBox".into(),
                    "adsb.lol (inbound)".into(),
                    "OpenSky".into(),
                ],
                source_statuses: Vec::new(),
                faa_alerts: Vec::new(),
                faa_checked: true,
                departure_metar: None,
                arrival_metar: None,
                warnings: Vec::new(),
                opensky_credits_remaining: Some(3970),
                last_updated: now,
                trail: inb_pts[..=idx].to_vec(),
                altitude_history: vec![
                    34000, 34000, 33800, 32000, 30500, 28000, 26200, 24400, 22600, 20800, 19000,
                    17200, 15400, 13600,
                ],
                is_demo: true,
            }
        }
    }
}
