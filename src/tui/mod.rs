//! Terminal UI using raw crossterm — no ratatui dependency.
//! Renders a full-screen paged briefing with tab navigation.

use anyhow::Result;
use crossterm::{
    cursor,
    event::{self, Event, KeyCode, KeyEvent},
    execute, queue,
    style::{Attribute, Color, Print, ResetColor, SetAttribute, SetForegroundColor},
    terminal::{self, ClearType},
};
use std::io::{self, Write};
use crate::{plan_args::PlanArgs, planning::FlightPlan};

const TABS: &[&str] = &[
    "1:Overview", "2:Route", "3:Weather", "4:Fuel",
    "5:Frequencies", "6:Alternates", "7:Emergency", "8:Notes",
];

struct Tui {
    tab: usize,
    scroll: usize,
    width: u16,
    height: u16,
}

impl Tui {
    fn new() -> Result<Self> {
        let (w, h) = terminal::size()?;
        Ok(Tui { tab: 0, scroll: 0, width: w, height: h })
    }

    fn next_tab(&mut self) { self.tab = (self.tab + 1) % TABS.len(); self.scroll = 0; }
    fn prev_tab(&mut self) { self.tab = self.tab.saturating_sub(1); self.scroll = 0; }
    fn jump_tab(&mut self, n: usize) { if n < TABS.len() { self.tab = n; self.scroll = 0; } }
    fn scroll_down(&mut self, lines: &[String]) {
        let max = lines.len().saturating_sub(self.content_height() as usize);
        self.scroll = (self.scroll + 1).min(max);
    }
    fn scroll_up(&mut self) { self.scroll = self.scroll.saturating_sub(1); }
    fn content_height(&self) -> u16 { self.height.saturating_sub(5) } // header(2)+tabs(1)+status(2)
}

pub async fn run_tui(plan: &FlightPlan, args: &PlanArgs) -> Result<()> {
    let mut stdout = io::stdout();
    terminal::enable_raw_mode()?;
    execute!(stdout, terminal::EnterAlternateScreen, cursor::Hide)?;

    let mut tui = Tui::new()?;
    let result = run_loop(&mut tui, &mut stdout, plan, args);

    execute!(stdout, terminal::LeaveAlternateScreen, cursor::Show)?;
    terminal::disable_raw_mode()?;
    result
}

fn run_loop(tui: &mut Tui, stdout: &mut impl Write, plan: &FlightPlan, args: &PlanArgs) -> Result<()> {
    loop {
        let lines = build_tab_lines(tui.tab, plan, args);
        render(tui, stdout, &lines, plan)?;

        match event::read()? {
            Event::Key(KeyEvent { code, .. }) => match code {
                KeyCode::Char('q') | KeyCode::Esc => break,
                KeyCode::Right | KeyCode::Tab  => tui.next_tab(),
                KeyCode::Left | KeyCode::BackTab => tui.prev_tab(),
                KeyCode::Down | KeyCode::Char('j') => tui.scroll_down(&lines),
                KeyCode::Up   | KeyCode::Char('k') => tui.scroll_up(),
                KeyCode::Char('1') => tui.jump_tab(0),
                KeyCode::Char('2') => tui.jump_tab(1),
                KeyCode::Char('3') => tui.jump_tab(2),
                KeyCode::Char('4') => tui.jump_tab(3),
                KeyCode::Char('5') => tui.jump_tab(4),
                KeyCode::Char('6') => tui.jump_tab(5),
                KeyCode::Char('7') => tui.jump_tab(6),
                KeyCode::Char('8') => tui.jump_tab(7),
                _ => {}
            },
            Event::Resize(w, h) => { tui.width = w; tui.height = h; }
            _ => {}
        }
    }
    Ok(())
}

