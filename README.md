# ✈ flight-tracker

A native Rust glass-cockpit TUI flight tracker built with [Ratatui](https://ratatui.rs/). Enter a flight number + date (defaults to today) to track your flight pre-flight (including live inbound aircraft tracking), in flight over public ADS-B, from your home/local RTL-SDR receiver, or offline over onboard airplane Wi-Fi.

## 4-Tier Intelligent Data Sources

`flight-tracker` automatically probes and merges whichever sources are available (all, any subset, or none), or lets you toggle individual tiers interactively via `[S]` or `--source`:

1. **Local Device ADS-B (SDR):** Auto-detects local `readsb` / `dump1090` / `jet1090` feeds (`/run/readsb/aircraft.json`, `127.0.0.1:8080`) and inspects Linux USB sysfs (`/sys/bus/usb/devices`) to detect an attached RTL-SDR dongle (`0bda:2838` / `0bda:2832`).
2. **Home ADS-B (Tailscale):** Fast-probes your home receiver (defaults to `http://nucbox:8080/data/aircraft.json`, configurable via `HOME_ADSB_URL`).
3. **Airplane Wi-Fi (In-Flight, Zero Paid Internet):**
   * **Southwest Airlines:** `http://getconnected.southwestwifi.com/current.json`
   * **Panasonic Avionics IFE** (United, Lufthansa, ANA, etc.): `services.inflightpanasonic.aero/.../flightdata`
   * **American Airlines (Viasat):** stubbed & ready to extend
4. **Internet / Public APIs:** `adsb.lol`, `airplanes.live`, OpenSky Network (auto-refreshing OAuth2 leg history), `hexdb.io`, `adsbdb.com`, and optional AeroDataBox schedules/gates/tail numbers.

## Usage

```bash
# Launch interactively (opens Search modal)
flight-tracker

# Track your flight today with live inbound aircraft tracking
flight-tracker WN53 --from LAS --to DAL --inbound WN457

# Or track directly by tail registration
flight-tracker WN53 --from LAS --to DAL --reg N8922Q

# Force a specific data source tier (auto | internet | wifi | home | local)
flight-tracker WN53 --source wifi
flight-tracker WN53 --source local

# Preview animated Demo mode (Southwest Onboard Wi-Fi + Pre-Flight Inbound)
flight-tracker --demo

# Non-interactive one-shot status check
flight-tracker WN53 --from LAS --to DAL --inbound WN457 --once
```

### Keybindings

| Key | Action |
| --- | --- |
| `/` or `s` | Search flight #, date, origin/dest, or inbound/tail # |
| `S` | Open 4-tier Data Sources manager (`1-4` toggle, `a` Auto, `p` Probe) |
| `i` | Toggle map & telemetry focus between flight and inbound aircraft |
| `w` | Probe onboard airplane Wi-Fi endpoints immediately |
| `d` | Cycle live Demo modes (Southwest Wi-Fi → Pre-Flight Inbound → Exit) |
| `h` | Open recent flight history |
| `r` | Force immediate live refresh |
| `?` | Help & configuration status |
| `q` | Quit |

## Configuration (`~/.config/flight-tracker/`)

* **OpenSky Network (auto-refreshing OAuth2):** `~/.config/flight-tracker/opensky-credentials.json` (or `OPENSKY_CLIENT_ID` / `OPENSKY_CLIENT_SECRET`).
* **Optional `~/.config/flight-tracker/config.toml`:**
  ```toml
  home_adsb_url = "http://nucbox:8080/data/aircraft.json"
  local_adsb_url = "http://127.0.0.1:8080/data/aircraft.json"
  aerodatabox_api_key = "your_key" # optional for pre-flight gates/terminals/tail
  aerodatabox_host = "rapidapi"    # or "apimarket"
  refresh_secs = 15
  ```

## Build & Install

```bash
cargo build --release
cp target/release/flight-tracker ~/.local/bin/flight-tracker
```

## Data Attribution

* Live ADS-B telemetry: [adsb.lol](https://adsb.lol/) / [airplanes.live](https://airplanes.live/)
* Aircraft leg history: [OpenSky Network](https://opensky-network.org/)
* Airport delay & NAS status: [FAA NAS Status](https://nasstatus.faa.gov/)
* Optional flight schedules, terminals & gates: [AeroDataBox](https://aerodatabox.com/)

