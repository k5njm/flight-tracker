use crate::models::FlightQuery;
use chrono::NaiveDate;

pub struct AirlineEntry {
    pub iata: &'static str,
    pub icao: &'static str,
    pub name: &'static str,
}

/// Curated IATA <-> ICAO carrier mapping for US & major global airlines.
pub const AIRLINES: &[AirlineEntry] = &[
    // US Major & Low-Cost
    AirlineEntry { iata: "WN", icao: "SWA", name: "Southwest Airlines" },
    AirlineEntry { iata: "UA", icao: "UAL", name: "United Airlines" },
    AirlineEntry { iata: "AA", icao: "AAL", name: "American Airlines" },
    AirlineEntry { iata: "DL", icao: "DAL", name: "Delta Air Lines" },
    AirlineEntry { iata: "AS", icao: "ASA", name: "Alaska Airlines" },
    AirlineEntry { iata: "B6", icao: "JBU", name: "JetBlue Airways" },
    AirlineEntry { iata: "F9", icao: "FFT", name: "Frontier Airlines" },
    AirlineEntry { iata: "NK", icao: "NKS", name: "Spirit Airlines" },
    AirlineEntry { iata: "G4", icao: "AAY", name: "Allegiant Air" },
    AirlineEntry { iata: "SY", icao: "SCX", name: "Sun Country Airlines" },
    AirlineEntry { iata: "HA", icao: "HAL", name: "Hawaiian Airlines" },
    AirlineEntry { iata: "MX", icao: "MXY", name: "Breeze Airways" },
    AirlineEntry { iata: "XP", icao: "VXP", name: "Avelo Airlines" },
    // US Regionals
    AirlineEntry { iata: "OO", icao: "SKW", name: "SkyWest Airlines" },
    AirlineEntry { iata: "YX", icao: "RPA", name: "Republic Airways" },
    AirlineEntry { iata: "MQ", icao: "ENY", name: "Envoy Air" },
    AirlineEntry { iata: "9E", icao: "EDV", name: "Endeavor Air" },
    AirlineEntry { iata: "OH", icao: "JIA", name: "PSA Airlines" },
    AirlineEntry { iata: "QX", icao: "QXE", name: "Horizon Air" },
    AirlineEntry { iata: "YV", icao: "ASH", name: "Mesa Airlines" },
    // Cargo
    AirlineEntry { iata: "FX", icao: "FDX", name: "FedEx Express" },
    AirlineEntry { iata: "5X", icao: "UPS", name: "UPS Airlines" },
    // Canada & Mexico
    AirlineEntry { iata: "AC", icao: "ACA", name: "Air Canada" },
    AirlineEntry { iata: "WS", icao: "WJA", name: "WestJet" },
    AirlineEntry { iata: "PD", icao: "POE", name: "Porter Airlines" },
    AirlineEntry { iata: "AM", icao: "AMX", name: "Aeromexico" },
    AirlineEntry { iata: "Y4", icao: "VOI", name: "Volaris" },
    AirlineEntry { iata: "VB", icao: "VIV", name: "Viva Aerobus" },
    // Europe
    AirlineEntry { iata: "BA", icao: "BAW", name: "British Airways" },
    AirlineEntry { iata: "VS", icao: "VIR", name: "Virgin Atlantic" },
    AirlineEntry { iata: "LH", icao: "DLH", name: "Lufthansa" },
    AirlineEntry { iata: "AF", icao: "AFR", name: "Air France" },
    AirlineEntry { iata: "KL", icao: "KLM", name: "KLM Royal Dutch Airlines" },
    AirlineEntry { iata: "LX", icao: "SWR", name: "SWISS" },
    AirlineEntry { iata: "OS", icao: "AUA", name: "Austrian Airlines" },
    AirlineEntry { iata: "IB", icao: "IBE", name: "Iberia" },
    AirlineEntry { iata: "EI", icao: "EIN", name: "Aer Lingus" },
    AirlineEntry { iata: "SK", icao: "SAS", name: "Scandinavian Airlines" },
    AirlineEntry { iata: "AY", icao: "FIN", name: "Finnair" },
    AirlineEntry { iata: "AZ", icao: "ITY", name: "ITA Airways" },
    AirlineEntry { iata: "TP", icao: "TAP", name: "TAP Air Portugal" },
    AirlineEntry { iata: "LO", icao: "LOT", name: "LOT Polish Airlines" },
    AirlineEntry { iata: "FR", icao: "RYR", name: "Ryanair" },
    AirlineEntry { iata: "U2", icao: "EZY", name: "easyJet" },
    AirlineEntry { iata: "W6", icao: "WZZ", name: "Wizz Air" },
    AirlineEntry { iata: "TK", icao: "THY", name: "Turkish Airlines" },
    AirlineEntry { iata: "FI", icao: "ICE", name: "Icelandair" },
    // Middle East
    AirlineEntry { iata: "EK", icao: "UAE", name: "Emirates" },
    AirlineEntry { iata: "QR", icao: "QTR", name: "Qatar Airways" },
    AirlineEntry { iata: "EY", icao: "ETD", name: "Etihad Airways" },
    AirlineEntry { iata: "LY", icao: "ELY", name: "El Al" },
    // Asia-Pacific
    AirlineEntry { iata: "JL", icao: "JAL", name: "Japan Airlines" },
    AirlineEntry { iata: "NH", icao: "ANA", name: "All Nippon Airways" },
    AirlineEntry { iata: "SQ", icao: "SIA", name: "Singapore Airlines" },
    AirlineEntry { iata: "CX", icao: "CPA", name: "Cathay Pacific" },
    AirlineEntry { iata: "KE", icao: "KAL", name: "Korean Air" },
    AirlineEntry { iata: "OZ", icao: "AAR", name: "Asiana Airlines" },
    AirlineEntry { iata: "BR", icao: "EVA", name: "EVA Air" },
    AirlineEntry { iata: "CI", icao: "CAL", name: "China Airlines" },
    AirlineEntry { iata: "QF", icao: "QFA", name: "Qantas" },
    AirlineEntry { iata: "NZ", icao: "ANZ", name: "Air New Zealand" },
    AirlineEntry { iata: "AI", icao: "AIC", name: "Air India" },
    // Latin America
    AirlineEntry { iata: "LA", icao: "LAN", name: "LATAM Airlines" },
    AirlineEntry { iata: "AV", icao: "AVA", name: "Avianca" },
    AirlineEntry { iata: "CM", icao: "CMP", name: "Copa Airlines" },
];

