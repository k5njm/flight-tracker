use crate::airports::{compass_cardinal, haversine_nm};
use crate::config::{AppConfig, HistoryEntry};
use crate::models::{FlightPhase, FlightSnapshot};
use crate::providers::faa::FaaAlertSeverity;
use crate::providers::weather::AirportMetar;
use crate::sources::{SourceHealth, SourceKind, SourceSelection, SourceStatus};
use chrono::{Local, Utc};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Gauge, List, ListItem, Paragraph, Sparkline, Wrap},
};

const BORDER: Color = Color::Rgb(71, 85, 105);
const SKY: Color = Color::Rgb(56, 189, 248);
const EMERALD: Color = Color::Rgb(52, 211, 153);
const AMBER: Color = Color::Rgb(251, 191, 36);
const CORAL: Color = Color::Rgb(248, 113, 113);
const MUTED: Color = Color::Rgb(148, 163, 184);
const TEXT: Color = Color::Rgb(226, 232, 240);

fn phase_color(phase: FlightPhase) -> Color {
    match phase {
        FlightPhase::Climbing | FlightPhase::Cruising | FlightPhase::Landed => EMERALD,
        FlightPhase::Descending | FlightPhase::Approach | FlightPhase::InboundEnRoute => AMBER,
        FlightPhase::Boarding | FlightPhase::Taxiing | FlightPhase::Scheduled => SKY,
        FlightPhase::Unknown => MUTED,
    }
}

pub fn render_header(
    frame: &mut Frame,
    area: Rect,
    snap: &FlightSnapshot,
    is_loading: bool,
    next_refresh_secs: u64,
) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(if snap.inflight_wifi.is_some() {
            EMERALD
        } else {
            SKY
        }));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(62), Constraint::Percentage(38)])
        .split(inner);

    let mut left_spans = vec![
        Span::styled(
            " ✈ ",
            Style::default().fg(SKY).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            snap.query.display_title(),
            Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
        ),
    ];

    if let Some(airline) = &snap.airline_name {
        left_spans.push(Span::styled(" · ", Style::default().fg(MUTED)));
        left_spans.push(Span::styled(airline.clone(), Style::default().fg(SKY)));
    }

    left_spans.push(Span::raw("  "));
    let pcol = phase_color(snap.phase);
    left_spans.push(Span::styled(
        format!(" {} ", snap.phase.label()),
        Style::default()
            .fg(Color::Black)
            .bg(pcol)
            .add_modifier(Modifier::BOLD),
    ));

    if snap.inflight_wifi.is_some() {
        left_spans.push(Span::raw(" "));
        left_spans.push(Span::styled(
            " ⚡ ONBOARD WI-FI ",
            Style::default()
                .fg(Color::Black)
                .bg(EMERALD)
                .add_modifier(Modifier::BOLD),
        ));
    }

    if snap.is_demo {
        left_spans.push(Span::raw(" "));
        left_spans.push(Span::styled(
            " DEMO ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Rgb(192, 132, 252))
                .add_modifier(Modifier::BOLD),
        ));
    }

    let tail_str = match (&snap.aircraft.registration, &snap.aircraft.icao_type) {
        (Some(r), Some(t)) => format!("{r} ({t})"),
        (Some(r), None) => r.clone(),
        (None, Some(t)) => t.clone(),
        (None, None) => "Tail —".to_string(),
    };

    let sync_str = if is_loading {
        "↻ syncing...".to_string()
    } else {
        format!("↻ {next_refresh_secs}s")
    };

    let right_line = Line::from(vec![
        Span::styled(
            snap.query.date.format("%Y-%m-%d").to_string(),
            Style::default().fg(MUTED),
        ),
        Span::styled(" · ", Style::default().fg(MUTED)),
        Span::styled(tail_str, Style::default().fg(AMBER).add_modifier(Modifier::BOLD)),
        Span::styled(" · ", Style::default().fg(MUTED)),
        Span::styled(
            sync_str,
            Style::default().fg(if is_loading { AMBER } else { EMERALD }),
        ),
        Span::raw(" "),
    ]);

    frame.render_widget(Paragraph::new(Line::from(left_spans)), cols[0]);
    frame.render_widget(
        Paragraph::new(right_line).alignment(Alignment::Right),
        cols[1],
    );
}