fn render(tui: &Tui, stdout: &mut impl Write, lines: &[String], plan: &FlightPlan) -> Result<()> {
    queue!(stdout, terminal::Clear(ClearType::All), cursor::MoveTo(0, 0))?;

    // Header bar
    let header = format!(
        " ✈  FLIGHT PLANNER   {} → {}   {}   {}   {}ft",
        plan.departure.icao, plan.destination.icao,
        plan.rules, plan.aircraft, plan.cruise_altitude,
    );
    queue!(
        stdout,
        SetForegroundColor(Color::White),
        SetAttribute(Attribute::Bold),
        Print(truncate(&header, tui.width as usize)),
        SetAttribute(Attribute::Reset),
        Print("\r\n"),
        SetForegroundColor(Color::DarkGrey),
        Print("─".repeat(tui.width as usize)),
        Print("\r\n"),
    )?;

    // Tab bar
    for (i, tab) in TABS.iter().enumerate() {
        if i == tui.tab {
            queue!(stdout,
                SetForegroundColor(Color::Yellow),
                SetAttribute(Attribute::Bold),
                Print(format!("[{}] ", tab)),
                SetAttribute(Attribute::Reset),
            )?;
        } else {
            queue!(stdout,
                SetForegroundColor(Color::DarkGrey),
                Print(format!(" {}  ", tab)),
            )?;
        }
    }
    queue!(stdout, ResetColor, Print("\r\n"))?;

    // Content
    let content_h = tui.content_height() as usize;
    let visible = lines.iter().skip(tui.scroll).take(content_h);
    for line in visible {
        let rendered = render_line(line, tui.width as usize);
        for chunk in rendered {
            queue!(stdout, Print(chunk))?;
        }
        queue!(stdout, Print("\r\n"))?;
    }

    // Pad remaining lines
    let shown = lines.len().saturating_sub(tui.scroll).min(content_h);
    for _ in shown..content_h {
        queue!(stdout, Print("\r\n"))?;
    }

    // Status bar
    let total = lines.len();
    let status = format!(
        " ←/→ Tabs  ↑/↓ Scroll  1-8 Jump  q Quit   Line {}/{}",
        (tui.scroll + 1).min(total), total
    );
    queue!(stdout,
        SetForegroundColor(Color::DarkGrey),
        Print("─".repeat(tui.width as usize)),
        Print("\r\n"),
        SetForegroundColor(Color::Grey),
        Print(truncate(&status, tui.width as usize)),
        ResetColor,
    )?;

    stdout.flush()?;
    Ok(())
}

/// Simple markup: lines starting with "##" are cyan+bold, "!!" are red, "**" are yellow
fn render_line(line: &str, width: usize) -> Vec<String> {
    let line = &truncate(line, width);
    if let Some(rest) = line.strip_prefix("##") {
        vec![
            format!("\x1b[1;36m{}\x1b[0m", rest),
        ]
    } else if let Some(rest) = line.strip_prefix("!!") {
        vec![format!("\x1b[1;31m{}\x1b[0m", rest)]
    } else if let Some(rest) = line.strip_prefix("**") {
        vec![format!("\x1b[1;33m{}\x1b[0m", rest)]
    } else if let Some(rest) = line.strip_prefix(">>") {
        vec![format!("\x1b[32m{}\x1b[0m", rest)]
    } else if let Some(rest) = line.strip_prefix("@@") {
        vec![format!("\x1b[90m{}\x1b[0m", rest)]
    } else {
        vec![line.to_string()]
    }
}

fn truncate(s: &str, width: usize) -> String {
    if width == 0 { return String::new(); }
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= width { s.to_string() }
    else { chars[..width].iter().collect() }
}

// ─── Tab content builders ──────────────────────────────────────────────────

fn sec(title: &str) -> String { format!("##\n##  ─── {}\n", title.to_uppercase()) }
fn kv(key: &str, val: &str) -> String { format!("    {:22}{}", key, val) }
fn note(s: &str) -> String { format!("**  {}", s) }
fn warn(s: &str) -> String { format!("!!  {}", s) }
fn dim(s: &str) -> String { format!("@@  {}", s) }
fn ok(s: &str) -> String { format!(">>  {}", s) }
fn blank() -> String { String::new() }

fn build_tab_lines(tab: usize, plan: &FlightPlan, _args: &PlanArgs) -> Vec<String> {
    match tab {
        0 => tab_overview(plan),
        1 => tab_route(plan),
        2 => tab_weather(plan),
        3 => tab_fuel(plan),
        4 => tab_frequencies(plan),
        5 => tab_alternates(plan),
        6 => tab_emergency(plan),
        7 => tab_notes(plan),
        _ => vec![],
    }
}

