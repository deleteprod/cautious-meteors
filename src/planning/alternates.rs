use serde::{Deserialize, Serialize};
use crate::apis::{airports::*, ourairports};
use super::fuel::FuelPlan;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Alternate {
    pub airport: Airport,
    pub distance_nm: f64,
    pub ete_min: f64,
    pub fuel_required: f64,
    pub reason: String,
}

pub async fn find_alternates(
    destination: &Airport,
    cruise_speed: u32,
    burn_rate: f64,
    _fuel: &FuelPlan,
) -> Vec<Alternate> {
    let (dlat, dlon) = (destination.latitude, destination.longitude);
    let nearby = tokio::task::spawn_blocking(move || {
        ourairports::search_near(dlat, dlon, 80.0, 10, true).unwrap_or_default()
    }).await.unwrap_or_default();

    let mut alternates: Vec<Alternate> = nearby.into_iter()
        .filter(|a| a.icao != destination.icao && !a.icao.is_empty())
        .filter(|a| !a.runways.is_empty() || a.icao.starts_with("EG")) // prefer licensed aerodromes
        .take(3)
        .map(|a| {
            let dist = haversine_nm(
                destination.latitude, destination.longitude,
                a.latitude, a.longitude,
            );
            let ete = dist / cruise_speed as f64 * 60.0;
            let fuel_req = (dist / cruise_speed as f64) * burn_rate;
            let reason = if a.has_ils() {
                "ILS equipped — suitable IFR alternate".to_string()
            } else {
                format!("{:.0}NM from destination", dist)
            };
            Alternate {
                airport: a,
                distance_nm: dist,
                ete_min: ete,
                fuel_required: fuel_req,
                reason,
            }
        })
        .collect();

    // Sort by distance
    alternates.sort_by(|a, b| a.distance_nm.partial_cmp(&b.distance_nm).unwrap());
    alternates
}
