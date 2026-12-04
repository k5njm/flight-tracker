use reqwest::Client;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

const FAA_NAS_URL: &str = "https://nasstatus.faa.gov/api/airport-status-information";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FaaAlertSeverity {
    GroundStop,
    Delay,
    Closure,
}

#[derive(Debug, Clone)]
pub struct FaaAirportAlert {
    pub airport_iata: String,
    pub severity: FaaAlertSeverity,
    pub summary: String,
}

#[derive(Debug, Clone)]
struct CachedFaa {
    fetched_at: Instant,
    alerts: HashMap<String, Vec<FaaAirportAlert>>,
}

pub struct FaaClient {
    http: Client,
    cache: Arc<Mutex<Option<CachedFaa>>>,
}

impl FaaClient {
    pub fn new(http: Client) -> Self {
        Self {
            http,
            cache: Arc::new(Mutex::new(None)),
        }
    }

    /// Fetch live FAA NAS delay/ground-stop/closure alerts for the given IATA airport codes.
    /// Cached in memory for 2 minutes; completely free and unauthenticated.
    pub async fn alerts_for(&self, iata_codes: &[String]) -> Option<Vec<FaaAirportAlert>> {
        let codes: Vec<String> = iata_codes
            .iter()
            .map(|c| c.trim().to_ascii_uppercase())
            .filter(|c| c.len() == 3)
            .collect();
        if codes.is_empty() {
            return Some(Vec::new());
        }

        {
            let guard = self.cache.lock().await;
            if let Some(c) = guard.as_ref() {
                if c.fetched_at.elapsed() < Duration::from_secs(120) {
                    return Some(collect_matching(&c.alerts, &codes));
                }
            }
        }

        let resp = self
            .http
            .get(FAA_NAS_URL)
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let xml = resp.text().await.ok()?;
        let parsed = parse_faa_nas_xml(&xml);

        let result = collect_matching(&parsed, &codes);
        let mut guard = self.cache.lock().await;
        *guard = Some(CachedFaa {
            fetched_at: Instant::now(),
            alerts: parsed,
        });
        Some(result)
    }
}

fn collect_matching(
    map: &HashMap<String, Vec<FaaAirportAlert>>,
    codes: &[String],
) -> Vec<FaaAirportAlert> {
    let mut out = Vec::new();
    for code in codes {
        if let Some(list) = map.get(code) {
            out.extend(list.iter().cloned());
        }
    }
    out
}

