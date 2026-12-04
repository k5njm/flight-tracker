pub mod adsb;
pub mod faa;
pub mod inflight;
pub mod metadata;
pub mod opensky;
pub mod schedule;
pub mod weather;

use crate::airlines::parse_flight_query;
use crate::airports::{self, haversine_nm};
use crate::config::AppConfig;
use crate::models::{FlightPhase, FlightQuery, FlightSnapshot, InboundState};
use crate::sources::{
    SourceHealth, SourceKind, SourceSelection, SourceStatus, detect_rtlsdr_usb,
};
use chrono::Utc;
use reqwest::Client;
use std::time::Duration;

pub struct FlightAggregator {
    adsb: adsb::AdsbClient,
    faa: faa::FaaClient,
    weather: weather::WeatherClient,
    opensky: opensky::OpenSkyClient,
    metadata: metadata::MetadataClient,
    schedule: schedule::ScheduleClient,
    inflight: inflight::InflightDetector,
}

impl FlightAggregator {
    pub fn new(cfg: &AppConfig) -> Self {
        let http = Client::builder()
            .timeout(Duration::from_secs(10))
            .user_agent("flight-tracker-tui/0.1")
            .build()
            .unwrap_or_else(|_| Client::new());

        Self {
            adsb: adsb::AdsbClient::new(http.clone(), cfg),
            faa: faa::FaaClient::new(http.clone()),
            weather: weather::WeatherClient::new(http.clone()),
            opensky: opensky::OpenSkyClient::new(
                http.clone(),
                cfg.opensky_client_id.clone(),
                cfg.opensky_client_secret.clone(),
            ),
            metadata: metadata::MetadataClient::new(http.clone()),
            schedule: schedule::ScheduleClient::new(
                http,
                cfg.aerodatabox_api_key.clone(),
                cfg.aerodatabox_host.clone(),
            ),
            inflight: inflight::InflightDetector::new(),
        }
    }

    pub async fn probe_inflight_only(&self) -> Option<crate::models::InflightWifiState> {
        self.inflight.probe().await
    }

    /// Probe availability of all 4 data source tiers concurrently.
    pub async fn probe_all_sources(&self, sel: &SourceSelection) -> Vec<SourceStatus> {
        let (local_feed, home_feed, wifi_opt, net_ok) = tokio::join!(
            async {
                if sel.local_adsb {
                    self.adsb.fetch_local_feed().await
                } else {
                    None
                }
            },
            async {
                if sel.home_adsb {
                    self.adsb.fetch_home_feed().await
                } else {
                    None
                }
            },
            async {
                if sel.airplane_wifi {
                    self.inflight.probe().await
                } else {
                    None
                }
            },
            async {
                if sel.internet {
                    self.adsb.check_internet_reachable().await
                } else {
                    false
                }
            },
        );

        build_source_statuses(
            sel,
            net_ok,
            wifi_opt.as_ref().map(|w| w.provider_name.as_str()),
            home_feed.as_ref(),
            self.adsb.home_url(),
            local_feed.as_ref(),
        )
    }

