mod airlines;
mod airports;
mod config;
mod demo;
mod map_data;
mod models;
mod providers;
mod sources;
mod ui;

use anyhow::Result;
use chrono::{Local, NaiveDate};
use clap::Parser;
use config::{AppConfig, HistoryEntry};
use crossterm::{
    event::{Event, EventStream, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use demo::{DemoScenario, build_demo_snapshot};
use futures::StreamExt;
use models::{FlightQuery, FlightSnapshot};
use providers::FlightAggregator;
use ratatui::{Terminal, backend::CrosstermBackend};
use sources::{SourceKind, SourceSelection, SourceStatus};
use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use ui::{ActiveModal, UiState};

#[derive(Parser, Debug)]
#[command(
    name = "flight-tracker",
    version,
    about = "Native Rust glass-cockpit TUI flight tracker with 4-tier intelligent data sources (Local SDR, Home Tailscale, Airplane Wi-Fi, Public APIs)"
)]
struct Cli {
    /// Flight number or callsign (e.g. "WN 53", "WN53", "SWA457", "UA123")
    flight: Option<String>,

    /// Flight date in YYYY-MM-DD (defaults to today)
    #[arg(short, long)]
    date: Option<String>,

    /// Departure airport IATA/ICAO override (e.g. LAS)
    #[arg(long)]
    from: Option<String>,

    /// Arrival airport IATA/ICAO override (e.g. DAL)
    #[arg(long)]
    to: Option<String>,

    /// Inbound flight number/callsign (e.g. WN457 or SWA457) for pre-flight inbound tracking
    #[arg(long)]
    inbound: Option<String>,

    /// Aircraft tail / registration override (e.g. N8922Q)
    #[arg(short, long)]
    reg: Option<String>,

    /// Data source mode: auto (default), internet, wifi, home, local
    #[arg(short, long, default_value = "auto")]
    source: String,

    /// Force probing onboard airplane Wi-Fi endpoints immediately on startup
    #[arg(long)]
    inflight: bool,

    /// Launch interactive live Demo mode (Southwest Onboard Wi-Fi / Pre-Flight Inbound)
    #[arg(long)]
    demo: bool,

    /// Non-interactive one-shot summary check (for scripting or quick verification)
    #[arg(long)]
    once: bool,

    /// Non-interactive one-shot JSON output (for Omarchy bar widget / scripts)
    #[arg(long)]
    json: bool,

    /// Persist this CLI query into shared flight history (used with --json / --once)
    #[arg(long)]
    save: bool,
}

enum AppEvent {
    SnapshotReady(FlightSnapshot),
    WifiProbeDone(Option<models::InflightWifiState>),
    SourcesProbed(Vec<SourceStatus>),
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let cfg = AppConfig::load();
    let aggregator = Arc::new(FlightAggregator::new(&cfg));
    let mut source_sel = SourceSelection::from_cli(&cli.source);
    if cli.inflight {
        source_sel.airplane_wifi = true;
    }

    let today = Local::now().date_naive();
    let target_date = cli
        .date
        .as_deref()
        .and_then(|s| NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok())
        .unwrap_or(today);

    if cli.once || cli.json {
        let mut history = AppConfig::load_history();
        let snap = if cli.demo {
            build_demo_snapshot(DemoScenario::InflightSouthwestWifi, 0)
        } else {
            let q = if let Some(ref flt) = cli.flight {
                let mut q = airlines::parse_flight_query(flt, target_date, cli.reg.clone());
                q.origin_override = cli.from.clone();
                q.destination_override = cli.to.clone();
                q.inbound_flight_override = cli.inbound.clone();
                q
            } else if let Some(ref reg) = cli.reg {
                let mut q = airlines::parse_flight_query(reg, target_date, Some(reg.clone()));
                q.origin_override = cli.from.clone();
                q.destination_override = cli.to.clone();
                q.inbound_flight_override = cli.inbound.clone();
                q
            } else if let Some(h) = history.first() {
                let d = NaiveDate::parse_from_str(&h.date, "%Y-%m-%d").unwrap_or(target_date);
                let mut q = airlines::parse_flight_query(&h.query, d, h.registration.clone());
                q.origin_override = h.origin.clone();
                q.destination_override = h.destination.clone();
                q.inbound_flight_override = h.inbound.clone();
                q
            } else {
                airlines::parse_flight_query("", target_date, None)
            };

            if cli.save && !q.raw_input.is_empty() {
                push_history(&mut history, &q);
            }

            if q.raw_input.is_empty() {
                let mut s = FlightSnapshot::empty(q);
                s.status_text = "No flight selected".to_string();
                s.source_statuses = aggregator.probe_all_sources(&source_sel).await;
                s
            } else {
                aggregator.fetch(&q, &source_sel, &[], &[]).await
            }
        };

        if cli.json {
            print_json_summary(&snap, &history);
        } else {
            print_once_summary(&snap);
        }
        return Ok(());
    }

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let res = run_app(&mut terminal, cli, cfg, aggregator, source_sel, target_date).await;

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;

