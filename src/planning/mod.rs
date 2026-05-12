pub mod route;
pub mod fuel;
pub mod emergency;
pub mod alternates;

use anyhow::Result;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use crate::plan_args::PlanArgs;
use crate::apis::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlightPlan {
    pub departure: Airport,
    pub destination: Airport,
    pub departure_time: DateTime<Utc>,
    pub rules: String,
    pub aircraft: String,
    pub cruise_speed: u32,
    pub cruise_altitude: u32,

    pub route: route::Route,
    pub weather: RouteWeather,
    pub fuel: fuel::FuelPlan,
    pub alternates: Vec<alternates::Alternate>,
    pub emergency_sites: Vec<emergency::EmergencyPoint>,
    pub sigmets: Vec<SigmetData>,
    pub pre_flight_notes: Vec<String>,
}

pub async fn build_flight_plan(args: &PlanArgs, departure_time: DateTime<Utc>) -> Result<FlightPlan> {
    // 1. Fetch departure and destination airports from OurAirports (no API key needed)
    let dep_result = tokio::task::spawn_blocking({
        let icao = args.departure.clone();
        move || ourairports::lookup_airport(&icao)
    }).await?;
    let dep = match dep_result {
        Ok(a) => {
            eprintln!("  ✓ Departure: {} ({})", a.name, a.icao);
            a
        }
        Err(e) => {
            eprintln!("  ! Could not fetch departure airport: {}", e);
            airports::stub_airport(&args.departure, 0.0, 0.0, &args.departure)
        }
    };

    let dest_result = tokio::task::spawn_blocking({
        let icao = args.destination.clone();
        move || ourairports::lookup_airport(&icao)
    }).await?;
    let dest = match dest_result {
        Ok(a) => {
            eprintln!("  ✓ Destination: {} ({})", a.name, a.icao);
            a
        }
        Err(e) => {
            eprintln!("  ! Could not fetch destination airport: {}", e);
            airports::stub_airport(&args.destination, 0.0, 0.0, &args.destination)
        }
    };

    // 2. Build route
    let route = route::build_route(&dep, &dest, args.cruise_speed, args.cruise_altitude, departure_time);
    eprintln!("  ✓ Route: {:.0} NM, ETE {}", route.total_distance_nm, route.format_ete());

    // 3. Fetch weather concurrently
    eprintln!("  … Fetching weather...");
    let (dep_wx, dest_wx, sigmets) = tokio::join!(
        weather::fetch_metar_taf(&args.departure),
        weather::fetch_metar_taf(&args.destination),
        weather::fetch_sigmets("EG")
    );

    let dep_wx = dep_wx.unwrap_or_else(|_| WeatherData {
        icao: args.departure.clone(),
        metar: None,
        taf: None,
        parsed: None,
    });
    let dest_wx = dest_wx.unwrap_or_else(|_| WeatherData {
        icao: args.destination.clone(),
        metar: None,
        taf: None,
        parsed: None,
    });
    let sigmets = sigmets.unwrap_or_default();

    eprintln!("  ✓ Weather fetched ({} SIGMETs active)", sigmets.len());

    // Wind component on track
    let track = airports::bearing_deg(dep.latitude, dep.longitude, dest.latitude, dest.longitude);
    let wind_component = dep_wx.parsed.as_ref().map(|p| {
        weather::estimate_wind_component(p.wind_dir, p.wind_speed, track)
    }).unwrap_or(0.0);

    let temp_deviation = dep_wx.parsed.as_ref()
        .and_then(|p| p.temperature)
        .map(|t| weather::calculate_isa_deviation(args.cruise_altitude, Some(t)))
        .unwrap_or(0.0);

    let route_weather = RouteWeather {
        departure: dep_wx,
        destination: dest_wx,
        alternates: Vec::new(),
        sigmets: sigmets.clone(),
        wind_component,
        temperature_deviation: temp_deviation,
    };

    // 4. Fuel planning
    let fuel = fuel::plan_fuel(
        route.total_distance_nm,
        args.cruise_speed as f64,
        args.fuel_burn,
        args.total_fuel,
        wind_component,
        &args.rules.clone(),
    );
    eprintln!("  ✓ Fuel: {:.1}L required, {:.1}L contingency, {:.1}L reserve",
        fuel.trip_fuel, fuel.contingency_fuel, fuel.final_reserve);

    // 5. Find alternates
    eprintln!("  … Searching for alternates...");
    let alternates = if dest.latitude != 0.0 {
        alternates::find_alternates(&dest, args.cruise_speed, args.fuel_burn, &fuel).await
    } else {
        Vec::new()
    };
    eprintln!("  ✓ {} alternates found", alternates.len());

    // 6. Emergency landing sites along route
    eprintln!("  … Computing emergency landing sites...");
    let emergency_sites = if dep.latitude != 0.0 && dest.latitude != 0.0 {
        emergency::compute_emergency_sites(
            &route,
            args.emergency_checks,
        ).await
    } else {
        Vec::new()
    };
    eprintln!("  ✓ {} emergency site checks computed", emergency_sites.len());

    // 7. ATC sectors — served from standard frequencies table

    // 8. Pre-flight notes
    let pre_flight_notes = generate_notes(args, &route, &route_weather, &fuel);

    eprintln!();
    eprintln!("  Flight plan complete.");
    eprintln!();

    Ok(FlightPlan {
        departure: dep,
        destination: dest,
        departure_time,
        rules: args.rules.clone(),
        aircraft: args.aircraft.clone(),
        cruise_speed: args.cruise_speed,
        cruise_altitude: args.cruise_altitude,
        route,
        weather: route_weather,
        fuel,
        alternates,
        emergency_sites,
        sigmets,
        pre_flight_notes,
    })
}

