use std::fs;
use chrono::Utc;
use crate::{plan_args::PlanArgs, planning::FlightPlan};

fn sep(ch: char, n: usize) -> String {
    std::iter::repeat(ch).take(n).collect()
}

fn section(title: &str) -> String {
    let line = sep('═', 70);
    format!("\n{}\n  {}\n{}\n", line, title.to_uppercase(), line)
}

fn subsection(title: &str) -> String {
    format!("\n  ─── {}\n", title)
}

pub fn build_briefing_text(plan: &FlightPlan, _args: &PlanArgs) -> String {
    let mut out = String::new();
    let generated = Utc::now().format("%Y-%m-%d %H:%MZ").to_string();

    out += &sep('═', 70);
    out += "\n  FLIGHT PLANNER — OPERATIONAL BRIEFING\n";
    out += &sep('═', 70);
    out += &format!("\n  Generated : {}\n", generated);
    out += &format!("  Route     : {} → {}\n", plan.departure.icao, plan.destination.icao);
    out += &format!("  Rules     : {}   Aircraft: {}   Compiled by: flight_planner v0.1\n", plan.rules, plan.aircraft);

    // 1. FLIGHT DETAILS
    out += &section("1. Flight Details");
    out += &format!("  Departure  : {} — {}\n", plan.departure.icao, plan.departure.name);
    out += &format!("  Destination: {} — {}\n", plan.destination.icao, plan.destination.name);
    out += &format!("  ETD        : {}\n", plan.departure_time.format("%Y-%m-%d %H:%MZ"));
    out += &format!("  ETE        : {}\n", plan.route.format_ete());
    out += &format!("  ETA        : {}\n", plan.route.eta.format("%H:%MZ"));
    out += &format!("  Distance   : {:.0} NM\n", plan.route.total_distance_nm);
    out += &format!("  Track      : {:.0}°T\n", plan.route.track_deg);
    out += &format!("  Cruise     : {}kt TAS  /  {}ft\n", plan.cruise_speed, plan.cruise_altitude);

    // 2. ROUTE LOG
    out += &section("2. Route Log");
    out += &format!("  {:8}  {:22}  {:>7}  {:>7}  {:>6}  {:>7}  {:>6}  {}\n",
        "IDENT", "NAME", "DIST", "CUM NM", "ALT FT", "ETE", "ETA", "PHASE");
    out += &format!("  {}\n", sep('-', 68));
    for wp in &plan.route.waypoints {
        let name = if wp.name.len() > 22 { &wp.name[..22] } else { &wp.name };
        let h = (wp.ete_from_departure / 60.0) as u32;
        let m = (wp.ete_from_departure % 60.0) as u32;
        out += &format!("  {:8}  {:22}  {:>6.0}NM  {:>6.0}NM  {:>6}  {:02}:{:02}  {}Z  {}\n",
            wp.ident, name,
            wp.distance_from_prev_nm, wp.cumulative_nm,
            wp.altitude_ft, h, m,
            wp.eta.format("%H%M"),
            wp.phase,
        );
    }

    // 3. WEATHER
    out += &section("3. Weather");
    for (label, wx) in [("DEPARTURE", &plan.weather.departure), ("DESTINATION", &plan.weather.destination)] {
        out += &subsection(&format!("{} — {}", label, wx.icao));
        if let Some(ref metar) = wx.metar {
            out += &format!("  METAR: {}\n", metar);
        } else {
            out += "  METAR: NOT AVAILABLE\n";
        }
        if let Some(ref parsed) = wx.parsed {
            out += &format!("  Category: {}\n", parsed.flight_category);
            if let (Some(d), Some(s)) = (parsed.wind_dir, parsed.wind_speed) {
                out += &format!("  Wind    : {:03}°/{:02}kt", d, s);
                if let Some(g) = parsed.wind_gust { out += &format!("G{:02}kt", g); }
                out += "\n";
            }
            if let Some(v) = parsed.visibility { out += &format!("  Vis     : {}m\n", v); }
            if let Some(c) = parsed.ceiling { out += &format!("  Ceiling : {}ft\n", c); }
            if let Some(q) = parsed.qnh { out += &format!("  QNH     : {} hPa\n", q); }
        }
        if let Some(ref taf) = wx.taf {
            out += &format!("\n  TAF:\n");
            for line in taf.lines() {
                out += &format!("    {}\n", line);
            }
        } else {
            out += "  TAF: NOT AVAILABLE\n";
        }
        out += "\n";
    }

    out += &subsection("Active SIGMETs (European Region)");
    if plan.sigmets.is_empty() {
        out += "  NIL\n";
    } else {
        for s in &plan.sigmets {
            out += &format!("  [{}] {} — {} valid {} to {}\n", s.id, s.hazard, s.area, s.valid_from, s.valid_to);
            if !s.raw.is_empty() {
                out += &format!("    RAW: {}\n", s.raw.lines().next().unwrap_or(""));
            }
        }
    }

    // 4. FUEL
    out += &section("4. Fuel Plan (UK CAA / EASA)");
    let f = &plan.fuel;
    out += &format!("  Trip Fuel      : {:>8.1}L  ({:.0} min)\n", f.trip_fuel, f.ete_hours * 60.0);
    out += &format!("  Contingency    : {:>8.1}L  ({})\n", f.contingency_fuel,
        if plan.rules == "IFR" { "5% IFR" } else { "10% VFR" });
    out += &format!("  Alternate Fuel : {:>8.1}L\n", f.alternate_fuel);
    out += &format!("  Final Reserve  : {:>8.1}L  ({} min)\n", f.final_reserve,
        if plan.rules == "IFR" { "30" } else { "45" });
    out += &format!("  Taxi Fuel      : {:>8.1}L\n", f.taxi_fuel);
    out += &format!("  {}\n", sep('-', 40));
    out += &format!("  TOTAL REQUIRED : {:>8.1}L\n", f.total_required);
    out += &format!("  AVAILABLE      : {:>8.1}L\n", f.total_fuel);
    out += &format!("  STATUS         : {}\n",
        if f.adequate { format!("ADEQUATE (+{:.1}L)", f.extra_fuel) }
        else { format!("INSUFFICIENT (-{:.1}L DEFICIT)", f.total_required - f.total_fuel) });
    out += &format!("  Endurance      : {:.1}hrs ({:.0} min)\n", f.endurance_hours, f.endurance_hours * 60.0);
    out += &format!("  Wind Component : {:.0}kt {}\n", plan.weather.wind_component.abs(),
        if plan.weather.wind_component >= 0.0 { "HW" } else { "TW" });

    // 5. FREQUENCIES
    out += &section("5. Frequencies");
    out += &subsection(&format!("Departure — {}", plan.departure.icao));
    if plan.departure.frequencies.is_empty() {
        out += "  No frequency data — check OurAirports coverage for this airfield\n";
    } else {
        for freq in &plan.departure.frequencies {
            out += &format!("  {:12}  {:8}  {:.3} MHz\n", freq.callsign, freq.freq_type, freq.frequency);
        }
    }
    out += &subsection(&format!("Destination — {}", plan.destination.icao));
    if plan.destination.frequencies.is_empty() {
        out += "  No frequency data — check OurAirports coverage for this airfield\n";
    } else {
        for freq in &plan.destination.frequencies {
            out += &format!("  {:12}  {:8}  {:.3} MHz\n", freq.callsign, freq.freq_type, freq.frequency);
        }
    }
    out += &subsection("En-Route ATC Sectors");
    out += "  Obtain sector frequencies from UK AIP ENR 6-1 or Bottlang for your route.\n";
    out += "  Request LARS from the nearest radar unit. London Info: 124.750 MHz.\n";
    out += &subsection("Standard Frequencies");
    out += "  GUARD        121.500 MHz  Emergency — always monitor\n";
    out += "  VOLMET S     128.600 MHz  London Volmet South\n";
    out += "  VOLMET N     126.600 MHz  London Volmet North\n";
    out += "  VOLMET W     135.375 MHz  London Volmet West\n";

    // 6. ALTERNATES
    out += &section("6. Alternates");
    if plan.alternates.is_empty() {
        out += "  No alternates found within 80NM\n";
    } else {
        for (i, alt) in plan.alternates.iter().enumerate() {
            out += &format!("\n  ALTERNATE {}: {} — {}\n", i + 1, alt.airport.icao, alt.airport.name);
            out += &format!("    Distance  : {:.0} NM  ETE: {:.0} min\n", alt.distance_nm, alt.ete_min);
            out += &format!("    Fuel Req  : {:.1}L\n", alt.fuel_required);
            out += &format!("    Reason    : {}\n", alt.reason);
            if !alt.airport.runways.is_empty() {
                for rwy in &alt.airport.runways {
                    out += &format!("    Runway    : RWY {} {}ft {}\n", rwy.ident, rwy.length_ft, rwy.surface);
                }
            }
            if !alt.airport.frequencies.is_empty() {
                for freq in alt.airport.frequencies.iter().take(3) {
                    out += &format!("    Freq      : {} {:.3} MHz\n", freq.freq_type, freq.frequency);
                }
            }
        }
    }

    // 7. EMERGENCY SITES
    out += &section("7. Emergency Landing Sites (Per Phase of Flight)");
    out += "  Nearest suitable landing sites at checkpoints along route.\n";
    out += "  Glide range calculated at 10:1 L/D. Always squawk 7700 / transmit MAYDAY 121.5 MHz.\n";

    if plan.emergency_sites.is_empty() {
        out += "\n  No emergency site data — destination coordinates did not resolve\n";
    } else {
        for ep in &plan.emergency_sites {
            out += &format!("\n  ◈ CHECKPOINT {:.0}NM  Altitude: {}ft  Phase: {}\n",
                ep.distance_from_dep_nm, ep.altitude_ft, ep.phase);
            out += &format!("    Position: {:.4}°N  {:.4}°E\n", ep.latitude, ep.longitude);
            if ep.nearest_sites.is_empty() {
                out += "    No airports found within glide range or search radius.\n";
            } else {
                for site in ep.nearest_sites.iter().take(3) {
                    out += &format!("    [{:10}] {} {} — {:.1}NM / {:03}°\n",
                        site.suitability.to_string(), site.icao, site.name,
                        site.distance_nm, site.bearing as u32);
                    out += &format!("               {}\n", site.runway_info);
                    out += &format!("      ACTION:  {}\n", site.action);
                }
            }
        }
    }

    // 8. PRE-FLIGHT NOTES
    out += &section("8. Pre-Flight Notes & Warnings");
    if plan.pre_flight_notes.is_empty() {
        out += "  No significant warnings. Safe flight.\n";
    } else {
        for note in &plan.pre_flight_notes {
            out += &format!("  {}\n", note);
        }
    }

    out += "\n";
    out += &sep('═', 70);
    out += "\n  END OF BRIEFING\n";
    out += &sep('═', 70);
    out += "\n";

    out
}

pub fn print_briefing(plan: &FlightPlan, args: &PlanArgs) {
    let text = build_briefing_text(plan, args);
    print!("{}", text);
}

pub fn export_to_file(plan: &FlightPlan, args: &PlanArgs, path: &str) -> anyhow::Result<()> {
    let text = build_briefing_text(plan, args);
    fs::write(path, &text)?;
    Ok(())
}