    res
}

fn print_json_summary(snap: &FlightSnapshot, history: &[HistoryEntry]) {
    use crate::airports::{compass_cardinal, haversine_nm};
    use chrono::Utc;

    let dep_countdown_min = snap
        .departure
        .estimated_utc
        .or(snap.departure.scheduled_utc)
        .map(|dt| (dt - Utc::now()).num_minutes());

    let route_distance_nm = match (&snap.departure.airport, &snap.arrival.airport) {
        (Some(d), Some(a)) => Some(haversine_nm(d.lat, d.lon, a.lat, a.lon).round() as i64),
        _ => None,
    };

    let block_minutes = match (snap.departure.scheduled_utc, snap.arrival.scheduled_utc) {
        (Some(d), Some(a)) if a > d => Some((a - d).num_minutes()),
        _ => None,
    };

    let payload = serde_json::json!({
        "has_flight": !snap.query.raw_input.is_empty(),
        "flight": snap.query.iata_flight.as_deref().or(snap.query.icao_callsign.as_deref()).unwrap_or(&snap.query.raw_input),
        "title": snap.query.display_title(),
        "callsign": snap.query.icao_callsign,
        "airline": snap.airline_name,
        "date": snap.query.date.format("%Y-%m-%d").to_string(),
        "phase": format!("{:?}", snap.phase),
        "phase_label": snap.phase.label(),
        "status_text": snap.status_text,
        "route_distance_nm": route_distance_nm,
        "block_minutes": block_minutes,
        "departure": {
            "code": snap.departure.display_code(),
            "city": snap.departure.display_city(),
            "scheduled": snap.departure.scheduled_local,
            "estimated": snap.departure.estimated_local,
            "runway_time": snap.departure.actual_local,
            "terminal": snap.departure.terminal,
            "gate": snap.departure.gate,
            "runway": snap.departure.runway,
            "delay_minutes": snap.departure.delay_minutes,
            "countdown_minutes": dep_countdown_min,
        },
        "arrival": {
            "code": snap.arrival.display_code(),
            "city": snap.arrival.display_city(),
            "scheduled": snap.arrival.scheduled_local,
            "estimated": snap.arrival.estimated_local,
            "predicted": snap.arrival.predicted_local,
            "terminal": snap.arrival.terminal,
            "gate": snap.arrival.gate,
            "baggage": snap.arrival.baggage_belt,
            "delay_minutes": snap.arrival.delay_minutes,
        },
        "aircraft": {
            "registration": snap.aircraft.registration,
            "hex": snap.aircraft.hex,
            "type": snap.aircraft.icao_type,
            "model": snap.aircraft.model,
            "operator": snap.aircraft.operator,
        },
        "telemetry": snap.telemetry.as_ref().map(|t| serde_json::json!({
            "alt_ft": t.alt_baro_ft,
            "gs_kts": t.ground_speed_kts.map(|v| v.round() as i64),
            "track_deg": t.track_deg.map(|v| v.round() as i64),
            "cardinal": t.track_deg.map(compass_cardinal),
            "vertical_rate_fpm": t.vertical_rate_fpm,
            "squawk": t.squawk,
            "percent_complete": t.percent_complete.map(|v| v.round() as i64),
            "dist_remaining_nm": t.dist_remaining_nm.map(|v| v.round() as i64),
            "time_remaining": t.time_remaining_str,
            "eta_local": t.eta_local_str,
            "source": t.source,
        })),
        "inbound": snap.inbound.as_ref().map(|i| serde_json::json!({
            "callsign": i.callsign,
            "origin": i.origin.as_ref().map(|a| a.iata.as_str()),
            "destination": i.destination.as_ref().map(|a| a.iata.as_str()),
            "live": i.telemetry.is_some(),
            "alt_ft": i.telemetry.as_ref().and_then(|t| t.alt_baro_ft),
            "gs_kts": i.telemetry.as_ref().and_then(|t| t.ground_speed_kts).map(|v| v.round() as i64),
            "dist_nm": i.distance_to_dest_nm.map(|d| d.round() as i64),
            "eta_min": i.eta_minutes,
            "progress_pct": i.progress_pct.map(|p| p.round() as i64),
        })),
        "faa": {
            "checked": snap.faa_checked,
            "normal": snap.faa_checked && snap.faa_alerts.is_empty(),
            "alerts": snap.faa_alerts.iter().map(|a| serde_json::json!({
                "airport": a.airport_iata,
                "severity": format!("{:?}", a.severity),
                "summary": a.summary,
            })).collect::<Vec<_>>(),
        },
        "weather": {
            "dep_cat": snap.departure_metar.as_ref().and_then(|m| m.flight_category.as_deref()),
            "dep_summary": snap.departure_metar.as_ref().map(|m| m.summary_line()),
            "arr_cat": snap.arrival_metar.as_ref().and_then(|m| m.flight_category.as_deref()),
            "arr_summary": snap.arrival_metar.as_ref().map(|m| m.summary_line()),
        },
        "wifi": snap.inflight_wifi.as_ref().map(|w| serde_json::json!({
            "provider": w.provider_name,
            "satcom": w.satcom_status,
        })),
        "opensky_credits": snap.opensky_credits_remaining,
        "sources": snap.source_statuses.iter().map(|s| serde_json::json!({
            "tag": s.kind.short_tag(),
            "label": s.kind.label(),
            "health": format!("{:?}", s.health),
            "detail": s.detail,
        })).collect::<Vec<_>>(),
        "recent_legs": snap.recent_legs.iter().take(5).map(|l| serde_json::json!({
            "callsign": l.callsign,
            "dep": l.departure_iata.as_deref().or(l.departure_icao.as_deref()).unwrap_or("???"),
            "arr": l.arrival_iata.as_deref().or(l.arrival_icao.as_deref()).unwrap_or(if l.is_current { "LIVE" } else { "???" }),
            "time_local": l.first_seen.with_timezone(&Local).format("%m/%d %H:%M").to_string(),
            "is_current": l.is_current,
            "is_inbound": l.is_inbound,
        })).collect::<Vec<_>>(),
        "history": history.iter().take(6).collect::<Vec<_>>(),
    });

    if let Ok(s) = serde_json::to_string(&payload) {
        println!("{s}");
    }
}