fn generate_notes(args: &PlanArgs, route: &route::Route, wx: &RouteWeather, fuel: &fuel::FuelPlan) -> Vec<String> {
    let mut notes = Vec::new();

    // Fuel warning
    if !fuel.adequate {
        notes.push(format!(
            "⚠ FUEL WARNING: Required {:.0}L exceeds available {:.0}L. Refuel or select shorter route.",
            fuel.total_required, fuel.total_fuel
        ));
    }

    // Weather category warnings
    if let Some(ref parsed) = wx.departure.parsed {
        match parsed.flight_category {
            FlightCategory::IFR | FlightCategory::LIFR => {
                if args.rules.to_uppercase() == "VFR" {
                    notes.push(format!(
                        "⚠ DEPARTURE WX: {} conditions at {} — VFR flight NOT recommended.",
                        parsed.flight_category, args.departure
                    ));
                }
            }
            FlightCategory::MVFR => {
                notes.push(format!(
                    "⚠ DEPARTURE WX: Marginal VFR ({}) at {}. Monitor closely.",
                    parsed.flight_category, args.departure
                ));
            }
            _ => {}
        }
    }

    if let Some(ref parsed) = wx.destination.parsed {
        match parsed.flight_category {
            FlightCategory::IFR | FlightCategory::LIFR => {
                notes.push(format!(
                    "⚠ DESTINATION WX: {} conditions at {} — verify approach minima.",
                    parsed.flight_category, args.destination
                ));
            }
            _ => {}
        }
    }

    // Wind
    if wx.wind_component > 20.0 {
        notes.push(format!("ℹ Strong headwind component ({:.0}kt). ETE and fuel estimates adjusted.", wx.wind_component));
    } else if wx.wind_component < -15.0 {
        notes.push(format!("ℹ Tailwind component ({:.0}kt). Favourable conditions.", wx.wind_component.abs()));
    }

    // SIGMETs
    if !wx.sigmets.is_empty() {
        notes.push(format!("⚠ {} active SIGMET(s) in region. Review SIGMET section.", wx.sigmets.len()));
    }

    // ISA deviation
    if wx.temperature_deviation.abs() > 10.0 {
        notes.push(format!(
            "ℹ ISA {}{:.0}°C — check aircraft performance charts for density altitude effects.",
            if wx.temperature_deviation > 0.0 { "+" } else { "" },
            wx.temperature_deviation
        ));
    }

    // Distance
    if route.total_distance_nm > 400.0 {
        notes.push("ℹ Long route: consider intermediate fuel stop and en-route weather checks.".to_string());
    }

    notes
}
