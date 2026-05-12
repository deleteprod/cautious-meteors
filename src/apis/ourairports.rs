//! OurAirports data layer — airport, runway, and frequency data.
//!
//! Downloads three CSV files from github.io on first use and caches them in
//! ~/.flight_planner/. All subsequent lookups are instant offline operations.
//! No API key required. Data is public domain and updated daily.

use anyhow::{Context, Result};
use std::collections::HashMap;
use std::path::PathBuf;
use super::airports::*;

const AIRPORTS_URL:    &str = "https://davidmegginson.github.io/ourairports-data/airports.csv";
const RUNWAYS_URL:     &str = "https://davidmegginson.github.io/ourairports-data/runways.csv";
const FREQS_URL:       &str = "https://davidmegginson.github.io/ourairports-data/airport-frequencies.csv";

fn cache_dir() -> Result<PathBuf> {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    let dir = PathBuf::from(home).join(".flight_planner");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn cached_path(filename: &str) -> Result<PathBuf> {
    Ok(cache_dir()?.join(filename))
}

/// Fetch a URL and return the body as a String. Uses minreq (no tokio — called from spawn_blocking).
fn fetch_text(url: &str) -> Result<String> {
    let resp = minreq::get(url)
        .with_header("User-Agent", "FlightPlanner/0.1")
        .with_timeout(60)
        .send()
        .with_context(|| format!("HTTP request failed for {}", url))?;
    if resp.status_code != 200 {
        anyhow::bail!("HTTP {} from {}", resp.status_code, url);
    }
    Ok(resp.as_str()
        .with_context(|| format!("Invalid UTF-8 in response from {}", url))?
        .to_string())
}

/// Return CSV content: from cache if fresh (< 7 days old), otherwise download and cache.
fn get_csv(url: &str, filename: &str) -> Result<String> {
    let path = cached_path(filename)?;
    if path.exists() {
        let age = std::fs::metadata(&path)?
            .modified()?
            .elapsed()
            .unwrap_or(std::time::Duration::from_secs(u64::MAX));
        if age.as_secs() < 7 * 24 * 3600 {
            return Ok(std::fs::read_to_string(&path)?);
        }
    }
    eprintln!("    Downloading {} ...", filename);
    let text = fetch_text(url)?;
    std::fs::write(&path, &text)?;
    Ok(text)
}

/// Parse a CSV row respecting quoted fields.
fn parse_csv_row(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                if in_quotes && chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = !in_quotes;
                }
            }
            ',' if !in_quotes => {
                fields.push(field.trim().to_string());
                field = String::new();
            }
            _ => field.push(c),
        }
    }
    fields.push(field.trim().to_string());
    fields
}

fn col(row: &[String], i: usize) -> &str {
    row.get(i).map(|s| s.as_str()).unwrap_or("")
}