fn print_once_summary(snap: &FlightSnapshot) {
    println!(
        "{} | {} | {}",
        snap.query.display_title(),
        snap.airline_name.as_deref().unwrap_or("Unknown Airline"),
        snap.phase.label()
    );
    println!(
        "Route: {} ({}) -> {} ({})",
        snap.departure.display_code(),
        snap.departure.display_city(),
        snap.arrival.display_code(),
        snap.arrival.display_city()
    );
    if snap.departure.scheduled_local.is_some() || snap.arrival.scheduled_local.is_some() {
        println!(
            "Schedule: DEP {} (Term {:?} Gate {:?} Rwy {:?} delay={:?}m) -> ARR {} (Term {:?} Gate {:?} Pred {:?} delay={:?}m)",
            snap.departure
                .estimated_local
                .as_deref()
                .or(snap.departure.scheduled_local.as_deref())
                .unwrap_or("—"),
            snap.departure.terminal,
            snap.departure.gate,
            snap.departure.runway,
            snap.departure.delay_minutes,
            snap.arrival
                .estimated_local
                .as_deref()
                .or(snap.arrival.scheduled_local.as_deref())
                .unwrap_or("—"),
            snap.arrival.terminal,
            snap.arrival.gate,
            snap.arrival.predicted_local,
            snap.arrival.delay_minutes,
        );
    }
    if let Some(reg) = &snap.aircraft.registration {
        println!(
            "Aircraft: {} {} (hex {})",
            reg,
            snap.aircraft
                .model
                .as_deref()
                .or(snap.aircraft.icao_type.as_deref())
                .unwrap_or(""),
            snap.aircraft.hex.as_deref().unwrap_or("—")
        );
    }
    if let Some(t) = &snap.telemetry {
        println!(
            "Telemetry [{}]: alt={:?}ft gs={:?}kts trk={:?}° vs={:?}fpm pos=({:?}, {:?})",
            t.source,
            t.alt_baro_ft,
            t.ground_speed_kts,
            t.track_deg,
            t.vertical_rate_fpm,
            t.lat,
            t.lon
        );
    }
    if let Some(inb) = &snap.inbound {
        let orig = inb.origin.as_ref().map(|a| a.iata.as_str()).unwrap_or("???");
        let dest = inb
            .destination
            .as_ref()
            .map(|a| a.iata.as_str())
            .unwrap_or("???");
        println!(
            "Inbound: {} ({} -> {}) dist={:?}nm eta={:?}m pct={:?}% live={}",
            inb.callsign,
            orig,
            dest,
            inb.distance_to_dest_nm.map(|d| d.round()),
            inb.eta_minutes,
            inb.progress_pct.map(|p| p.round()),
            inb.telemetry.is_some()
        );
    }
    if snap.faa_checked {
        if snap.faa_alerts.is_empty() {
            println!("FAA NAS: Normal (no ground stops or delays)");
        } else {
            for a in &snap.faa_alerts {
                println!("FAA NAS Alert [{}]: {}", a.airport_iata, a.summary);
            }
        }
    }
    if !snap.recent_legs.is_empty() {
        println!("Recent Legs ({}):", snap.recent_legs.len());
        for l in snap.recent_legs.iter().take(4) {
            println!(
                "  {} {} -> {}{}{}",
                l.callsign,
                l.departure_iata
                    .as_deref()
                    .or(l.departure_icao.as_deref())
                    .unwrap_or("???"),
                l.arrival_iata
                    .as_deref()
                    .or(l.arrival_icao.as_deref())
                    .unwrap_or("???"),
                if l.is_current { " [CURRENT]" } else { "" },
                if l.is_inbound { " [INBOUND]" } else { "" },
            );
        }
    }
    if let Some(m) = &snap.departure_metar {
        println!(
            "Weather {}: [{}] {}",
            snap.departure.display_code(),
            m.flight_category.as_deref().unwrap_or("—"),
            m.summary_line()
        );
    }
    if let Some(m) = &snap.arrival_metar {
        println!(
            "Weather {}: [{}] {}",
            snap.arrival.display_code(),
            m.flight_category.as_deref().unwrap_or("—"),
            m.summary_line()
        );
    }
    println!("Source Status:");
    for st in &snap.source_statuses {
        println!("  - {:<26} {:?}: {}", st.kind.label(), st.health, st.detail);
    }
}

