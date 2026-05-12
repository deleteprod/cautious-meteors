use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeatherData {
    pub icao: String,
    pub metar: Option<String>,
    pub taf: Option<String>,
    pub parsed: Option<ParsedWeather>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedWeather {
    pub wind_dir: Option<u32>,
    pub wind_speed: Option<u32>,
    pub wind_gust: Option<u32>,
    pub visibility: Option<u32>,
    pub ceiling: Option<u32>,
    pub conditions: Vec<String>,
    pub temperature: Option<f64>,
    pub dewpoint: Option<f64>,
    pub qnh: Option<u32>,
    pub flight_category: FlightCategory,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum FlightCategory {
    VFR,
    MVFR,
    IFR,
    LIFR,
    Unknown,
}

impl std::fmt::Display for FlightCategory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FlightCategory::VFR => write!(f, "VFR"),
            FlightCategory::MVFR => write!(f, "MVFR"),
            FlightCategory::IFR => write!(f, "IFR"),
            FlightCategory::LIFR => write!(f, "LIFR"),
            FlightCategory::Unknown => write!(f, "UNKNOWN"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SigmetData {
    pub id: String,
    pub hazard: String,
    pub area: String,
    pub valid_from: String,
    pub valid_to: String,
    pub raw: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteWeather {
    pub departure: WeatherData,
    pub destination: WeatherData,
    pub alternates: Vec<WeatherData>,
    pub sigmets: Vec<SigmetData>,
    pub wind_component: f64,
    pub temperature_deviation: f64,
}

pub(crate) fn http_get_text(url: &str) -> Option<String> {
    let resp = minreq::get(url)
        .with_header("User-Agent", "FlightPlanner/0.1")
        .with_timeout(10)
        .send()
        .ok()?;
    if resp.status_code == 200 {
        let text = resp.as_str().ok()?.trim().to_string();
        if text.is_empty() { None } else { Some(text) }
    } else {
        None
    }
}

pub(crate) fn http_get_json(url: &str) -> Option<serde_json::Value> {
    let resp = minreq::get(url)
        .with_header("User-Agent", "FlightPlanner/0.1")
        .with_timeout(10)
        .send()
        .ok()?;
    if resp.status_code == 200 {
        serde_json::from_str(resp.as_str().unwrap_or("")).ok()
    } else {
        None
    }
}



pub async fn fetch_metar_taf(icao: &str) -> Result<WeatherData> {
    let icao_owned = icao.to_uppercase();
    let metar_url = format!(
        "https://aviationweather.gov/api/data/metar?ids={}&format=raw&hours=2",
        icao_owned
    );
    let taf_url = format!(
        "https://aviationweather.gov/api/data/taf?ids={}&format=raw",
        icao_owned
    );
    let icao_clone = icao_owned.clone();
    let result = tokio::task::spawn_blocking(move || -> WeatherData {
        let metar = http_get_text(&metar_url);
        let taf = http_get_text(&taf_url);
        let parsed = metar.as_ref().map(|m| parse_metar(m));
        WeatherData { icao: icao_clone, metar, taf, parsed }
    }).await?;
    Ok(result)
}

pub fn parse_metar(raw: &str) -> ParsedWeather {
    let mut wind_dir = None;
    let mut wind_speed = None;
    let mut wind_gust = None;
    let mut visibility = None;
    let mut ceiling = None;
    let mut conditions = Vec::new();
    let mut temperature = None;
    let mut dewpoint = None;
    let mut qnh = None;
    let tokens: Vec<&str> = raw.split_whitespace().collect();
    for token in &tokens {
        if token.ends_with("KT") || token.ends_with("MPS") {
            let t = token.trim_end_matches("KT").trim_end_matches("MPS");
            if t.starts_with("VRB") {
                wind_dir = Some(360);
                if let Ok(spd) = t[3..].parse::<u32>() { wind_speed = Some(spd); }
            } else if t.len() >= 5 {
                wind_dir = t[..3].parse::<u32>().ok();
                if let Some(g_pos) = t.find('G') {
                    wind_speed = t[3..g_pos].parse::<u32>().ok();
                    wind_gust = t[g_pos+1..].parse::<u32>().ok();
                } else {
                    wind_speed = t[3..].parse::<u32>().ok();
                }
            }
            continue;
        }
        if *token == "CAVOK" { visibility = Some(10000); continue; }
        if token.len() == 4 {
            if let Ok(vis) = token.parse::<u32>() {
                if vis <= 9999 { visibility = Some(vis); continue; }
            }
        }
        if token.len() >= 6 {
            let prefix = &token[..3];
            if ["FEW", "SCT", "BKN", "OVC"].contains(&prefix) {
                if let Ok(layer) = token[3..6].parse::<u32>() {
                    let layer_ft = layer * 100;
                    if prefix == "BKN" || prefix == "OVC" {
                        if ceiling.map_or(true, |c| layer_ft < c) { ceiling = Some(layer_ft); }
                    }
                }
            }
        }
        // Temperature/dewpoint: must be exactly T/Td format e.g. 11/07 M02/M05 15/M01
        // Both parts must be 1–3 digits optionally prefixed with M (minus)
        if token.contains('/') && !token.contains(':') {
            let parts: Vec<&str> = token.split('/').collect();
            if parts.len() == 2 {
                let is_temp_str = |s: &str| -> bool {
                    let s = s.strip_prefix('M').unwrap_or(s);
                    !s.is_empty() && s.len() <= 3 && s.chars().all(|c| c.is_ascii_digit())
                };
                if is_temp_str(parts[0]) && is_temp_str(parts[1]) {
                    let parse_temp = |s: &str| -> Option<f64> {
                        if let Some(rest) = s.strip_prefix('M') {
                            rest.parse::<f64>().ok().map(|v| -v)
                        } else { s.parse::<f64>().ok() }
                    };
                    if let Some(t) = parse_temp(parts[0]) {
                        if t > -50.0 && t < 60.0 { temperature = Some(t); dewpoint = parse_temp(parts[1]); }
                    }
                }
            }
        }
        if let Some(rest) = token.strip_prefix('Q') {
            if let Ok(q) = rest.parse::<u32>() {
                if q > 900 && q < 1100 { qnh = Some(q); }
            }
        }
        let wx_codes = ["RA", "SN", "TS", "FG", "BR", "HZ", "DZ", "SH", "GR", "FZRA", "+RA", "-RA", "+SN", "TSRA"];
        for code in &wx_codes {
            if token.contains(code) { conditions.push(token.to_string()); break; }
        }
    }
    ParsedWeather {
        wind_dir, wind_speed, wind_gust, visibility, ceiling, conditions,
        temperature, dewpoint, qnh,
        flight_category: determine_flight_category(visibility, ceiling),
    }
}

fn determine_flight_category(visibility: Option<u32>, ceiling: Option<u32>) -> FlightCategory {
    match (visibility, ceiling) {
        (None, None) => FlightCategory::Unknown,
        (vis, ceil) => {
            let v = vis.unwrap_or(9999);
            let c = ceil.unwrap_or(99999);
            if c < 200 || v < 800 { FlightCategory::LIFR }
            else if c < 1000 || v < 1600 { FlightCategory::IFR }
            else if c < 3000 || v < 5000 { FlightCategory::MVFR }
            else { FlightCategory::VFR }
        }
    }
}

pub async fn fetch_sigmets(_region: &str) -> Result<Vec<SigmetData>> {
    let result = tokio::task::spawn_blocking(|| -> Vec<SigmetData> {
        let url = "https://aviationweather.gov/api/data/isigmet?format=json&hazard=all&level=0";
        let json = match http_get_json(url) {
            Some(j) => j,
            None => return Vec::new(),
        };
        parse_sigmets_json(&json)
    }).await?;
    Ok(result)
}

fn parse_sigmets_json(json: &serde_json::Value) -> Vec<SigmetData> {
    let mut result = Vec::new();
    if let Some(arr) = json.as_array() {
        for item in arr.iter().take(10) {
            let fir = item["firId"].as_str().unwrap_or("");
            if !fir.is_empty() && !fir.starts_with("EG") && !fir.starts_with("EH")
                && !fir.starts_with("EB") && !fir.starts_with("ED") && !fir.starts_with("LF") {
                continue;
            }
            result.push(SigmetData {
                id: item["sigmetId"].as_str().unwrap_or("").to_string(),
                hazard: item["hazard"].as_str().unwrap_or("UNKNOWN").to_string(),
                area: item["firId"].as_str().unwrap_or("").to_string(),
                valid_from: item["validTimeFrom"].as_str().unwrap_or("").to_string(),
                valid_to: item["validTimeTo"].as_str().unwrap_or("").to_string(),
                raw: item["rawSigmet"].as_str().unwrap_or("").to_string(),
            });
        }
    }
    result
}

pub fn calculate_isa_deviation(_altitude_ft: u32, temperature: Option<f64>) -> f64 {
    // ISA deviation = observed surface temperature minus ISA standard at MSL (15°C).
    // The same offset applies throughout the column — e.g. ISA+5 means every level
    // is 5°C warmer than standard, so at FL150 OAT ≈ -14.7 + 5 = -9.7°C.
    temperature.map(|t| t - 15.0).unwrap_or(0.0)
}

pub fn estimate_wind_component(wind_dir: Option<u32>, wind_speed: Option<u32>, track: f64) -> f64 {
    match (wind_dir, wind_speed) {
        (Some(dir), Some(spd)) => {
            let angle = (dir as f64 - track).to_radians();
            spd as f64 * angle.cos()
        }
        _ => 0.0,
    }
}

