# FICSIT CAD - Satisfactory Factory Planner & Optimizer

An ultralight desktop CAD blueprint planner and factory auto-optimizer built in **Rust + `egui`/`eframe`**, designed to run alongside Satisfactory with near-zero idle CPU/RAM usage.

## Features
- **True `8×8 m` Foundation Grid**: Each `F(x, y)` cell matches one in-game foundation, with a `2 m` sub-grid when zoomed in and configurable snap (`1m / 2m / 4m / 8m`).
- **Satisfactory 1.0 Building Footprints & Recipes**: `Miner Mk.1`, `Smelter`, `Foundry`, `Constructor`, `Assembler`, `Splitter`, `Merger`, `Storage Container`, `Biomass Burner`, and `Power Pole Mk.1` with green input and orange output ports.
- **Orthogonal A\* Belt Router**:
  - Clicking any input or output port starts a belt immediately (using the selected belt tier, `Mk.1` by default).
  - Enforces a straight `>= 1 m` stub out of machine ports before turning.
  - Prevents belts from clipping through machines and avoids overlapping belts unless a bridge crossing makes the layout significantly more compact.
- **Factory Auto-Optimizer**:
  - Choose one or multiple target outputs (`/min`), allowed buildings, node purity, max belt tier, symmetric underclocking for minimum MW power draw, and **prioritized Overclocking (Power Shards)** (assigning shards to resource Miners first, capped by max belt, then production machines).
  - Automatically computes machine counts, clock percentages, splitters/mergers, foundations, belts, and generates a clean non-overlapping layout.
- **Inspector, Net Item Balance & Total BOM** in real time.
- **Portable JSON Blueprints** saved in `blueprints/` next to the executable.
- **Built-in Update Checker**: Checks GitHub Releases in the background on startup and displays a popup when a newer portable release is available.

## Keyboard Shortcuts
- `V`: Select / Move buildings
- `F`: Paint or erase `8×8 m` foundations (left-click places, right-click erases)
- `B`: Place building (right-click or `R` rotates 90°)
- `C`: Route conveyor belt (left-click adds waypoint / snaps to port; right-click finishes)
- `R`: Rotate selected building or placement preview by 90°
- `Del` / `Backspace`: Delete selected building or belt
- `Esc`: Cancel current belt/placement and return to **Select**
- **Mouse Wheel**: Zoom toward cursor
- **Middle Mouse Drag** (or Right Mouse Drag in Select/Build): Pan camera

## Download & Build
Portable Windows builds are published on the [Releases](https://github.com/Unai78o/satisfactory-planner/releases) page.

To run tests or compile from source:
```powershell
cargo test
cargo build --release
```
The compiled portable executable is written to `target/release/satisfactory-planner.exe`.