async fn run_app(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    cli: Cli,
    cfg: AppConfig,
    aggregator: Arc<FlightAggregator>,
    mut source_sel: SourceSelection,
    initial_date: NaiveDate,
) -> Result<()> {
    let refresh_interval = Duration::from_secs(cfg.refresh_secs());
    let mut history = AppConfig::load_history();

    let mut demo_mode: Option<DemoScenario> = if cli.demo {
        Some(DemoScenario::InflightSouthwestWifi)
    } else {
        None
    };
    let mut demo_tick: u64 = 0;

    let mut active_query: Option<FlightQuery> = if let Some(ref flt) = cli.flight {
        let mut q = airlines::parse_flight_query(flt, initial_date, cli.reg.clone());
        q.origin_override = cli.from.clone();
        q.destination_override = cli.to.clone();
        q.inbound_flight_override = cli.inbound.clone();
        Some(q)
    } else if let Some(ref reg) = cli.reg {
        let mut q = airlines::parse_flight_query(reg, initial_date, Some(reg.clone()));
        q.origin_override = cli.from.clone();
        q.destination_override = cli.to.clone();
        q.inbound_flight_override = cli.inbound.clone();
        Some(q)
    } else {
        history.first().map(|h| {
            let d = NaiveDate::parse_from_str(&h.date, "%Y-%m-%d").unwrap_or(initial_date);
            let mut q = airlines::parse_flight_query(&h.query, d, h.registration.clone());
            q.origin_override = h.origin.clone();
            q.destination_override = h.destination.clone();
            q.inbound_flight_override = h.inbound.clone();
            q
        })
    };

    let mut snapshot = if let Some(scen) = demo_mode {
        build_demo_snapshot(scen, 0)
    } else if let Some(ref q) = active_query {
        FlightSnapshot::empty(q.clone())
    } else {
        let placeholder = airlines::parse_flight_query("", initial_date, None);
        let mut s = FlightSnapshot::empty(placeholder);
        s.status_text =
            "Enter a flight number (e.g. WN 53) or press [d] for Demo · [S] for Data Sources"
                .to_string();
        s
    };

    let mut modal = if demo_mode.is_none() && active_query.is_none() && !cli.inflight {
        ActiveModal::Search
    } else {
        ActiveModal::None
    };

    let mut search_flight = cli.flight.unwrap_or_default();
    let mut search_date = initial_date.format("%Y-%m-%d").to_string();
    let mut search_from = cli.from.unwrap_or_default();
    let mut search_to = cli.to.unwrap_or_default();
    let mut search_inbound_or_reg = cli.inbound.or(cli.reg).unwrap_or_default();
    let mut search_field: usize = 0;
    let mut history_selected: usize = 0;
    let mut focus_inbound = active_query
        .as_ref()
        .is_some_and(|q| q.inbound_flight_override.is_some());
    let mut is_loading = false;
    let mut last_refresh = Instant::now();
    let mut toast: Option<(String, Instant)> = None;

    let (tx, mut rx) = mpsc::channel::<AppEvent>(8);

    if demo_mode.is_none() {
        if let Some(ref q) = active_query {
            push_history(&mut history, q);
            is_loading = true;
            spawn_fetch(
                aggregator.clone(),
                q.clone(),
                source_sel.clone(),
                Vec::new(),
                Vec::new(),
                tx.clone(),
            );
        } else {
            // Even when starting on the search modal, probe all 4 source tiers in the background
            let agg = aggregator.clone();
            let sel = source_sel.clone();
            let tx2 = tx.clone();
            tokio::spawn(async move {
                let statuses = agg.probe_all_sources(&sel).await;
                let _ = tx2.send(AppEvent::SourcesProbed(statuses)).await;
            });
        }
    }

    let mut events = EventStream::new();
    let mut ui_tick = tokio::time::interval(Duration::from_millis(250));

    loop {
        if let Some((_, ts)) = &toast {
            if ts.elapsed() > Duration::from_secs(4) {
                toast = None;
            }
        }

        let next_refresh_secs = if demo_mode.is_some() {
            1
        } else {
            refresh_interval
                .saturating_sub(last_refresh.elapsed())
                .as_secs()
        };

        terminal.draw(|f| {
            let state = UiState {
                snapshot: &snapshot,
                cfg: &cfg,
                source_sel: &source_sel,
                is_loading,
                next_refresh_secs,
                focus_inbound,
                modal: &modal,
                search_flight: &search_flight,
                search_date: &search_date,
                search_from: &search_from,
                search_to: &search_to,
                search_inbound_or_reg: &search_inbound_or_reg,
                search_field,
                history: &history,
                history_selected,
                toast: toast.as_ref().map(|(m, _)| m.as_str()),
            };
            ui::render(f, &state);
        })?;

        tokio::select! {
            _ = ui_tick.tick() => {
                if let Some(scen) = demo_mode {
                    demo_tick = demo_tick.wrapping_add(1);
                    if demo_tick % 4 == 0 {
                        snapshot = build_demo_snapshot(scen, demo_tick / 4);
                    }
                } else if !is_loading && last_refresh.elapsed() >= refresh_interval {
                    if let Some(ref q) = active_query {
                        is_loading = true;
                        last_refresh = Instant::now();
                        spawn_fetch(
                            aggregator.clone(),
                            q.clone(),
                            source_sel.clone(),
                            snapshot.trail.clone(),
                            snapshot.altitude_history.clone(),
                            tx.clone(),
                        );
                    }
                }
            }

            Some(app_ev) = rx.recv() => {
                match app_ev {
                    AppEvent::SnapshotReady(new_snap) => {
                        is_loading = false;
                        last_refresh = Instant::now();
                        if demo_mode.is_none() {
                            snapshot = new_snap;
                        }
                    }
                    AppEvent::SourcesProbed(statuses) => {
                        is_loading = false;
                        snapshot.source_statuses = statuses;
                    }
                    AppEvent::WifiProbeDone(wifi_opt) => {
                        is_loading = false;
                        if let Some(wifi) = wifi_opt {
                            let label = wifi.provider_name.clone();
                            snapshot.inflight_wifi = Some(wifi.clone());
                            if snapshot.telemetry.is_none() {
                                snapshot.telemetry = Some(wifi.telemetry);
                            }
                            if !snapshot.active_sources.contains(&label) {
                                snapshot.active_sources.insert(0, label.clone());
                            }
                            toast = Some((format!("Connected to {label}!"), Instant::now()));
                        } else {
                            toast = Some((
                                "No onboard airplane Wi-Fi portal detected on current network".to_string(),
                                Instant::now(),
                            ));
                        }
                    }
                }
            }

            Some(Ok(ev)) = events.next() => {
                if let Event::Key(key) = ev {
                    if key.kind != KeyEventKind::Press {
                        continue;
                    }
                    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
                        break;
                    }

                    match modal {
                        ActiveModal::Search => {
                            if handle_search_key(
                                key,
                                &mut search_flight,
                                &mut search_date,
                                &mut search_from,
                                &mut search_to,
                                &mut search_inbound_or_reg,
                                &mut search_field,
                            ) {
                                modal = ActiveModal::None;
                                demo_mode = None;
                                let d = NaiveDate::parse_from_str(search_date.trim(), "%Y-%m-%d")
                                    .unwrap_or_else(|_| Local::now().date_naive());
                                let (reg_ov, inb_ov) = classify_inbound_or_reg(&search_inbound_or_reg);
                                let q_input = if search_flight.trim().is_empty() {
                                    reg_ov.clone().or(inb_ov.clone()).unwrap_or_default()
                                } else {
                                    search_flight.trim().to_string()
                                };
                                if !q_input.is_empty() {
                                    let mut q = airlines::parse_flight_query(&q_input, d, reg_ov);
                                    q.origin_override = non_empty_upper(&search_from);
                                    q.destination_override = non_empty_upper(&search_to);
                                    q.inbound_flight_override = inb_ov;
                                    push_history(&mut history, &q);
                                    snapshot = FlightSnapshot::empty(q.clone());
                                    focus_inbound = q.inbound_flight_override.is_some();
                                    active_query = Some(q.clone());
                                    is_loading = true;
                                    last_refresh = Instant::now();
                                    spawn_fetch(
                                        aggregator.clone(),
                                        q,
                                        source_sel.clone(),
                                        Vec::new(),
                                        Vec::new(),
                                        tx.clone(),
                                    );
                                }
                            } else if key.code == KeyCode::Esc {
                                modal = ActiveModal::None;
                            }
                        }

                        ActiveModal::Sources => match key.code {
                            KeyCode::Esc | KeyCode::Char('s') | KeyCode::Char('S') => {
                                modal = ActiveModal::None;
                                if demo_mode.is_none() {
                                    if let Some(ref q) = active_query {
                                        is_loading = true;
                                        last_refresh = Instant::now();
                                        spawn_fetch(
                                            aggregator.clone(),
                                            q.clone(),
                                            source_sel.clone(),
                                            snapshot.trail.clone(),
                                            snapshot.altitude_history.clone(),
                                            tx.clone(),
                                        );
                                    }
                                }
                            }
                            KeyCode::Char('1') => source_sel.toggle(SourceKind::Internet),
                            KeyCode::Char('2') => source_sel.toggle(SourceKind::AirplaneWifi),
                            KeyCode::Char('3') => source_sel.toggle(SourceKind::HomeAdsb),
                            KeyCode::Char('4') => source_sel.toggle(SourceKind::LocalAdsb),
                            KeyCode::Char('a') => {
                                source_sel.reset_auto();
                                toast = Some(("All 4 data sources reset to AUTO".into(), Instant::now()));
                            }
                            KeyCode::Char('p') => {
                                is_loading = true;
                                toast = Some(("Probing all 4 data sources...".into(), Instant::now()));
                                let agg = aggregator.clone();
                                let sel = source_sel.clone();
                                let tx2 = tx.clone();
                                tokio::spawn(async move {
                                    let statuses = agg.probe_all_sources(&sel).await;
                                    let _ = tx2.send(AppEvent::SourcesProbed(statuses)).await;
                                });
                            }
                            _ => {}
                        },

                        ActiveModal::History => match key.code {
                            KeyCode::Esc | KeyCode::Char('h') => modal = ActiveModal::None,
                            KeyCode::Up | KeyCode::Char('k') => {
                                history_selected = history_selected.saturating_sub(1);
                            }
                            KeyCode::Down | KeyCode::Char('j') => {
                                if !history.is_empty() {
                                    history_selected = (history_selected + 1).min(history.len() - 1);
                                }
                            }
                            KeyCode::Enter => {
                                if let Some(entry) = history.get(history_selected).cloned() {
                                    modal = ActiveModal::None;
                                    demo_mode = None;
                                    let d = NaiveDate::parse_from_str(&entry.date, "%Y-%m-%d")
                                        .unwrap_or_else(|_| Local::now().date_naive());
                                    let mut q = airlines::parse_flight_query(
                                        &entry.query,
                                        d,
                                        entry.registration.clone(),
                                    );
                                    q.origin_override = entry.origin.clone();
                                    q.destination_override = entry.destination.clone();
                                    q.inbound_flight_override = entry.inbound.clone();
                                    snapshot = FlightSnapshot::empty(q.clone());
                                    focus_inbound = q.inbound_flight_override.is_some();
                                    active_query = Some(q.clone());
                                    is_loading = true;
                                    last_refresh = Instant::now();
                                    spawn_fetch(
                                        aggregator.clone(),
                                        q,
                                        source_sel.clone(),
                                        Vec::new(),
                                        Vec::new(),
                                        tx.clone(),
                                    );
                                }
                            }
                            _ => {}
                        },

                        ActiveModal::Help => match key.code {
                            KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('q') => {
                                modal = ActiveModal::None;
                            }
                            _ => {}
                        },

                        ActiveModal::None => match key.code {
                            KeyCode::Char('q') => break,
                            KeyCode::Char('/') => {
                                modal = ActiveModal::Search;
                                search_field = 0;
                            }
                            KeyCode::Char('s') | KeyCode::Char('S') => {
                                modal = ActiveModal::Sources;
                                if snapshot.source_statuses.is_empty() {
                                    is_loading = true;
                                    let agg = aggregator.clone();
                                    let sel = source_sel.clone();
                                    let tx2 = tx.clone();
                                    tokio::spawn(async move {
                                        let statuses = agg.probe_all_sources(&sel).await;
                                        let _ = tx2.send(AppEvent::SourcesProbed(statuses)).await;
                                    });
                                }
                            }
                            KeyCode::Char('h') => {
                                history_selected = 0;
                                modal = ActiveModal::History;
                            }
                            KeyCode::Char('?') => modal = ActiveModal::Help,
                            KeyCode::Char('i') => {
                                focus_inbound = !focus_inbound;
                                toast = Some((
                                    if focus_inbound {
                                        "Focused on inbound aircraft".to_string()
                                    } else {
                                        "Focused on primary flight".to_string()
                                    },
                                    Instant::now(),
                                ));
                            }
                            KeyCode::Char('d') => {
                                let next = match demo_mode {
                                    None => DemoScenario::InflightSouthwestWifi,
                                    Some(DemoScenario::InflightSouthwestWifi) => DemoScenario::PreflightInbound,
                                    Some(DemoScenario::PreflightInbound) => {
                                        demo_mode = None;
                                        toast = Some(("Exited Demo mode".to_string(), Instant::now()));
                                        if let Some(ref q) = active_query {
                                            is_loading = true;
                                            spawn_fetch(
                                                aggregator.clone(),
                                                q.clone(),
                                                source_sel.clone(),
                                                Vec::new(),
                                                Vec::new(),
                                                tx.clone(),
                                            );
                                        }
                                        continue;
                                    }
                                };
                                demo_mode = Some(next);
                                demo_tick = 0;
                                focus_inbound = next == DemoScenario::PreflightInbound;
                                snapshot = build_demo_snapshot(next, 0);
                                toast = Some((
                                    match next {
                                        DemoScenario::InflightSouthwestWifi => {
                                            "Demo: Southwest In-Flight Wi-Fi (press d again for Pre-Flight Inbound)".to_string()
                                        }
                                        DemoScenario::PreflightInbound => {
                                            "Demo: Pre-Flight Tracking Live Inbound Aircraft (press d again to exit)".to_string()
                                        }
                                    },
                                    Instant::now(),
                                ));
                            }
                            KeyCode::Char('w') => {
                                is_loading = true;
                                toast = Some(("Probing onboard airplane Wi-Fi...".to_string(), Instant::now()));
                                let agg = aggregator.clone();
                                let tx2 = tx.clone();
                                tokio::spawn(async move {
                                    let res = agg.probe_inflight_only().await;
                                    let _ = tx2.send(AppEvent::WifiProbeDone(res)).await;
                                });
                            }
                            KeyCode::Char('r') => {
                                if demo_mode.is_none() {
                                    if let Some(ref q) = active_query {
                                        is_loading = true;
                                        last_refresh = Instant::now();
                                        toast = Some(("Refreshing live flight data...".to_string(), Instant::now()));
                                        spawn_fetch(
                                            aggregator.clone(),
                                            q.clone(),
                                            source_sel.clone(),
                                            snapshot.trail.clone(),
                                            snapshot.altitude_history.clone(),
                                            tx.clone(),
                                        );
                                    }
                                }
                            }
                            _ => {}
                        },
                    }
                }
            }
        }
    }

    Ok(())
}