/// Load all airports, runways, and frequencies; return the Airport for the given ICAO.
pub fn lookup_airport(icao: &str) -> Result<Airport> {
    let icao_upper = icao.to_uppercase();

    // ── airports.csv ────────────────────────────────────────────────────────
    let apt_csv  = get_csv(AIRPORTS_URL,  "airports.csv")?;
    let rwy_csv  = get_csv(RUNWAYS_URL,   "runways.csv")?;
    let freq_csv = get_csv(FREQS_URL,     "airport-frequencies.csv")?;

    // Parse airports.csv — find matching row
    // Columns: id(0) ident(1) type(2) name(3) lat(4) lon(5) elev_ft(6) ...
    //          icao_code(12) ...
    let mut apt_row: Option<Vec<String>> = None;
    let mut apt_id = String::new();

    for line in apt_csv.lines().skip(1) {
        if line.is_empty() { continue; }
        let row = parse_csv_row(line);
        // ident (col 1) is the primary code — icao_code (col 12) is a secondary field
        let ident   = col(&row, 1).to_uppercase();
        let icao_f  = col(&row, 12).to_uppercase();
        if ident == icao_upper || icao_f == icao_upper {
            apt_id = col(&row, 0).to_string();
            apt_row = Some(row);
            break;
        }
    }

    let apt_row = apt_row.ok_or_else(|| anyhow::anyhow!(
        "Airport {} not found in OurAirports dataset", icao_upper
    ))?;

    let name = col(&apt_row, 3).to_string();
    let lat: f64  = col(&apt_row, 4).parse().unwrap_or(0.0);
    let lon: f64  = col(&apt_row, 5).parse().unwrap_or(0.0);
    let elev: i32 = col(&apt_row, 6).parse().unwrap_or(0);
    let apt_type = match col(&apt_row, 2) {
        "large_airport"  => AirportType::Large,
        "medium_airport" => AirportType::Medium,
        "small_airport"  => AirportType::Small,
        "heliport"       => AirportType::Heliport,
        "seaplane_base"  => AirportType::SeaplaneBase,
        _                => AirportType::Unknown,
    };

    // ── runways.csv ─────────────────────────────────────────────────────────
    // Columns: id(0) airport_ref(1) airport_ident(2) length_ft(3) width_ft(4)
    //          surface(5) lighted(6) closed(7)
    //          le_ident(8) ... le_heading_degT(12) ...
    //          he_ident(14) ... he_heading_degT(18) ...
    let mut runways: Vec<Runway> = Vec::new();
    for line in rwy_csv.lines().skip(1) {
        if line.is_empty() { continue; }
        let row = parse_csv_row(line);
        let rwy_apt_id    = col(&row, 1);
        let rwy_apt_ident = col(&row, 2).to_uppercase();
        if rwy_apt_id != apt_id && rwy_apt_ident != icao_upper { continue; }
        if col(&row, 7) == "1" { continue; } // closed

        let length_ft: u32 = col(&row, 3).parse().unwrap_or(0);
        let width_ft:  u32 = col(&row, 4).parse().unwrap_or(0);
        let surface = col(&row, 5).to_uppercase();
        let lights  = col(&row, 6) == "1";

        let le_ident   = col(&row,  8).to_string();
        let le_heading: f64 = col(&row, 12).parse().unwrap_or(0.0);
        let le_elev: i32    = col(&row, 11).parse().unwrap_or(elev);
        let le_disp: u32    = col(&row, 13).parse().unwrap_or(0);

        let he_ident   = col(&row, 14).to_string();
        let he_heading: f64 = col(&row, 18).parse().unwrap_or((le_heading + 180.0) % 360.0);
        let he_elev: i32    = col(&row, 17).parse().unwrap_or(elev);
        let he_disp: u32    = col(&row, 19).parse().unwrap_or(0);

        // Emit one Runway struct per direction
        if !le_ident.is_empty() {
            runways.push(Runway {
                ident: le_ident.clone(),
                length_ft, width_ft,
                surface: surface.clone(),
                heading: le_heading,
                ils_freq: None, ils_ident: None,
                threshold_elevation: le_elev,
                displaced_threshold_ft: le_disp,
                lights,
                reciprocal_ident: he_ident.clone(),
            });
        }
        if !he_ident.is_empty() {
            runways.push(Runway {
                ident: he_ident,
                length_ft, width_ft,
                surface: surface.clone(),
                heading: he_heading,
                ils_freq: None, ils_ident: None,
                threshold_elevation: he_elev,
                displaced_threshold_ft: he_disp,
                lights,
                reciprocal_ident: le_ident,
            });
        }
    }

    // ── airport-frequencies.csv ─────────────────────────────────────────────
    // Columns: id(0) airport_ref(1) airport_ident(2) type(3) description(4) frequency_mhz(5)
    let mut frequencies: Vec<Frequency> = Vec::new();
    for line in freq_csv.lines().skip(1) {
        if line.is_empty() { continue; }
        let row = parse_csv_row(line);
        let freq_apt_id    = col(&row, 1);
        let freq_apt_ident = col(&row, 2).to_uppercase();
        if freq_apt_id != apt_id && freq_apt_ident != icao_upper { continue; }

        let ftype = col(&row, 3).to_uppercase();
        let desc  = col(&row, 4).to_string();
        let freq: f64 = col(&row, 5).parse().unwrap_or(0.0);
        if freq < 100.0 || freq > 400.0 { continue; } // sanity check

        frequencies.push(Frequency {
            freq_type: ftype.clone(),
            frequency: freq,
            name: desc.clone(),
            callsign: if desc.is_empty() { ftype } else { desc },
        });
    }

    // Sort frequencies by type priority
    let priority = |t: &str| match t {
        "ATIS" => 0, "CLEARANCE" | "DEL" => 1, "GROUND" | "GND" => 2,
        "TOWER" | "TWR" => 3, "APPROACH" | "APP" => 4,
        "DEPARTURE" | "DEP" => 5, "RADAR" => 6, _ => 7,
    };
    frequencies.sort_by_key(|f| priority(&f.freq_type));

    Ok(Airport {
        icao: icao_upper,
        name, latitude: lat, longitude: lon,
        elevation: elev, airport_type: apt_type,
        runways, frequencies, approaches: Vec::new(),
    })
}

