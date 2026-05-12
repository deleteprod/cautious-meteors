# flight_planner

A command-line VFR/IFR flight planning tool for UK and European pilots.

## Features

- **Route generation** — great-circle route with climb/cruise/descent waypoint profile, per-leg headings, leg times, and ETAs
- **Live weather** — METAR, TAF, and SIGMET fetched from aviationweather.gov
- **Airport data** — frequencies, runways, and elevations via OurAirports (no API key needed, cached locally)
- **Fuel planning** — UK CAA / EASA rules (VFR: 10% contingency + 45 min reserve; IFR: 5% + 30 min + alternate)
- **Alternates** — nearest paved aerodromes searched automatically
- **Emergency landing sites** — nearest suitable airfields at each checkpoint with glide-range assessment and action cards
- **Interactive TUI** — full-screen tabbed display; runs in any terminal
- **Export** — formatted plain-text briefing sheet saved to any path

## Build

Requires Rust 1.75+.

```bash
cargo build --release
```

## Usage

```
flight_planner [OPTIONS] --departure <ICAO> --destination <ICAO>
```

### Options

| Flag | Short | Description | Default |
|---|---|---|---|
| `--departure` | `-d` | Departure airport ICAO | required |
| `--destination` | `-a` | Destination airport ICAO | required |
| `--departure-time` | `-t` | ETD in UTC ISO 8601 (e.g. 2024-06-15T10:00:00Z) | now |
| `--rules` | `-r` | `vfr` or `ifr` | `vfr` |
| `--aircraft` | `-c` | Aircraft type designator (e.g. TBM9, C172, PA28) | `C172` |
| `--cruise-speed` | `-s` | True airspeed in knots | `110` |
| `--cruise-altitude` | `-l` | Cruise altitude in feet | `3500` |
| `--fuel-burn` | `-f` | Fuel burn in litres/hour | `30` |
| `--total-fuel` | `-u` | Usable fuel in litres | `150` |
| `--export` | `-e` | Export briefing to text file | |
| `--no-tui` | | Skip TUI, print to stdout | |
| `--emergency-checks` | | Number of route checkpoints for emergency sites | `10` |

### Examples

```bash
# Glasgow to Prestwick, VFR, TBM 960
./flight_planner -d EGPF -a EGPK -r vfr -c TBM9 -s 310 -l 15000 -f 110 -u 1500

# IFR, export briefing sheet
./flight_planner -d EGPF -a EGLL -r ifr -c TBM9 -s 310 -l 15000 \
  -f 110 -u 1500 -e briefing_EGPF_EGLL.txt

# No TUI — pipe to less
./flight_planner -d EGHI -a EGHH -r vfr -c PA28 --no-tui | less
```

### TUI Navigation

| Key | Action |
|---|---|
| `←` / `→` / `Tab` | Switch tabs |
| `↑` / `↓` / `j` / `k` | Scroll |
| `1`–`8` | Jump to tab |
| `q` / `Esc` | Quit |

### Tabs

1. **Overview** — route summary, departure/destination weather, fuel status
2. **Route** — full waypoint log with per-leg headings, leg times, and ETAs
3. **Weather** — METAR, TAF, SIGMET
4. **Fuel** — full UK CAA breakdown with adequacy check
5. **Frequencies** — departure, destination ATC, standard UK frequencies
6. **Alternates** — nearest paved aerodromes with fuel requirements
7. **Emergency** — per-checkpoint nearest landing sites with glide-range assessment and action cards
8. **Notes** — computed warnings and standard pre-flight checks

## Data Sources

### OurAirports (airport/runway/frequency data)
No registration required. Public domain dataset updated daily.
On first run, three CSV files (~18MB total) are downloaded and cached in `~/.flight_planner/`.
Refreshed automatically every 7 days. All lookups thereafter are instant and offline.

### aviationweather.gov (weather)
No key required. Provides METAR, TAF, and SIGMET.

## Fuel Planning Rules

**VFR (UK CAA / EASA NCO.OP.125):**
- Trip fuel (wind-corrected groundspeed)
- +10% contingency
- +45 min final reserve at cruise burn

**IFR (EASA NCO.OP.130):**
- Trip fuel
- +5% contingency
- +Alternate fuel (100 NM assumed)
- +30 min final reserve

## Emergency Landing Assessment

At each checkpoint the tool:
1. Calculates glide range (10:1 L/D from current altitude)
2. Searches OurAirports within that radius
3. Ranks sites: PREFERRED (hard surface >800ft), ACCEPTABLE (grass >500ft), POSSIBLE (other)
4. Generates a per-site action card with bearing, distance, and Mayday procedure

## Architecture

```
src/
├── main.rs              — CLI parsing, orchestration
├── apis/
│   ├── weather.rs       — aviationweather.gov METAR/TAF/SIGMET
│   ├── ourairports.rs   — OurAirports CSV: airports, runways, frequencies
│   └── airports.rs      — geo types: haversine, bearing, interpolation
├── planning/
│   ├── mod.rs           — flight plan assembly
│   ├── route.rs         — waypoint generation, phase modelling, per-leg headings
│   ├── fuel.rs          — UK CAA fuel rules
│   ├── alternates.rs    — alternate search
│   └── emergency.rs     — emergency site computation
├── tui/
│   └── mod.rs           — crossterm full-screen TUI
└── export/
    └── mod.rs           — plain-text briefing generator
```
