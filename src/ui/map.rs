use crate::airports::great_circle_points;
use crate::map_data::COASTLINES;
use crate::models::FlightSnapshot;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    symbols::Marker,
    text::Span,
    widgets::{
        Block, BorderType, Borders,
        canvas::{Canvas, Line as CanvasLine, Points},
    },
};

const BORDER_COLOR: Color = Color::Rgb(71, 85, 105);
const COAST_COLOR: Color = Color::Rgb(51, 65, 85);
const ROUTE_COLOR: Color = Color::Rgb(56, 189, 248);
const TRAIL_COLOR: Color = Color::Rgb(52, 211, 153);
const INBOUND_COLOR: Color = Color::Rgb(251, 191, 36);
const PLANE_COLOR: Color = Color::Rgb(250, 204, 21);

pub fn render_map(frame: &mut Frame, area: Rect, snap: &FlightSnapshot, focus_inbound: bool) {
    let mut focus_points: Vec<(f64, f64)> = Vec::new();

    if let Some(ap) = &snap.departure.airport {
        focus_points.push((ap.lon, ap.lat));
    }
    if let Some(ap) = &snap.arrival.airport {
        focus_points.push((ap.lon, ap.lat));
    }
    if let Some(tel) = &snap.telemetry {
        if let (Some(lat), Some(lon)) = (tel.lat, tel.lon) {
            focus_points.push((lon, lat));
        }
    }
    if let Some(inb) = &snap.inbound {
        if focus_inbound || snap.telemetry.is_none() {
            if let Some(ap) = &inb.origin {
                focus_points.push((ap.lon, ap.lat));
            }
            if let Some(ap) = &inb.destination {
                focus_points.push((ap.lon, ap.lat));
            }
            if let Some(tel) = &inb.telemetry {
                if let (Some(lat), Some(lon)) = (tel.lat, tel.lon) {
                    focus_points.push((lon, lat));
                }
            }
        }
    }

    // Default to continental US if no coordinates resolved yet
    let (x_bounds, y_bounds) = if focus_points.is_empty() {
        ([-128.0, -65.0], [23.0, 50.0])
    } else {
        let mut min_lon = f64::INFINITY;
        let mut max_lon = f64::NEG_INFINITY;
        let mut min_lat = f64::INFINITY;
        let mut max_lat = f64::NEG_INFINITY;
        for &(lon, lat) in &focus_points {
            min_lon = min_lon.min(lon);
            max_lon = max_lon.max(lon);
            min_lat = min_lat.min(lat);
            max_lat = max_lat.max(lat);
        }

        let span_lon = (max_lon - min_lon).max(8.0);
        let span_lat = (max_lat - min_lat).max(5.0);
        let pad_lon = (span_lon * 0.25).max(3.5);
        let pad_lat = (span_lat * 0.28).max(2.5);

        let cx = (min_lon + max_lon) / 2.0;
        let cy = (min_lat + max_lat) / 2.0;

        // Keep reasonable aspect ratio for terminal Braille cells (~2:1 width:height visually)
        let mut half_x = (span_lon / 2.0) + pad_lon;
        let mut half_y = (span_lat / 2.0) + pad_lat;
        let aspect = (area.width.max(10) as f64) / (area.height.max(6) as f64 * 2.0);
        let desired_x = half_y * aspect.max(1.2);
        let desired_y = half_x / aspect.max(1.2);
        if half_x < desired_x {
            half_x = desired_x;
        } else if half_y < desired_y {
            half_y = desired_y;
        }

        (
            [(cx - half_x).max(-180.0), (cx + half_x).min(180.0)],
            [(cy - half_y).max(-85.0), (cy + half_y).min(85.0)],
        )
    };

    let title = if focus_inbound && snap.inbound.is_some() {
        " LIVE RADAR MAP · FOCUSED ON INBOUND AIRCRAFT "
    } else if snap.inflight_wifi.is_some() {
        " LIVE MOVING MAP · ONBOARD WI-FI "
    } else {
        " LIVE ROUTE & POSITION MAP "
    };

    let route_arc: Vec<(f64, f64)> =
        match (&snap.departure.airport, &snap.arrival.airport) {
            (Some(dep), Some(arr)) => great_circle_points(dep.lat, dep.lon, arr.lat, arr.lon, 72),
            _ => Vec::new(),
        };

    let inbound_arc: Vec<(f64, f64)> = match &snap.inbound {
        Some(inb) if focus_inbound || snap.telemetry.is_none() => {
            match (&inb.origin, &inb.destination) {
                (Some(o), Some(d)) => great_circle_points(o.lat, o.lon, d.lat, d.lon, 56),
                _ => Vec::new(),
            }
        }
        _ => Vec::new(),
    };

    let canvas = Canvas::default()
        .block(
            Block::default()
                .title(Span::styled(
                    title,
                    Style::default()
                        .fg(Color::Rgb(125, 211, 252))
                        .add_modifier(Modifier::BOLD),
                ))
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(BORDER_COLOR)),
        )
        .marker(Marker::Braille)
        .x_bounds(x_bounds)
        .y_bounds(y_bounds)
        .paint(move |ctx| {
            // 1. Coastlines & borders
            for poly in COASTLINES {
                for seg in poly.windows(2) {
                    let (x1, y1) = seg[0];
                    let (x2, y2) = seg[1];
                    if (x1 - x2).abs() > 40.0 {
                        continue;
                    }
                    ctx.draw(&CanvasLine {
                        x1,
                        y1,
                        x2,
                        y2,
                        color: COAST_COLOR,
                    });
                }
            }

            // 2. Planned primary route (great-circle dashed effect via alternating segments)
            for (idx, seg) in route_arc.windows(2).enumerate() {
                if idx % 2 == 0 {
                    ctx.draw(&CanvasLine {
                        x1: seg[0].0,
                        y1: seg[0].1,
                        x2: seg[1].0,
                        y2: seg[1].1,
                        color: ROUTE_COLOR,
                    });
                }
            }

            // 3. Inbound route arc (amber)
            if !inbound_arc.is_empty() {
                for (idx, seg) in inbound_arc.windows(2).enumerate() {
                    if idx % 2 == 0 {
                        ctx.draw(&CanvasLine {
                            x1: seg[0].0,
                            y1: seg[0].1,
                            x2: seg[1].0,
                            y2: seg[1].1,
                            color: INBOUND_COLOR,
                        });
                    }
                }
            }

            // 4. Observed live breadcrumb trail
            if snap.trail.len() >= 2 {
                let trail_col = if snap.telemetry.is_some() {
                    TRAIL_COLOR
                } else {
                    INBOUND_COLOR
                };
                for seg in snap.trail.windows(2) {
                    ctx.draw(&CanvasLine {
                        x1: seg[0].0,
                        y1: seg[0].1,
                        x2: seg[1].0,
                        y2: seg[1].1,
                        color: trail_col,
                    });
                }
            }

            ctx.layer();

            // 5. Airport markers & labels
            if let Some(inb) = &snap.inbound {
                if focus_inbound || snap.telemetry.is_none() {
                    if let Some(orig) = &inb.origin {
                        ctx.draw(&Points {
                            coords: &[(orig.lon, orig.lat)],
                            color: INBOUND_COLOR,
                        });
                        ctx.print(
                            orig.lon,
                            orig.lat,
                            Span::styled(
                                format!("◆ {}", orig.iata),
                                Style::default()
                                    .fg(INBOUND_COLOR)
                                    .add_modifier(Modifier::BOLD),
                            ),
                        );
                    }
                }
            }

            if let Some(dep) = &snap.departure.airport {
                ctx.print(
                    dep.lon,
                    dep.lat,
                    Span::styled(
                        format!("● {}", dep.iata),
                        Style::default()
                            .fg(Color::Rgb(56, 189, 248))
                            .add_modifier(Modifier::BOLD),
                    ),
                );
            }
            if let Some(arr) = &snap.arrival.airport {
                ctx.print(
                    arr.lon,
                    arr.lat,
                    Span::styled(
                        format!("◎ {}", arr.iata),
                        Style::default()
                            .fg(Color::Rgb(52, 211, 153))
                            .add_modifier(Modifier::BOLD),
                    ),
                );
            }

            // 6. Live aircraft position + heading vector
            let active_tel = if focus_inbound {
                snap.inbound
                    .as_ref()
                    .and_then(|i| i.telemetry.as_ref())
                    .or(snap.telemetry.as_ref())
            } else {
                snap.telemetry
                    .as_ref()
                    .or_else(|| snap.inbound.as_ref().and_then(|i| i.telemetry.as_ref()))
            };

            if let Some(tel) = active_tel {
                if let (Some(lat), Some(lon)) = (tel.lat, tel.lon) {
                    if let Some(trk) = tel.track_deg {
                        let rad = trk.to_radians();
                        let vec_len = ((x_bounds[1] - x_bounds[0]) * 0.045).clamp(0.4, 2.5);
                        let dx = rad.sin() * vec_len;
                        let dy = rad.cos() * vec_len * 0.75;
                        ctx.draw(&CanvasLine {
                            x1: lon,
                            y1: lat,
                            x2: lon + dx,
                            y2: lat + dy,
                            color: PLANE_COLOR,
                        });
                    }
                    let label = if snap.telemetry.is_none() || focus_inbound {
                        snap.inbound
                            .as_ref()
                            .map(|i| format!("✈ {}", i.callsign))
                            .unwrap_or_else(|| "✈".to_string())
                    } else {
                        format!(
                            "✈ {}",
                            snap.query
                                .iata_flight
                                .as_deref()
                                .or(snap.query.icao_callsign.as_deref())
                                .unwrap_or("FLT")
                        )
                    };
                    ctx.print(
                        lon,
                        lat,
                        Span::styled(
                            label,
                            Style::default()
                                .fg(PLANE_COLOR)
                                .add_modifier(Modifier::BOLD),
                        ),
                    );
                }
            }
        });

    frame.render_widget(canvas, area);
}