    /// Intelligently fetch and merge a complete `FlightSnapshot` across whichever
    /// combination of the 4 source tiers is enabled and currently reachable.
    pub async fn fetch(
        &self,
        query: &FlightQuery,
        sel: &SourceSelection,
        prev_trail: &[(f64, f64)],
        prev_alt_history: &[u64],
    ) -> FlightSnapshot {
        let mut snap = FlightSnapshot::empty(query.clone());
        snap.trail = prev_trail.to_vec();
        snap.altitude_history = prev_alt_history.to_vec();

        // Pre-populate user-supplied --from / --to airports immediately
        let ap_db = airports::db();
        if let Some(orig_code) = query.origin_override.as_deref() {
            snap.departure.airport = ap_db.lookup(orig_code);
            snap.departure.raw_code = Some(orig_code.to_ascii_uppercase());
        }
        if let Some(dest_code) = query.destination_override.as_deref() {
            snap.arrival.airport = ap_db.lookup(dest_code);
            snap.arrival.raw_code = Some(dest_code.to_ascii_uppercase());
        }

        // Normalize explicit inbound flight override (e.g. "WN457" -> "SWA457")
        let inbound_callsign_override = query.inbound_flight_override.as_deref().map(|raw| {
            let parsed = parse_flight_query(raw, query.date, None);
            parsed
                .icao_callsign
                .unwrap_or_else(|| raw.trim().to_ascii_uppercase())
        });

        // 1. Concurrently probe all enabled tiers:
        //    - Local device SDR feed (aircraft.json / jet1090)
        //    - Home Tailscale feed (nucbox:8080)
        //    - Airplane onboard Wi-Fi portal
        //    - Internet: optional AeroDataBox schedule + adsb.lol callsign/reg/inbound
        let local_fut = async {
            if sel.local_adsb {
                self.adsb.fetch_local_feed().await
            } else {
                None
            }
        };
        let home_fut = async {
            if sel.home_adsb {
                self.adsb.fetch_home_feed().await
            } else {
                None
            }
        };
        let wifi_fut = async {
            if sel.airplane_wifi {
                self.inflight.probe().await
            } else {
                None
            }
        };

        let sched_num = query
            .iata_flight
            .as_deref()
            .or(query.icao_callsign.as_deref())
            .unwrap_or(&query.raw_input);
        let sched_fut = async {
            if sel.internet {
                self.schedule
                    .fetch_flight(
                        sched_num,
                        query.date,
                        query.origin_override.as_deref(),
                        query.destination_override.as_deref(),
                    )
                    .await
            } else {
                None
            }
        };

        let pub_cs_fut = async {
            if sel.internet {
                if let Some(cs) = query.icao_callsign.as_deref() {
                    self.adsb.public_by_callsign(cs).await
                } else {
                    (None, false)
                }
            } else {
                (None, false)
            }
        };

        let pub_reg_fut = async {
            if sel.internet {
                if let Some(reg) = query.registration_override.as_deref() {
                    self.adsb.public_by_registration(reg).await
                } else {
                    (None, false)
                }
            } else {
                (None, false)
            }
        };

        let pub_inb_fut = async {
            if sel.internet {
                if let Some(ref inb_cs) = inbound_callsign_override {
                    self.adsb.public_by_callsign(inb_cs).await
                } else {
                    (None, false)
                }
            } else {
                (None, false)
            }
        };

        let (
            local_feed,
            home_feed,
            wifi_opt,
            sched_opt,
            (pub_cs_opt, net_ok1),
            (pub_reg_opt, net_ok2),
            (pub_inb_opt, net_ok3),
        ) = tokio::join!(
            local_fut,
            home_fut,
            wifi_fut,
            sched_fut,
            pub_cs_fut,
            pub_reg_fut,
            pub_inb_fut
        );

        let mut internet_reachable = net_ok1 || net_ok2 || net_ok3 || sched_opt.is_some();

        // Apply onboard Wi-Fi if detected
        let wifi_name_for_status = wifi_opt.as_ref().map(|w| w.provider_name.clone());
        if let Some(wifi) = wifi_opt {
            snap.active_sources.push(wifi.provider_name.clone());
            snap.inflight_wifi = Some(wifi);
        }

        // Apply AeroDataBox schedule if available (fills gates, terminals, times, tail)
        if let Some(sched) = sched_opt {
            snap.active_sources.push("AeroDataBox".to_string());
            if let Some(name) = sched.airline_name {
                snap.airline_name = Some(name);
            }
            if let Some(st) = sched.status {
                snap.status_text = st;
            }
            // Preserve user overrides if present, otherwise use schedule
            if snap.departure.airport.is_none() {
                snap.departure = sched.departure;
            } else {
                snap.departure.terminal = sched.departure.terminal;
                snap.departure.gate = sched.departure.gate;
                snap.departure.runway = sched.departure.runway;
                snap.departure.scheduled_local = sched.departure.scheduled_local;
                snap.departure.estimated_local = sched.departure.estimated_local;
                snap.departure.predicted_local = sched.departure.predicted_local;
                snap.departure.actual_local = sched.departure.actual_local;
                snap.departure.delay_minutes = sched.departure.delay_minutes;
            }
            if snap.arrival.airport.is_none() {
                snap.arrival = sched.arrival;
            } else {
                snap.arrival.terminal = sched.arrival.terminal;
                snap.arrival.gate = sched.arrival.gate;
                snap.arrival.runway = sched.arrival.runway;
                snap.arrival.baggage_belt = sched.arrival.baggage_belt;
                snap.arrival.scheduled_local = sched.arrival.scheduled_local;
                snap.arrival.estimated_local = sched.arrival.estimated_local;
                snap.arrival.predicted_local = sched.arrival.predicted_local;
                snap.arrival.actual_local = sched.arrival.actual_local;
                snap.arrival.delay_minutes = sched.arrival.delay_minutes;
            }
            merge_aircraft(&mut snap.aircraft, sched.aircraft);
        }

        // Helper closure to resolve a callsign / reg / hex prioritizing:
        // Local SDR -> Home Tailscale ADS-B -> Public Internet ADS-B
        let find_local_or_home_cs = |cs: &str| {
            local_feed
                .as_ref()
                .and_then(|f| f.find_callsign(cs))
                .or_else(|| home_feed.as_ref().and_then(|f| f.find_callsign(cs)))
        };
        let find_local_or_home_reg = |reg: &str| {
            local_feed
                .as_ref()
                .and_then(|f| f.find_registration(reg))
                .or_else(|| home_feed.as_ref().and_then(|f| f.find_registration(reg)))
        };
        let find_local_or_home_hex = |hex: &str| {
            local_feed
                .as_ref()
                .and_then(|f| f.find_hex(hex))
                .or_else(|| home_feed.as_ref().and_then(|f| f.find_hex(hex)))
        };

        // 2. Match primary flight across Local SDR -> Home ADS-B -> Internet ADS-B
        let mut live_adsb = query
            .icao_callsign
            .as_deref()
            .and_then(find_local_or_home_cs)
            .or(pub_cs_opt);

        // 3. If primary flight isn't airborne yet, check explicit --inbound callsign OR assigned tail!
        if live_adsb.is_none() {
            let inbound_match = inbound_callsign_override
                .as_deref()
                .and_then(find_local_or_home_cs)
                .or(pub_inb_opt);

            let reg_to_check = query
                .registration_override
                .clone()
                .or_else(|| snap.aircraft.registration.clone());
            let hex_to_check = snap.aircraft.hex.clone();

            let tail_match = if inbound_match.is_some() {
                inbound_match
            } else if let Some(ref reg) = reg_to_check {
                find_local_or_home_reg(reg).or(pub_reg_opt).or({
                    if sel.internet {
                        let (m, ok) = self.adsb.public_by_registration(reg).await;
                        internet_reachable |= ok;
                        m
                    } else {
                        None
                    }
                })
            } else if let Some(ref hex) = hex_to_check {
                find_local_or_home_hex(hex).or({
                    if sel.internet {
                        let (m, ok) = self.adsb.public_by_hex(hex).await;
                        internet_reachable |= ok;
                        m
                    } else {
                        None
                    }
                })
            } else {
                None
            };

            if let Some(tm) = tail_match {
                let target_cs = query.icao_callsign.as_deref().unwrap_or("");
                let flying_different_leg = inbound_callsign_override.is_some()
                    || tm
                        .callsign
                        .as_deref()
                        .map(|c| !target_cs.is_empty() && !c.eq_ignore_ascii_case(target_cs))
                        .unwrap_or(false);

                merge_aircraft(&mut snap.aircraft, tm.aircraft.clone());
                if flying_different_leg {
                    let inbound_cs = tm
                        .callsign
                        .clone()
                        .or_else(|| inbound_callsign_override.clone())
                        .unwrap_or_else(|| "INBOUND".to_string());
                    let dest_ap = snap.departure.airport.clone();
                    let dist = match (&tm.telemetry.lat, &tm.telemetry.lon, &dest_ap) {
                        (Some(lat), Some(lon), Some(ap)) => {
                            Some(haversine_nm(*lat, *lon, ap.lat, ap.lon))
                        }
                        _ => None,
                    };
                    let eta_min = match (dist, tm.telemetry.ground_speed_kts) {
                        (Some(d), Some(gs)) if gs > 60.0 => Some(((d / gs) * 60.0).round() as i64),
                        _ => None,
                    };
                    snap.active_sources
                        .push(format!("{} (inbound)", tm.telemetry.source));
                    snap.inbound = Some(InboundState {
                        callsign: inbound_cs,
                        origin: None,
                        destination: dest_ap,
                        telemetry: Some(tm.telemetry),
                        distance_to_dest_nm: dist,
                        eta_minutes: eta_min,
                        progress_pct: None,
                    });
                } else {
                    live_adsb = Some(tm);
                }
            }
        }

        if let Some(m) = live_adsb {
            snap.active_sources.push(m.telemetry.source.clone());
            merge_aircraft(&mut snap.aircraft, m.aircraft);
            snap.telemetry = Some(m.telemetry);
        }

        // Overlay or promote Onboard Airplane Wi-Fi telemetry (works 100% offline in-flight!)
        if let Some(wifi) = &snap.inflight_wifi {
            if let Some(tel) = snap.telemetry.as_mut() {
                if tel.time_remaining_str.is_none() {
                    tel.time_remaining_str = wifi.telemetry.time_remaining_str.clone();
                }
                if tel.eta_local_str.is_none() {
                    tel.eta_local_str = wifi.telemetry.eta_local_str.clone();
                }
                if tel.percent_complete.is_none() {
                    tel.percent_complete = wifi.telemetry.percent_complete;
                }
                if tel.dist_remaining_nm.is_none() {
                    tel.dist_remaining_nm = wifi.telemetry.dist_remaining_nm;
                }
            } else {
                snap.telemetry = Some(wifi.telemetry.clone());
            }
        }

        // 4. Internet metadata enrichment (HexDB + OpenSky tail leg chain + ADSBDB route fallback)
        if sel.internet {
            let hex_clone = snap.aircraft.hex.clone();
            let target_cs = query.icao_callsign.clone();

            let hexdb_fut = async {
                if let Some(ref h) = hex_clone {
                    self.metadata.aircraft_by_hex(h).await
                } else {
                    None
                }
            };

            let opensky_fut = async {
                if let Some(ref h) = hex_clone {
                    self.opensky.aircraft_legs(h, target_cs.as_deref()).await
                } else {
                    (Vec::new(), None)
                }
            };

            let need_route = snap.departure.airport.is_none() || snap.arrival.airport.is_none();
            let adsbdb_fut = async {
                if need_route {
                    if let Some(ref cs) = target_cs {
                        self.metadata.route_by_callsign(cs).await
                    } else {
                        None
                    }
                } else {
                    None
                }
            };

            let (hex_info, (legs, os_credits), route_fallback) =
                tokio::join!(hexdb_fut, opensky_fut, adsbdb_fut);

            if let Some(info) = hex_info {
                internet_reachable = true;
                snap.active_sources.push("hexdb.io".to_string());
                merge_aircraft(&mut snap.aircraft, info);
            }

            if let Some(c) = os_credits {
                internet_reachable = true;
                snap.opensky_credits_remaining = Some(c);
            }

            if !legs.is_empty() {
                internet_reachable = true;
                snap.active_sources.push("OpenSky".to_string());

                if let Some(cur) = legs.iter().find(|l| l.is_current) {
                    if snap.departure.airport.is_none() {
                        if let Some(dep_icao) = cur.departure_icao.as_deref() {
                            snap.departure.airport = ap_db.lookup(dep_icao);
                            snap.departure.raw_code = Some(dep_icao.to_string());
                        }
                    }
                    if snap.arrival.airport.is_none() {
                        if let Some(arr_icao) = cur.arrival_icao.as_deref() {
                            snap.arrival.airport = ap_db.lookup(arr_icao);
                            snap.arrival.raw_code = Some(arr_icao.to_string());
                        }
                    }
                }

                if let Some(inb_leg) = legs.iter().find(|l| l.is_inbound) {
                    let inb_orig = inb_leg
                        .departure_icao
                        .as_deref()
                        .and_then(|c| ap_db.lookup(c));
                    let inb_dest = inb_leg
                        .arrival_icao
                        .as_deref()
                        .and_then(|c| ap_db.lookup(c))
                        .or_else(|| snap.departure.airport.clone());

                    if let Some(inb) = snap.inbound.as_mut() {
                        if inb.origin.is_none() {
                            inb.origin = inb_orig;
                        }
                        if inb.destination.is_none() {
                            inb.destination = inb_dest;
                        }
                    } else {
                        snap.inbound = Some(InboundState {
                            callsign: inb_leg.callsign.clone(),
                            origin: inb_orig,
                            destination: inb_dest,
                            telemetry: None,
                            distance_to_dest_nm: None,
                            eta_minutes: None,
                            progress_pct: None,
                        });
                    }
                }

                snap.recent_legs = legs;
            }

            if let Some(route) = route_fallback {
                internet_reachable = true;
                if snap.airline_name.is_none() {
                    snap.airline_name = route.airline_name;
                }
                let dep_matches = match (&snap.departure.airport, &route.origin) {
                    (Some(obs), Some(cand)) => obs.icao == cand.icao,
                    (None, _) => true,
                    _ => false,
                };
                if dep_matches {
                    if snap.departure.airport.is_none() {
                        snap.departure.airport = route.origin;
                    }
                    if snap.arrival.airport.is_none() {
                        snap.arrival.airport = route.destination;
                    }
                    snap.active_sources.push("adsbdb".to_string());
                }
            }

            // Free live FAA NAS delay/ground-stop status for departure, arrival, and inbound origin
            let mut faa_codes: Vec<String> = Vec::new();
            for code in [
                snap.departure.airport.as_ref().map(|a| a.iata.clone()),
                snap.arrival.airport.as_ref().map(|a| a.iata.clone()),
                snap.inbound
                    .as_ref()
                    .and_then(|i| i.origin.as_ref())
                    .map(|a| a.iata.clone()),
            ]
            .into_iter()
            .flatten()
            {
                if !code.is_empty() && !faa_codes.contains(&code) {
                    faa_codes.push(code);
                }
            }
            if !faa_codes.is_empty() {
                let mut metar_icaos = Vec::new();
                if let Some(ap) = &snap.departure.airport {
                    if ap.icao.len() == 4 {
                        metar_icaos.push(ap.icao.clone());
                    }
                }
                if let Some(ap) = &snap.arrival.airport {
                    if ap.icao.len() == 4 {
                        metar_icaos.push(ap.icao.clone());
                    }
                }

                let (faa_res, metars) =
                    tokio::join!(self.faa.alerts_for(&faa_codes), self.weather.fetch_metars(&metar_icaos));

                if let Some(alerts) = faa_res {
                    snap.faa_alerts = alerts;
                    snap.faa_checked = true;
                    snap.active_sources.push("FAA-NAS".to_string());
                }
                if !metars.is_empty() {
                    if let Some(ap) = &snap.departure.airport {
                        snap.departure_metar = metars.get(&ap.icao.to_ascii_uppercase()).cloned();
                    }
                    if let Some(ap) = &snap.arrival.airport {
                        snap.arrival_metar = metars.get(&ap.icao.to_ascii_uppercase()).cloned();
                    }
                    snap.active_sources.push("METAR".to_string());
                }
            }
        }

        // Build full 4-tier SourceStatus telemetry
        snap.source_statuses = build_source_statuses(
            sel,
            internet_reachable,
            wifi_name_for_status.as_deref(),
            home_feed.as_ref(),
            self.adsb.home_url(),
            local_feed.as_ref(),
        );

        let any_reachable = snap
            .source_statuses
            .iter()
            .any(|s| s.health == SourceHealth::Available);
        if !any_reachable {
            snap.warnings.push(
                "No data sources reachable right now (offline). Connect to Wi-Fi, plane Wi-Fi, Tailscale, or plug in RTL-SDR + decoder."
                    .to_string(),
            );
        } else if sel.internet && !self.schedule.is_configured() && snap.departure.gate.is_none() {
            snap.warnings.push(
                "Tip: Pass --from/--to/--inbound (or set AERODATABOX_API_KEY) for pre-flight gates & schedule"
                    .to_string(),
            );
        }

        compute_derived_metrics(&mut snap);
        snap.last_updated = Utc::now();
        snap
    }
}

