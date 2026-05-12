mod apis;
mod plan_args;
mod planning;
mod tui;
mod export;

use anyhow::Result;
use plan_args::PlanArgs;
use clap::Parser;
use chrono::{DateTime, Utc};

/// Flight Planner - VFR/IFR planning tool for UK/Europe
#[derive(Parser, Debug)]
#[command(name = "flight_planner", about = "Comprehensive flight planning for UK/Europe pilots", version)]
pub struct Args {
    /// Departure airport ICAO code (e.g. EGPF)
    #[arg(short = 'd', long)]
    pub departure: String,

    /// Destination airport ICAO code (e.g. EGLL)
    #[arg(short = 'a', long)]
    pub destination: String,

    /// Departure time in UTC (e.g. 2024-06-15T10:00:00Z). Defaults to now.
    #[arg(short = 't', long)]
    pub departure_time: Option<String>,

    /// Flight rules: VFR or IFR
    #[arg(short = 'r', long, default_value = "VFR")]
    pub rules: FlightRules,

    /// Aircraft type / ICAO designator (e.g. C172, TBM9, PA28)
    #[arg(short = 'c', long, default_value = "C172")]
    pub aircraft: String,

    /// Cruise speed in knots (TAS)
    #[arg(short = 's', long, default_value = "110")]
    pub cruise_speed: u32,

    /// Cruise altitude in feet (IFR: FL, VFR: altitude)
    #[arg(short = 'l', long, default_value = "3500")]
    pub cruise_altitude: u32,

    /// Fuel burn rate in litres/hour
    #[arg(short = 'f', long, default_value = "30")]
    pub fuel_burn: f64,

    /// Total usable fuel in litres
    #[arg(short = 'u', long, default_value = "150")]
    pub total_fuel: f64,

    /// Export briefing to text file (specify output path)
    #[arg(short = 'e', long)]
    pub export: Option<String>,

    /// Disable interactive TUI (always print briefing to stdout)
    #[arg(long)]
    pub no_tui: bool,

    /// Number of emergency landing checks along route
    #[arg(long, default_value = "10")]
    pub emergency_checks: usize,
}

#[derive(Debug, Clone, clap::ValueEnum, PartialEq)]
pub enum FlightRules {
    #[value(name = "vfr", alias = "VFR")]
    VFR,
    #[value(name = "ifr", alias = "IFR")]
    IFR,
}

impl std::fmt::Display for FlightRules {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FlightRules::VFR => write!(f, "VFR"),
            FlightRules::IFR => write!(f, "IFR"),
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();

    let departure_time: DateTime<Utc> = match &args.departure_time {
        Some(t) => t.parse::<DateTime<Utc>>()
            .map_err(|_| anyhow::anyhow!("Invalid departure time format. Use ISO 8601, e.g. 2024-06-15T10:00:00Z"))?,
        None => Utc::now(),
    };

    eprintln!("╔══════════════════════════════════════════════════════╗");
    eprintln!("║          FLIGHT PLANNER — UK/EUROPE EDITION          ║");
    eprintln!("╚══════════════════════════════════════════════════════╝");
    eprintln!();
    eprintln!("  Route    : {} → {}", args.departure.to_uppercase(), args.destination.to_uppercase());
    eprintln!("  Rules    : {}", args.rules);
    eprintln!("  Aircraft : {} @ {}kt, {}ft", args.aircraft, args.cruise_speed, args.cruise_altitude);
    eprintln!("  ETD      : {}", departure_time.format("%Y-%m-%d %H:%MZ"));
    eprintln!();
    eprintln!("  Fetching data...");
    eprintln!();

    // Convert clap Args to shared PlanArgs
    let pargs = PlanArgs {
        departure:        args.departure.clone(),
        destination:      args.destination.clone(),
        departure_time:   args.departure_time.clone(),
        rules:            args.rules.to_string(),
        aircraft:         args.aircraft.clone(),
        cruise_speed:     args.cruise_speed,
        cruise_altitude:  args.cruise_altitude,
        fuel_burn:        args.fuel_burn,
        total_fuel:       args.total_fuel,
        export:           args.export.clone(),
        no_tui:           args.no_tui,
        emergency_checks: args.emergency_checks,
    };

    // Build the flight plan
    let plan = planning::build_flight_plan(&pargs, departure_time).await?;

    if !pargs.no_tui && pargs.export.is_none() {
        if crossterm::terminal::is_raw_mode_enabled().unwrap_or(false) {
            tui::run_tui(&plan, &pargs).await?;
        } else {
            export::print_briefing(&plan, &pargs);
        }
    } else {
        export::print_briefing(&plan, &pargs);
    }

    if let Some(export_path) = &pargs.export {
        export::export_to_file(&plan, &pargs, export_path)?;
        eprintln!("\n  Briefing exported to: {}", export_path);
    }

    Ok(())
}