pub fn render_route_hero(frame: &mut Frame, area: Rect, snap: &FlightSnapshot) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER))
        .title(Span::styled(
            " FLIGHT ROUTE & PROGRESS ",
            Style::default().fg(MUTED).add_modifier(Modifier::BOLD),
        ));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(28),
            Constraint::Percentage(44),
            Constraint::Percentage(28),
        ])
        .split(inner);

    // Departure column: prefer revised -> scheduled for gate departure time (runwayTime is wheels-up!)
    let dep_time = snap
        .departure
        .estimated_local
        .as_deref()
        .or(snap.departure.scheduled_local.as_deref())
        .or(snap.departure.actual_local.as_deref())
        .unwrap_or("—");
    let dep_delay_span = match snap.departure.delay_minutes {
        Some(m) if m >= 10 => Span::styled(format!(" (+{m}m)"), Style::default().fg(CORAL).add_modifier(Modifier::BOLD)),
        Some(m) if m > 0 => Span::styled(format!(" (+{m}m)"), Style::default().fg(AMBER)),
        Some(m) if m < 0 => Span::styled(format!(" ({m}m)"), Style::default().fg(EMERALD)),
        Some(0) => Span::styled(" (on time)", Style::default().fg(EMERALD)),
        _ => Span::raw(""),
    };
    let dep_gate = format_gate(
        snap.departure.terminal.as_deref(),
        snap.departure.gate.as_deref(),
        snap.departure.runway.as_deref(),
        None,
    );
    let dep_lines = vec![
        Line::from(vec![
            Span::raw(" "),
            Span::styled(
                snap.departure.display_code(),
                Style::default().fg(SKY).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("  {}", snap.departure.display_city()),
                Style::default().fg(TEXT),
            ),
        ]),
        Line::from(vec![
            Span::styled(" DEP ", Style::default().fg(MUTED)),
            Span::styled(dep_time, Style::default().fg(TEXT).add_modifier(Modifier::BOLD)),
            dep_delay_span,
        ]),
        Line::from(vec![
            Span::raw(" "),
            Span::styled(dep_gate, Style::default().fg(AMBER)),
        ]),
    ];
    frame.render_widget(Paragraph::new(dep_lines), cols[0]);

    // Center progress column
    let center_rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Length(1), Constraint::Length(1)])
        .split(cols[1]);

    let tel = snap.telemetry.as_ref();
    let inbound_pct = snap.inbound.as_ref().and_then(|i| i.progress_pct);
    let pct = tel
        .and_then(|t| t.percent_complete)
        .or(if snap.phase == FlightPhase::InboundEnRoute {
            inbound_pct
        } else {
            None
        })
        .unwrap_or(0.0)
        .clamp(0.0, 100.0);

    let dist_line = match (
        tel.and_then(|t| t.dist_flown_nm),
        tel.and_then(|t| t.dist_remaining_nm),
        tel.and_then(|t| t.time_remaining_str.as_deref()),
    ) {
        (Some(flown), Some(rem), Some(ttg)) => format!(
            "{:.0} nm flown  ·  {:.0} nm remaining  ·  ETE {}",
            flown, rem, ttg
        ),
        (None, Some(rem), Some(ttg)) => {
            format!("{:.0} nm remaining  ·  ETE {}", rem, ttg)
        }
        (Some(flown), Some(rem), None) => {
            format!("{:.0} nm flown  ·  {:.0} nm remaining", flown, rem)
        }
        _ => snap.status_text.clone(),
    };

    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            dist_line,
            Style::default().fg(TEXT),
        )))
        .alignment(Alignment::Center),
        center_rows[0],
    );

    let gauge_label = if tel.is_some() {
        format!("✈  {:.0}%", pct)
    } else if snap.phase == FlightPhase::InboundEnRoute {
        if let (Some(inb), Some(ipct)) = (&snap.inbound, inbound_pct) {
            format!("◎ INBOUND {} · {:.0}%", inb.callsign, ipct)
        } else {
            "◎ INBOUND AIRCRAFT EN ROUTE".to_string()
        }
    } else {
        snap.phase.label().to_string()
    };

    let gauge_fg = if snap.inflight_wifi.is_some() {
        EMERALD
    } else if snap.phase == FlightPhase::InboundEnRoute {
        AMBER
    } else {
        SKY
    };

    let gauge = Gauge::default()
        .gauge_style(Style::default().fg(gauge_fg).bg(Color::Rgb(30, 41, 59)))
        .ratio(pct / 100.0)
        .label(Span::styled(
            gauge_label,
            Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
        ));
    frame.render_widget(gauge, center_rows[1]);

    // Line 3: Live FAA NAS Delay / Ground Stop status (or ETA if in-flight with no FAA alerts)
    let bottom_line = if !snap.faa_alerts.is_empty() {
        let a = &snap.faa_alerts[0];
        let col = match a.severity {
            FaaAlertSeverity::GroundStop | FaaAlertSeverity::Closure => CORAL,
            FaaAlertSeverity::Delay => AMBER,
        };
        Line::from(Span::styled(
            format!("⚠ FAA NAS {}: {}", a.airport_iata, a.summary),
            Style::default().fg(col).add_modifier(Modifier::BOLD),
        ))
    } else if snap.faa_checked {
        let dep_c = snap.departure.display_code();
        let arr_c = snap.arrival.display_code();
        let eta_prefix = tel
            .and_then(|t| t.eta_local_str.as_deref())
            .map(|e| format!("ETA {e}  ·  "))
            .unwrap_or_default();
        Line::from(vec![
            Span::styled(eta_prefix, Style::default().fg(TEXT)),
            Span::styled("FAA NAS: ", Style::default().fg(MUTED)),
            Span::styled(
                format!("{dep_c} ✓ Normal · {arr_c} ✓ Normal"),
                Style::default().fg(EMERALD),
            ),
        ])
    } else {
        let fallback = tel
            .and_then(|t| t.eta_local_str.as_deref())
            .map(|e| format!("ETA {e}"))
            .unwrap_or_default();
        Line::from(Span::styled(fallback, Style::default().fg(MUTED)))
    };

    frame.render_widget(
        Paragraph::new(bottom_line).alignment(Alignment::Center),
        center_rows[2],
    );

    // Arrival column
    let arr_time = snap
        .arrival
        .estimated_local
        .as_deref()
        .or(snap.arrival.scheduled_local.as_deref())
        .or(snap.arrival.actual_local.as_deref())
        .or(tel.and_then(|t| t.eta_local_str.as_deref()))
        .unwrap_or("—");
    let arr_delay_span = match snap.arrival.delay_minutes {
        Some(m) if m >= 15 => Span::styled(format!(" (+{m}m)"), Style::default().fg(CORAL).add_modifier(Modifier::BOLD)),
        Some(m) if m > 0 => Span::styled(format!(" (+{m}m)"), Style::default().fg(AMBER)),
        Some(m) if m < 0 => Span::styled(format!(" ({m}m)"), Style::default().fg(EMERALD)),
        Some(0) => Span::styled(" (on time)", Style::default().fg(EMERALD)),
        _ => Span::raw(""),
    };
    let mut arr_gate = format_gate(
        snap.arrival.terminal.as_deref(),
        snap.arrival.gate.as_deref(),
        snap.arrival.runway.as_deref(),
        snap.arrival.baggage_belt.as_deref(),
    );
    if let Some(pred) = &snap.arrival.predicted_local {
        if pred != arr_time {
            arr_gate = format!("{arr_gate} · Pred {pred}");
        }
    }
    let arr_lines = vec![
        Line::from(vec![
            Span::styled(
                format!("{}  ", snap.arrival.display_city()),
                Style::default().fg(TEXT),
            ),
            Span::styled(
                snap.arrival.display_code(),
                Style::default().fg(EMERALD).add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
        ]),
        Line::from(vec![
            Span::styled("ARR ", Style::default().fg(MUTED)),
            Span::styled(arr_time, Style::default().fg(TEXT).add_modifier(Modifier::BOLD)),
            arr_delay_span,
            Span::raw(" "),
        ]),
        Line::from(vec![
            Span::styled(arr_gate, Style::default().fg(AMBER)),
            Span::raw(" "),
        ]),
    ];
    frame.render_widget(
        Paragraph::new(arr_lines).alignment(Alignment::Right),
        cols[2],
    );
}

