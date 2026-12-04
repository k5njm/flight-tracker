use crate::config::AppConfig;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SourceKind {
    Internet,
    AirplaneWifi,
    HomeAdsb,
    LocalAdsb,
}

impl SourceKind {
    pub const ALL: [SourceKind; 4] = [
        SourceKind::Internet,
        SourceKind::AirplaneWifi,
        SourceKind::HomeAdsb,
        SourceKind::LocalAdsb,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SourceKind::Internet => "Internet / Public APIs",
            SourceKind::AirplaneWifi => "Airplane Wi-Fi (In-Flight)",
            SourceKind::HomeAdsb => "Home ADS-B (Tailscale)",
            SourceKind::LocalAdsb => "Local Device ADS-B (SDR)",
        }
    }

    pub fn short_tag(self) -> &'static str {
        match self {
            SourceKind::Internet => "NET",
            SourceKind::AirplaneWifi => "WIFI",
            SourceKind::HomeAdsb => "HOME",
            SourceKind::LocalAdsb => "LOCAL",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceHealth {
    Unknown,
    Available,
    /// e.g. RTL-SDR USB dongle plugged in, but no local readsb/dump1090/jet1090 HTTP server running yet
    HardwareOnly,
    Unavailable,
    Disabled,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct SourceStatus {
    pub kind: SourceKind,
    pub enabled: bool,
    pub health: SourceHealth,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct SourceSelection {
    pub internet: bool,
    pub airplane_wifi: bool,
    pub home_adsb: bool,
    pub local_adsb: bool,
    pub auto_mode: bool,
}

impl Default for SourceSelection {
    fn default() -> Self {
        Self {
            internet: true,
            airplane_wifi: true,
            home_adsb: true,
            local_adsb: true,
            auto_mode: true,
        }
    }
}

impl SourceSelection {
    pub fn from_cli(mode: &str) -> Self {
        match mode.trim().to_ascii_lowercase().as_str() {
            "internet" | "net" | "public" => Self {
                internet: true,
                airplane_wifi: false,
                home_adsb: false,
                local_adsb: false,
                auto_mode: false,
            },
            "wifi" | "inflight" | "plane" => Self {
                internet: false,
                airplane_wifi: true,
                home_adsb: false,
                local_adsb: false,
                auto_mode: false,
            },
            "home" | "tailscale" | "nucbox" => Self {
                internet: false,
                airplane_wifi: false,
                home_adsb: true,
                local_adsb: false,
                auto_mode: false,
            },
            "local" | "sdr" | "device" => Self {
                internet: false,
                airplane_wifi: false,
                home_adsb: false,
                local_adsb: true,
                auto_mode: false,
            },
            _ => Self::default(),
        }
    }

    pub fn is_enabled(&self, kind: SourceKind) -> bool {
        match kind {
            SourceKind::Internet => self.internet,
            SourceKind::AirplaneWifi => self.airplane_wifi,
            SourceKind::HomeAdsb => self.home_adsb,
            SourceKind::LocalAdsb => self.local_adsb,
        }
    }

    pub fn toggle(&mut self, kind: SourceKind) {
        self.auto_mode = false;
        match kind {
            SourceKind::Internet => self.internet = !self.internet,
            SourceKind::AirplaneWifi => self.airplane_wifi = !self.airplane_wifi,
            SourceKind::HomeAdsb => self.home_adsb = !self.home_adsb,
            SourceKind::LocalAdsb => self.local_adsb = !self.local_adsb,
        }
    }

    pub fn reset_auto(&mut self) {
        *self = Self::default();
    }
}

/// Pure-Rust sysfs USB check for an attached RTL-SDR (Realtek 0bda:2838 / 0bda:2832).
/// Works instantly with zero subprocesses on Linux.
pub fn detect_rtlsdr_usb() -> Option<String> {
    let usb_dir = Path::new("/sys/bus/usb/devices");
    let entries = fs::read_dir(usb_dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let vid = fs::read_to_string(path.join("idVendor"))
            .ok()
            .map(|s| s.trim().to_ascii_lowercase());
        let pid = fs::read_to_string(path.join("idProduct"))
            .ok()
            .map(|s| s.trim().to_ascii_lowercase());
        if vid.as_deref() == Some("0bda")
            && matches!(pid.as_deref(), Some("2838") | Some("2832"))
        {
            let prod = fs::read_to_string(path.join("product"))
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "RTL-SDR USB Dongle".to_string());
            let serial = fs::read_to_string(path.join("serial"))
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            return Some(match serial {
                Some(sn) => format!("{prod} (S/N {sn})"),
                None => prod,
            });
        }
    }
    None
}

/// Candidate local device aircraft.json files and HTTP endpoints.
pub fn local_adsb_candidates(cfg: &AppConfig) -> (Vec<String>, Vec<String>) {
    let mut files = vec![
        "/run/readsb/aircraft.json".to_string(),
        "/run/dump1090-fa/aircraft.json".to_string(),
        "/run/dump1090-mutability/aircraft.json".to_string(),
        "/tmp/adsb/aircraft.json".to_string(),
    ];
    let mut urls = Vec::new();
    if let Some(custom) = &cfg.local_adsb_url {
        if custom.starts_with('/') {
            files.insert(0, custom.clone());
        } else {
            urls.push(custom.clone());
        }
    }
    for default_url in [
        "http://127.0.0.1:8080/data/aircraft.json",
        "http://127.0.0.1:8080/aircraft.json",
        "http://127.0.0.1:8081/data/aircraft.json",
        "http://127.0.0.1:8080/",
    ] {
        if !urls.iter().any(|u| u == default_url) {
            urls.push(default_url.to_string());
        }
    }
    (files, urls)
}

pub fn home_adsb_url(cfg: &AppConfig) -> String {
    cfg.home_adsb_url
        .clone()
        .unwrap_or_else(|| "http://nucbox:8080/data/aircraft.json".to_string())
}