fn spawn_fetch(
    aggregator: Arc<FlightAggregator>,
    query: FlightQuery,
    source_sel: SourceSelection,
    trail: Vec<(f64, f64)>,
    alt_history: Vec<u64>,
    tx: mpsc::Sender<AppEvent>,
) {
    tokio::spawn(async move {
        let snap = aggregator
            .fetch(&query, &source_sel, &trail, &alt_history)
            .await;
        let _ = tx.send(AppEvent::SnapshotReady(snap)).await;
    });
}

fn non_empty_upper(s: &str) -> Option<String> {
    let t = s.trim().to_ascii_uppercase();
    if t.is_empty() { None } else { Some(t) }
}

/// Distinguish an aircraft tail registration (e.g. "N8922Q", "G-EUUU") from an inbound flight # (e.g. "WN457", "SWA457").
fn classify_inbound_or_reg(raw: &str) -> (Option<String>, Option<String>) {
    let t = raw.trim().to_ascii_uppercase();
    if t.is_empty() {
        return (None, None);
    }
    let compact: String = t.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    if compact.starts_with('N')
        && compact.len() >= 4
        && compact.chars().nth(1).is_some_and(|c| c.is_ascii_digit())
    {
        return (Some(compact), None);
    }
    if compact.contains('-') {
        return (Some(compact), None);
    }
    (None, Some(t))
}