fn format_gate(
    term: Option<&str>,
    gate: Option<&str>,
    runway: Option<&str>,
    bag: Option<&str>,
) -> String {
    let mut parts = Vec::new();
    if let Some(t) = term {
        parts.push(format!("Term {t}"));
    }
    if let Some(g) = gate {
        parts.push(format!("Gate {g}"));
    }
    if let Some(r) = runway {
        parts.push(format!("Rwy {r}"));
    }
    if let Some(b) = bag {
        parts.push(format!("Bag {b}"));
    }
    if parts.is_empty() {
        "Gate —".to_string()
    } else {
        parts.join(" · ")
    }
}

pub fn render_telemetry(frame: &mut Frame, area: Rect, snap: &FlightSnapshot, focus_inbound: bool) {
    let showing_inbound = focus_inbound || snap.telemetry.is_none();
    let tel = if showing_inbound {
        snap.inbound
            .as_ref()
            .and_then(|i| i.telemetry.as_ref())
            .or(snap.telemetry.as_ref())
    } else {
        snap.telemetry.as_ref()
    };

    let Some(t) = tel else {
        render_preflight_briefing(frame, area, snap);
        return;
    };

    let title = if showing_inbound && snap.inbound.as_ref().and_then(|i| i.telemetry.as_ref()).is_some() {
        " COCKPIT TELEMETRY (INBOUND AIRCRAFT) "
    } else {
        " COCKPIT TELEMETRY "
    };

    let block = Block::default()
        .title(Span::styled(
            title,
            Style::default().fg(SKY).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(6), Constraint::Length(3)])
        .split(inner);

    let alt_str = t
        .alt_baro_ft
        .map(|a| format!("{a:>6} ft"))
        .unwrap_or_else(|| "     —".to_string());
    let mcp_str = t
        .nav_alt_mcp_ft
        .map(|m| format!(" (MCP {m})"))
        .unwrap_or_default();

    let spd_str = match (t.ground_speed_kts, t.mach) {
        (Some(gs), Some(m)) => format!("{:.0} kts ({:.0} mph · M{:.2})", gs, gs * 1.15078, m),
        (Some(gs), None) => format!("{:.0} kts ({:.0} mph)", gs, gs * 1.15078),
        _ => "—".to_string(),
    };

    let (vr_str, vr_col) = match t.vertical_rate_fpm {
        Some(v) if v > 150 => (format!("▲ +{v} fpm"), EMERALD),
        Some(v) if v < -150 => (format!("▼ {v} fpm"), AMBER),
        Some(_) => ("─ LEVEL".to_string(), SKY),
        None => ("—".to_string(), MUTED),
    };

    let hdg_str = t
        .track_deg
        .map(|d| format!("{:03.0}° {}", d, compass_cardinal(d)))
        .unwrap_or_else(|| "—".to_string());

    let sqk_str = t.squawk.as_deref().unwrap_or("—");
    let sqk_emergency = matches!(sqk_str, "7500" | "7600" | "7700");

    let pos_str = match (t.lat, t.lon) {
        (Some(lat), Some(lon)) => {
            let ns = if lat >= 0.0 { "N" } else { "S" };
            let ew = if lon >= 0.0 { "E" } else { "W" };
            format!("{:.3}°{}, {:.3}°{}", lat.abs(), ns, lon.abs(), ew)
        }
        _ => "—".to_string(),
    };

    let mut lines = vec![
        Line::from(vec![
            Span::styled(" ALT   ", Style::default().fg(MUTED)),
            Span::styled(alt_str, Style::default().fg(TEXT).add_modifier(Modifier::BOLD)),
            Span::styled(mcp_str, Style::default().fg(MUTED)),
        ]),
        Line::from(vec![
            Span::styled(" SPD   ", Style::default().fg(MUTED)),
            Span::styled(spd_str, Style::default().fg(SKY).add_modifier(Modifier::BOLD)),
        ]),
        Line::from(vec![
            Span::styled(" V/S   ", Style::default().fg(MUTED)),
            Span::styled(vr_str, Style::default().fg(vr_col).add_modifier(Modifier::BOLD)),
            Span::styled("   HDG ", Style::default().fg(MUTED)),
            Span::styled(hdg_str, Style::default().fg(TEXT)),
        ]),
        Line::from(vec![
            Span::styled(" POS   ", Style::default().fg(MUTED)),
            Span::styled(pos_str, Style::default().fg(TEXT)),
        ]),
        Line::from(vec![
            Span::styled(" SQK   ", Style::default().fg(MUTED)),
            Span::styled(
                sqk_str,
                Style::default()
                    .fg(if sqk_emergency { CORAL } else { TEXT })
                    .add_modifier(if sqk_emergency {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            ),
            Span::styled("   OAT ", Style::default().fg(MUTED)),
            Span::styled(
                t.outside_temp_c
                    .map(|c| format!("{c:.0}°C"))
                    .unwrap_or_else(|| "—".to_string()),
                Style::default().fg(TEXT),
            ),
            Span::styled("   SRC ", Style::default().fg(MUTED)),
            Span::styled(&t.source, Style::default().fg(EMERALD)),
        ]),
    ];

    if let Some(wifi) = &snap.inflight_wifi {
        lines.push(Line::from(vec![
            Span::styled(" WIFI  ", Style::default().fg(EMERALD).add_modifier(Modifier::BOLD)),
            Span::styled(
                format!(
                    "{} · satcom: {}",
                    wifi.provider_name,
                    wifi.satcom_status.as_deref().unwrap_or("connected")
                ),
                Style::default().fg(EMERALD),
            ),
        ]));
    }

    frame.render_widget(Paragraph::new(lines), split[0]);

    // Altitude profile sparkline
    if !snap.altitude_history.is_empty() {
        let latest = snap.altitude_history.last().copied().unwrap_or(0);
        let pts = snap.altitude_history.len();
        let spark = Sparkline::default()
            .block(
                Block::default()
                    .title(Span::styled(
                        format!(" Altitude Profile ({latest} ft · {pts} pts) "),
                        Style::default().fg(MUTED),
                    ))
                    .borders(Borders::TOP)
                    .border_style(Style::default().fg(Color::Rgb(51, 65, 85))),
            )
            .data(&snap.altitude_history)
            .max(43000)
            .style(Style::default().fg(SKY));
        frame.render_widget(spark, split[1]);
    }
}

fn render_preflight_briefing(frame: &mut Frame, area: Rect, snap: &FlightSnapshot) {
    let block = Block::default()
        .title(Span::styled(
            " PRE-FLIGHT BRIEFING & AIRPORT WEATHER ",
            Style::default().fg(SKY).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let mut lines: Vec<Line> = Vec::new();

    // Countdown to departure
    if let Some(dep_utc) = snap.departure.estimated_utc.or(snap.departure.scheduled_utc) {
        let mins = (dep_utc - Utc::now()).num_minutes();
        let (cd_str, cd_col) = if mins > 60 {
            (format!("Departs in {}h {:02}m", mins / 60, mins % 60), EMERALD)
        } else if mins > 0 {
            (format!("Departs in {}m (Boarding soon)", mins), AMBER)
        } else {
            (format!("Scheduled {}m ago", -mins), AMBER)
        };
        lines.push(Line::from(vec![
            Span::styled(" T-MINUS ", Style::default().fg(MUTED)),
            Span::styled(cd_str, Style::default().fg(cd_col).add_modifier(Modifier::BOLD)),
        ]));
    }

    // Departure breakdown
    if let Some(sched) = &snap.departure.scheduled_local {
        let rev = snap.departure.estimated_local.as_deref().unwrap_or(sched);
        let rwy = snap
            .departure
            .actual_local
            .as_deref()
            .map(|t| format!(" · Wheels-up {t}"))
            .unwrap_or_default();
        let rwy_id = snap
            .departure
            .runway
            .as_deref()
            .map(|r| format!(" (Rwy {r})"))
            .unwrap_or_default();
        lines.push(Line::from(vec![
            Span::styled(" DEP     ", Style::default().fg(MUTED)),
            Span::styled(
                format!("{}: Sched {sched} · Est {rev}{rwy}{rwy_id}", snap.departure.display_code()),
                Style::default().fg(TEXT),
            ),
        ]));
    }

    // Arrival breakdown
    if let Some(sched) = &snap.arrival.scheduled_local {
        let rev = snap.arrival.estimated_local.as_deref().unwrap_or(sched);
        let pred = snap
            .arrival
            .predicted_local
            .as_deref()
            .map(|p| format!(" · ML Pred {p}"))
            .unwrap_or_default();
        lines.push(Line::from(vec![
            Span::styled(" ARR     ", Style::default().fg(MUTED)),
            Span::styled(
                format!("{}: Sched {sched} · Est {rev}{pred}", snap.arrival.display_code()),
                Style::default().fg(TEXT),
            ),
        ]));
    }

    // Planned distance + block time
    if let (Some(dep), Some(arr)) = (&snap.departure.airport, &snap.arrival.airport) {
        let nm = haversine_nm(dep.lat, dep.lon, arr.lat, arr.lon);
        let mi = nm * 1.15078;
        let block_s = match (snap.departure.scheduled_utc, snap.arrival.scheduled_utc) {
            (Some(d), Some(a)) if a > d => {
                let m = (a - d).num_minutes();
                format!(" · Block {}h {:02}m", m / 60, m % 60)
            }
            _ => String::new(),
        };
        lines.push(Line::from(vec![
            Span::styled(" PLAN    ", Style::default().fg(MUTED)),
            Span::styled(format!("{nm:.0} nm ({mi:.0} mi){block_s}"), Style::default().fg(SKY)),
        ]));
    }

    // Live NOAA METAR weather for departure & arrival
    if snap.departure_metar.is_some() || snap.arrival_metar.is_some() {
        lines.push(Line::from(Span::styled(
            " ── Live Airport Weather (NOAA METAR) ──",
            Style::default().fg(MUTED),
        )));
        if let Some(m) = &snap.departure_metar {
            lines.push(format_metar_line(&snap.departure.display_code(), m));
        }
        if let Some(m) = &snap.arrival_metar {
            lines.push(format_metar_line(&snap.arrival.display_code(), m));
        }
    }

    if lines.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "  Waiting for flight schedule or airborne ADS-B...",
            Style::default().fg(MUTED),
        )));
    } else if snap.aircraft.registration.is_none() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "  ℹ Tip: Press [/] & add Inbound # (e.g. WN457) to live-track your incoming plane",
            Style::default().fg(AMBER),
        )));
    }

    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
}

