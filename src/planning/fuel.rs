use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FuelPlan {
    pub trip_fuel: f64,          // litres for planned route
    pub contingency_fuel: f64,   // 10% VFR / 5% IFR
    pub alternate_fuel: f64,     // to reach alternate
    pub final_reserve: f64,      // 45 min VFR / 30 min IFR
    pub taxi_fuel: f64,
    pub total_required: f64,
    pub total_fuel: f64,
    pub endurance_hours: f64,    // total at burn rate
    pub adequate: bool,
    pub extra_fuel: f64,
    pub ete_hours: f64,
    pub wind_adjusted_fuel: f64,
}

impl FuelPlan {
    #[allow(dead_code)]
    pub fn summary(&self) -> String {
        format!(
            "Trip: {:.1}L | Cont: {:.1}L | Alt: {:.1}L | Res: {:.1}L | Taxi: {:.1}L = TOTAL: {:.1}L (available {:.1}L)",
            self.trip_fuel,
            self.contingency_fuel,
            self.alternate_fuel,
            self.final_reserve,
            self.taxi_fuel,
            self.total_required,
            self.total_fuel,
        )
    }
}

/// UK CAA fuel planning rules
/// VFR Day: trip + 10% contingency + 45 min final reserve
/// VFR Night: trip + 10% contingency + 45 min final reserve
/// IFR: trip + 5% contingency + alternate + 30 min final reserve
pub fn plan_fuel(
    distance_nm: f64,
    cruise_speed_kt: f64,
    burn_rate_lph: f64,
    total_fuel_l: f64,
    wind_component: f64,  // positive = headwind
    rules: &str,
) -> FuelPlan {
    // Effective groundspeed
    let groundspeed = (cruise_speed_kt - wind_component).max(50.0);
    let ete_hours = distance_nm / groundspeed;

    // Trip fuel (with wind adjustment for climb/descent phases)
    let trip_fuel = ete_hours * burn_rate_lph;

    // Contingency
    let contingency_pct = if rules.to_uppercase() == "IFR" { 0.05 } else { 0.10 };
    let contingency_fuel = trip_fuel * contingency_pct;

    // Final reserve (EASA CAT rules applied to GA)
    let reserve_minutes = if rules.to_uppercase() == "IFR" { 30.0 } else { 45.0 };
    let final_reserve = (reserve_minutes / 60.0) * burn_rate_lph;

    // Alternate fuel (IFR: assume 100NM alternate, VFR: 50NM)
    let alt_dist = if rules.to_uppercase() == "IFR" { 100.0 } else { 50.0 };
    let alt_ete = alt_dist / groundspeed;
    let alternate_fuel = if rules.to_uppercase() == "IFR" {
        alt_ete * burn_rate_lph
    } else {
        0.0 // VFR alternates not mandatory but good practice
    };

    // Taxi fuel (10 min)
    let taxi_fuel = (10.0 / 60.0) * burn_rate_lph;

    let total_required = trip_fuel + contingency_fuel + alternate_fuel + final_reserve + taxi_fuel;
    let extra_fuel = (total_fuel_l - total_required).max(0.0);
    let endurance_hours = total_fuel_l / burn_rate_lph;

    FuelPlan {
        trip_fuel,
        contingency_fuel,
        alternate_fuel,
        final_reserve,
        taxi_fuel,
        total_required,
        total_fuel: total_fuel_l,
        endurance_hours,
        adequate: total_fuel_l >= total_required,
        extra_fuel,
        ete_hours,
        wind_adjusted_fuel: trip_fuel,
    }
}
