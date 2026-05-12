//! Interactive flight planner — full-screen TUI form entry.
//! Presents a structured ncurses-style input form, validates all fields,
//! then hands off to the same planning and output pipeline as the CLI binary.

mod apis;
mod plan_args;
mod planning;
mod tui;
mod export;

use anyhow::Result;
use chrono::{DateTime, Utc, NaiveDate, NaiveDateTime};
use crossterm::{
    cursor,
    event::{self, Event, KeyCode, KeyEvent, KeyModifiers},
    execute, queue,
    style::{Attribute, Color, Print, ResetColor, SetAttribute, SetForegroundColor},
    terminal::{self, ClearType},
};
use std::io::{self, Write};
use plan_args::PlanArgs;

// ── Field definitions ────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
enum FieldKind {
    Text,
    Toggle(Vec<&'static str>),
}

#[derive(Debug, Clone)]
struct Field {
    label:      &'static str,
    hint:       &'static str,
    value:      String,
    error:      Option<String>,
    kind:       FieldKind,
    opt_idx:    usize,
}

impl Field {
    fn text(label: &'static str, hint: &'static str, default: &str) -> Self {
        Field { label, hint, value: default.to_string(), error: None,
                kind: FieldKind::Text, opt_idx: 0 }
    }
    fn toggle(label: &'static str, hint: &'static str, opts: Vec<&'static str>) -> Self {
        let v = opts[0].to_string();
        Field { label, hint, value: v, error: None,
                kind: FieldKind::Toggle(opts), opt_idx: 0 }
    }
    fn is_toggle(&self) -> bool { matches!(self.kind, FieldKind::Toggle(_)) }