fn tab_overview(plan: &FlightPlan) -> Vec<String> {
    let mut v = vec![blank()];
    v.push(sec("Flight Details"));
    v.push(kv("Departure:", &format!("{} — {}", plan.departure.icao, plan.departure.name)));
    v.push(kv("Destination:", &format!("{} — {}", plan.destination.icao, plan.destination.name)));
    v.push(kv("ETD:", &plan.departure_time.format("%Y-%m-%d %H:%MZ").to_string()));
    v.push(kv("ETE:", &plan.route.format_ete()));
    v.push(kv("ETA:", &plan.route.eta.format("%H:%MZ").to_string()));
    v.push(kv("Distance:", &format!("{:.0} NM", plan.route.total_distance_nm)));
    v.push(kv("Track:", &format!("{:.0}°T", plan.route.track_deg)));
    v.push(kv("Rules:", &plan.rules));
    v.push(kv("Aircraft:", &plan.aircraft));
    v.push(kv("Cruise Speed:", &format!("{} kt TAS", plan.cruise_speed)));
    v.push(kv("Cruise Altitude:", &format!("{}ft", plan.cruise_altitude)));

    v.push(blank());
    v.push(sec("Departure Weather"));
    let dep = &plan.weather.departure;
    if let Some(ref p) = dep.parsed {
        let cat = p.flight_category.to_string();
        let cat_line = match cat.as_str() {
            "VFR"  => ok(&format!("Category: {}", cat)),
            "MVFR" => note(&format!("Category: {}", cat)),
            _      => warn(&format!("Category: {}", cat)),
        };
        v.push(cat_line);
        if let (Some(d), Some(s)) = (p.wind_dir, p.wind_speed) {
            let gust = p.wind_gust.map(|g| format!("G{:02}", g)).unwrap_or_default();
            v.push(kv("Wind:", &format!("{:03}°/{:02}{}kt", d, s, gust)));
        }
        if let Some(vis) = p.visibility { v.push(kv("Visibility:", &format!("{}m", vis))); }
        if let Some(c) = p.ceiling { v.push(kv("Ceiling:", &format!("{}ft", c))); }
        if let Some(q) = p.qnh { v.push(kv("QNH:", &format!("{} hPa", q))); }
    }
    match &dep.metar {
        Some(m) => v.push(dim(&format!("METAR: {}", m.lines().next().unwrap_or("")))),
        None    => v.push(dim("METAR: not available")),
    }

    v.push(blank());
    v.push(sec("Destination Weather"));
    let dest = &plan.weather.destination;
    if let Some(ref p) = dest.parsed {
        let cat = p.flight_category.to_string();
        let cat_line = match cat.as_str() {
            "VFR"  => ok(&format!("Category: {}", cat)),
            "MVFR" => note(&format!("Category: {}", cat)),
            _      => warn(&format!("Category: {}", cat)),
        };
        v.push(cat_line);
    }
    match &dest.metar {
        Some(m) => v.push(dim(&format!("METAR: {}", m.lines().next().unwrap_or("")))),
        None    => v.push(dim("METAR: not available")),
    }

    v.push(blank());
    v.push(sec("Fuel Summary"));
    let f = &plan.fuel;
    v.push(kv("Required:", &format!("{:.1}L", f.total_required)));
    v.push(kv("Available:", &format!("{:.1}L", f.total_fuel)));
    if f.adequate {
        v.push(ok(&format!("Status: ADEQUATE  (+{:.1}L extra)", f.extra_fuel)));
    } else {
        v.push(warn(&format!("Status: INSUFFICIENT  (-{:.1}L deficit)", f.total_required - f.total_fuel)));
    }
    v
}