fn format_metar_line<'a>(code: &str, m: &AirportMetar) -> Line<'a> {
    let cat = m.flight_category.as_deref().unwrap_or("—");
    let cat_col = match cat {
        "VFR" => EMERALD,
        "MVFR" => SKY,
        "IFR" => AMBER,
        "LIFR" => CORAL,
        _ => MUTED,
    };
    Line::from(vec![
        Span::styled(format!(" {code:<4} "), Style::default().fg(TEXT).add_modifier(Modifier::BOLD)),
        Span::styled(
            format!(" {cat} "),
            Style::default()
                .fg(Color::Black)
                .bg(cat_col)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(format!(" {}", m.summary_line()), Style::default().fg(TEXT)),
    ])
}

pub fn render_inbound_panel(frame: &mut Frame, area: Rect, snap: &FlightSnapshot) {
    let block = Block::default()
        .title(Span::styled(
            " WHERE'S MY PLANE? · AIRFRAME & INBOUND ",
            Style::default().fg(AMBER).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let mut lines: Vec<Line> = Vec::new();

    // Airframe summary
    let model = snap
        .aircraft
        .model
        .as_deref()
        .or(snap.aircraft.icao_type.as_deref())
        .unwrap_or("Aircraft unknown");
    let reg = snap.aircraft.registration.as_deref().unwrap_or("—");
    let hex = snap.aircraft.hex.as_deref().unwrap_or("—");

    lines.push(Line::from(vec![
        Span::styled(" TAIL ", Style::default().fg(MUTED)),
        Span::styled(reg, Style::default().fg(AMBER).add_modifier(Modifier::BOLD)),
        Span::styled(format!(" · {model}"), Style::default().fg(TEXT)),
        Span::styled(format!(" (hex {hex})"), Style::default().fg(MUTED)),
    ]));

    if let Some(op) = &snap.aircraft.operator {
        lines.push(Line::from(vec![
            Span::styled(" OPER ", Style::default().fg(MUTED)),
            Span::styled(op.clone(), Style::default().fg(TEXT)),
        ]));
    }

    // Live inbound callout if inbound aircraft is currently airborne
    if let Some(inb) = &snap.inbound {
        if let Some(tel) = &inb.telemetry {
            let orig = inb
                .origin
                .as_ref()
                .map(|a| a.iata.as_str())
                .unwrap_or("???");
            let dest = inb
                .destination
                .as_ref()
                .map(|a| a.iata.as_str())
                .unwrap_or("???");
            let alt = tel
                .alt_baro_ft
                .map(|a| format!("{a} ft"))
                .unwrap_or_else(|| "—".into());
            let eta = inb
                .eta_minutes
                .map(|m| format!("ETA {m}m"))
                .unwrap_or_else(|| "en route".into());
            let dist = inb
                .distance_to_dest_nm
                .map(|d| format!("{d:.0} nm out"))
                .unwrap_or_default();

            lines.push(Line::from(vec![
                Span::styled(
                    " ◎ LIVE INBOUND ",
                    Style::default()
                        .fg(Color::Black)
                        .bg(AMBER)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!(" {} ({orig}→{dest}) · {alt} · {dist} · {eta}", inb.callsign),
                    Style::default().fg(AMBER).add_modifier(Modifier::BOLD),
                ),
            ]));
        }
    }

    lines.push(Line::from(Span::styled(
        " ── Recent Aircraft Legs (OpenSky) ──",
        Style::default().fg(MUTED),
    )));

    if snap.recent_legs.is_empty() {
        lines.push(Line::from(Span::styled(
            "  No recent tail leg history yet (needs live Mode-S hex + OpenSky)",
            Style::default().fg(MUTED),
        )));
    } else {
        for leg in snap.recent_legs.iter().take(6) {
            let dep = leg
                .departure_iata
                .as_deref()
                .or(leg.departure_icao.as_deref())
                .unwrap_or("???");
            let arr = leg
                .arrival_iata
                .as_deref()
                .or(leg.arrival_icao.as_deref())
                .unwrap_or(if leg.is_current { "LIVE" } else { "???" });

            let t_local = leg.first_seen.with_timezone(&Local).format("%m/%d %H:%M");
            let (tag, col) = if leg.is_current {
                (" ◀ CURRENT", EMERALD)
            } else if leg.is_inbound {
                (" ◀ INBOUND", AMBER)
            } else {
                ("", MUTED)
            };

            lines.push(Line::from(vec![
                Span::styled(format!("  {t_local} "), Style::default().fg(MUTED)),
                Span::styled(
                    format!("{:<8}", leg.callsign),
                    Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
                ),
                Span::styled(format!("{dep} → {arr}"), Style::default().fg(SKY)),
                Span::styled(tag, Style::default().fg(col).add_modifier(Modifier::BOLD)),
            ]));
        }
    }

    // Any soft warnings (e.g., no schedule API key configured)
    for w in snap.warnings.iter().take(2) {
        lines.push(Line::from(Span::styled(
            format!("  ℹ {w}"),
            Style::default().fg(MUTED),
        )));
    }

    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
}

pub fn render_footer(
    frame: &mut Frame,
    area: Rect,
    snap: &FlightSnapshot,
    source_sel: &SourceSelection,
    toast: Option<&str>,
) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(64), Constraint::Percentage(36)])
        .split(area);

    let keys = if let Some(msg) = toast {
        Line::from(Span::styled(
            format!(" ★ {msg}"),
            Style::default().fg(AMBER).add_modifier(Modifier::BOLD),
        ))
    } else {
        Line::from(vec![
            Span::styled(" [/]", Style::default().fg(SKY).add_modifier(Modifier::BOLD)),
            Span::styled(" Search ", Style::default().fg(MUTED)),
            Span::styled("[S]", Style::default().fg(EMERALD).add_modifier(Modifier::BOLD)),
            Span::styled(" Sources ", Style::default().fg(MUTED)),
            Span::styled("[i]", Style::default().fg(AMBER).add_modifier(Modifier::BOLD)),
            Span::styled(" Inbound ", Style::default().fg(MUTED)),
            Span::styled("[w]", Style::default().fg(EMERALD).add_modifier(Modifier::BOLD)),
            Span::styled(" Wi-Fi ", Style::default().fg(MUTED)),
            Span::styled("[d]", Style::default().fg(Color::Rgb(192, 132, 252)).add_modifier(Modifier::BOLD)),
            Span::styled(" Demo ", Style::default().fg(MUTED)),
            Span::styled("[h]", Style::default().fg(SKY).add_modifier(Modifier::BOLD)),
            Span::styled(" Hist ", Style::default().fg(MUTED)),
            Span::styled("[r]", Style::default().fg(SKY).add_modifier(Modifier::BOLD)),
            Span::styled(" Sync ", Style::default().fg(MUTED)),
            Span::styled("[?]", Style::default().fg(SKY).add_modifier(Modifier::BOLD)),
            Span::styled(" Help ", Style::default().fg(MUTED)),
            Span::styled("[q]", Style::default().fg(CORAL).add_modifier(Modifier::BOLD)),
            Span::styled(" Quit", Style::default().fg(MUTED)),
        ])
    };

    let mut right_spans: Vec<Span> = Vec::new();
    if !snap.source_statuses.is_empty() {
        if source_sel.auto_mode {
            right_spans.push(Span::styled("AUTO ", Style::default().fg(MUTED)));
        }
        for st in &snap.source_statuses {
            let (sym, col) = health_badge(st.health);
            right_spans.push(Span::styled(
                format!("{}{} ", st.kind.short_tag(), sym),
                Style::default().fg(col).add_modifier(if st.health == SourceHealth::Available {
                    Modifier::BOLD
                } else {
                    Modifier::empty()
                }),
            ));
        }
    } else if !snap.active_sources.is_empty() {
        right_spans.push(Span::styled(
            format!("{} ", snap.active_sources.join(" · ")),
            Style::default().fg(MUTED),
        ));
    }

    if let Some(cr) = snap.opensky_credits_remaining {
        right_spans.push(Span::styled(format!("OS:{cr}cr "), Style::default().fg(MUTED)));
    }

    frame.render_widget(Paragraph::new(keys), cols[0]);
    frame.render_widget(
        Paragraph::new(Line::from(right_spans)).alignment(Alignment::Right),
        cols[1],
    );
}

