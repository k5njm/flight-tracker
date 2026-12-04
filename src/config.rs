use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppConfig {
    pub opensky_client_id: Option<String>,
    pub opensky_client_secret: Option<String>,
    /// Optional AeroDataBox API key (RapidAPI or API.Market) for pre-flight gates/terminals/tail
    pub aerodatabox_api_key: Option<String>,
    /// "rapidapi" (default) or "apimarket"
    pub aerodatabox_host: Option<String>,
    /// Home ADS-B receiver via Tailscale (default: "http://nucbox:8080/data/aircraft.json")
    pub home_adsb_url: Option<String>,
    /// Local device ADS-B HTTP URL or file path (e.g. "http://127.0.0.1:8080/data/aircraft.json")
    pub local_adsb_url: Option<String>,
    /// Refresh interval in seconds (default 15)
    pub refresh_secs: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct OpenSkyCredsFile {
    #[serde(alias = "clientId", alias = "client_id")]
    client_id: Option<String>,
    #[serde(alias = "clientSecret", alias = "client_secret")]
    client_secret: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub query: String,
    pub date: String,
    pub registration: Option<String>,
    #[serde(default)]
    pub origin: Option<String>,
    #[serde(default)]
    pub destination: Option<String>,
    #[serde(default)]
    pub inbound: Option<String>,
    pub label: String,
}

impl AppConfig {
    pub fn config_dir() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("flight-tracker")
    }

    pub fn load() -> Self {
        let dir = Self::config_dir();
        let mut cfg = fs::read_to_string(dir.join("config.toml"))
            .ok()
            .and_then(|s| toml::from_str::<AppConfig>(&s).ok())
            .unwrap_or_default();

        let cred_paths = [
            dir.join("opensky-credentials.json"),
            dir.join("credentials.json"),
            PathBuf::from("credentials.json"),
        ];
        for path in cred_paths {
            if cfg.opensky_client_id.is_some() && cfg.opensky_client_secret.is_some() {
                break;
            }
            if let Ok(raw) = fs::read_to_string(&path) {
                if let Ok(parsed) = serde_json::from_str::<OpenSkyCredsFile>(&raw) {
                    if cfg.opensky_client_id.is_none() {
                        cfg.opensky_client_id = parsed.client_id;
                    }
                    if cfg.opensky_client_secret.is_none() {
                        cfg.opensky_client_secret = parsed.client_secret;
                    }
                }
            }
        }

        if let Ok(v) = std::env::var("OPENSKY_CLIENT_ID") {
            if !v.is_empty() {
                cfg.opensky_client_id = Some(v);
            }
        }
        if let Ok(v) = std::env::var("OPENSKY_CLIENT_SECRET") {
            if !v.is_empty() {
                cfg.opensky_client_secret = Some(v);
            }
        }
        if let Ok(v) = std::env::var("AERODATABOX_API_KEY") {
            if !v.is_empty() {
                cfg.aerodatabox_api_key = Some(v);
            }
        }
        if let Ok(v) = std::env::var("AERODATABOX_HOST") {
            if !v.is_empty() {
                cfg.aerodatabox_host = Some(v);
            }
        }
        if let Ok(v) = std::env::var("HOME_ADSB_URL") {
            if !v.is_empty() {
                cfg.home_adsb_url = Some(v);
            }
        }
        if let Ok(v) = std::env::var("LOCAL_ADSB_URL").or_else(|_| std::env::var("ADSB_LOCAL_URL")) {
            if !v.is_empty() {
                cfg.local_adsb_url = Some(v);
            }
        }

        cfg
    }

    pub fn refresh_secs(&self) -> u64 {
        self.refresh_secs.unwrap_or(15).clamp(5, 300)
    }

    pub fn load_history() -> Vec<HistoryEntry> {
        let path = Self::config_dir().join("history.json");
        fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save_history(entries: &[HistoryEntry]) {
        let dir = Self::config_dir();
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("history.json");
        if let Ok(json) = serde_json::to_string_pretty(entries) {
            let _ = fs::write(path, json);
        }
    }
}
