use crate::airports;
use crate::models::LegSummary;
use chrono::{DateTime, Utc};
use reqwest::Client;
use serde::Deserialize;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

const TOKEN_URL: &str =
    "https://auth.opensky-network.org/auth/realms/opensky-network/protocol/openid-connect/token";

#[derive(Debug, Clone)]
struct CachedToken {
    access_token: String,
    expires_at: Instant,
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default = "default_expires_in")]
    expires_in: u64,
}

fn default_expires_in() -> u64 {
    1800
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OpenSkyFlight {
    #[allow(dead_code)]
    icao24: Option<String>,
    first_seen: Option<i64>,
    last_seen: Option<i64>,
    est_departure_airport: Option<String>,
    est_arrival_airport: Option<String>,
    callsign: Option<String>,
}

pub struct OpenSkyClient {
    http: Client,
    client_id: Option<String>,
    client_secret: Option<String>,
    token: Arc<Mutex<Option<CachedToken>>>,
}

impl OpenSkyClient {
    pub fn new(http: Client, client_id: Option<String>, client_secret: Option<String>) -> Self {
        Self {
            http,
            client_id,
            client_secret,
            token: Arc::new(Mutex::new(None)),
        }
    }

    #[allow(dead_code)]
    pub fn is_configured(&self) -> bool {
        self.client_id.is_some() && self.client_secret.is_some()
    }

    async fn get_bearer_token(&self) -> Option<String> {
        let client_id = self.client_id.as_deref()?;
        let client_secret = self.client_secret.as_deref()?;

        {
            let guard = self.token.lock().await;
            if let Some(cached) = guard.as_ref() {
                if Instant::now() < cached.expires_at {
                    return Some(cached.access_token.clone());
                }
            }
        }

        let resp = self
            .http
            .post(TOKEN_URL)
            .form(&[
                ("grant_type", "client_credentials"),
                ("client_id", client_id),
                ("client_secret", client_secret),
            ])
            .send()
            .await
            .ok()?;

        if !resp.status().is_success() {
            return None;
        }

        let parsed: TokenResponse = resp.json().await.ok()?;
        let ttl = parsed.expires_in.saturating_sub(120).max(60);
        let cached = CachedToken {
            access_token: parsed.access_token.clone(),
            expires_at: Instant::now() + Duration::from_secs(ttl),
        };
        let mut guard = self.token.lock().await;
        *guard = Some(cached);
        Some(parsed.access_token)
    }

    /// Fetch recent flight legs (past 36h) for an aircraft Mode-S hex.
    /// Returns `(legs_newest_first, x_rate_limit_remaining)`.
    pub async fn aircraft_legs(
        &self,
        icao24: &str,
        target_callsign: Option<&str>,
    ) -> (Vec<LegSummary>, Option<i32>) {
        let hex = icao24.trim().to_ascii_lowercase();
        if hex.is_empty() {
            return (Vec::new(), None);
        }

        let now = Utc::now().timestamp();
        let begin = now - (36 * 3600);
        let url = format!(
            "https://opensky-network.org/api/flights/aircraft?icao24={hex}&begin={begin}&end={now}"
        );

        let mut req = self.http.get(&url);
        if let Some(tok) = self.get_bearer_token().await {
            req = req.bearer_auth(tok);
        }

        let Ok(resp) = req.send().await else {
            return (Vec::new(), None);
        };

        let remaining = resp
            .headers()
            .get("x-rate-limit-remaining")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<i32>().ok());

        if !resp.status().is_success() {
            return (Vec::new(), remaining);
        }

        let Ok(raw_flights) = resp.json::<Vec<OpenSkyFlight>>().await else {
            return (Vec::new(), remaining);
        };

        let ap_db = airports::db();
        let mut legs: Vec<LegSummary> = raw_flights
            .into_iter()
            .filter_map(|f| {
                let first = DateTime::from_timestamp(f.first_seen?, 0)?;
                let last = DateTime::from_timestamp(f.last_seen?, 0)?;
                let cs = f
                    .callsign
                    .map(|s| s.trim().to_ascii_uppercase())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| hex.to_ascii_uppercase());

                let dep_icao = f
                    .est_departure_airport
                    .map(|s| s.trim().to_ascii_uppercase())
                    .filter(|s| !s.is_empty());
                let arr_icao = f
                    .est_arrival_airport
                    .map(|s| s.trim().to_ascii_uppercase())
                    .filter(|s| !s.is_empty());

                let dep_iata = dep_icao
                    .as_deref()
                    .and_then(|c| ap_db.lookup(c))
                    .map(|a| a.iata);
                let arr_iata = arr_icao
                    .as_deref()
                    .and_then(|c| ap_db.lookup(c))
                    .map(|a| a.iata);

                Some(LegSummary {
                    callsign: cs,
                    departure_icao: dep_icao,
                    departure_iata: dep_iata,
                    arrival_icao: arr_icao,
                    arrival_iata: arr_iata,
                    first_seen: first,
                    last_seen: last,
                    is_current: false,
                    is_inbound: false,
                })
            })
            .collect();

        // Sort newest first
        legs.sort_by(|a, b| b.first_seen.cmp(&a.first_seen));

        if let Some(target) = target_callsign {
            let target_u = target.trim().to_ascii_uppercase();
            if let Some(idx) = legs.iter().position(|l| l.callsign == target_u) {
                legs[idx].is_current = true;
                if idx + 1 < legs.len() {
                    legs[idx + 1].is_inbound = true;
                }
            } else if let Some(first) = legs.first_mut() {
                // Target flight hasn't departed yet; most recent observed leg IS the inbound aircraft!
                first.is_inbound = true;
            }
        } else if let Some(first) = legs.first_mut() {
            first.is_current = true;
            if legs.len() > 1 {
                legs[1].is_inbound = true;
            }
        }

        (legs, remaining)
    }
}
