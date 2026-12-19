# FICSIT CAD - Satisfactory Factory Planner & Optimizer

An ultralight desktop CAD blueprint planner and factory auto-optimizer built in **Rust + `egui`/`eframe`**, designed to run alongside Satisfactory with near-zero idle CPU/RAM usage.

## Features
- **True `8×8 m` Foundation Grid**: Each `F(x, y)` cell matches one in-game foundation, with a `2 m` sub-grid when zoomed in and configurable snap (`1m / 2m / 4m / 8m`).
- **Full Satisfactory 1.0 Buildings & Recipes**:
  - **Extraction**: `Miner Mk.1 / Mk.2 / Mk.3`, `Water Extractor`, `Oil Extractor`, `Resource Well Pressurizer`, `Resource Well Extractor`.
  - **Production**: `Smelter`, `Foundry`, `Constructor`, `Assembler`, `Manufacturer`, `Packager`, `Refinery`, `Blender`, `Particle Accelerator`, `Converter`, `Quantum Encoder`.
  - **Belt & Pipe Logistics**: `Conveyor Splitter`, `Conveyor Merger`, `Storage Container`, `Industrial Storage Container`, `Pipeline Junction Cross`, `Pipeline Pump Mk.1 / Mk.2`, `Fluid Buffer`, `Industrial Fluid Buffer`, plus `Biomass Burner` and `Power Pole Mk.1`.
- **Conveyor Belts (`Mk.1`–`Mk.6`) & Pipelines (`Mk.1` / `Mk.2`)**:
  - Distinct visual styles: solid belts with tier chevrons (`>`–`>>>`) and metallic tubular pipes with specular sheen, flange rings, and hollow ring flange ports.
  - **Real-Time Flow Simulator**: Animated mini item icons moving along belts (scaled by belt speed & load) and animated fluid slugs with fluid icons flowing through pipes, with `Flow Sim: ON/OFF` and `0.5x / 1x / 2x` speed controls in the toolbar.
  - Clicking any belt or pipe port starts routing immediately with a straight `>= 1 m` stub before turning.
  - **Wokwi-style live editing**: moving or rotating buildings keeps connected belts & pipes attached, drag any segment to slide, double-click to add a bend, or drag endpoints to reconnect.
  - Optional strict **0-overlap planar mode** (uncheck *Allow conveyor/pipe overlap & bridges*) to force flat non-crossing layouts with `0` bridges and `0` stacked overlaps even on mega-factories (e.g., `20/m Neural-Quantum Processor`).
- **Factory Auto-Optimizer & Searchable Material Picker**:
  - Searchable, category-filtered **Target Material Picker** with **official Satisfactory 1.0 icons** (downloaded on demand in the background and cached locally in `icons/` next to the `.exe`), plus `Shift+Click` multi-add.
  - **Layout Modes**: Choose between **Square (Compact Grid)**, **Horizontal (Wide)**, and **Vertical (Tall)** factory layouts, with full rectangular foundation coverage and smooth zoomed-out rendering.
  - Supports multi-target outputs (`/min` and `m³/min`), allowed buildings, node purity, max belt & pipe tiers, symmetric underclocking for minimum MW power draw, and **prioritized Overclocking (Power Shards)**.
  - Runs asynchronously in the background with a live progress bar & Cancel button, automatically computing machine counts, clock percentages, splitters/mergers/junctions, foundations, belts, pipes, and generating a clean layout.
- **Inspector, Material Consumption, Net Balance & Total BOM** in real time.
- **Portable JSON Blueprints** saved in `blueprints/` next to the executable.
- **Built-in 1-Click Auto-Updater**: Checks GitHub Releases on startup and offers an **Update & Restart** button that downloads, verifies, atomically swaps the executable, and restarts automatically while preserving `blueprints/` and `icons/`.

## Keyboard Shortcuts
- `V`: Select / Move buildings / Edit belts & pipes
- `F`: Paint or erase `8×8 m` foundations (left-click places, right-click erases)
- `B`: Place building (right-click or `R` rotates 90°)
- `C`: Route conveyor belt (left-click adds waypoint / snaps to port; right-click finishes)
- `P`: Route pipeline (left-click adds waypoint / snaps to fluid port; right-click finishes)
- `R`: Rotate selected building or placement preview by 90°
- `Del` / `Backspace`: Delete selected building, belt, or pipe
- `Esc`: Cancel current conduit/placement or close picker and return to **Select**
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
