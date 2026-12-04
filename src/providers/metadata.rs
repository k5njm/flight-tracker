use crate::airports;
use crate::models::{AircraftInfo, AirportRef};
use reqwest::Client;
use serde::Deserialize;

#[derive(Debug, Clone)]
pub struct RouteLookup {
    pub airline_name: Option<String>,
    pub origin: Option<AirportRef>,
    pub destination: Option<AirportRef>,
}

#[derive(Debug, Deserialize)]
struct HexDbAircraft {
    #[serde(rename = "ModeS")]
    mode_s: Option<String>,
    #[serde(rename = "Registration")]
    registration: Option<String>,
    #[serde(rename = "Manufacturer")]
    manufacturer: Option<String>,
    #[serde(rename = "ICAOTypeCode")]
    icao_type_code: Option<String>,
    #[serde(rename = "Type")]
    aircraft_type: Option<String>,
    #[serde(rename = "RegisteredOwners")]
    registered_owners: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AdsbDbWrapper {
    response: Option<AdsbDbResponse>,
}

#[derive(Debug, Deserialize)]
struct AdsbDbResponse {
    flightroute: Option<AdsbDbRoute>,
}

#[derive(Debug, Deserialize)]
struct AdsbDbRoute {
    airline: Option<AdsbDbAirline>,
    origin: Option<AdsbDbAirport>,
    destination: Option<AdsbDbAirport>,
}

#[derive(Debug, Deserialize)]
struct AdsbDbAirline {
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AdsbDbAirport {
    icao_code: Option<String>,
    iata_code: Option<String>,
    name: Option<String>,
    municipality: Option<String>,
    country_iso_name: Option<String>,
    latitude: Option<f64>,
    longitude: Option<f64>,
    elevation: Option<i32>,
}

impl AdsbDbAirport {
    fn into_airport_ref(self) -> Option<AirportRef> {
        let ap_db = airports::db();
        if let Some(icao) = self.icao_code.as_deref() {
            if let Some(found) = ap_db.lookup(icao) {
                return Some(found);
            }
        }
        if let Some(iata) = self.iata_code.as_deref() {
            if let Some(found) = ap_db.lookup(iata) {
                return Some(found);
            }
        }
        Some(AirportRef {
            icao: self.icao_code.unwrap_or_default(),
            iata: self.iata_code.unwrap_or_default(),
            name: self.name.unwrap_or_default(),
            city: self.municipality.unwrap_or_default(),
            country: self.country_iso_name.unwrap_or_default(),
            lat: self.latitude?,
            lon: self.longitude?,
            elevation_ft: self.elevation.unwrap_or(0),
            tz: String::new(),
        })
    }
}

pub struct MetadataClient {
    http: Client,
}

impl MetadataClient {
    pub fn new(http: Client) -> Self {
        Self { http }
    }

    pub async fn aircraft_by_hex(&self, hex: &str) -> Option<AircraftInfo> {
        let hex = hex.trim().to_ascii_lowercase();
        if hex.is_empty() {
            return None;
        }
        let url = format!("https://hexdb.io/api/v1/aircraft/{hex}");
        let resp = self.http.get(url).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let raw: HexDbAircraft = resp.json().await.ok()?;
        Some(AircraftInfo {
            registration: raw.registration.filter(|s| !s.is_empty()),
            hex: raw.mode_s.map(|s| s.to_ascii_lowercase()),
            icao_type: raw.icao_type_code.filter(|s| !s.is_empty()),
            model: raw.aircraft_type.filter(|s| !s.is_empty()),
            manufacturer: raw.manufacturer.filter(|s| !s.is_empty()),
            operator: raw.registered_owners.filter(|s| !s.is_empty()),
        })
    }

    pub async fn route_by_callsign(&self, callsign: &str) -> Option<RouteLookup> {
        let cs = callsign.trim().to_ascii_uppercase();
        if cs.is_empty() {
            return None;
        }
        let url = format!("https://api.adsbdb.com/v0/callsign/{cs}");
        let resp = self.http.get(url).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let parsed: AdsbDbWrapper = resp.json().await.ok()?;
        let route = parsed.response?.flightroute?;
        Some(RouteLookup {
            airline_name: route.airline.and_then(|a| a.name),
            origin: route.origin.and_then(|o| o.into_airport_ref()),
            destination: route.destination.and_then(|d| d.into_airport_ref()),
        })
    }
}