    fn cycle(&mut self, forward: bool) {
        if let FieldKind::Toggle(ref opts) = self.kind {
            let n = opts.len();
            self.opt_idx = if forward {
                (self.opt_idx + 1) % n
            } else {
                (self.opt_idx + n - 1) % n
            };
            self.value = opts[self.opt_idx].to_string();
            self.error = None;
        }
    }
}

// Field indices — keep in sync with make_fields()
const F_DEP:    usize = 0;
const F_DEST:   usize = 1;
const F_DATE:   usize = 2;
const F_TIME:   usize = 3;
const F_RULES:  usize = 4;
const F_ACFT:   usize = 5;
const F_SPEED:  usize = 6;
const F_ALT:    usize = 7;
const F_BURN:   usize = 8;
const F_FUEL:   usize = 9;
const F_EMERG:  usize = 10;
const F_EXPORT: usize = 11;

fn make_fields() -> Vec<Field> {
    let now = Utc::now();
    vec![
        Field::text(  "Departure ICAO   ", "e.g. EGPH",                     ""),
        Field::text(  "Destination ICAO ", "e.g. EGLL",                     ""),
        Field::text(  "Departure Date   ", "YYYY-MM-DD (UTC)",               &now.format("%Y-%m-%d").to_string()),
        Field::text(  "Departure Time   ", "HHMM UTC  (e.g. 1030)",         &now.format("%H%M").to_string()),
        Field::toggle("Flight Rules     ", "← / Space / → to toggle",       vec!["VFR", "IFR"]),
        Field::text(  "Aircraft Type    ", "ICAO designator e.g. C172 TBM9", "C172"),
        Field::text(  "Cruise Speed     ", "knots TAS",                      "110"),
        Field::text(  "Cruise Altitude  ", "feet  (e.g. 3500 or 15000)",     "3500"),
        Field::text(  "Fuel Burn        ", "litres / hour",                  "30"),
        Field::text(  "Total Fuel       ", "litres usable",                  "150"),
        Field::text(  "Emergency Checks ", "route checkpoints  1 – 20",      "10"),
        Field::text(  "Export to file   ", "path, or leave blank",           ""),
    ]
}

// ── Validation ───────────────────────────────────────────────────────────────

fn validate(fields: &mut Vec<Field>) -> bool {
    let mut ok = true;
    for i in 0..fields.len() {
        fields[i].error = check(&fields[i], i);
        if fields[i].error.is_some() { ok = false; }
    }
    ok
}

fn check(f: &Field, idx: usize) -> Option<String> {
    let v = f.value.trim();
    match idx {
        F_DEP | F_DEST => {
            if v.is_empty() { return Some("Required".into()); }
            if v.len() < 3 || v.len() > 4 { return Some("Must be 3–4 characters".into()); }
            if !v.chars().all(|c| c.is_ascii_alphanumeric()) { return Some("Letters/digits only".into()); }
            None
        }
        F_DATE => {
            if NaiveDate::parse_from_str(v, "%Y-%m-%d").is_err() {
                Some("Use YYYY-MM-DD".into())
            } else { None }
        }
        F_TIME => {
            if v.len() != 4 || !v.chars().all(|c| c.is_ascii_digit()) {
                return Some("Use HHMM e.g. 1030".into());
            }
            let h: u32 = v[..2].parse().unwrap_or(99);
            let m: u32 = v[2..].parse().unwrap_or(99);
            if h > 23 || m > 59 { Some("Invalid time".into()) } else { None }
        }
        F_RULES  => None,
        F_ACFT   => if v.is_empty() { Some("Required".into()) } else { None },
        F_SPEED  => chk_u32(v, 30, 600, "Speed"),
        F_ALT    => chk_u32(v, 500, 60000, "Altitude"),
        F_BURN   => chk_f64(v, 1.0, 2000.0, "Fuel burn"),
        F_FUEL   => chk_f64(v, 1.0, 100000.0, "Total fuel"),
        F_EMERG  => chk_u32(v, 1, 20, "Checks"),
        F_EXPORT => None,
        _        => None,
    }
}

fn chk_u32(s: &str, lo: u32, hi: u32, name: &str) -> Option<String> {
    match s.parse::<u32>() {
        Ok(v) if v >= lo && v <= hi => None,
        Ok(_)  => Some(format!("{} must be {} – {}", name, lo, hi)),
        Err(_) => Some(format!("{}: enter a whole number", name)),
    }
}
fn chk_f64(s: &str, lo: f64, hi: f64, name: &str) -> Option<String> {
    match s.parse::<f64>() {
        Ok(v) if v >= lo && v <= hi => None,
        Ok(_)  => Some(format!("{} must be {:.0} – {:.0}", name, lo, hi)),
        Err(_) => Some(format!("{}: enter a number", name)),
    }
}

fn build_plan_args(fields: &[Field]) -> Result<(PlanArgs, DateTime<Utc>)> {
    let g = |i: usize| fields[i].value.trim().to_string();
    let date = g(F_DATE);
    let time = g(F_TIME);
    let dt_str = format!("{} {}:{}", date, &time[..2], &time[2..]);
    let naive = NaiveDateTime::parse_from_str(&dt_str, "%Y-%m-%d %H:%M")
        .map_err(|e| anyhow::anyhow!("Date/time: {}", e))?;
    let departure_time = DateTime::from_naive_utc_and_offset(naive, Utc);

    let export = {
        let p = g(F_EXPORT);
        if p.is_empty() { None } else { Some(p) }
    };

    Ok((PlanArgs {
        departure:        g(F_DEP).to_uppercase(),
        destination:      g(F_DEST).to_uppercase(),
        departure_time:   Some(departure_time.to_rfc3339()),
        rules:            g(F_RULES),
        aircraft:         g(F_ACFT).to_uppercase(),
        cruise_speed:     g(F_SPEED).parse().unwrap_or(110),
        cruise_altitude:  g(F_ALT).parse().unwrap_or(3500),
        fuel_burn:        g(F_BURN).parse().unwrap_or(30.0),
        total_fuel:       g(F_FUEL).parse().unwrap_or(150.0),
        emergency_checks: g(F_EMERG).parse().unwrap_or(10),
        export,
        no_tui: false,
    }, departure_time))
}

// ── Rendering ────────────────────────────────────────────────────────────────

const BOX_W: usize = 40;
const FORM_W: usize = 72;

fn draw(stdout: &mut impl Write, fields: &[Field], focus: usize, status: &str,
        tw: u16, th: u16) -> Result<()> {
    queue!(stdout, terminal::Clear(ClearType::All), cursor::MoveTo(0, 0))?;

    let lpad = ((tw as usize).saturating_sub(FORM_W)) / 2;
    let p = " ".repeat(lpad);

    // Each field = 3 rows (label, input, gap). Header ~5, footer ~5.
    let form_h = fields.len() * 3 + 10;
    let top_rows = ((th as usize).saturating_sub(form_h)) / 2;
    for _ in 0..top_rows { queue!(stdout, Print("\r\n"))?; }

    // ── Header ──────────────────────────────────────────────────────────────
    queue!(stdout,
        Print(&p),
        SetForegroundColor(Color::Cyan), SetAttribute(Attribute::Bold),
        Print("╔══════════════════════════════════════════════════════════════════════╗\r\n"),
        Print(&p), Print("║"),
        SetForegroundColor(Color::White),
        Print("          FLIGHT PLANNER — UK / EUROPE  ✈  INTERACTIVE             "),
        SetForegroundColor(Color::Cyan),
        Print("║\r\n"),
        Print(&p),
        Print("╚══════════════════════════════════════════════════════════════════════╝\r\n"),
        SetAttribute(Attribute::Reset), Print("\r\n"),
    )?;

    // ── Fields ───────────────────────────────────────────────────────────────
    for (i, f) in fields.iter().enumerate() {
        let focused = i == focus;

        // Label line
        queue!(stdout, Print(&p))?;
        if focused {
            queue!(stdout, SetForegroundColor(Color::Yellow), SetAttribute(Attribute::Bold),
                   Print("▶ "), SetAttribute(Attribute::Reset),
                   SetForegroundColor(Color::Yellow), Print(f.label))?;
        } else {
            queue!(stdout, SetForegroundColor(if f.error.is_some() { Color::Red } else { Color::Grey }),
                   Print("  "), Print(f.label))?;
        }
        queue!(stdout, SetForegroundColor(Color::DarkGrey), SetAttribute(Attribute::Italic),
               Print(format!("  {}", f.hint)), SetAttribute(Attribute::Reset), Print("\r\n"))?;

        // Input line
        queue!(stdout, Print(&p), Print("  "))?;

        if f.is_toggle() {
            if let FieldKind::Toggle(ref opts) = f.kind {
                for (oi, opt) in opts.iter().enumerate() {
                    if oi == f.opt_idx {
                        queue!(stdout, SetForegroundColor(Color::Black),
                               Print("\x1b[43m"), // yellow background
                               SetAttribute(Attribute::Bold),
                               Print(format!(" {} ", opt)),
                               Print("\x1b[0m"),
                               ResetColor)?;
                    } else {
                        queue!(stdout, SetForegroundColor(Color::DarkGrey),
                               Print(format!("  {}  ", opt)), ResetColor)?;
                    }
                }
            }
        } else {
            let disp = clip(&f.value, BOX_W - 2);
            if focused {
                queue!(stdout, SetForegroundColor(Color::White),
                       Print(format!("┌{:─<w$}┐\r\n", "", w = BOX_W)),
                       Print(&p), Print("  "),
                       Print("│ "), SetAttribute(Attribute::Bold),
                       Print(format!("{:<w$}", disp, w = BOX_W - 2)),
                       SetAttribute(Attribute::Reset), SetForegroundColor(Color::White),
                       Print("│\r\n"),
                       Print(&p), Print("  "),
                       Print(format!("└{:─<w$}┘", "", w = BOX_W)))?;
            } else {
                let col = if f.error.is_some() { Color::Red } else { Color::DarkGrey };
                queue!(stdout, SetForegroundColor(col),
                       Print(format!("  {:<w$}", disp, w = BOX_W)))?;
            }
        }

        // Error annotation
        if let Some(ref e) = f.error {
            queue!(stdout, SetForegroundColor(Color::Red),
                   Print(format!("  ⚠ {}", e)), ResetColor)?;
        }
        queue!(stdout, ResetColor, Print("\r\n"))?;
    }

    // ── Status / keymap ───────────────────────────────────────────────────────
    queue!(stdout, Print("\r\n"), Print(&p))?;
    if !status.is_empty() {
        queue!(stdout, SetForegroundColor(Color::Red), SetAttribute(Attribute::Bold),
               Print(format!("  ⚠  {}", status)), SetAttribute(Attribute::Reset), ResetColor,
               Print("\r\n"), Print(&p))?;
    }
    queue!(stdout, Print("\r\n"), Print(&p),
           SetForegroundColor(Color::DarkGrey),
           Print("  ↑ / ↓  Navigate    ← Space →  Toggle    Tab  Next    Enter  Plan"),
           Print("\r\n"), Print(&p),
           Print("  Ctrl+C  Quit"),
           ResetColor, Print("\r\n"))?;

    // Place cursor at end of text in focused text field
    if focus < fields.len() && !fields[focus].is_toggle() {
        let field_row = top_rows as u16 + 4 // header rows
            + focus as u16 * 3 + 1;         // label + input
        let col = lpad as u16 + 2 + 2;      // left_pad + "  " + "│ "
        let vlen = fields[focus].value.len().min(BOX_W - 2) as u16;
        queue!(stdout, cursor::MoveTo(col + vlen, field_row), cursor::Show)?;
    } else {
        queue!(stdout, cursor::Hide)?;
    }

    stdout.flush()?;
    Ok(())
}

fn clip(s: &str, max: usize) -> String {
    if s.len() <= max { s.to_string() }
    else { format!("…{}", &s[s.len().saturating_sub(max - 1)..]) }
}

// ── Event loop ───────────────────────────────────────────────────────────────

fn run_form() -> Result<Option<(PlanArgs, DateTime<Utc>)>> {
    let mut stdout = io::stdout();
    terminal::enable_raw_mode()?;
    execute!(stdout, terminal::EnterAlternateScreen, cursor::Hide)?;

    let mut fields = make_fields();
    let mut focus  = 0usize;
    let mut status = String::new();
    let n = fields.len();

    let result = loop {
        let (tw, th) = terminal::size().unwrap_or((120, 40));
        draw(&mut stdout, &fields, focus, &status, tw, th)?;

        let ev = match event::read() {
            Ok(e) => e,
            Err(_) => break None,
        };

        status.clear();

        match ev {
            Event::Key(KeyEvent { code, modifiers, .. }) => match (code, modifiers) {
                (KeyCode::Char('c'), KeyModifiers::CONTROL) |
                (KeyCode::Esc, _) => break None,

                (KeyCode::Up, _) | (KeyCode::BackTab, _) => {
                    fields[focus].error = check(&fields[focus], focus);
                    focus = focus.saturating_sub(1);
                }
                (KeyCode::Down, _) | (KeyCode::Tab, _) => {
                    fields[focus].error = check(&fields[focus], focus);
                    focus = (focus + 1).min(n - 1);
                }

                // Toggle navigation
                (KeyCode::Left, _) if fields[focus].is_toggle()  => fields[focus].cycle(false),
                (KeyCode::Right, _) if fields[focus].is_toggle() => fields[focus].cycle(true),
                (KeyCode::Char(' '), _) if fields[focus].is_toggle() => fields[focus].cycle(true),

                // Text editing
                (KeyCode::Char(c), KeyModifiers::NONE) |
                (KeyCode::Char(c), KeyModifiers::SHIFT) if !fields[focus].is_toggle() => {
                    fields[focus].value.push(c);
                    fields[focus].error = None;
                }
                (KeyCode::Backspace, _) if !fields[focus].is_toggle() => {
                    fields[focus].value.pop();
                    fields[focus].error = None;
                }

                // Submit
                (KeyCode::Enter, _) => {
                    if validate(&mut fields) {
                        match build_plan_args(&fields) {
                            Ok(result) => break Some(result),
                            Err(e)     => status = e.to_string(),
                        }
                    } else {
                        focus = fields.iter().position(|f| f.error.is_some()).unwrap_or(0);
                        status = "Please correct the highlighted fields.".to_string();
                    }
                }
                _ => {}
            },
            Event::Resize(_, _) => {}
            _ => {}
        }
    };

    execute!(stdout, terminal::LeaveAlternateScreen, cursor::Show)?;
    terminal::disable_raw_mode()?;
    Ok(result)
}

// ── Entry point ───────────────────────────────────────────────────────────────

#[tokio::main]
async fn main() -> Result<()> {
    let Some((args, departure_time)) = run_form()? else {
        return Ok(());
    };

    // Switch back to normal terminal and print progress
    println!("\x1b[1;36m╔══════════════════════════════════════════════════════╗\x1b[0m");
    println!("\x1b[1;36m║          FLIGHT PLANNER — UK/EUROPE EDITION          ║\x1b[0m");
    println!("\x1b[1;36m╚══════════════════════════════════════════════════════╝\x1b[0m");
    println!();
    println!("  Route    : {} → {}", args.departure, args.destination);
    println!("  Rules    : {}", args.rules);
    println!("  Aircraft : {} @ {}kt, {}ft", args.aircraft, args.cruise_speed, args.cruise_altitude);
    println!("  ETD      : {}", departure_time.format("%Y-%m-%d %H:%MZ"));
    println!();
    println!("  Fetching data...");
    println!();

    let plan = planning::build_flight_plan(&args, departure_time).await?;

    if args.export.is_none() {
        if crossterm::terminal::is_raw_mode_enabled().unwrap_or(false) {
            tui::run_tui(&plan, &args).await?;
        } else {
            tui::run_tui(&plan, &args).await?;
        }
    } else {
        export::print_briefing(&plan, &args);
    }

    if let Some(ref export_path) = args.export {
        export::export_to_file(&plan, &args, export_path)?;
        println!("\n  Briefing exported to: {}", export_path);
    }

    Ok(())
}