fn handle_search_key(
    key: KeyEvent,
    flight: &mut String,
    date: &mut String,
    from: &mut String,
    to: &mut String,
    inb: &mut String,
    field: &mut usize,
) -> bool {
    match key.code {
        KeyCode::Enter => return true,
        KeyCode::Tab | KeyCode::Down => *field = (*field + 1) % 5,
        KeyCode::BackTab | KeyCode::Up => *field = (*field + 4) % 5,
        KeyCode::Backspace => {
            target_buf(*field, flight, date, from, to, inb).pop();
        }
        KeyCode::Char(c) => {
            if !key.modifiers.contains(KeyModifiers::CONTROL) {
                let buf = target_buf(*field, flight, date, from, to, inb);
                if buf.len() < 16 {
                    buf.push(c);
                }
            }
        }
        _ => {}
    }
    false
}

fn target_buf<'a>(
    field: usize,
    flight: &'a mut String,
    date: &'a mut String,
    from: &'a mut String,
    to: &'a mut String,
    inb: &'a mut String,
) -> &'a mut String {
    match field {
        0 => flight,
        1 => date,
        2 => from,
        3 => to,
        _ => inb,
    }
}

fn push_history(history: &mut Vec<HistoryEntry>, q: &FlightQuery) {
    let key = q
        .iata_flight
        .clone()
        .or_else(|| q.icao_callsign.clone())
        .unwrap_or_else(|| q.raw_input.clone());
    let date_s = q.date.format("%Y-%m-%d").to_string();
    history.retain(|e| !(e.query.eq_ignore_ascii_case(&key) && e.date == date_s));
    history.insert(
        0,
        HistoryEntry {
            query: key,
            date: date_s,
            registration: q.registration_override.clone(),
            origin: q.origin_override.clone(),
            destination: q.destination_override.clone(),
            inbound: q.inbound_flight_override.clone(),
            label: q
                .airline_name
                .clone()
                .unwrap_or_else(|| "Flight".to_string()),
        },
    );
    history.truncate(20);
    AppConfig::save_history(history);
}
