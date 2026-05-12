use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Airport {
    pub icao: String,
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
    pub elevation: i32,
    pub airport_type: AirportType,
    pub runways: Vec<Runway>,
    pub frequencies: Vec<Frequency>,
    pub approaches: Vec<Approach>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum AirportType { Large, Medium, Small, Heliport, SeaplaneBase, Unknown }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Runway {
    pub ident: String,
    pub length_ft: u32,
    pub width_ft: u32,
    pub surface: String,
    pub heading: f64,
    pub ils_freq: Option<f64>,
    pub ils_ident: Option<String>,
    pub threshold_elevation: i32,
    pub displaced_threshold_ft: u32,
    pub lights: bool,
    pub reciprocal_ident: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Frequency {
    pub freq_type: String,
    pub frequency: f64,
    pub name: String,
    pub callsign: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Approach {
    pub approach_type: String,
    pub runway: String,
    pub ident: String,
    pub decision_altitude: Option<u32>,
    pub minimum_visibility: Option<u32>,
}

impl Airport {
    pub fn has_ils(&self) -> bool {
        self.runways.iter().any(|r| r.ils_freq.is_some())
            || self.approaches.iter().any(|a| a.approach_type.contains("ILS"))
    }

}

pub fn haversine_nm(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let r = 3440.065;
    let dlat = (lat2 - lat1).to_radians();
    let dlon = (lon2 - lon1).to_radians();
    let a = (dlat / 2.0).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (dlon / 2.0).sin().powi(2);
    let c = 2.0 * a.sqrt().atan2((1.0 - a).sqrt());
    r * c
}

pub fn bearing_deg(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let dlon = (lon2 - lon1).to_radians();
    let lat1r = lat1.to_radians();
    let lat2r = lat2.to_radians();
    let y = dlon.sin() * lat2r.cos();
    let x = lat1r.cos() * lat2r.sin() - lat1r.sin() * lat2r.cos() * dlon.cos();
    (y.atan2(x).to_degrees() + 360.0) % 360.0
}

pub fn interpolate_point(lat1: f64, lon1: f64, lat2: f64, lon2: f64, fraction: f64) -> (f64, f64) {
    let lat1r = lat1.to_radians(); let lon1r = lon1.to_radians();
    let lat2r = lat2.to_radians(); let lon2r = lon2.to_radians();
    let d = 2.0 * ((((lat2r - lat1r) / 2.0).sin().powi(2)
        + lat1r.cos() * lat2r.cos() * ((lon2r - lon1r) / 2.0).sin().powi(2)).sqrt()).asin();
    if d.abs() < 1e-10 { return (lat1, lon1); }
    let a = ((1.0 - fraction) * d).sin() / d.sin();
    let b = (fraction * d).sin() / d.sin();
    let x = a * lat1r.cos() * lon1r.cos() + b * lat2r.cos() * lon2r.cos();
    let y = a * lat1r.cos() * lon1r.sin() + b * lat2r.cos() * lon2r.sin();
    let z = a * lat1r.sin() + b * lat2r.sin();
    (z.atan2((x * x + y * y).sqrt()).to_degrees(), y.atan2(x).to_degrees())
}

pub fn stub_airport(icao: &str, lat: f64, lon: f64, name: &str) -> Airport {
    Airport {
        icao: icao.to_uppercase(), name: name.to_string(),
        latitude: lat, longitude: lon, elevation: 0,
        airport_type: AirportType::Unknown,
        runways: Vec::new(), frequencies: Vec::new(), approaches: Vec::new(),
    }
}