/// Lightweight, zero-dependency parser for the FAA NAS XML feed.
pub fn parse_faa_nas_xml(xml: &str) -> HashMap<String, Vec<FaaAirportAlert>> {
    let mut map: HashMap<String, Vec<FaaAirportAlert>> = HashMap::new();

    // 1. Ground Stops: <Program><ARPT>...</ARPT><Reason>...</Reason><End_Time>...</End_Time></Program>
    for block in extract_blocks(xml, "Program") {
        if let Some(arpt) = extract_tag(block, "ARPT") {
            let reason = extract_tag(block, "Reason").unwrap_or("Ground Stop");
            let end = extract_tag(block, "End_Time")
                .map(|e| format!(" until {e}"))
                .unwrap_or_default();
            map.entry(arpt.to_ascii_uppercase())
                .or_default()
                .push(FaaAirportAlert {
                    airport_iata: arpt.to_ascii_uppercase(),
                    severity: FaaAlertSeverity::GroundStop,
                    summary: format!("GROUND STOP ({reason}){end}"),
                });
        }
    }

    // 2. Ground Delay Programs: <Ground_Delay><ARPT>...</ARPT><Reason>...</Reason><Avg>...</Avg><Max>...</Max></Ground_Delay>
    for block in extract_blocks(xml, "Ground_Delay") {
        if let Some(arpt) = extract_tag(block, "ARPT") {
            let reason = extract_tag(block, "Reason").unwrap_or("GDP");
            let avg = extract_tag(block, "Avg").unwrap_or("delay");
            let max = extract_tag(block, "Max")
                .map(|m| format!(" / max {m}"))
                .unwrap_or_default();
            map.entry(arpt.to_ascii_uppercase())
                .or_default()
                .push(FaaAirportAlert {
                    airport_iata: arpt.to_ascii_uppercase(),
                    severity: FaaAlertSeverity::Delay,
                    summary: format!("GDP avg {avg}{max} ({reason})"),
                });
        }
    }

    // 3. General Arrival/Departure Delays: <Delay><ARPT>...</ARPT><Reason>...</Reason>...<Min>...</Min><Max>...</Max>...</Delay>
    for block in extract_blocks(xml, "Delay") {
        if let Some(arpt) = extract_tag(block, "ARPT") {
            let reason = extract_tag(block, "Reason").unwrap_or("Delay");
            let min = extract_tag(block, "Min").unwrap_or("");
            let max = extract_tag(block, "Max").unwrap_or("");
            let kind = if block.contains("Type=\"Departure\"") {
                "Dep"
            } else if block.contains("Type=\"Arrival\"") {
                "Arr"
            } else {
                "Delay"
            };
            let range = match (min.is_empty(), max.is_empty()) {
                (false, false) => format!("{min}–{max}"),
                (false, true) => min.to_string(),
                (true, false) => max.to_string(),
                (true, true) => "active".to_string(),
            };
            map.entry(arpt.to_ascii_uppercase())
                .or_default()
                .push(FaaAirportAlert {
                    airport_iata: arpt.to_ascii_uppercase(),
                    severity: FaaAlertSeverity::Delay,
                    summary: format!("{kind} +{range} ({reason})"),
                });
        }
    }

    // 4. Airport Closures (skip routine GA/VTOL-only NOTAMs that don't affect commercial flights)
    for block in extract_blocks(xml, "Airport") {
        if let Some(arpt) = extract_tag(block, "ARPT") {
            let reason = extract_tag(block, "Reason").unwrap_or("Closed");
            let upper_r = reason.to_ascii_uppercase();
            if upper_r.contains("TRANSIENT GA")
                || upper_r.contains("V-22")
                || upper_r.contains("F-35")
            {
                continue;
            }
            map.entry(arpt.to_ascii_uppercase())
                .or_default()
                .push(FaaAirportAlert {
                    airport_iata: arpt.to_ascii_uppercase(),
                    severity: FaaAlertSeverity::Closure,
                    summary: format!("Closure NOTAM ({reason})"),
                });
        }
    }

    map
}

fn extract_blocks<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find(&open) {
        let after = &rest[start + open.len()..];
        if let Some(end) = after.find(&close) {
            out.push(&after[..end]);
            rest = &after[end + close.len()..];
        } else {
            break;
        }
    }
    out
}

fn extract_tag<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)?;
    let val = xml[start..start + end].trim();
    if val.is_empty() { None } else { Some(val) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_faa_nas_xml() {
        let xml = r#"<AIRPORT_STATUS_INFORMATION>
            <Delay_type><Name>General Arrival/Departure Delay Info</Name>
                <Arrival_Departure_Delay_List>
                    <Delay><ARPT>ATL</ARPT><Reason>WX:Thunderstorms</Reason><Arrival_Departure Type="Departure"><Min>46 minutes</Min><Max>1 hour</Max><Trend>Increasing</Trend></Arrival_Departure></Delay>
                </Arrival_Departure_Delay_List>
            </Delay_type>
            <Delay_type><Name>Airport Closures</Name>
                <Airport_Closure_List>
                    <Airport><ARPT>LAS</ARPT><Reason>!LAS 10/160 LAS AD AP CLSD TO NON SKED TRANSIENT GA ACFT</Reason></Airport>
                </Airport_Closure_List>
            </Delay_type>
        </AIRPORT_STATUS_INFORMATION>"#;
        let parsed = parse_faa_nas_xml(xml);
        assert_eq!(parsed.get("ATL").map(Vec::len), Some(1));
        assert!(parsed.get("LAS").is_none(), "routine GA NOTAM should be ignored");
    }
}