fn build_source_statuses(
    sel: &SourceSelection,
    internet_ok: bool,
    wifi_provider: Option<&str>,
    home_feed: Option<&adsb::FeedSnapshot>,
    home_url: &str,
    local_feed: Option<&adsb::FeedSnapshot>,
) -> Vec<SourceStatus> {
    let net_status = if !sel.internet {
        SourceStatus {
            kind: SourceKind::Internet,
            enabled: false,
            health: SourceHealth::Disabled,
            detail: "Disabled by user".to_string(),
        }
    } else if internet_ok {
        SourceStatus {
            kind: SourceKind::Internet,
            enabled: true,
            health: SourceHealth::Available,
            detail: "Online (adsb.lol · OpenSky · hexdb)".to_string(),
        }
    } else {
        SourceStatus {
            kind: SourceKind::Internet,
            enabled: true,
            health: SourceHealth::Unavailable,
            detail: "Offline / unreachable".to_string(),
        }
    };

    let wifi_status = if !sel.airplane_wifi {
        SourceStatus {
            kind: SourceKind::AirplaneWifi,
            enabled: false,
            health: SourceHealth::Disabled,
            detail: "Disabled by user".to_string(),
        }
    } else if let Some(name) = wifi_provider {
        SourceStatus {
            kind: SourceKind::AirplaneWifi,
            enabled: true,
            health: SourceHealth::Available,
            detail: format!("Connected ({name})"),
        }
    } else {
        SourceStatus {
            kind: SourceKind::AirplaneWifi,
            enabled: true,
            health: SourceHealth::Unavailable,
            detail: "Not on airplane Wi-Fi portal".to_string(),
        }
    };

    let home_status = if !sel.home_adsb {
        SourceStatus {
            kind: SourceKind::HomeAdsb,
            enabled: false,
            health: SourceHealth::Disabled,
            detail: "Disabled by user".to_string(),
        }
    } else if let Some(feed) = home_feed {
        SourceStatus {
            kind: SourceKind::HomeAdsb,
            enabled: true,
            health: SourceHealth::Available,
            detail: format!("{} ({} aircraft)", feed.endpoint, feed.aircraft.len()),
        }
    } else {
        SourceStatus {
            kind: SourceKind::HomeAdsb,
            enabled: true,
            health: SourceHealth::Unavailable,
            detail: format!("Unreachable ({home_url})"),
        }
    };

    let local_status = if !sel.local_adsb {
        SourceStatus {
            kind: SourceKind::LocalAdsb,
            enabled: false,
            health: SourceHealth::Disabled,
            detail: "Disabled by user".to_string(),
        }
    } else if let Some(feed) = local_feed {
        SourceStatus {
            kind: SourceKind::LocalAdsb,
            enabled: true,
            health: SourceHealth::Available,
            detail: format!("{} ({} aircraft)", feed.endpoint, feed.aircraft.len()),
        }
    } else if let Some(usb_dev) = detect_rtlsdr_usb() {
        SourceStatus {
            kind: SourceKind::LocalAdsb,
            enabled: true,
            health: SourceHealth::HardwareOnly,
            detail: format!("{usb_dev} detected — start readsb/jet1090 on :8080"),
        }
    } else {
        SourceStatus {
            kind: SourceKind::LocalAdsb,
            enabled: true,
            health: SourceHealth::Unavailable,
            detail: "No local decoder (:8080) or RTL-SDR USB detected".to_string(),
        }
    };

    vec![net_status, wifi_status, home_status, local_status]
}

