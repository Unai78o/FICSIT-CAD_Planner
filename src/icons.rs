use crate::game_data::{BuildingKind, ItemId};
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const WORKER_COUNT: usize = 4;
const WIKI_USER_AGENT: &str = "FICSIT-CAD/0.3";

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconKey {
    Item(ItemId),
    Building(BuildingKind),
}

impl IconKey {
    /// Exact official filename on `satisfactory.wiki.gg` (verified against MediaWiki API).
    pub fn wiki_filename(self) -> &'static str {
        match self {
            IconKey::Item(item) => item_wiki_filename(item),
            IconKey::Building(kind) => building_wiki_filename(kind),
        }
    }
}

pub fn item_wiki_filename(item: ItemId) -> &'static str {
    match item {
        // Raw solid ores
        ItemId::IronOre => "Iron_Ore.png",
        ItemId::CopperOre => "Copper_Ore.png",
        ItemId::Limestone => "Limestone.png",
        ItemId::Coal => "Coal.png",
        ItemId::CateriumOre => "Caterium_Ore.png",
        ItemId::RawQuartz => "Raw_Quartz.png",
        ItemId::Sulfur => "Sulfur.png",
        ItemId::Bauxite => "Bauxite.png",
        ItemId::Uranium => "Uranium.png",
        ItemId::SAM => "SAM.png",
        // Raw fluids & gases
        ItemId::Water => "Water.png",
        ItemId::CrudeOil => "Crude_Oil.png",
        ItemId::NitrogenGas => "Nitrogen_Gas.png",
        // Processed fluids & gases
        ItemId::HeavyOilResidue => "Heavy_Oil_Residue.png",
        ItemId::Fuel => "Fuel.png",
        ItemId::Turbofuel => "Turbofuel.png",
        ItemId::AluminaSolution => "Alumina_Solution.png",
        ItemId::SulfuricAcid => "Sulfuric_Acid.png",
        ItemId::NitricAcid => "Nitric_Acid.png",
        ItemId::ExcitedPhotonicMatter => "Excited_Photonic_Matter.png",
        ItemId::DarkMatterResidue => "Dark_Matter_Residue.png",
        // Ingots & basic refined
        ItemId::IronIngot => "Iron_Ingot.png",
        ItemId::CopperIngot => "Copper_Ingot.png",
        ItemId::SteelIngot => "Steel_Ingot.png",
        ItemId::CateriumIngot => "Caterium_Ingot.png",
        ItemId::AluminumIngot => "Aluminum_Ingot.png",
        ItemId::FicsiteIngot => "Ficsite_Ingot.png",
        ItemId::Concrete => "Concrete.png",
        // Basic & intermediate solids
        ItemId::IronPlate => "Iron_Plate.png",
        ItemId::IronRod => "Iron_Rod.png",
        ItemId::Screw => "Screws.png",
        ItemId::Wire => "Wire.png",
        ItemId::Cable => "Cable.png",
        ItemId::CopperSheet => "Copper_Sheet.png",
        ItemId::Quickwire => "Quickwire.png",
        ItemId::QuartzCrystal => "Quartz_Crystal.png",
        ItemId::Silica => "Silica.png",
        ItemId::SteelBeam => "Steel_Beam.png",
        ItemId::SteelPipe => "Steel_Pipe.png",
        ItemId::AluminumCasing => "Aluminum_Casing.png",
        ItemId::EmptyCanister => "Empty_Canister.png",
        ItemId::CopperPowder => "Copper_Powder.png",
        ItemId::ReanimatedSAM => "Reanimated_SAM.png",
        ItemId::Plastic => "Plastic.png",
        ItemId::Rubber => "Rubber.png",
        ItemId::PetroleumCoke => "Petroleum_Coke.png",
        ItemId::AluminumScrap => "Aluminum_Scrap.png",
        // Packaged fluids
        ItemId::PackagedWater => "Packaged_Water.png",
        ItemId::PackagedFuel => "Packaged_Fuel.png",
        // Assembler parts
        ItemId::ReinforcedIronPlate => "Reinforced_Iron_Plate.png",
        ItemId::Rotor => "Rotor.png",
        ItemId::ModularFrame => "Modular_Frame.png",
        ItemId::SmartPlating => "Smart_Plating.png",
        ItemId::Stator => "Stator.png",
        ItemId::Motor => "Motor.png",
        ItemId::EncasedIndustrialBeam => "Encased_Industrial_Beam.png",
        ItemId::CircuitBoard => "Circuit_Board.png",
        ItemId::AILimiter => "AI_Limiter.png",
        ItemId::AlcladAluminumSheet => "Alclad_Aluminum_Sheet.png",
        ItemId::HeatSink => "Heat_Sink.png",
        ItemId::ElectromagneticControlRod => "Electromagnetic_Control_Rod.png",
        ItemId::AutomatedWiring => "Automated_Wiring.png",
        // Manufacturer parts
        ItemId::Computer => "Computer.png",
        ItemId::HeavyModularFrame => "Heavy_Modular_Frame.png",
        ItemId::HighSpeedConnector => "High-Speed_Connector.png",
        ItemId::Supercomputer => "Supercomputer.png",
        ItemId::CrystalOscillator => "Crystal_Oscillator.png",
        // Blender parts
        ItemId::CoolingSystem => "Cooling_System.png",
        ItemId::FusedModularFrame => "Fused_Modular_Frame.png",
        ItemId::Battery => "Battery.png",
        // Particle Accelerator / Converter / Quantum Encoder parts
        ItemId::Diamonds => "Diamonds.png",
        ItemId::TimeCrystal => "Time_Crystal.png",
        ItemId::DarkMatterCrystal => "Dark_Matter_Crystal.png",
        ItemId::NuclearPasta => "Nuclear_Pasta.png",
        ItemId::SuperpositionOscillator => "Superposition_Oscillator.png",
        ItemId::NeuralQuantumProcessor => "Neural-Quantum_Processor.png",
        ItemId::AIExpansionServer => "AI_Expansion_Server.png",
    }
}