fn tab_route(plan: &FlightPlan) -> Vec<String> {
    let mut v = vec![blank()];
    v.push(sec("Route Log"));
    // Header: IDENT | HDG | DIST | LEG T | CUM | ALT | ETE | ETA | PHASE
    v.push(dim(&format!("  {:8}  {:>5}  {:>7}  {:>6}  {:>7}  {:>7}  {:>5}  {:>5}  {}",
        "IDENT", "HDG°T", "DIST", "LEG T", "CUM NM", "ALT FT", "ETE", "ETA", "PHASE")));
    v.push(dim(&format!("  {}", "─".repeat(78))));

    let wps = &plan.route.waypoints;
    for (i, wp) in wps.iter().enumerate() {

        // Leg time = difference from previous waypoint's ETE
        let leg_min = if i == 0 {
            0.0
        } else {
            wp.ete_from_departure - wps[i - 1].ete_from_departure
        };
        let leg_h = (leg_min / 60.0) as u32;
        let leg_m = (leg_min % 60.0) as u32;
        let leg_str = if i == 0 {
            "  —  ".to_string()
        } else if leg_h > 0 {
            format!("{:02}:{:02}", leg_h, leg_m)
        } else {
            format!("  {:02}m", leg_m)
        };

        // Cumulative ETE
        let cum_h = (wp.ete_from_departure / 60.0) as u32;
        let cum_m = (wp.ete_from_departure % 60.0) as u32;

        // Heading to next (blank on last waypoint)
        let hdg_str = if i + 1 < wps.len() {
            format!("{:03}°", wp.bearing_to_next as u32)
        } else {
            "  —  ".to_string()
        };

        let phase_tag = match wp.phase {
            crate::planning::route::FlightPhase::Climb   => "**",
            crate::planning::route::FlightPhase::Cruise  => ">>",
            crate::planning::route::FlightPhase::Descent => "**",
            _ => "  ",
        };

        v.push(format!("{}  {:8}  {:>5}  {:>6.0}NM  {:>5}  {:>6.0}NM  {:>6}ft  {:02}:{:02}  {}Z  {}",
            phase_tag, wp.ident, hdg_str,
            wp.distance_from_prev_nm, leg_str,
            wp.cumulative_nm, wp.altitude_ft,
            cum_h, cum_m,
            wp.eta.format("%H%M"),
            wp.phase,
        ));
    }

    v.push(blank());
    v.push(sec("Cruise Profile"));
    v.push(kv("Track:", &format!("{:.0}°T", plan.route.track_deg)));
    v.push(kv("Cruise TAS:", &format!("{} kt", plan.cruise_speed)));
    let wc = plan.weather.wind_component;
    let gs = plan.cruise_speed as f64 - wc;
    let wc_str = if wc >= 0.0 {
        format!("{:.0}kt headwind — GS {:.0}kt", wc, gs)
    } else {
        format!("{:.0}kt tailwind — GS {:.0}kt", wc.abs(), gs)
    };
    v.push(kv("Wind:", &wc_str));
    v.push(kv("ISA Deviation:", &format!("{:+.0}°C", plan.weather.temperature_deviation)));
    v
}

fn tab_weather(plan: &FlightPlan) -> Vec<String> {
    let mut v = vec![blank()];
    for (label, wx) in [("DEPARTURE", &plan.weather.departure), ("DESTINATION", &plan.weather.destination)] {
        v.push(sec(&format!("{} — {}", label, wx.icao)));
        match &wx.metar {
            Some(m) => { for l in m.lines().take(3) { v.push(format!("  {}", l)); } }
            None    => { v.push(dim("  METAR not available")); }
        }
        v.push(blank());
        match &wx.taf {
            Some(t) => {
                v.push(kv("TAF:", ""));
                for l in t.lines().take(10) { v.push(format!("@@    {}", l)); }
            }
            None => { v.push(dim("  TAF not available")); }
        }
        v.push(blank());
    }

    v.push(sec("Active SIGMETs (European Region)"));
    if plan.sigmets.is_empty() {
        v.push(ok("  NIL — no SIGMETs active"));
    } else {
        for s in &plan.sigmets {
            v.push(warn(&format!("[{}] {} — {} valid {} to {}",
                s.id, s.hazard, s.area, s.valid_from, s.valid_to)));
            if !s.raw.is_empty() {
                v.push(dim(&format!("  {}", s.raw.lines().next().unwrap_or(""))));
            }
        }
    }
    v
}