fn merge_aircraft(dst: &mut crate::models::AircraftInfo, src: crate::models::AircraftInfo) {
    if dst.registration.is_none() {
        dst.registration = src.registration;
    }
    if dst.hex.is_none() {
        dst.hex = src.hex;
    }
    if dst.icao_type.is_none() {
        dst.icao_type = src.icao_type;
    }
    if dst.model.is_none() {
        dst.model = src.model;
    }
    if dst.manufacturer.is_none() {
        dst.manufacturer = src.manufacturer;
    }
    if dst.operator.is_none() {
        dst.operator = src.operator;
    }
}

fn compute_derived_metrics(snap: &mut FlightSnapshot) {
    // Record live trail & altitude sparkline (primary or active inbound if pre-flight)
    let active_pos_alt = snap
        .telemetry
        .as_ref()
        .or_else(|| snap.inbound.as_ref().and_then(|i| i.telemetry.as_ref()))
        .map(|t| (t.lat, t.lon, t.alt_baro_ft));

    if let Some((Some(lat), Some(lon), _)) = active_pos_alt {
        let push = snap
            .trail
            .last()
            .map(|&(plon, plat)| (plon - lon).abs() > 0.002 || (plat - lat).abs() > 0.002)
            .unwrap_or(true);
        if push {
            snap.trail.push((lon, lat));
            if snap.trail.len() > 240 {
                snap.trail.remove(0);
            }
        }
    }
    if let Some((_, _, Some(alt))) = active_pos_alt {
        snap.altitude_history.push(alt.max(0) as u64);
        if snap.altitude_history.len() > 60 {
            snap.altitude_history.remove(0);
        }
    }

    if let Some(tel) = snap.telemetry.as_mut() {
        if let (Some(lat), Some(lon), Some(dep), Some(arr)) = (
            tel.lat,
            tel.lon,
            snap.departure.airport.as_ref(),
            snap.arrival.airport.as_ref(),
        ) {
            let total = haversine_nm(dep.lat, dep.lon, arr.lat, arr.lon);
            let rem = haversine_nm(lat, lon, arr.lat, arr.lon);
            let flown = haversine_nm(dep.lat, dep.lon, lat, lon);

            if tel.dist_remaining_nm.is_none() {
                tel.dist_remaining_nm = Some(rem);
            }
            if tel.dist_flown_nm.is_none() {
                tel.dist_flown_nm = Some(flown);
            }
            if tel.percent_complete.is_none() && total > 5.0 {
                let pct = ((total - rem) / total * 100.0).clamp(0.0, 100.0);
                tel.percent_complete = Some(pct);
            }
            if tel.time_remaining_str.is_none() {
                if let Some(gs) = tel.ground_speed_kts {
                    if gs > 60.0 {
                        let mins = ((rem / gs) * 60.0).round() as i64;
                        let h = mins / 60;
                        let m = mins % 60;
                        tel.time_remaining_str = Some(if h > 0 {
                            format!("{h}h {m:02}m")
                        } else {
                            format!("{m}m")
                        });
                    }
                }
            }
        }
    }

    // Compute inbound progress % when inbound origin, destination, and live telemetry are available
    if let Some(inb) = snap.inbound.as_mut() {
        if let (Some(orig), Some(dest), Some(tel)) =
            (inb.origin.as_ref(), inb.destination.as_ref(), inb.telemetry.as_ref())
        {
            if let (Some(lat), Some(lon)) = (tel.lat, tel.lon) {
                let total = haversine_nm(orig.lat, orig.lon, dest.lat, dest.lon);
                let rem = haversine_nm(lat, lon, dest.lat, dest.lon);
                inb.distance_to_dest_nm = Some(rem);
                if total > 5.0 {
                    inb.progress_pct = Some(((total - rem) / total * 100.0).clamp(0.0, 100.0));
                }
                if let Some(gs) = tel.ground_speed_kts {
                    if gs > 60.0 {
                        inb.eta_minutes = Some(((rem / gs) * 60.0).round() as i64);
                    }
                }
            }
        }
    }

    snap.phase = infer_phase(snap);
    if snap.status_text == "Fetching live flight data..." || snap.status_text.is_empty() {
        snap.status_text = match snap.phase {
            FlightPhase::InboundEnRoute => {
                if let Some(inb) = &snap.inbound {
                    let dist_s = inb
                        .distance_to_dest_nm
                        .map(|d| format!(" · {d:.0} nm out"))
                        .unwrap_or_default();
                    let eta_s = inb
                        .eta_minutes
                        .map(|m| format!(" · ETA {}h {:02}m", m / 60, m % 60))
                        .unwrap_or_default();
                    format!("Inbound {} en route{}{}", inb.callsign, dist_s, eta_s)
                } else {
                    "Inbound aircraft en route".to_string()
                }
            }
            FlightPhase::Unknown if snap.telemetry.is_none() => {
                "Not currently airborne on active sources (press / to search or S to manage sources)"
                    .to_string()
            }
            p => p.label().to_string(),
        };
    }
}

