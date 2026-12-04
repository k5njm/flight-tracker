use crate::providers::faa::FaaAirportAlert;
use crate::providers::weather::AirportMetar;
use crate::sources::SourceStatus;
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlightQuery {
    /// Original user input, e.g. "WN 53" or "SWA53"
    pub raw_input: String,
    /// Normalized IATA flight number if known, e.g. "WN53"
    pub iata_flight: Option<String>,
    /// Normalized ICAO callsign if known, e.g. "SWA53"
    pub icao_callsign: Option<String>,
    /// Airline display name if resolved locally
    pub airline_name: Option<String>,
    /// Target flight date (defaults to local today)
    pub date: NaiveDate,
    /// Optional explicit tail/registration override, e.g. "N8922Q"
    pub registration_override: Option<String>,
    /// Optional explicit departure airport code (e.g. "LAS")
    #[serde(default)]
    pub origin_override: Option<String>,
    /// Optional explicit arrival airport code (e.g. "DAL")
    #[serde(default)]
    pub destination_override: Option<String>,
    /// Optional explicit inbound flight number/callsign (e.g. "WN457" / "SWA457")
    #[serde(default)]
    pub inbound_flight_override: Option<String>,
}

impl FlightQuery {
    pub fn display_title(&self) -> String {
        match (&self.iata_flight, &self.icao_callsign) {
            (Some(iata), Some(icao)) if iata != icao => format!("{iata} ({icao})"),
            (Some(iata), _) => iata.clone(),
            (None, Some(icao)) => icao.clone(),
            (None, None) => self.raw_input.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlightPhase {
    Scheduled,
    InboundEnRoute,
    Boarding,
    Taxiing,
    Climbing,
    Cruising,
    Descending,
    Approach,
    Landed,
    Unknown,
}

impl FlightPhase {
    pub fn label(&self) -> &'static str {
        match self {
            FlightPhase::Scheduled => "PRE-FLIGHT · SCHEDULED",
            FlightPhase::InboundEnRoute => "PRE-FLIGHT · INBOUND EN ROUTE",
            FlightPhase::Boarding => "BOARDING / AT GATE",
            FlightPhase::Taxiing => "TAXIING",
            FlightPhase::Climbing => "IN FLIGHT · CLIMBING",
            FlightPhase::Cruising => "IN FLIGHT · CRUISING",
            FlightPhase::Descending => "IN FLIGHT · DESCENDING",
            FlightPhase::Approach => "FINAL APPROACH",
            FlightPhase::Landed => "LANDED",
            FlightPhase::Unknown => "TRACKING",
        }
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct AirportRef {
    pub icao: String,
    pub iata: String,
    pub name: String,
    pub city: String,
    pub country: String,
    pub lat: f64,
    pub lon: f64,
    pub elevation_ft: i32,
    pub tz: String,
}

#[derive(Debug, Clone, Default)]
#[allow(dead_code)]
pub struct EndpointInfo {
    pub airport: Option<AirportRef>,
    pub raw_code: Option<String>,
    pub terminal: Option<String>,
    pub gate: Option<String>,
    pub runway: Option<String>,
    pub baggage_belt: Option<String>,
    pub scheduled_local: Option<String>,
    pub estimated_local: Option<String>,
    pub predicted_local: Option<String>,
    pub actual_local: Option<String>,
    pub delay_minutes: Option<i64>,
    pub scheduled_utc: Option<DateTime<Utc>>,
    pub estimated_utc: Option<DateTime<Utc>>,
    pub actual_utc: Option<DateTime<Utc>>,
}

impl EndpointInfo {
    pub fn display_code(&self) -> String {
        if let Some(ap) = &self.airport {
            if !ap.iata.is_empty() {
                return ap.iata.clone();
            }
            return ap.icao.clone();
        }
        self.raw_code.clone().unwrap_or_else(|| "???".to_string())
    }

    pub fn display_city(&self) -> String {
        if let Some(ap) = &self.airport {
            if !ap.city.is_empty() {
                return ap.city.clone();
            }
            return ap.name.clone();
        }
        String::new()
    }
}

#[derive(Debug, Clone, Default)]
pub struct AircraftInfo {
    pub registration: Option<String>,
    pub hex: Option<String>,
    pub icao_type: Option<String>,
    pub model: Option<String>,
    pub manufacturer: Option<String>,
    pub operator: Option<String>,
}

#[derive(Debug, Clone, Default)]
#[allow(dead_code)]
pub struct Telemetry {
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub alt_baro_ft: Option<i32>,
    pub alt_geom_ft: Option<i32>,
    pub nav_alt_mcp_ft: Option<i32>,
    pub ground_speed_kts: Option<f64>,
    pub true_airspeed_kts: Option<f64>,
    pub mach: Option<f64>,
    pub track_deg: Option<f64>,
    pub vertical_rate_fpm: Option<i32>,
    pub squawk: Option<String>,
    pub on_ground: bool,
    pub outside_temp_c: Option<f64>,
    pub dist_remaining_nm: Option<f64>,
    pub dist_flown_nm: Option<f64>,
    pub percent_complete: Option<f64>,
    pub time_remaining_str: Option<String>,
    pub eta_local_str: Option<String>,
    pub source: String,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct LegSummary {
    pub callsign: String,
    pub departure_icao: Option<String>,
    pub departure_iata: Option<String>,
    pub arrival_icao: Option<String>,
    pub arrival_iata: Option<String>,
    pub first_seen: DateTime<Utc>,
    pub last_seen: DateTime<Utc>,
    pub is_current: bool,
    pub is_inbound: bool,
}

#[derive(Debug, Clone)]
pub struct InboundState {
    pub callsign: String,
    pub origin: Option<AirportRef>,
    pub destination: Option<AirportRef>,
    pub telemetry: Option<Telemetry>,
    pub distance_to_dest_nm: Option<f64>,
    pub eta_minutes: Option<i64>,
    pub progress_pct: Option<f64>,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct InflightWifiState {
    pub provider_name: String,
    pub carrier_hint: String,
    pub endpoint: String,
    pub satcom_status: Option<String>,
    pub within_us: Option<bool>,
    pub local_aircraft_time: Option<String>,
    pub telemetry: Telemetry,
}

#[derive(Debug, Clone)]
pub struct FlightSnapshot {
    pub query: FlightQuery,
    pub phase: FlightPhase,
    pub status_text: String,
    pub airline_name: Option<String>,
    pub departure: EndpointInfo,
    pub arrival: EndpointInfo,
    pub aircraft: AircraftInfo,
    pub telemetry: Option<Telemetry>,
    pub inbound: Option<InboundState>,
    pub recent_legs: Vec<LegSummary>,
    pub inflight_wifi: Option<InflightWifiState>,
    pub active_sources: Vec<String>,
    pub source_statuses: Vec<SourceStatus>,
    pub faa_alerts: Vec<FaaAirportAlert>,
    pub faa_checked: bool,
    pub departure_metar: Option<AirportMetar>,
    pub arrival_metar: Option<AirportMetar>,
    pub warnings: Vec<String>,
    pub opensky_credits_remaining: Option<i32>,
    pub last_updated: DateTime<Utc>,
    /// Observed position trail (lon, lat)
    pub trail: Vec<(f64, f64)>,
    /// Altitude history in feet for sparkline
    pub altitude_history: Vec<u64>,
    pub is_demo: bool,
}

impl FlightSnapshot {
    pub fn empty(query: FlightQuery) -> Self {
        Self {
            airline_name: query.airline_name.clone(),
            query,
            phase: FlightPhase::Unknown,
            status_text: "Fetching live flight data...".to_string(),
            departure: EndpointInfo::default(),
            arrival: EndpointInfo::default(),
            aircraft: AircraftInfo::default(),
            telemetry: None,
            inbound: None,
            recent_legs: Vec::new(),
            inflight_wifi: None,
            active_sources: Vec::new(),
            source_statuses: Vec::new(),
            faa_alerts: Vec::new(),
            faa_checked: false,
            departure_metar: None,
            arrival_metar: None,
            warnings: Vec::new(),
            opensky_credits_remaining: None,
            last_updated: Utc::now(),
            trail: Vec::new(),
            altitude_history: Vec::new(),
            is_demo: false,
        }
    }
}