fn tab_fuel(plan: &FlightPlan) -> Vec<String> {
    let f = &plan.fuel;
    let mut v = vec![blank()];
    v.push(sec("Fuel Plan — UK CAA / EASA GA Rules"));
    v.push(kv("Trip Fuel:", &format!("{:.1}L  ({:.0} min)", f.trip_fuel, f.ete_hours * 60.0)));
    let cont_label = if plan.rules == "IFR" { "5% IFR" } else { "10% VFR" };
    v.push(kv("Contingency:", &format!("{:.1}L  ({})", f.contingency_fuel, cont_label)));
    v.push(kv("Alternate Fuel:", &format!("{:.1}L", f.alternate_fuel)));
    let res_min = if plan.rules == "IFR" { "30" } else { "45" };
    v.push(kv("Final Reserve:", &format!("{:.1}L  ({} min)", f.final_reserve, res_min)));
    v.push(kv("Taxi Fuel:", &format!("{:.1}L  (10 min)", f.taxi_fuel)));
    v.push(dim(&format!("  {}", "─".repeat(40))));
    v.push(kv("TOTAL REQUIRED:", &format!("{:.1}L", f.total_required)));
    v.push(kv("AVAILABLE:", &format!("{:.1}L", f.total_fuel)));
    if f.adequate {
        v.push(ok(&format!("STATUS: ADEQUATE  (+{:.1}L / +{:.0}min extra)",
            f.extra_fuel,
            f.extra_fuel / (f.trip_fuel / (f.ete_hours * 60.0).max(1.0)))));
    } else {
        v.push(warn(&format!("STATUS: INSUFFICIENT  ({:.1}L DEFICIT)", f.total_required - f.total_fuel)));
    }
    v.push(blank());
    v.push(kv("Endurance:", &format!("{:.1}hrs ({:.0} min)", f.endurance_hours, f.endurance_hours * 60.0)));
    let wc = plan.weather.wind_component;
    v.push(kv("Wind:", &if wc >= 0.0 { format!("{:.0}kt HW — burns more fuel", wc) }
                         else { format!("{:.0}kt TW — burns less fuel", wc.abs()) }));
    v
}

fn tab_frequencies(plan: &FlightPlan) -> Vec<String> {
    let mut v = vec![blank()];

    for (label, apt) in [("DEPARTURE", &plan.departure), ("DESTINATION", &plan.destination)] {
        v.push(sec(&format!("{} Frequencies — {}", label, apt.icao)));
        if apt.frequencies.is_empty() {
            v.push(dim("  No frequency data — check OurAirports coverage for this airfield"));
        } else {
            for f in &apt.frequencies {
                v.push(format!("**  {:14} {:10}  {:.3} MHz", f.callsign, f.freq_type, f.frequency));
            }
        }
        v.push(blank());
    }

    v.push(sec("En-Route ATC Sectors"));
    v.push(dim("  Obtain sector frequencies from UK AIP ENR 6-1 or Bottlang for your route."));
    v.push(dim("  Request LARS from the nearest radar unit. London Info: 124.750 MHz."));

    v.push(blank());
    v.push(sec("Standard Frequencies (UK)"));
    let stds = [
        ("GUARD",     "121.500", "Emergency — always monitor"),
        ("DISTRESS",  "121.500", "Mayday / Pan-Pan initial call"),
        ("VOLMET S",  "128.600", "London Volmet South"),
        ("VOLMET N",  "126.600", "London Volmet North"),
        ("VOLMET W",  "135.375", "London Volmet West & N Ireland"),
        ("VOLMET SC", "125.725", "Scottish Volmet"),
        ("FIS ENG",   "124.750", "Scottish Flight Information"),
        ("FIS SCO",   "119.875", "Scottish FIS North"),
    ];
    for (name, freq, note_text) in &stds {
        v.push(format!("  {:12}  {:10}  {}", name, freq, note_text));
    }
    v
}

fn tab_alternates(plan: &FlightPlan) -> Vec<String> {
    let mut v = vec![blank()];
    v.push(sec("Suggested Alternates"));

    if plan.alternates.is_empty() {
        v.push(dim("  No alternates found within 80NM — destination coordinates may not have resolved"));
    } else {
        for (i, alt) in plan.alternates.iter().enumerate() {
            v.push(format!("##  ┌─ ALTERNATE {} ──────────────────────────────────────", i + 1));
            v.push(kv("  Aerodrome:", &format!("{} — {}", alt.airport.icao, alt.airport.name)));
            v.push(kv("  Distance:", &format!("{:.0} NM", alt.distance_nm)));
            v.push(kv("  ETE:", &format!("{:.0} min", alt.ete_min)));
            v.push(kv("  Fuel Required:", &format!("{:.1}L", alt.fuel_required)));
            v.push(kv("  Reason:", &alt.reason));
            if !alt.airport.runways.is_empty() {
                let rwys: Vec<String> = alt.airport.runways.iter()
                    .map(|r| format!("RWY {} {}ft {}", r.ident, r.length_ft, r.surface))
                    .collect();
                v.push(kv("  Runways:", &rwys.join(" / ")));
            }
            if !alt.airport.frequencies.is_empty() {
                let freqs: Vec<String> = alt.airport.frequencies.iter()
                    .filter(|f| ["TOWER","APPROACH","RADIO","INFO"].contains(&f.freq_type.as_str()))
                    .take(3)
                    .map(|f| format!("{} {:.3}", f.freq_type, f.frequency))
                    .collect();
                if !freqs.is_empty() { v.push(kv("  Frequencies:", &freqs.join("  "))); }
            }
            v.push(blank());
        }
    }

    v.push(sec("Approaches at Destination"));
    if plan.destination.runways.is_empty() {
        v.push(dim("  No runway data available — check OurAirports coverage for this airfield"));
    } else {
        for rwy in &plan.destination.runways {
            if let Some(freq) = rwy.ils_freq {
                v.push(ok(&format!("  ILS RWY {}  —  {:.2} MHz  {}ft  {}",
                    rwy.ident, freq, rwy.length_ft, rwy.surface)));
            } else {
                v.push(format!("  RNAV/VISUAL RWY {}  —  {}ft  {}", rwy.ident, rwy.length_ft, rwy.surface));
            }
        }
    }
    v
}