/// Search for airports near a position within radius_nm. Returns up to max_results,
/// sorted by distance. Filters to paved surfaces if paved_only is true.
pub fn search_near(
    lat: f64, lon: f64,
    radius_nm: f64,
    max_results: usize,
    paved_only: bool,
) -> Result<Vec<Airport>> {
    let apt_csv  = get_csv(AIRPORTS_URL,  "airports.csv")?;
    let rwy_csv  = get_csv(RUNWAYS_URL,   "runways.csv")?;
    let freq_csv = get_csv(FREQS_URL,     "airport-frequencies.csv")?;

    // Build runway index: airport_ident -> Vec<runway rows>
    let mut rwy_index: HashMap<String, Vec<Vec<String>>> = HashMap::new();
    for line in rwy_csv.lines().skip(1) {
        if line.is_empty() { continue; }
        let row = parse_csv_row(line);
        if col(&row, 7) == "1" { continue; } // closed
        let ident = col(&row, 2).to_uppercase();
        rwy_index.entry(ident).or_default().push(row);
    }

    // Build frequency index
    let mut freq_index: HashMap<String, Vec<Vec<String>>> = HashMap::new();
    for line in freq_csv.lines().skip(1) {
        if line.is_empty() { continue; }
        let row = parse_csv_row(line);
        let ident = col(&row, 2).to_uppercase();
        freq_index.entry(ident).or_default().push(row);
    }

    let mut results: Vec<(f64, Airport)> = Vec::new();

    for line in apt_csv.lines().skip(1) {
        if line.is_empty() { continue; }
        let row = parse_csv_row(line);
        let alat: f64 = match col(&row, 4).parse() { Ok(v) => v, Err(_) => continue };
        let alon: f64 = match col(&row, 5).parse() { Ok(v) => v, Err(_) => continue };
        let dist = haversine_nm(lat, lon, alat, alon);
        if dist > radius_nm { continue; }

        let ident = col(&row, 1).to_uppercase();
        if ident.is_empty() { continue; }

        // Build runways
        let mut runways: Vec<Runway> = Vec::new();
        if let Some(rwy_rows) = rwy_index.get(&ident) {
            for r in rwy_rows {
                let surface = col(r, 5).to_uppercase();
                let length_ft: u32 = col(r, 3).parse().unwrap_or(0);
                let lights = col(r, 6) == "1";
                let le_ident = col(r, 8).to_string();
                let he_ident = col(r, 14).to_string();
                let le_heading: f64 = col(r, 12).parse().unwrap_or(0.0);
                let he_heading: f64 = col(r, 18).parse().unwrap_or((le_heading + 180.0) % 360.0);
                let elev_i: i32 = col(&row, 6).parse().unwrap_or(0);
                if !le_ident.is_empty() {
                    runways.push(Runway {
                        ident: le_ident.clone(), length_ft, width_ft: col(r, 4).parse().unwrap_or(0),
                        surface: surface.clone(), heading: le_heading,
                        ils_freq: None, ils_ident: None,
                        threshold_elevation: elev_i, displaced_threshold_ft: col(r, 13).parse().unwrap_or(0),
                        lights, reciprocal_ident: he_ident.clone(),
                    });
                }
                if !he_ident.is_empty() {
                    runways.push(Runway {
                        ident: he_ident, length_ft, width_ft: col(r, 4).parse().unwrap_or(0),
                        surface: surface.clone(), heading: he_heading,
                        ils_freq: None, ils_ident: None,
                        threshold_elevation: elev_i, displaced_threshold_ft: col(r, 19).parse().unwrap_or(0),
                        lights, reciprocal_ident: le_ident,
                    });
                }
            }
        }

        if paved_only {
            let has_paved = runways.iter().any(|r| {
                let s = r.surface.to_uppercase();
                s.contains("ASP") || s.contains("CON") || s.contains("TAR")
                    || s.contains("BIT") || s.contains("PAV")
            });
            if !has_paved && !runways.is_empty() { continue; }
        }

        // Build frequencies
        let mut frequencies: Vec<Frequency> = Vec::new();
        if let Some(freq_rows) = freq_index.get(&ident) {
            for f in freq_rows {
                let freq: f64 = match col(f, 5).parse() { Ok(v) => v, Err(_) => continue };
                if freq < 100.0 || freq > 400.0 { continue; }
                let ftype = col(f, 3).to_uppercase();
                let desc  = col(f, 4).to_string();
                frequencies.push(Frequency {
                    freq_type: ftype.clone(), frequency: freq,
                    name: desc.clone(),
                    callsign: if desc.is_empty() { ftype } else { desc },
                });
            }
        }

        let elev: i32 = col(&row, 6).parse().unwrap_or(0);
        let apt_type = match col(&row, 2) {
            "large_airport"  => AirportType::Large,
            "medium_airport" => AirportType::Medium,
            "small_airport"  => AirportType::Small,
            "heliport"       => AirportType::Heliport,
            "seaplane_base"  => AirportType::SeaplaneBase,
            _                => AirportType::Unknown,
        };
        let icao_code = col(&row, 12).to_uppercase();
        let display_icao = if !icao_code.is_empty() { icao_code } else { ident };

        results.push((dist, Airport {
            icao: display_icao,
            name: col(&row, 3).to_string(),
            latitude: alat, longitude: alon,
            elevation: elev, airport_type: apt_type,
            runways, frequencies, approaches: Vec::new(),
        }));
    }

    results.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    Ok(results.into_iter().take(max_results).map(|(_, a)| a).collect())
}