fn health_badge(health: SourceHealth) -> (&'static str, Color) {
    match health {
        SourceHealth::Available => ("●", EMERALD),
        SourceHealth::HardwareOnly => ("◐", AMBER),
        SourceHealth::Unavailable => ("○", MUTED),
        SourceHealth::Disabled => ("✕", Color::Rgb(100, 116, 139)),
        SourceHealth::Unknown => ("?", MUTED),
    }
}

pub fn render_sources_modal(
    frame: &mut Frame,
    sel: &SourceSelection,
    statuses: &[SourceStatus],
) {
    let area = centered_rect(72, 16, frame.area());
    frame.render_widget(Clear, area);

    let mode_tag = if sel.auto_mode { "AUTO (all enabled)" } else { "CUSTOM" };
    let block = Block::default()
        .title(Span::styled(
            format!(" 📡 DATA SOURCES · {mode_tag} "),
            Style::default().fg(EMERALD).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(EMERALD));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let mut lines = vec![
        Line::from(Span::styled(
            "  Intelligent fallback priority: Local SDR → Home Tailscale → Airplane Wi-Fi → Internet",
            Style::default().fg(MUTED),
        )),
        Line::from(""),
    ];

    for (idx, kind) in SourceKind::ALL.iter().enumerate() {
        let st = statuses.iter().find(|s| s.kind == *kind);
        let enabled = sel.is_enabled(*kind);
        let health = if !enabled {
            SourceHealth::Disabled
        } else {
            st.map(|s| s.health).unwrap_or(SourceHealth::Unknown)
        };
        let detail = st
            .map(|s| s.detail.as_str())
            .unwrap_or(if enabled { "Press [p] to probe" } else { "Disabled" });
        let (sym, col) = health_badge(health);
        let check = if enabled { "[x]" } else { "[ ]" };

        lines.push(Line::from(vec![
            Span::styled(
                format!("  [{}] {} ", idx + 1, check),
                Style::default().fg(SKY).add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!("{sym} "), Style::default().fg(col).add_modifier(Modifier::BOLD)),
            Span::styled(
                format!("{:<27}", kind.label()),
                Style::default().fg(if enabled { TEXT } else { MUTED }).add_modifier(Modifier::BOLD),
            ),
            Span::styled(detail, Style::default().fg(col)),
        ]));
        lines.push(Line::from(""));
    }

    lines.push(Line::from(Span::styled(
        "  [1-4] Toggle source   [a] Reset Auto (all on)   [p] Probe now   [Esc] Close & Apply",
        Style::default().fg(MUTED),
    )));

    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
}

pub fn render_search_modal(
    frame: &mut Frame,
    flight_input: &str,
    date_input: &str,
    from_input: &str,
    to_input: &str,
    inbound_or_reg_input: &str,
    active_field: usize,
) {
    let area = centered_rect(64, 17, frame.area());
    frame.render_widget(Clear, area);

    let block = Block::default()
        .title(Span::styled(
            " ✈ TRACK A FLIGHT ",
            Style::default().fg(SKY).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(SKY));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let field_line = |idx: usize, label: &str, val: &str, hint: &str| {
        let active = active_field == idx;
        let cursor = if active { "█" } else { "" };
        Line::from(vec![
            Span::styled(
                if active { " ▶ " } else { "   " },
                Style::default().fg(SKY).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("{label:<18}"),
                Style::default()
                    .fg(if active { TEXT } else { MUTED })
                    .add_modifier(if active { Modifier::BOLD } else { Modifier::empty() }),
            ),
            Span::styled(
                format!("{val}{cursor}"),
                Style::default()
                    .fg(if active { AMBER } else { TEXT })
                    .add_modifier(Modifier::BOLD),
            ),
            if val.is_empty() {
                Span::styled(format!("  ({hint})"), Style::default().fg(MUTED))
            } else {
                Span::raw("")
            },
        ])
    };

    let lines = vec![
        Line::from(""),
        field_line(0, "Flight #:", flight_input, "e.g. WN 53, UA 123, SWA457"),
        Line::from(""),
        field_line(1, "Date:", date_input, "YYYY-MM-DD, defaults to today"),
        Line::from(""),
        field_line(2, "From (opt):", from_input, "e.g. LAS"),
        Line::from(""),
        field_line(3, "To (opt):", to_input, "e.g. DAL"),
        Line::from(""),
        field_line(
            4,
            "Inbound / Tail:",
            inbound_or_reg_input,
            "e.g. WN457 or N8922Q (pre-flight inbound)",
        ),
        Line::from(""),
        Line::from(Span::styled(
            "   [Tab/↑↓] Switch field   [Enter] Track   [Esc] Cancel",
            Style::default().fg(MUTED),
        )),
    ];

    frame.render_widget(Paragraph::new(lines), inner);
}

pub fn render_history_modal(frame: &mut Frame, entries: &[HistoryEntry], selected: usize) {
    let area = centered_rect(56, 15, frame.area());
    frame.render_widget(Clear, area);

    let block = Block::default()
        .title(Span::styled(
            " RECENT FLIGHTS (↑↓ + Enter, Esc to close) ",
            Style::default().fg(SKY).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(SKY));

    if entries.is_empty() {
        let p = Paragraph::new("\n  No recent flights saved yet.\n  Press [/] to search a flight.")
            .block(block)
            .style(Style::default().fg(MUTED));
        frame.render_widget(p, area);
        return;
    }

    let items: Vec<ListItem> = entries
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let prefix = if i == selected { "▶ " } else { "  " };
            let tail = e
                .registration
                .as_deref()
                .map(|r| format!(" · {r}"))
                .unwrap_or_default();
            let style = if i == selected {
                Style::default().fg(AMBER).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(TEXT)
            };
            ListItem::new(format!("{prefix}{} ({}){} — {}", e.query, e.date, tail, e.label))
                .style(style)
        })
        .collect();

    frame.render_widget(List::new(items).block(block), area);
}

pub fn render_help_modal(frame: &mut Frame, cfg: &AppConfig) {
    let area = centered_rect(70, 19, frame.area());
    frame.render_widget(Clear, area);

    let os_status = if cfg.opensky_client_id.is_some() {
        "Configured (auto-refresh OAuth2)"
    } else {
        "Not configured (optional)"
    };
    let adb_status = if cfg.aerodatabox_api_key.is_some() {
        "Configured (gates/terminals/tail)"
    } else {
        "Not set — set AERODATABOX_API_KEY for pre-flight gates & tail"
    };
    let home_status = cfg
        .home_adsb_url
        .as_deref()
        .unwrap_or("http://nucbox:8080/data/aircraft.json (default Tailscale)");
    let local_status = cfg
        .local_adsb_url
        .as_deref()
        .unwrap_or("Auto-probe localhost:8080 & /run/readsb/aircraft.json + USB RTL-SDR");

    let lines = vec![
        Line::from(Span::styled(
            " Keybindings",
            Style::default().fg(SKY).add_modifier(Modifier::BOLD),
        )),
        Line::from("  / or s   Search flight #, date, origin/dest, or inbound/tail #"),
        Line::from("  S        Manage 4-tier Data Sources (Internet / Wi-Fi / Home / Local SDR)"),
        Line::from("  i        Toggle map & telemetry focus between flight and inbound aircraft"),
        Line::from("  w        Probe onboard airplane Wi-Fi (Southwest, Panasonic IFE, AA Viasat)"),
        Line::from("  d        Cycle live Demo modes (Southwest Onboard Wi-Fi / Pre-Flight Inbound)"),
        Line::from("  h        Open recent flight history"),
        Line::from("  r        Force immediate live refresh"),
        Line::from("  q        Quit"),
        Line::from(""),
        Line::from(Span::styled(
            " Data Sources & Config (~/.config/flight-tracker/config.toml)",
            Style::default().fg(AMBER).add_modifier(Modifier::BOLD),
        )),
        Line::from("  1. Internet:   adsb.lol · airplanes.live · OpenSky · hexdb · AeroDataBox"),
        Line::from("  2. Plane WiFi: Southwest current.json · Panasonic IFE · AA Viasat stub"),
        Line::from(format!("  3. Home ADS-B: {home_status}")),
        Line::from(format!("  4. Local SDR:  {local_status}")),
        Line::from(format!("  • OpenSky:     {os_status}")),
        Line::from(format!("  • Schedule:    {adb_status}")),
        Line::from(""),
        Line::from(Span::styled(
            " Press [Esc] or [?] to close",
            Style::default().fg(MUTED),
        )),
    ];

    let block = Block::default()
        .title(Span::styled(
            " ✈ FLIGHT-TRACKER HELP & SOURCES ",
            Style::default().fg(SKY).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(SKY));

    frame.render_widget(Paragraph::new(lines).block(block).wrap(Wrap { trim: false }), area);
}

fn centered_rect(percent_x: u16, height: u16, r: Rect) -> Rect {
    let vert = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(r.height.saturating_sub(height) / 2),
            Constraint::Length(height.min(r.height)),
            Constraint::Min(0),
        ])
        .split(r);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vert[1])[1]
}