pub fn building_wiki_filename(kind: BuildingKind) -> &'static str {
    match kind {
        // Extraction
        BuildingKind::MinerMk1 => "Miner_Mk.1.png",
        BuildingKind::MinerMk2 => "Miner_Mk.2.png",
        BuildingKind::MinerMk3 => "Miner_Mk.3.png",
        BuildingKind::WaterExtractor => "Water_Extractor.png",
        BuildingKind::OilExtractor => "Oil_Extractor.png",
        BuildingKind::ResourceWellPressurizer => "Resource_Well_Pressurizer.png",
        BuildingKind::ResourceWellExtractor => "Resource_Well_Extractor.png",
        // Production
        BuildingKind::Smelter => "Smelter.png",
        BuildingKind::Foundry => "Foundry.png",
        BuildingKind::Constructor => "Constructor.png",
        BuildingKind::Assembler => "Assembler.png",
        BuildingKind::Manufacturer => "Manufacturer.png",
        BuildingKind::Packager => "Packager.png",
        BuildingKind::Refinery => "Refinery.png",
        BuildingKind::Blender => "Blender.png",
        BuildingKind::ParticleAccelerator => "Particle_Accelerator.png",
        BuildingKind::Converter => "Converter.png",
        BuildingKind::QuantumEncoder => "Quantum_Encoder.png",
        // Belt logistics & storage
        BuildingKind::Splitter => "Conveyor_Splitter.png",
        BuildingKind::Merger => "Conveyor_Merger.png",
        BuildingKind::StorageContainer => "Storage_Container.png",
        BuildingKind::IndustrialStorageContainer => "Industrial_Storage_Container.png",
        // Pipe logistics & fluid storage
        BuildingKind::PipelineJunctionCross => "Pipeline_Junction.png",
        BuildingKind::PipelinePumpMk1 => "Pipeline_Pump_Mk.1.png",
        BuildingKind::PipelinePumpMk2 => "Pipeline_Pump_Mk.2.png",
        BuildingKind::FluidBuffer => "Fluid_Buffer.png",
        BuildingKind::IndustrialFluidBuffer => "Industrial_Fluid_Buffer.png",
        // Power
        BuildingKind::BiomassBurner => "Biomass_Burner.png",
        BuildingKind::PowerPoleMk1 => "Power_Pole_Mk.1.png",
    }
}