fn infer_phase(snap: &FlightSnapshot) -> FlightPhase {
    if let Some(tel) = &snap.telemetry {
        if tel.on_ground {
            let gs = tel.ground_speed_kts.unwrap_or(0.0);
            if gs > 4.0 {
                return FlightPhase::Taxiing;
            }
            if tel.percent_complete.is_some_and(|p| p > 80.0) {
                return FlightPhase::Landed;
            }
            return FlightPhase::Boarding;
        }

        let alt = tel.alt_baro_ft.unwrap_or(0);
        let vr = tel.vertical_rate_fpm.unwrap_or(0);
        if alt < 6000 && vr < -250 && tel.dist_remaining_nm.is_some_and(|d| d < 35.0) {
            return FlightPhase::Approach;
        }
        if vr > 300 {
            return FlightPhase::Climbing;
        }
        if vr < -300 {
            return FlightPhase::Descending;
        }
        return FlightPhase::Cruising;
    }

    if let Some(inb) = &snap.inbound {
        if inb.telemetry.is_some() {
            return FlightPhase::InboundEnRoute;
        }
    }

    let st_lower = snap.status_text.to_ascii_lowercase();
    if st_lower.contains("arrived") || st_lower.contains("landed") {
        return FlightPhase::Landed;
    }
    if st_lower.contains("boarding") {
        return FlightPhase::Boarding;
    }
    if st_lower.contains("expected") || st_lower.contains("scheduled") {
        return FlightPhase::Scheduled;
    }

    FlightPhase::Unknown
}
