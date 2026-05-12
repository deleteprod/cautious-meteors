use chrono::{DateTime, Utc, Duration};
use serde::{Deserialize, Serialize};
use crate::apis::airports::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Route {
    pub waypoints: Vec<Waypoint>,
    pub total_distance_nm: f64,
    pub track_deg: f64,
    pub ete_minutes: f64,
    pub eta: DateTime<Utc>,
    pub cruise_speed: u32,
    pub cruise_altitude: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Waypoint {
    pub ident: String,
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
    pub distance_from_prev_nm: f64,
    pub cumulative_nm: f64,
    pub bearing_to_next: f64,
    pub ete_from_departure: f64,   // minutes
    pub eta: DateTime<Utc>,
    pub waypoint_type: WaypointType,
    pub altitude_ft: u32,
    pub phase: FlightPhase,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum WaypointType {
    Departure,
    EnRoute,
    Destination,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum FlightPhase {
    Taxi,
    Takeoff,
    Climb,
    Cruise,
    Descent,
    Approach,
    Landing,
}

impl std::fmt::Display for FlightPhase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FlightPhase::Taxi => write!(f, "TAXI"),
            FlightPhase::Takeoff => write!(f, "TAKEOFF"),
            FlightPhase::Climb => write!(f, "CLIMB"),
            FlightPhase::Cruise => write!(f, "CRUISE"),
            FlightPhase::Descent => write!(f, "DESCENT"),
            FlightPhase::Approach => write!(f, "APPROACH"),
            FlightPhase::Landing => write!(f, "LANDING"),
        }
    }
}

impl Route {
    pub fn format_ete(&self) -> String {
        let h = (self.ete_minutes / 60.0) as u32;
        let m = (self.ete_minutes % 60.0) as u32;
        format!("{:02}:{:02}", h, m)
    }
}

/// Build a direct great-circle route with intermediate waypoints
pub fn build_route(
    departure: &crate::apis::airports::Airport,
    destination: &crate::apis::airports::Airport,
    cruise_speed: u32,
    cruise_altitude: u32,
    dep_time: DateTime<Utc>,
) -> Route {
    let total_nm = haversine_nm(
        departure.latitude, departure.longitude,
        destination.latitude, destination.longitude,
    );

    let track = bearing_deg(
        departure.latitude, departure.longitude,
        destination.latitude, destination.longitude,
    );

    // Model a simple climb/cruise/descent profile
    let climb_rate_fpm = 700.0;
    let descent_rate_fpm = 500.0;
    let climb_speed = (cruise_speed as f64 * 0.80) as u32;
    let descent_speed = (cruise_speed as f64 * 0.85) as u32;

    let climb_time_min = cruise_altitude as f64 / climb_rate_fpm;
    let descent_time_min = cruise_altitude as f64 / descent_rate_fpm;

    let climb_dist_nm = (climb_speed as f64 * climb_time_min) / 60.0;
    let descent_dist_nm = (descent_speed as f64 * descent_time_min) / 60.0;

    // Determine number of en-route waypoints (every ~50 NM or 5, min 2 if short)
    let num_segments = if total_nm < 100.0 { 3 } else { (total_nm / 50.0).ceil() as usize + 1 };

    let mut waypoints: Vec<Waypoint> = Vec::new();
    let mut cumulative = 0.0;

    // Departure waypoint
    waypoints.push(Waypoint {
        ident: departure.icao.clone(),
        name: departure.name.clone(),
        latitude: departure.latitude,
        longitude: departure.longitude,
        distance_from_prev_nm: 0.0,
        cumulative_nm: 0.0,
        bearing_to_next: track,
        ete_from_departure: 0.0,
        eta: dep_time,
        waypoint_type: WaypointType::Departure,
        altitude_ft: departure.elevation as u32,
        phase: FlightPhase::Takeoff,
    });

    // Intermediate waypoints
    for i in 1..num_segments {
        let frac = i as f64 / num_segments as f64;
        let (lat, lon) = interpolate_point(
            departure.latitude, departure.longitude,
            destination.latitude, destination.longitude,
            frac,
        );
        let dist_from_prev = total_nm / num_segments as f64;
        cumulative += dist_from_prev;

        // Determine phase and altitude
        let (phase, altitude) = if cumulative <= climb_dist_nm {
            let alt = (cruise_altitude as f64 * (cumulative / climb_dist_nm.max(0.1))) as u32;
            (FlightPhase::Climb, alt.min(cruise_altitude))
        } else if cumulative >= total_nm - descent_dist_nm {
            let remaining = total_nm - cumulative;
            let alt = (cruise_altitude as f64 * (remaining / descent_dist_nm.max(0.1))) as u32;
            (FlightPhase::Descent, alt)
        } else {
            (FlightPhase::Cruise, cruise_altitude)
        };

        // Estimate speed at this phase
        let speed = match phase {
            FlightPhase::Climb => climb_speed as f64,
            FlightPhase::Descent => descent_speed as f64,
            _ => cruise_speed as f64,
        };

        let ete_prev_segment = dist_from_prev / speed * 60.0;
        let total_ete = if waypoints.is_empty() {
            ete_prev_segment
        } else {
            waypoints.last().unwrap().ete_from_departure + ete_prev_segment
        };

        let eta = dep_time + Duration::seconds((total_ete * 60.0) as i64);
        let ident = format!("WP{:02}", i);

        waypoints.push(Waypoint {
            ident,
            name: format!("{:.0}NM from {}", cumulative, departure.icao),
            latitude: lat,
            longitude: lon,
            distance_from_prev_nm: dist_from_prev,
            cumulative_nm: cumulative,
            bearing_to_next: track,
            ete_from_departure: total_ete,
            eta,
            waypoint_type: WaypointType::EnRoute,
            altitude_ft: altitude,
            phase,
        });
    }

    // Destination
    let cruise_dist = (total_nm - climb_dist_nm - descent_dist_nm).max(0.0);
    let cruise_time_min = cruise_dist / cruise_speed as f64 * 60.0;
    let total_ete = climb_time_min + cruise_time_min + descent_time_min;
    let dest_eta = dep_time + Duration::seconds((total_ete * 60.0) as i64);

    waypoints.push(Waypoint {
        ident: destination.icao.clone(),
        name: destination.name.clone(),
        latitude: destination.latitude,
        longitude: destination.longitude,
        distance_from_prev_nm: descent_dist_nm,
        cumulative_nm: total_nm,
        bearing_to_next: 0.0,
        ete_from_departure: total_ete,
        eta: dest_eta,
        waypoint_type: WaypointType::Destination,
        altitude_ft: destination.elevation as u32,
        phase: FlightPhase::Landing,
    });

    // Post-process: compute accurate per-leg bearing and leg time for each waypoint
    let n = waypoints.len();
    for i in 0..n {
        if i + 1 < n {
            let (alat, alon) = (waypoints[i].latitude, waypoints[i].longitude);
            let (blat, blon) = (waypoints[i+1].latitude, waypoints[i+1].longitude);
            waypoints[i].bearing_to_next = bearing_deg(alat, alon, blat, blon);
        }
    }

    Route {
        waypoints,
        total_distance_nm: total_nm,
        track_deg: track,
        ete_minutes: total_ete,
        eta: dest_eta,
        cruise_speed,
        cruise_altitude,
    }
}
