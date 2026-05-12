//! Shared argument/parameter type used by both the CLI and interactive UI entry points.
//! Kept free of clap so the UI binary doesn't need to depend on it.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanArgs {
    pub departure: String,
    pub destination: String,
    pub departure_time: Option<String>,
    /// "VFR" or "IFR"
    pub rules: String,
    pub aircraft: String,
    pub cruise_speed: u32,
    pub cruise_altitude: u32,
    pub fuel_burn: f64,
    pub total_fuel: f64,
    pub export: Option<String>,
    pub no_tui: bool,
    pub emergency_checks: usize,
}

impl PlanArgs {
    #[allow(dead_code)]
    pub fn is_ifr(&self) -> bool {
        self.rules.to_uppercase() == "IFR"
    }
}