pub fn lookup_by_iata(code: &str) -> Option<&'static AirlineEntry> {
    let upper = code.to_ascii_uppercase();
    AIRLINES.iter().find(|a| a.iata == upper)
}

pub fn lookup_by_icao(code: &str) -> Option<&'static AirlineEntry> {
    let upper = code.to_ascii_uppercase();
    AIRLINES.iter().find(|a| a.icao == upper)
}

/// Parse user input like "WN 490", "WN490", "SWA490", "B6 123", "9E4812" into a normalized `FlightQuery`.
pub fn parse_flight_query(
    input: &str,
    date: NaiveDate,
    registration_override: Option<String>,
) -> FlightQuery {
    let compact: String = input
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect();

    // Try matching known 3-letter ICAO prefix followed by digits (e.g. SWA490)
    if compact.len() >= 4 {
        let prefix3 = &compact[..3];
        let rest3 = &compact[3..];
        if rest3.chars().all(|c| c.is_ascii_digit()) {
            let trimmed_num = rest3.trim_start_matches('0');
            let num = if trimmed_num.is_empty() { "0" } else { trimmed_num };
            if let Some(entry) = lookup_by_icao(prefix3) {
                return FlightQuery {
                    raw_input: input.trim().to_string(),
                    iata_flight: Some(format!("{}{}", entry.iata, num)),
                    icao_callsign: Some(format!("{}{}", entry.icao, num)),
                    airline_name: Some(entry.name.to_string()),
                    date,
                    registration_override,
                    origin_override: None,
                    destination_override: None,
                    inbound_flight_override: None,
                };
            }
        }
    }

    // Try matching known 2-char IATA prefix followed by digits (e.g. WN490, B6123, 9E4812)
    if compact.len() >= 3 {
        let prefix2 = &compact[..2];
        let rest2 = &compact[2..];
        if rest2.chars().all(|c| c.is_ascii_digit()) {
            let trimmed_num = rest2.trim_start_matches('0');
            let num = if trimmed_num.is_empty() { "0" } else { trimmed_num };
            if let Some(entry) = lookup_by_iata(prefix2) {
                return FlightQuery {
                    raw_input: input.trim().to_string(),
                    iata_flight: Some(format!("{}{}", entry.iata, num)),
                    icao_callsign: Some(format!("{}{}", entry.icao, num)),
                    airline_name: Some(entry.name.to_string()),
                    date,
                    registration_override,
                    origin_override: None,
                    destination_override: None,
                    inbound_flight_override: None,
                };
            }
            // Unknown 2-letter IATA airline code
            return FlightQuery {
                raw_input: input.trim().to_string(),
                iata_flight: Some(format!("{}{}", prefix2, num)),
                icao_callsign: None,
                airline_name: None,
                date,
                registration_override,
                origin_override: None,
                destination_override: None,
                inbound_flight_override: None,
            };
        }
    }

    // Fallback: treat as raw callsign (e.g. N-number or unknown 3-letter ICAO)
    FlightQuery {
        raw_input: input.trim().to_string(),
        iata_flight: None,
        icao_callsign: if compact.is_empty() { None } else { Some(compact) },
        airline_name: None,
        date,
        registration_override,
        origin_override: None,
        destination_override: None,
        inbound_flight_override: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_southwest_variants() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 4).unwrap();
        let q1 = parse_flight_query("WN 490", d, None);
        assert_eq!(q1.iata_flight.as_deref(), Some("WN490"));
        assert_eq!(q1.icao_callsign.as_deref(), Some("SWA490"));
        assert_eq!(q1.airline_name.as_deref(), Some("Southwest Airlines"));

        let q2 = parse_flight_query("swa0490", d, None);
        assert_eq!(q2.iata_flight.as_deref(), Some("WN490"));
        assert_eq!(q2.icao_callsign.as_deref(), Some("SWA490"));
    }

    #[test]
    fn parses_alphanumeric_iata_prefixes() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 4).unwrap();
        let q = parse_flight_query("B6 415", d, None);
        assert_eq!(q.iata_flight.as_deref(), Some("B6415"));
        assert_eq!(q.icao_callsign.as_deref(), Some("JBU415"));
    }
}