/// Persistent local cache directory (`icons/` next to the executable).
pub fn icons_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            return parent.join("icons");
        }
    }
    PathBuf::from("icons")
}

/// Decodes raw PNG bytes into an `egui::ColorImage` (RGBA8 unmultiplied).
pub fn decode_png_to_color_image(bytes: &[u8]) -> Result<egui::ColorImage, String> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let raw = &buf[..info.buffer_size()];

    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => raw.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((raw.len() / 3) * 4);
            for chunk in raw.chunks_exact(3) {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity(raw.len() * 4);
            for &v in raw {
                out.extend_from_slice(&[v, v, v, 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((raw.len() / 2) * 4);
            for chunk in raw.chunks_exact(2) {
                out.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
            out
        }
        png::ColorType::Indexed => {
            return Err("unexpected indexed PNG after EXPAND transformation".to_string());
        }
    };

    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [info.width as usize, info.height as usize],
        &rgba,
    ))
}

fn download_url_to_file(url: &str, dest: &Path) -> bool {
    let curl_bin = if cfg!(windows) { "curl.exe" } else { "curl" };
    let mut cmd = Command::new(curl_bin);
    cmd.args([
        "-sSL",
        "--fail",
        "--max-time",
        "12",
        "-A",
        WIKI_USER_AGENT,
        "-o",
    ])
    .arg(dest)
    .arg(url);

    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    matches!(cmd.status(), Ok(s) if s.success())
}

fn load_or_download_icon(key: IconKey, cache_dir: &Path) -> Option<egui::ColorImage> {
    let filename = key.wiki_filename();
    let cache_path = cache_dir.join(filename);

    // 1. Fast path: load from local disk cache.
    if let Ok(bytes) = std::fs::read(&cache_path) {
        if let Ok(img) = decode_png_to_color_image(&bytes) {
            return Some(img);
        }
        let _ = std::fs::remove_file(&cache_path);
    }

    // 2. Download from satisfactory.wiki.gg (64px thumb first, full PNG fallback).
    if std::fs::create_dir_all(cache_dir).is_err() {
        return None;
    }

    let urls = [
        format!("https://satisfactory.wiki.gg/images/thumb/{filename}/64px-{filename}"),
        format!("https://satisfactory.wiki.gg/images/{filename}"),
    ];

    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_path = cache_dir.join(format!("{filename}.{seq}.part"));

    for url in &urls {
        if download_url_to_file(url, &tmp_path) {
            if let Ok(bytes) = std::fs::read(&tmp_path) {
                if let Ok(img) = decode_png_to_color_image(&bytes) {
                    if std::fs::rename(&tmp_path, &cache_path).is_err() {
                        let _ = std::fs::remove_file(&cache_path);
                        let _ = std::fs::rename(&tmp_path, &cache_path);
                    }
                    return Some(img);
                }
            }
        }
        let _ = std::fs::remove_file(&tmp_path);
    }

    None
}

/// Asynchronous icon loader with persistent local disk caching in `icons/`.
pub struct IconCache {
    textures: HashMap<IconKey, egui::TextureHandle>,
    requested: HashSet<IconKey>,
    req_tx: mpsc::Sender<IconKey>,
    res_rx: mpsc::Receiver<(IconKey, egui::ColorImage)>,
}

