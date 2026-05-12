use serde::{Deserialize, Serialize};
use crate::apis::{airports::*, ourairports};
use super::route::Route;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmergencyPoint {
    pub distance_from_dep_nm: f64,
    pub latitude: f64,
    pub longitude: f64,
    pub altitude_ft: u32,
    pub phase: String,
    pub nearest_sites: Vec<EmergencySite>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmergencySite {
    pub icao: String,
    pub name: String,
    pub distance_nm: f64,
    pub bearing: f64,
    pub runway_info: String,
    pub surface: String,
    pub max_runway_ft: u32,
    pub has_lights: bool,
    pub suitability: Suitability,
    pub action: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum Suitability {
    Preferred,   // licensed aerodrome, hard surface
    Acceptable,  // licensed aerodrome, grass
    Possible,    // unlicensed / short / grass
}

impl std::fmt::Display for Suitability {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Suitability::Preferred => write!(f, "PREFERRED"),
            Suitability::Acceptable => write!(f, "ACCEPTABLE"),
            Suitability::Possible => write!(f, "POSSIBLE"),
        }
    }
}

pub async fn compute_emergency_sites(
    route: &Route,
    num_checks: usize,
) -> Vec<EmergencyPoint> {
    let mut points = Vec::new();

    // Distribute checks evenly along route
    let step = 1.0 / (num_checks + 1) as f64;

    for i in 1..=num_checks {
        let frac = i as f64 * step;
        let total = route.total_distance_nm;
        let dist = frac * total;

        // Find which waypoint segment we're in
        let mut lat = 0.0;
        let mut lon = 0.0;
        let mut altitude = route.cruise_altitude;
        let mut phase = String::from("CRUISE");

        // Interpolate from waypoints
        let mut found = false;
        for w in 0..route.waypoints.len().saturating_sub(1) {
            let wp_a = &route.waypoints[w];
            let wp_b = &route.waypoints[w + 1];
            if dist >= wp_a.cumulative_nm && dist <= wp_b.cumulative_nm {
                let seg_len = wp_b.cumulative_nm - wp_a.cumulative_nm;
                let frac_in_seg = if seg_len > 0.0 {
                    (dist - wp_a.cumulative_nm) / seg_len
                } else {
                    0.0
                };
                let (ilat, ilon) = interpolate_point(
                    wp_a.latitude, wp_a.longitude,
                    wp_b.latitude, wp_b.longitude,
                    frac_in_seg,
                );
                lat = ilat;
                lon = ilon;
                altitude = wp_a.altitude_ft + ((wp_b.altitude_ft as f64 - wp_a.altitude_ft as f64) * frac_in_seg) as u32;
                phase = wp_a.phase.to_string();
                found = true;
                break;
            }
        }
        if !found && !route.waypoints.is_empty() {
            let last = route.waypoints.last().unwrap();
            lat = last.latitude;
            lon = last.longitude;
            altitude = last.altitude_ft;
            phase = last.phase.to_string();
        }

        if lat == 0.0 && lon == 0.0 {
            continue;
        }

        // Search radius based on altitude (glide ratio ~10:1 for typical GA)
        let glide_dist_nm = (altitude as f64 / 6076.0) * 10.0; // ft to NM, 10:1 glide
        let search_radius = (glide_dist_nm * 1.2).max(10.0).min(50.0);

        let nearby = tokio::task::spawn_blocking(move || {
            ourairports::search_near(lat, lon, search_radius, 5, false).unwrap_or_default()
        }).await.unwrap_or_default();

        let sites: Vec<EmergencySite> = nearby.into_iter().map(|apt| {
            let dist = haversine_nm(lat, lon, apt.latitude, apt.longitude);
            let bearing = bearing_deg(lat, lon, apt.latitude, apt.longitude);
            let max_rwy = apt.runways.iter().map(|r| r.length_ft).max().unwrap_or(0);
            let has_hard = apt.runways.iter().any(|r| {
                r.surface.contains("ASPHALT") || r.surface.contains("CONCRETE")
            });
            let has_lights = apt.runways.iter().any(|r| r.lights);
            let surface = apt.runways.first()
                .map(|r| r.surface.clone())
                .unwrap_or_else(|| "UNKNOWN".to_string());
            let runway_info = if apt.runways.is_empty() {
                "No runway data".to_string()
            } else {
                apt.runways.iter()
                    .map(|r| format!("RWY {} {}ft {}", r.ident, r.length_ft, r.surface))
                    .collect::<Vec<_>>()
                    .join(" / ")
            };

            let suitability = if has_hard && max_rwy > 800 {
                Suitability::Preferred
            } else if max_rwy > 500 {
                Suitability::Acceptable
            } else {
                Suitability::Possible
            };

            let reachable_with_glide = dist <= glide_dist_nm;
            let action = build_emergency_action(&apt.icao, &apt.name, dist, bearing, &suitability, reachable_with_glide, altitude);

            EmergencySite {
                icao: apt.icao,
                name: apt.name,
                distance_nm: dist,
                bearing,
                runway_info,
                surface,
                max_runway_ft: max_rwy,
                has_lights,
                suitability,
                action,
            }
        }).collect();

        points.push(EmergencyPoint {
            distance_from_dep_nm: dist,
            latitude: lat,
            longitude: lon,
            altitude_ft: altitude,
            phase,
            nearest_sites: sites,
        });
    }

    points
}

fn build_emergency_action(
    icao: &str,
    name: &str,
    dist_nm: f64,
    bearing: f64,
    suitability: &Suitability,
    reachable: bool,
    altitude_ft: u32,
) -> String {
    let reachability = if reachable {
        format!("REACHABLE (within glide range from {}ft)", altitude_ft)
    } else {
        format!("OUTSIDE GLIDE RANGE ({:.0}NM, est. glide {:.0}NM)", dist_nm, altitude_ft as f64 / 6076.0 * 10.0)
    };

    format!(
        "PAN-PAN/MAYDAY → 121.5 MHz. {} {} ({}) bearing {:03}°, {:.1}NM. {}. {}",
        suitability,
        name,
        icao,
        bearing as u32,
        dist_nm,
        reachability,
        if reachable { "Squawk 7700. Advise ATC. Plan straight-in." } else { "Seek nearest suitable field. Consider forced landing." }
    )
}