fn tab_emergency(plan: &FlightPlan) -> Vec<String> {
    let mut v = vec![blank()];
    v.push(sec("Emergency Landing Sites — Per Route Checkpoint"));
    v.push(dim("  Glide ratio estimated 10:1. Squawk 7700. Transmit MAYDAY on 121.5 MHz."));
    v.push(blank());

    if plan.emergency_sites.is_empty() {
        v.push(dim("  No emergency site data — destination coordinates did not resolve"));
    } else {
        for ep in &plan.emergency_sites {
            v.push(format!("##  ◈  {:.0}NM  Alt: {}ft  Phase: {}  ({:.4}°N {:.4}°E)",
                ep.distance_from_dep_nm, ep.altitude_ft, ep.phase,
                ep.latitude, ep.longitude));

            if ep.nearest_sites.is_empty() {
                v.push(warn("    No airports found within search radius or glide range."));
            } else {
                for site in ep.nearest_sites.iter().take(3) {
                    let suit = site.suitability.to_string();
                    let prefix = match site.suitability {
                        crate::planning::emergency::Suitability::Preferred  => ">>",
                        crate::planning::emergency::Suitability::Acceptable => "**",
                        crate::planning::emergency::Suitability::Possible   => "!!",
                    };
                    v.push(format!("{}  [{:10}]  {} {}  —  {:.1}NM  {:03}°",
                        prefix, suit, site.icao, site.name,
                        site.distance_nm, site.bearing as u32));
                    v.push(dim(&format!("               {}", site.runway_info)));
                    v.push(note(&format!("    ACTION: {}", site.action)));
                }
            }
            v.push(blank());
        }
    }
    v
}

fn tab_notes(plan: &FlightPlan) -> Vec<String> {
    let mut v = vec![blank()];
    v.push(sec("Pre-Flight Notes & Warnings"));

    if plan.pre_flight_notes.is_empty() {
        v.push(ok("  No significant warnings. Have a safe flight."));
    } else {
        for n in &plan.pre_flight_notes {
            if n.contains('⚠') {
                v.push(warn(&format!("  {}", n)));
            } else {
                v.push(note(&format!("  {}", n)));
            }
            v.push(blank());
        }
    }

    v.push(blank());
    v.push(sec("Standard Pre-Flight Checks"));
    let checks = [
        "□  NOTAMs checked — departure, en-route, destination, alternates",
        "□  AIP SUPs reviewed for route",
        "□  SIGMET / AIRMET actioned",
        "□  TFRs / Restricted / Danger Areas verified for route",
        "□  Aircraft documents: C of A, C of R, radio licence, insurance",
        "□  Pilot documents: licence, medical, logbook",
        "□  Weight & balance calculated within CG envelope",
        "□  Performance: take-off, en-route, landing (density altitude adjusted)",
        "□  Transponder: code assigned or squawk VFR 7000 (UK standard)",
        "□  Flight plan filed via AFPEX / NATS if required (IFR mandatory)",
        "□  ATIS obtained before taxi",
        "□  Emergency equipment on board and serviceable",
        "□  Alternate confirmed VMC/IMC capable as required",
    ];
    for c in &checks {
        v.push(format!("  {}", c));
    }
    v
}