impl IconCache {
    pub fn new(ctx: egui::Context) -> Self {
        let (req_tx, req_rx) = mpsc::channel::<IconKey>();
        let (res_tx, res_rx) = mpsc::channel::<(IconKey, egui::ColorImage)>();
        let shared_rx = Arc::new(Mutex::new(req_rx));
        let cache_dir = icons_dir();

        for _ in 0..WORKER_COUNT {
            let rx = Arc::clone(&shared_rx);
            let tx = res_tx.clone();
            let ctx_clone = ctx.clone();
            let dir = cache_dir.clone();
            let _ = thread::Builder::new()
                .name("icon-loader".to_string())
                .spawn(move || loop {
                    let key = {
                        let guard = match rx.lock() {
                            Ok(g) => g,
                            Err(_) => break,
                        };
                        match guard.recv() {
                            Ok(k) => k,
                            Err(_) => break,
                        }
                    };

                    if let Some(img) = load_or_download_icon(key, &dir) {
                        if tx.send((key, img)).is_err() {
                            break;
                        }
                        ctx_clone.request_repaint();
                    }
                });
        }

        Self {
            textures: HashMap::new(),
            requested: HashSet::new(),
            req_tx,
            res_rx,
        }
    }

    /// Uploads any newly loaded/downloaded icons to GPU textures (non-blocking).
    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Ok((key, image)) = self.res_rx.try_recv() {
            let tex_name = format!("game_icon_{}", key.wiki_filename());
            let handle = ctx.load_texture(tex_name, image, egui::TextureOptions::LINEAR);
            self.textures.insert(key, handle);
        }
    }

    /// Returns the loaded `TextureId` if already uploaded, without queuing a new request.
    pub fn get_loaded(&self, key: IconKey) -> Option<egui::TextureId> {
        self.textures.get(&key).map(|h| h.id())
    }

    /// Returns the loaded `TextureId` if ready, or queues a background load/download once.
    pub fn get_or_request(&mut self, key: IconKey) -> Option<egui::TextureId> {
        if let Some(handle) = self.textures.get(&key) {
            return Some(handle.id());
        }
        if self.requested.insert(key) {
            let _ = self.req_tx.send(key);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_items_and_buildings_have_valid_wiki_filenames() {
        for &item in &ItemId::ALL_CRAFTABLE {
            let name = IconKey::Item(item).wiki_filename();
            assert!(name.ends_with(".png"), "item {item:?} missing .png: {name}");
            assert!(!name.contains(' '), "item {item:?} contains space: {name}");
        }

        let all_buildings = BuildingKind::EXTRACTION_BUILDINGS
            .iter()
            .chain(BuildingKind::PRODUCTION_BUILDINGS.iter())
            .chain(BuildingKind::BELT_LOGISTICS_BUILDINGS.iter())
            .chain(BuildingKind::PIPE_LOGISTICS_BUILDINGS.iter())
            .chain(BuildingKind::POWER_BUILDINGS.iter());
        for &kind in all_buildings {
            let name = IconKey::Building(kind).wiki_filename();
            assert!(
                name.ends_with(".png"),
                "building {kind:?} missing .png: {name}"
            );
            assert!(
                !name.contains(' '),
                "building {kind:?} contains space: {name}"
            );
        }
    }

    #[test]
    fn decode_png_handles_valid_and_invalid_bytes() {
        // Encode a tiny 2x2 RGBA PNG in memory using the `png` crate itself.
        let mut png_bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png_bytes, 2, 2);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            let pixels = [
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 128,
            ];
            writer.write_image_data(&pixels).unwrap();
        }

        let img = decode_png_to_color_image(&png_bytes).expect("valid PNG should decode");
        assert_eq!(img.size, [2, 2]);
        assert_eq!(img.pixels[0], egui::Color32::from_rgba_unmultiplied(255, 0, 0, 255));
        assert_eq!(img.pixels[3], egui::Color32::from_rgba_unmultiplied(255, 255, 255, 128));

        assert!(
            decode_png_to_color_image(b"not a png").is_err(),
            "corrupted bytes must return Err"
        );
    }
}
