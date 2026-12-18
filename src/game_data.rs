use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Standard Satisfactory foundation size in meters (8m x 8m).
pub const FOUNDATION_SIZE_M: f32 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum BuildingKind {
    // Extraction (all Satisfactory 1.0 extractors)
    MinerMk1,
    MinerMk2,
    MinerMk3,
    WaterExtractor,
    OilExtractor,
    ResourceWellPressurizer,
    ResourceWellExtractor,
    // Production (all Satisfactory 1.0 automated production buildings)
    Smelter,
    Foundry,
    Constructor,
    Assembler,
    Manufacturer,
    Packager,
    Refinery,
    Blender,
    ParticleAccelerator,
    Converter,
    QuantumEncoder,
    // Belt logistics & storage
    Splitter,
    Merger,
    StorageContainer,
    IndustrialStorageContainer,
    // Pipe logistics & fluid storage
    PipelineJunctionCross,
    PipelinePumpMk1,
    PipelinePumpMk2,
    FluidBuffer,
    IndustrialFluidBuffer,
    // Power
    BiomassBurner,
    PowerPoleMk1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PortMedium {
    Belt,
    Pipe,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortKind {
    Input,
    Output,
    Bidirectional,
}

#[derive(Debug, Clone, Copy)]
pub struct PortDef {
    pub kind: PortKind,
    pub medium: PortMedium,
    /// Local offset from building center in meters (Rotation::Deg0 faces +Y / South).
    pub local_x: f32,
    pub local_y: f32,
    /// Outward unit direction vector in local coordinates.
    pub dir_x: f32,
    pub dir_y: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum BeltTier {
    Mk1,
    Mk2,
    Mk3,
    Mk4,
    Mk5,
    Mk6,
}

impl BeltTier {
    pub const ALL: [BeltTier; 6] = [
        BeltTier::Mk1,
        BeltTier::Mk2,
        BeltTier::Mk3,
        BeltTier::Mk4,
        BeltTier::Mk5,
        BeltTier::Mk6,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BeltTier::Mk1 => "Belt Mk.1 (60/m)",
            BeltTier::Mk2 => "Belt Mk.2 (120/m)",
            BeltTier::Mk3 => "Belt Mk.3 (270/m)",
            BeltTier::Mk4 => "Belt Mk.4 (480/m)",
            BeltTier::Mk5 => "Belt Mk.5 (780/m)",
            BeltTier::Mk6 => "Belt Mk.6 (1200/m)",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            BeltTier::Mk1 => "Mk.1",
            BeltTier::Mk2 => "Mk.2",
            BeltTier::Mk3 => "Mk.3",
            BeltTier::Mk4 => "Mk.4",
            BeltTier::Mk5 => "Mk.5",
            BeltTier::Mk6 => "Mk.6",
        }
    }

    pub fn capacity_per_min(self) -> f32 {
        match self {
            BeltTier::Mk1 => 60.0,
            BeltTier::Mk2 => 120.0,
            BeltTier::Mk3 => 270.0,
            BeltTier::Mk4 => 480.0,
            BeltTier::Mk5 => 780.0,
            BeltTier::Mk6 => 1200.0,
        }
    }

    pub fn min_for_rate(rate: f32) -> BeltTier {
        for tier in BeltTier::ALL {
            if rate <= tier.capacity_per_min() + 0.01 {
                return tier;
            }
        }
        BeltTier::Mk6
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PipeTier {
    Mk1,
    Mk2,
}

impl PipeTier {
    pub const ALL: [PipeTier; 2] = [PipeTier::Mk1, PipeTier::Mk2];

    pub fn label(self) -> &'static str {
        match self {
            PipeTier::Mk1 => "Pipe Mk.1 (300 m³/m)",
            PipeTier::Mk2 => "Pipe Mk.2 (600 m³/m)",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            PipeTier::Mk1 => "Pipe Mk.1",
            PipeTier::Mk2 => "Pipe Mk.2",
        }
    }

    pub fn badge_label(self) -> &'static str {
        match self {
            PipeTier::Mk1 => "P-Mk.1",
            PipeTier::Mk2 => "P-Mk.2",
        }
    }

    pub fn capacity_per_min(self) -> f32 {
        match self {
            PipeTier::Mk1 => 300.0,
            PipeTier::Mk2 => 600.0,
        }
    }

    pub fn min_for_rate(rate: f32) -> PipeTier {
        if rate <= 300.01 {
            PipeTier::Mk1
        } else {
            PipeTier::Mk2
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NodePurity {
    Impure,
    Normal,
    Pure,
}

impl NodePurity {
    pub const ALL: [NodePurity; 3] = [NodePurity::Impure, NodePurity::Normal, NodePurity::Pure];

    pub fn label(self) -> &'static str {
        match self {
            NodePurity::Impure => "Impure (0.5x)",
            NodePurity::Normal => "Normal (1.0x)",
            NodePurity::Pure => "Pure (2.0x)",
        }
    }

    pub fn multiplier(self) -> f32 {
        match self {
            NodePurity::Impure => 0.5,
            NodePurity::Normal => 1.0,
            NodePurity::Pure => 2.0,
        }
    }

    pub fn miner_mk1_rate(self) -> f32 {
        60.0 * self.multiplier()
    }

    pub fn extractor_rate(self, kind: BuildingKind) -> f32 {
        match kind {
            BuildingKind::MinerMk1 => 60.0 * self.multiplier(),
            BuildingKind::MinerMk2 => 120.0 * self.multiplier(),
            BuildingKind::MinerMk3 => 240.0 * self.multiplier(),
            BuildingKind::OilExtractor => 120.0 * self.multiplier(),
            BuildingKind::ResourceWellExtractor => 60.0 * self.multiplier(),
            BuildingKind::WaterExtractor => 120.0,
            _ => 60.0 * self.multiplier(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ItemId {
    // Raw solid ores
    IronOre,
    CopperOre,
    Limestone,
    Coal,
    CateriumOre,
    RawQuartz,
    Sulfur,
    Bauxite,
    Uranium,
    SAM,
    // Raw fluids & gases
    Water,
    CrudeOil,
    NitrogenGas,
    // Processed fluids & gases
    HeavyOilResidue,
    Fuel,
    Turbofuel,
    AluminaSolution,
    SulfuricAcid,
    NitricAcid,
    ExcitedPhotonicMatter,
    DarkMatterResidue,
    // Ingots & basic refined
    IronIngot,
    CopperIngot,
    SteelIngot,
    CateriumIngot,
    AluminumIngot,
    FicsiteIngot,
    Concrete,
    // Basic & intermediate solids
    IronPlate,
    IronRod,
    Screw,
    Wire,
    Cable,
    CopperSheet,
    Quickwire,
    QuartzCrystal,
    Silica,
    SteelBeam,
    SteelPipe,
    AluminumCasing,
    EmptyCanister,
    CopperPowder,
    ReanimatedSAM,
    Plastic,
    Rubber,
    PetroleumCoke,
    AluminumScrap,
    // Packaged fluids
    PackagedWater,
    PackagedFuel,
    // Assembler parts
    ReinforcedIronPlate,
    Rotor,
    ModularFrame,
    SmartPlating,
    Stator,
    Motor,
    EncasedIndustrialBeam,
    CircuitBoard,
    AILimiter,
    AlcladAluminumSheet,
    HeatSink,
    ElectromagneticControlRod,
    AutomatedWiring,
    // Manufacturer parts
    Computer,
    HeavyModularFrame,
    HighSpeedConnector,
    Supercomputer,
    CrystalOscillator,
    // Blender parts
    CoolingSystem,
    FusedModularFrame,
    Battery,
    // Particle Accelerator / Converter / Quantum Encoder parts
    Diamonds,
    TimeCrystal,
    DarkMatterCrystal,
    NuclearPasta,
    SuperpositionOscillator,
    NeuralQuantumProcessor,
    AIExpansionServer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemCategory {
    Ingots,
    Basic,
    Fluids,
    Mechanical,
    Electronics,
    LateGame,
}

impl ItemCategory {
    pub const ALL: [ItemCategory; 6] = [
        ItemCategory::Ingots,
        ItemCategory::Basic,
        ItemCategory::Fluids,
        ItemCategory::Mechanical,
        ItemCategory::Electronics,
        ItemCategory::LateGame,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ItemCategory::Ingots => "Ingots",
            ItemCategory::Basic => "Basic",
            ItemCategory::Fluids => "Fluids",
            ItemCategory::Mechanical => "Parts",
            ItemCategory::Electronics => "Tech",
            ItemCategory::LateGame => "Late",
        }
    }
}

impl ItemId {
    pub const ALL_CRAFTABLE: [ItemId; 64] = [
        ItemId::Concrete,
        ItemId::IronIngot,
        ItemId::CopperIngot,
        ItemId::SteelIngot,
        ItemId::CateriumIngot,
        ItemId::AluminumIngot,
        ItemId::FicsiteIngot,
        ItemId::IronPlate,
        ItemId::IronRod,
        ItemId::Screw,
        ItemId::Wire,
        ItemId::Cable,
        ItemId::CopperSheet,
        ItemId::Quickwire,
        ItemId::QuartzCrystal,
        ItemId::Silica,
        ItemId::SteelBeam,
        ItemId::SteelPipe,
        ItemId::AluminumCasing,
        ItemId::EmptyCanister,
        ItemId::CopperPowder,
        ItemId::ReanimatedSAM,
        ItemId::Plastic,
        ItemId::Rubber,
        ItemId::PetroleumCoke,
        ItemId::AluminumScrap,
        ItemId::HeavyOilResidue,
        ItemId::Fuel,
        ItemId::Turbofuel,
        ItemId::AluminaSolution,
        ItemId::SulfuricAcid,
        ItemId::NitricAcid,
        ItemId::ExcitedPhotonicMatter,
        ItemId::DarkMatterResidue,
        ItemId::PackagedWater,
        ItemId::PackagedFuel,
        ItemId::ReinforcedIronPlate,
        ItemId::Rotor,
        ItemId::ModularFrame,
        ItemId::SmartPlating,
        ItemId::Stator,
        ItemId::Motor,
        ItemId::EncasedIndustrialBeam,
        ItemId::CircuitBoard,
        ItemId::AILimiter,
        ItemId::AlcladAluminumSheet,
        ItemId::HeatSink,
        ItemId::ElectromagneticControlRod,
        ItemId::AutomatedWiring,
        ItemId::Computer,
        ItemId::HeavyModularFrame,
        ItemId::HighSpeedConnector,
        ItemId::Supercomputer,
        ItemId::CrystalOscillator,
        ItemId::CoolingSystem,
        ItemId::FusedModularFrame,
        ItemId::Battery,
        ItemId::Diamonds,
        ItemId::TimeCrystal,
        ItemId::DarkMatterCrystal,
        ItemId::NuclearPasta,
        ItemId::SuperpositionOscillator,
        ItemId::NeuralQuantumProcessor,
        ItemId::AIExpansionServer,
    ];

    pub fn category(self) -> ItemCategory {
        match self {
            ItemId::IronIngot
            | ItemId::CopperIngot
            | ItemId::SteelIngot
            | ItemId::CateriumIngot
            | ItemId::AluminumIngot
            | ItemId::FicsiteIngot => ItemCategory::Ingots,
            ItemId::Water
            | ItemId::CrudeOil
            | ItemId::NitrogenGas
            | ItemId::HeavyOilResidue
            | ItemId::Fuel
            | ItemId::Turbofuel
            | ItemId::AluminaSolution
            | ItemId::SulfuricAcid
            | ItemId::NitricAcid
            | ItemId::ExcitedPhotonicMatter
            | ItemId::DarkMatterResidue
            | ItemId::PackagedWater
            | ItemId::PackagedFuel => ItemCategory::Fluids,
            ItemId::Concrete
            | ItemId::IronPlate
            | ItemId::IronRod
            | ItemId::Screw
            | ItemId::Wire
            | ItemId::Cable
            | ItemId::CopperSheet
            | ItemId::Quickwire
            | ItemId::QuartzCrystal
            | ItemId::Silica
            | ItemId::SteelBeam
            | ItemId::SteelPipe
            | ItemId::AluminumCasing
            | ItemId::EmptyCanister
            | ItemId::CopperPowder
            | ItemId::ReanimatedSAM
            | ItemId::Plastic
            | ItemId::Rubber
            | ItemId::PetroleumCoke
            | ItemId::AluminumScrap
            | ItemId::IronOre
            | ItemId::CopperOre
            | ItemId::Limestone
            | ItemId::Coal
            | ItemId::CateriumOre
            | ItemId::RawQuartz
            | ItemId::Sulfur
            | ItemId::Bauxite
            | ItemId::Uranium
            | ItemId::SAM => ItemCategory::Basic,
            ItemId::ReinforcedIronPlate
            | ItemId::Rotor
            | ItemId::ModularFrame
            | ItemId::SmartPlating
            | ItemId::Stator
            | ItemId::Motor
            | ItemId::EncasedIndustrialBeam
            | ItemId::AlcladAluminumSheet
            | ItemId::HeatSink
            | ItemId::HeavyModularFrame
            | ItemId::CoolingSystem
            | ItemId::FusedModularFrame
            | ItemId::Battery => ItemCategory::Mechanical,
            ItemId::CircuitBoard
            | ItemId::AILimiter
            | ItemId::ElectromagneticControlRod
            | ItemId::AutomatedWiring
            | ItemId::Computer
            | ItemId::HighSpeedConnector
            | ItemId::Supercomputer
            | ItemId::CrystalOscillator => ItemCategory::Electronics,
            ItemId::Diamonds
            | ItemId::TimeCrystal
            | ItemId::DarkMatterCrystal
            | ItemId::NuclearPasta
            | ItemId::SuperpositionOscillator
            | ItemId::NeuralQuantumProcessor
            | ItemId::AIExpansionServer => ItemCategory::LateGame,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ItemId::IronOre => "Iron Ore",
            ItemId::CopperOre => "Copper Ore",
            ItemId::Limestone => "Limestone",
            ItemId::Coal => "Coal",
            ItemId::CateriumOre => "Caterium Ore",
            ItemId::RawQuartz => "Raw Quartz",
            ItemId::Sulfur => "Sulfur",
            ItemId::Bauxite => "Bauxite",
            ItemId::Uranium => "Uranium",
            ItemId::SAM => "SAM",
            ItemId::Water => "Water",
            ItemId::CrudeOil => "Crude Oil",
            ItemId::NitrogenGas => "Nitrogen Gas",
            ItemId::HeavyOilResidue => "Heavy Oil Residue",
            ItemId::Fuel => "Fuel",
            ItemId::Turbofuel => "Turbofuel",
            ItemId::AluminaSolution => "Alumina Solution",
            ItemId::SulfuricAcid => "Sulfuric Acid",
            ItemId::NitricAcid => "Nitric Acid",
            ItemId::ExcitedPhotonicMatter => "Excited Photonic Matter",
            ItemId::DarkMatterResidue => "Dark Matter Residue",
            ItemId::IronIngot => "Iron Ingot",
            ItemId::CopperIngot => "Copper Ingot",
            ItemId::SteelIngot => "Steel Ingot",
            ItemId::CateriumIngot => "Caterium Ingot",
            ItemId::AluminumIngot => "Aluminum Ingot",
            ItemId::FicsiteIngot => "Ficsite Ingot",
            ItemId::Concrete => "Concrete",
            ItemId::IronPlate => "Iron Plate",
            ItemId::IronRod => "Iron Rod",
            ItemId::Screw => "Screw",
            ItemId::Wire => "Wire",
            ItemId::Cable => "Cable",
            ItemId::CopperSheet => "Copper Sheet",
            ItemId::Quickwire => "Quickwire",
            ItemId::QuartzCrystal => "Quartz Crystal",
            ItemId::Silica => "Silica",
            ItemId::SteelBeam => "Steel Beam",
            ItemId::SteelPipe => "Steel Pipe",
            ItemId::AluminumCasing => "Aluminum Casing",
            ItemId::EmptyCanister => "Empty Canister",
            ItemId::CopperPowder => "Copper Powder",
            ItemId::ReanimatedSAM => "Reanimated SAM",
            ItemId::Plastic => "Plastic",
            ItemId::Rubber => "Rubber",
            ItemId::PetroleumCoke => "Petroleum Coke",
            ItemId::AluminumScrap => "Aluminum Scrap",
            ItemId::PackagedWater => "Packaged Water",
            ItemId::PackagedFuel => "Packaged Fuel",
            ItemId::ReinforcedIronPlate => "Reinforced Iron Plate",
            ItemId::Rotor => "Rotor",
            ItemId::ModularFrame => "Modular Frame",
            ItemId::SmartPlating => "Smart Plating",
            ItemId::Stator => "Stator",
            ItemId::Motor => "Motor",
            ItemId::EncasedIndustrialBeam => "Encased Industrial Beam",
            ItemId::CircuitBoard => "Circuit Board",
            ItemId::AILimiter => "AI Limiter",
            ItemId::AlcladAluminumSheet => "Alclad Aluminum Sheet",
            ItemId::HeatSink => "Heat Sink",
            ItemId::ElectromagneticControlRod => "Electromagnetic Control Rod",
            ItemId::AutomatedWiring => "Automated Wiring",
            ItemId::Computer => "Computer",
            ItemId::HeavyModularFrame => "Heavy Modular Frame",
            ItemId::HighSpeedConnector => "High-Speed Connector",
            ItemId::Supercomputer => "Supercomputer",
            ItemId::CrystalOscillator => "Crystal Oscillator",
            ItemId::CoolingSystem => "Cooling System",
            ItemId::FusedModularFrame => "Fused Modular Frame",
            ItemId::Battery => "Battery",
            ItemId::Diamonds => "Diamonds",
            ItemId::TimeCrystal => "Time Crystal",
            ItemId::DarkMatterCrystal => "Dark Matter Crystal",
            ItemId::NuclearPasta => "Nuclear Pasta",
            ItemId::SuperpositionOscillator => "Superposition Oscillator",
            ItemId::NeuralQuantumProcessor => "Neural-Quantum Processor",
            ItemId::AIExpansionServer => "AI Expansion Server",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            ItemId::IronOre => "IronOre",
            ItemId::CopperOre => "CopOre",
            ItemId::Limestone => "Limestone",
            ItemId::Coal => "Coal",
            ItemId::CateriumOre => "CatOre",
            ItemId::RawQuartz => "Quartz",
            ItemId::Sulfur => "Sulfur",
            ItemId::Bauxite => "Bauxite",
            ItemId::Uranium => "Uranium",
            ItemId::SAM => "SAM",
            ItemId::Water => "Water",
            ItemId::CrudeOil => "CrudeOil",
            ItemId::NitrogenGas => "Nitrogen",
            ItemId::HeavyOilResidue => "HOR",
            ItemId::Fuel => "Fuel",
            ItemId::Turbofuel => "Turbofuel",
            ItemId::AluminaSolution => "Alumina",
            ItemId::SulfuricAcid => "SulfAcid",
            ItemId::NitricAcid => "NitrAcid",
            ItemId::ExcitedPhotonicMatter => "EPM",
            ItemId::DarkMatterResidue => "DMR",
            ItemId::IronIngot => "IronIng",
            ItemId::CopperIngot => "CopIng",
            ItemId::SteelIngot => "SteelIng",
            ItemId::CateriumIngot => "CatIng",
            ItemId::AluminumIngot => "AlumIng",
            ItemId::FicsiteIngot => "Ficsite",
            ItemId::Concrete => "Concrete",
            ItemId::IronPlate => "Plates",
            ItemId::IronRod => "Rods",
            ItemId::Screw => "Screws",
            ItemId::Wire => "Wire",
            ItemId::Cable => "Cable",
            ItemId::CopperSheet => "CopSheet",
            ItemId::Quickwire => "QWire",
            ItemId::QuartzCrystal => "QCrystal",
            ItemId::Silica => "Silica",
            ItemId::SteelBeam => "Beams",
            ItemId::SteelPipe => "Pipes",
            ItemId::AluminumCasing => "AlCasing",
            ItemId::EmptyCanister => "Canister",
            ItemId::CopperPowder => "CopPwdr",
            ItemId::ReanimatedSAM => "ReSAM",
            ItemId::Plastic => "Plastic",
            ItemId::Rubber => "Rubber",
            ItemId::PetroleumCoke => "PetCoke",
            ItemId::AluminumScrap => "AlScrap",
            ItemId::PackagedWater => "PkgWater",
            ItemId::PackagedFuel => "PkgFuel",
            ItemId::ReinforcedIronPlate => "RIP",
            ItemId::Rotor => "Rotor",
            ItemId::ModularFrame => "ModFrame",
            ItemId::SmartPlating => "SmartPlt",
            ItemId::Stator => "Stator",
            ItemId::Motor => "Motor",
            ItemId::EncasedIndustrialBeam => "EncBeam",
            ItemId::CircuitBoard => "Circuit",
            ItemId::AILimiter => "AILim",
            ItemId::AlcladAluminumSheet => "Alclad",
            ItemId::HeatSink => "HeatSink",
            ItemId::ElectromagneticControlRod => "EMRod",
            ItemId::AutomatedWiring => "AutoWire",
            ItemId::Computer => "Computer",
            ItemId::HeavyModularFrame => "HMF",
            ItemId::HighSpeedConnector => "HSConn",
            ItemId::Supercomputer => "SuperCmp",
            ItemId::CrystalOscillator => "CrystOsc",
            ItemId::CoolingSystem => "Cooling",
            ItemId::FusedModularFrame => "FusedMF",
            ItemId::Battery => "Battery",
            ItemId::Diamonds => "Diamonds",
            ItemId::TimeCrystal => "TimeCrys",
            ItemId::DarkMatterCrystal => "DMCryst",
            ItemId::NuclearPasta => "NucPasta",
            ItemId::SuperpositionOscillator => "SupOsc",
            ItemId::NeuralQuantumProcessor => "NQP",
            ItemId::AIExpansionServer => "AIServer",
        }
    }

    pub fn is_raw_ore(self) -> bool {
        matches!(
            self,
            ItemId::IronOre
                | ItemId::CopperOre
                | ItemId::Limestone
                | ItemId::Coal
                | ItemId::CateriumOre
                | ItemId::RawQuartz
                | ItemId::Sulfur
                | ItemId::Bauxite
                | ItemId::Uranium
                | ItemId::SAM
        )
    }

    pub fn is_raw_fluid(self) -> bool {
        matches!(self, ItemId::Water | ItemId::CrudeOil | ItemId::NitrogenGas)
    }

    pub fn is_raw_resource(self) -> bool {
        self.is_raw_ore() || self.is_raw_fluid()
    }

    pub fn is_fluid(self) -> bool {
        matches!(
            self,
            ItemId::Water
                | ItemId::CrudeOil
                | ItemId::NitrogenGas
                | ItemId::HeavyOilResidue
                | ItemId::Fuel
                | ItemId::Turbofuel
                | ItemId::AluminaSolution
                | ItemId::SulfuricAcid
                | ItemId::NitricAcid
                | ItemId::ExcitedPhotonicMatter
                | ItemId::DarkMatterResidue
        )
    }

    pub fn unit_suffix(self) -> &'static str {
        if self.is_fluid() {
            " m³/m"
        } else {
            "/m"
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RecipeId {
    // Solid ore extraction
    MineIron,
    MineCopper,
    MineLimestone,
    MineCoal,
    MineCaterium,
    MineQuartz,
    MineSulfur,
    MineBauxite,
    MineUranium,
    MineSAM,
    // Fluid & gas extraction
    ExtractWater,
    ExtractCrudeOil,
    ExtractNitrogenGas,
    // Smelter
    IronIngot,
    CopperIngot,
    CateriumIngot,
    // Foundry
    SteelIngot,
    AluminumIngot,
    // Constructor
    Concrete,
    IronPlate,
    IronRod,
    Screw,
    CastScrew,
    Wire,
    Cable,
    CopperSheet,
    Quickwire,
    QuartzCrystal,
    Silica,
    SteelBeam,
    SteelPipe,
    AluminumCasing,
    EmptyCanister,
    CopperPowder,
    ReanimatedSAM,
    // Assembler
    ReinforcedIronPlate,
    Rotor,
    ModularFrame,
    SmartPlating,
    Stator,
    Motor,
    EncasedIndustrialBeam,
    CircuitBoard,
    AILimiter,
    AlcladAluminumSheet,
    HeatSink,
    ElectromagneticControlRod,
    AutomatedWiring,
    // Refinery
    Plastic,
    Rubber,
    Fuel,
    HeavyOilResidue,
    PetroleumCoke,
    AluminaSolution,
    AluminumScrap,
    SulfuricAcid,
    // Packager
    PackagedWater,
    PackagedFuel,
    // Manufacturer
    Computer,
    HeavyModularFrame,
    HighSpeedConnector,
    Supercomputer,
    CrystalOscillator,
    // Blender
    CoolingSystem,
    FusedModularFrame,
    Battery,
    NitricAcid,
    Turbofuel,
    // Particle Accelerator
    Diamonds,
    NuclearPasta,
    // Converter
    FicsiteIngot,
    TimeCrystal,
    ExcitedPhotonicMatter,
    DarkMatterResidue,
    DarkMatterCrystal,
    // Quantum Encoder
    SuperpositionOscillator,
    NeuralQuantumProcessor,
    AIExpansionServer,
}

#[derive(Debug, Clone, Copy)]
pub struct RecipeDef {
    pub id: RecipeId,
    pub label: &'static str,
    pub building: BuildingKind,
    pub inputs: &'static [(ItemId, f32)],
    pub output: (ItemId, f32),
    pub byproduct: Option<(ItemId, f32)>,
    pub is_alternate: bool,
}

pub const ALL_RECIPES: &[RecipeDef] = &[
    // Solid Ore Extractors (base Normal 60/m on Mk.1; scaled by Mk.2/Mk.3 & purity)
    RecipeDef {
        id: RecipeId::MineIron,
        label: "Mine Iron Ore (Normal 60/m Mk.1)",
        building: BuildingKind::MinerMk1,
        inputs: &[],
        output: (ItemId::IronOre, 60.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::MineCopper,
        label: "Mine Copper Ore (Normal 60/m Mk.1)",
        building: BuildingKind::MinerMk1,
        inputs: &[],
        output: (ItemId::CopperOre, 60.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::MineLimestone,
        label: "Mine Limestone (Normal 60/m Mk.1)",
        building: BuildingKind::MinerMk1,
        inputs: &[],
        output: (ItemId::Limestone, 60.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::MineCoal,
        label: "Mine Coal (Normal 60/m Mk.1)",
        building: BuildingKind::MinerMk1,
        inputs: &[],
        output: (ItemId::Coal, 60.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::MineCaterium,
        label: "Mine Caterium Ore (Normal 60/m Mk.1)",
        building: BuildingKind::MinerMk1,
        inputs: &[],
        output: (ItemId::CateriumOre, 60.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::MineQuartz,
        label: "Mine Raw Quartz (Normal 60/m Mk.1)",
        building: BuildingKind::MinerMk1,
        inputs: &[],
        output: (ItemId::RawQuartz, 60.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::MineSulfur,
        label: "Mine Sulfur (Normal 60/m Mk.1)",
        building: BuildingKind::MinerMk1,
        inputs: &[],
        output: (ItemId::Sulfur, 60.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::MineBauxite,
        label: "Mine Bauxite (Normal 60/m Mk.1)",
        building: BuildingKind::MinerMk1,
        inputs: &[],
        output: (ItemId::Bauxite, 60.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::MineUranium,
        label: "Mine Uranium (Normal 60/m Mk.1)",
        building: BuildingKind::MinerMk1,
        inputs: &[],
        output: (ItemId::Uranium, 60.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::MineSAM,
        label: "Mine SAM (Normal 60/m Mk.1)",
        building: BuildingKind::MinerMk1,
        inputs: &[],
        output: (ItemId::SAM, 60.0),
        byproduct: None,
        is_alternate: false,
    },
    // Fluid & Gas Extractors
    RecipeDef {
        id: RecipeId::ExtractWater,
        label: "Extract Water (120 m³/m)",
        building: BuildingKind::WaterExtractor,
        inputs: &[],
        output: (ItemId::Water, 120.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::ExtractCrudeOil,
        label: "Extract Crude Oil (Normal 120 m³/m)",
        building: BuildingKind::OilExtractor,
        inputs: &[],
        output: (ItemId::CrudeOil, 120.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::ExtractNitrogenGas,
        label: "Extract Nitrogen Gas (Normal 60 m³/m)",
        building: BuildingKind::ResourceWellExtractor,
        inputs: &[],
        output: (ItemId::NitrogenGas, 60.0),
        byproduct: None,
        is_alternate: false,
    },
    // Smelter
    RecipeDef {
        id: RecipeId::IronIngot,
        label: "Iron Ingot (30 -> 30)",
        building: BuildingKind::Smelter,
        inputs: &[(ItemId::IronOre, 30.0)],
        output: (ItemId::IronIngot, 30.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::CopperIngot,
        label: "Copper Ingot (30 -> 30)",
        building: BuildingKind::Smelter,
        inputs: &[(ItemId::CopperOre, 30.0)],
        output: (ItemId::CopperIngot, 30.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::CateriumIngot,
        label: "Caterium Ingot (45 -> 15)",
        building: BuildingKind::Smelter,
        inputs: &[(ItemId::CateriumOre, 45.0)],
        output: (ItemId::CateriumIngot, 15.0),
        byproduct: None,
        is_alternate: false,
    },
    // Foundry
    RecipeDef {
        id: RecipeId::SteelIngot,
        label: "Steel Ingot (45+45 -> 45)",
        building: BuildingKind::Foundry,
        inputs: &[(ItemId::IronOre, 45.0), (ItemId::Coal, 45.0)],
        output: (ItemId::SteelIngot, 45.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::AluminumIngot,
        label: "Aluminum Ingot (90+75 -> 60)",
        building: BuildingKind::Foundry,
        inputs: &[(ItemId::AluminumScrap, 90.0), (ItemId::Silica, 75.0)],
        output: (ItemId::AluminumIngot, 60.0),
        byproduct: None,
        is_alternate: false,
    },
    // Constructor
    RecipeDef {
        id: RecipeId::Concrete,
        label: "Concrete (45 -> 15)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::Limestone, 45.0)],
        output: (ItemId::Concrete, 15.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::IronPlate,
        label: "Iron Plate (30 -> 20)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::IronIngot, 30.0)],
        output: (ItemId::IronPlate, 20.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::IronRod,
        label: "Iron Rod (15 -> 15)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::IronIngot, 15.0)],
        output: (ItemId::IronRod, 15.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::Screw,
        label: "Screw (10 -> 40)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::IronRod, 10.0)],
        output: (ItemId::Screw, 40.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::CastScrew,
        label: "[Alt] Cast Screw (12.5 -> 50)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::IronIngot, 12.5)],
        output: (ItemId::Screw, 50.0),
        byproduct: None,
        is_alternate: true,
    },
    RecipeDef {
        id: RecipeId::Wire,
        label: "Wire (15 -> 30)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::CopperIngot, 15.0)],
        output: (ItemId::Wire, 30.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::Cable,
        label: "Cable (60 -> 30)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::Wire, 60.0)],
        output: (ItemId::Cable, 30.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::CopperSheet,
        label: "Copper Sheet (20 -> 10)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::CopperIngot, 20.0)],
        output: (ItemId::CopperSheet, 10.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::Quickwire,
        label: "Quickwire (12 -> 60)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::CateriumIngot, 12.0)],
        output: (ItemId::Quickwire, 60.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::QuartzCrystal,
        label: "Quartz Crystal (37.5 -> 22.5)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::RawQuartz, 37.5)],
        output: (ItemId::QuartzCrystal, 22.5),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::Silica,
        label: "Silica (22.5 -> 37.5)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::RawQuartz, 22.5)],
        output: (ItemId::Silica, 37.5),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::SteelBeam,
        label: "Steel Beam (60 -> 15)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::SteelIngot, 60.0)],
        output: (ItemId::SteelBeam, 15.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::SteelPipe,
        label: "Steel Pipe (30 -> 20)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::SteelIngot, 30.0)],
        output: (ItemId::SteelPipe, 20.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::AluminumCasing,
        label: "Aluminum Casing (90 -> 60)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::AluminumIngot, 90.0)],
        output: (ItemId::AluminumCasing, 60.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::EmptyCanister,
        label: "Empty Canister (30 -> 60)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::Plastic, 30.0)],
        output: (ItemId::EmptyCanister, 60.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::CopperPowder,
        label: "Copper Powder (300 -> 50)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::CopperIngot, 300.0)],
        output: (ItemId::CopperPowder, 50.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::ReanimatedSAM,
        label: "Reanimated SAM (120 -> 30)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::SAM, 120.0)],
        output: (ItemId::ReanimatedSAM, 30.0),
        byproduct: None,
        is_alternate: false,
    },
    // Assembler
    RecipeDef {
        id: RecipeId::ReinforcedIronPlate,
        label: "Reinforced Iron Plate (30+60 -> 5)",
        building: BuildingKind::Assembler,
        inputs: &[(ItemId::IronPlate, 30.0), (ItemId::Screw, 60.0)],
        output: (ItemId::ReinforcedIronPlate, 5.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::Rotor,
        label: "Rotor (20+100 -> 4)",
        building: BuildingKind::Assembler,
        inputs: &[(ItemId::IronRod, 20.0), (ItemId::Screw, 100.0)],
        output: (ItemId::Rotor, 4.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::ModularFrame,
        label: "Modular Frame (3+12 -> 2)",
        building: BuildingKind::Assembler,
        inputs: &[(ItemId::ReinforcedIronPlate, 3.0), (ItemId::IronRod, 12.0)],
        output: (ItemId::ModularFrame, 2.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::SmartPlating,
        label: "Smart Plating (2+2 -> 2)",
        building: BuildingKind::Assembler,
        inputs: &[(ItemId::ReinforcedIronPlate, 2.0), (ItemId::Rotor, 2.0)],
        output: (ItemId::SmartPlating, 2.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::Stator,
        label: "Stator (15+40 -> 5)",
        building: BuildingKind::Assembler,
        inputs: &[(ItemId::SteelPipe, 15.0), (ItemId::Wire, 40.0)],
        output: (ItemId::Stator, 5.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::Motor,
        label: "Motor (10+10 -> 5)",
        building: BuildingKind::Assembler,
        inputs: &[(ItemId::Rotor, 10.0), (ItemId::Stator, 10.0)],
        output: (ItemId::Motor, 5.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::EncasedIndustrialBeam,
        label: "Encased Ind. Beam (24+30 -> 6)",
        building: BuildingKind::Assembler,
        inputs: &[(ItemId::SteelBeam, 24.0), (ItemId::Concrete, 30.0)],
        output: (ItemId::EncasedIndustrialBeam, 6.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::CircuitBoard,
        label: "Circuit Board (15 CopSh + 30 Plas -> 7.5)",
        building: BuildingKind::Assembler,
        inputs: &[(ItemId::CopperSheet, 15.0), (ItemId::Plastic, 30.0)],
        output: (ItemId::CircuitBoard, 7.5),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::AILimiter,
        label: "AI Limiter (25 CopSh + 100 QWire -> 5)",
        building: BuildingKind::Assembler,
        inputs: &[(ItemId::CopperSheet, 25.0), (ItemId::Quickwire, 100.0)],
        output: (ItemId::AILimiter, 5.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::AlcladAluminumSheet,
        label: "Alclad Alum. Sheet (30+10 -> 30)",
        building: BuildingKind::Assembler,
        inputs: &[(ItemId::AluminumIngot, 30.0), (ItemId::CopperIngot, 10.0)],
        output: (ItemId::AlcladAluminumSheet, 30.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::HeatSink,
        label: "Heat Sink (37.5 Alclad + 22.5 CopSh -> 7.5)",
        building: BuildingKind::Assembler,
        inputs: &[(ItemId::AlcladAluminumSheet, 37.5), (ItemId::CopperSheet, 22.5)],
        output: (ItemId::HeatSink, 7.5),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::ElectromagneticControlRod,
        label: "EM Control Rod (6 Stator + 4 AILim -> 4)",
        building: BuildingKind::Assembler,
        inputs: &[(ItemId::Stator, 6.0), (ItemId::AILimiter, 4.0)],
        output: (ItemId::ElectromagneticControlRod, 4.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::AutomatedWiring,
        label: "Automated Wiring (2.5 Stator + 50 Cable -> 2.5)",
        building: BuildingKind::Assembler,
        inputs: &[(ItemId::Stator, 2.5), (ItemId::Cable, 50.0)],
        output: (ItemId::AutomatedWiring, 2.5),
        byproduct: None,
        is_alternate: false,
    },
    // Refinery
    RecipeDef {
        id: RecipeId::Plastic,
        label: "Plastic (30 Oil -> 20 Plastic + 10 HOR)",
        building: BuildingKind::Refinery,
        inputs: &[(ItemId::CrudeOil, 30.0)],
        output: (ItemId::Plastic, 20.0),
        byproduct: Some((ItemId::HeavyOilResidue, 10.0)),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::Rubber,
        label: "Rubber (30 Oil -> 20 Rubber + 20 HOR)",
        building: BuildingKind::Refinery,
        inputs: &[(ItemId::CrudeOil, 30.0)],
        output: (ItemId::Rubber, 20.0),
        byproduct: Some((ItemId::HeavyOilResidue, 20.0)),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::Fuel,
        label: "Fuel (60 Oil -> 40 Fuel)",
        building: BuildingKind::Refinery,
        inputs: &[(ItemId::CrudeOil, 60.0)],
        output: (ItemId::Fuel, 40.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::HeavyOilResidue,
        label: "Heavy Oil Residue (30 Oil -> 40 HOR)",
        building: BuildingKind::Refinery,
        inputs: &[(ItemId::CrudeOil, 30.0)],
        output: (ItemId::HeavyOilResidue, 40.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::PetroleumCoke,
        label: "Petroleum Coke (40 HOR -> 120 Coke)",
        building: BuildingKind::Refinery,
        inputs: &[(ItemId::HeavyOilResidue, 40.0)],
        output: (ItemId::PetroleumCoke, 120.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::AluminaSolution,
        label: "Alumina Solution (120 Baux + 180 Water -> 120 Alumina + 50 Silica)",
        building: BuildingKind::Refinery,
        inputs: &[(ItemId::Bauxite, 120.0), (ItemId::Water, 180.0)],
        output: (ItemId::AluminaSolution, 120.0),
        byproduct: Some((ItemId::Silica, 50.0)),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::AluminumScrap,
        label: "Aluminum Scrap (240 Alumina + 120 Coal -> 360 Scrap + 120 Water)",
        building: BuildingKind::Refinery,
        inputs: &[(ItemId::Coal, 120.0), (ItemId::AluminaSolution, 240.0)],
        output: (ItemId::AluminumScrap, 360.0),
        byproduct: Some((ItemId::Water, 120.0)),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::SulfuricAcid,
        label: "Sulfuric Acid (50 Sulfur + 50 Water -> 50 Acid)",
        building: BuildingKind::Refinery,
        inputs: &[(ItemId::Sulfur, 50.0), (ItemId::Water, 50.0)],
        output: (ItemId::SulfuricAcid, 50.0),
        byproduct: None,
        is_alternate: false,
    },
    // Packager
    RecipeDef {
        id: RecipeId::PackagedWater,
        label: "Packaged Water (60 Can + 60 Water -> 60)",
        building: BuildingKind::Packager,
        inputs: &[(ItemId::EmptyCanister, 60.0), (ItemId::Water, 60.0)],
        output: (ItemId::PackagedWater, 60.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::PackagedFuel,
        label: "Packaged Fuel (40 Can + 40 Fuel -> 40)",
        building: BuildingKind::Packager,
        inputs: &[(ItemId::EmptyCanister, 40.0), (ItemId::Fuel, 40.0)],
        output: (ItemId::PackagedFuel, 40.0),
        byproduct: None,
        is_alternate: false,
    },
    // Manufacturer
    RecipeDef {
        id: RecipeId::Computer,
        label: "Computer (10 Circ + 20 Cable + 40 Plas -> 2.5)",
        building: BuildingKind::Manufacturer,
        inputs: &[
            (ItemId::CircuitBoard, 10.0),
            (ItemId::Cable, 20.0),
            (ItemId::Plastic, 40.0),
        ],
        output: (ItemId::Computer, 2.5),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::HeavyModularFrame,
        label: "Heavy Modular Frame (10 MF + 40 Pipe + 10 EncBeam + 240 Screw -> 2)",
        building: BuildingKind::Manufacturer,
        inputs: &[
            (ItemId::ModularFrame, 10.0),
            (ItemId::SteelPipe, 40.0),
            (ItemId::EncasedIndustrialBeam, 10.0),
            (ItemId::Screw, 240.0),
        ],
        output: (ItemId::HeavyModularFrame, 2.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::HighSpeedConnector,
        label: "High-Speed Connector (210 QWire + 37.5 Cable + 3.75 Circ -> 3.75)",
        building: BuildingKind::Manufacturer,
        inputs: &[
            (ItemId::Quickwire, 210.0),
            (ItemId::Cable, 37.5),
            (ItemId::CircuitBoard, 3.75),
        ],
        output: (ItemId::HighSpeedConnector, 3.75),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::Supercomputer,
        label: "Supercomputer (7.5 Comp + 3.75 AILim + 5.625 HSConn + 52.5 Plas -> 1.875)",
        building: BuildingKind::Manufacturer,
        inputs: &[
            (ItemId::Computer, 7.5),
            (ItemId::AILimiter, 3.75),
            (ItemId::HighSpeedConnector, 5.625),
            (ItemId::Plastic, 52.5),
        ],
        output: (ItemId::Supercomputer, 1.875),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::CrystalOscillator,
        label: "Crystal Oscillator (18 QCryst + 14 Cable + 2.5 RIP -> 1)",
        building: BuildingKind::Manufacturer,
        inputs: &[
            (ItemId::QuartzCrystal, 18.0),
            (ItemId::Cable, 14.0),
            (ItemId::ReinforcedIronPlate, 2.5),
        ],
        output: (ItemId::CrystalOscillator, 1.0),
        byproduct: None,
        is_alternate: false,
    },
    // Blender
    RecipeDef {
        id: RecipeId::CoolingSystem,
        label: "Cooling System (12 HeatSink + 12 Rubber + 30 Water + 150 N2 -> 6)",
        building: BuildingKind::Blender,
        inputs: &[
            (ItemId::HeatSink, 12.0),
            (ItemId::Rubber, 12.0),
            (ItemId::Water, 30.0),
            (ItemId::NitrogenGas, 150.0),
        ],
        output: (ItemId::CoolingSystem, 6.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::FusedModularFrame,
        label: "Fused Modular Frame (1.5 HMF + 75 AlCasing + 37.5 N2 -> 1.5)",
        building: BuildingKind::Blender,
        inputs: &[
            (ItemId::HeavyModularFrame, 1.5),
            (ItemId::AluminumCasing, 75.0),
            (ItemId::NitrogenGas, 37.5),
        ],
        output: (ItemId::FusedModularFrame, 1.5),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::Battery,
        label: "Battery (50 SulfAcid + 40 Alumina + 20 AlCasing -> 20 + 30 Water)",
        building: BuildingKind::Blender,
        inputs: &[
            (ItemId::AluminumCasing, 20.0),
            (ItemId::SulfuricAcid, 50.0),
            (ItemId::AluminaSolution, 40.0),
        ],
        output: (ItemId::Battery, 20.0),
        byproduct: Some((ItemId::Water, 30.0)),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::NitricAcid,
        label: "Nitric Acid (120 N2 + 30 Water + 10 IronPlate -> 30)",
        building: BuildingKind::Blender,
        inputs: &[
            (ItemId::IronPlate, 10.0),
            (ItemId::NitrogenGas, 120.0),
            (ItemId::Water, 30.0),
        ],
        output: (ItemId::NitricAcid, 30.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::Turbofuel,
        label: "Turbofuel (30 Fuel + 20 Sulfur + 40 Coal -> 30)",
        building: BuildingKind::Blender,
        inputs: &[
            (ItemId::Sulfur, 20.0),
            (ItemId::Coal, 40.0),
            (ItemId::Fuel, 30.0),
        ],
        output: (ItemId::Turbofuel, 30.0),
        byproduct: None,
        is_alternate: false,
    },
    // Particle Accelerator
    RecipeDef {
        id: RecipeId::Diamonds,
        label: "Diamonds (600 Coal -> 30)",
        building: BuildingKind::ParticleAccelerator,
        inputs: &[(ItemId::Coal, 600.0)],
        output: (ItemId::Diamonds, 30.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::NuclearPasta,
        label: "Nuclear Pasta (100 CopPwdr + 0.5 FusedMF -> 0.5)",
        building: BuildingKind::ParticleAccelerator,
        inputs: &[(ItemId::CopperPowder, 100.0), (ItemId::FusedModularFrame, 0.5)],
        output: (ItemId::NuclearPasta, 0.5),
        byproduct: None,
        is_alternate: false,
    },
    // Converter
    RecipeDef {
        id: RecipeId::FicsiteIngot,
        label: "Ficsite Ingot (40 ReSAM + 240 IronIng -> 10)",
        building: BuildingKind::Converter,
        inputs: &[(ItemId::ReanimatedSAM, 40.0), (ItemId::IronIngot, 240.0)],
        output: (ItemId::FicsiteIngot, 10.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::TimeCrystal,
        label: "Time Crystal (12 Diamonds -> 6)",
        building: BuildingKind::Converter,
        inputs: &[(ItemId::Diamonds, 12.0)],
        output: (ItemId::TimeCrystal, 6.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::ExcitedPhotonicMatter,
        label: "Excited Photonic Matter (0 -> 200 m³)",
        building: BuildingKind::Converter,
        inputs: &[],
        output: (ItemId::ExcitedPhotonicMatter, 200.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::DarkMatterResidue,
        label: "Dark Matter Residue (50 ReSAM -> 100 m³)",
        building: BuildingKind::Converter,
        inputs: &[(ItemId::ReanimatedSAM, 50.0)],
        output: (ItemId::DarkMatterResidue, 100.0),
        byproduct: None,
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::DarkMatterCrystal,
        label: "Dark Matter Crystal (30 Diamonds + 150 DMR -> 30)",
        building: BuildingKind::Converter,
        inputs: &[(ItemId::Diamonds, 30.0), (ItemId::DarkMatterResidue, 150.0)],
        output: (ItemId::DarkMatterCrystal, 30.0),
        byproduct: None,
        is_alternate: false,
    },
    // Quantum Encoder
    RecipeDef {
        id: RecipeId::SuperpositionOscillator,
        label: "Superposition Oscillator (5 DMCryst + 5 CrystOsc + 45 Alclad + 125 EPM -> 5 + 125 DMR)",
        building: BuildingKind::QuantumEncoder,
        inputs: &[
            (ItemId::DarkMatterCrystal, 5.0),
            (ItemId::CrystalOscillator, 5.0),
            (ItemId::AlcladAluminumSheet, 45.0),
            (ItemId::ExcitedPhotonicMatter, 125.0),
        ],
        output: (ItemId::SuperpositionOscillator, 5.0),
        byproduct: Some((ItemId::DarkMatterResidue, 125.0)),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::NeuralQuantumProcessor,
        label: "Neural-Quantum Processor (15 TimeCrys + 3 SuperCmp + 45 Ficsite + 75 EPM -> 3 + 75 DMR)",
        building: BuildingKind::QuantumEncoder,
        inputs: &[
            (ItemId::TimeCrystal, 15.0),
            (ItemId::Supercomputer, 3.0),
            (ItemId::FicsiteIngot, 45.0),
            (ItemId::ExcitedPhotonicMatter, 75.0),
        ],
        output: (ItemId::NeuralQuantumProcessor, 3.0),
        byproduct: Some((ItemId::DarkMatterResidue, 75.0)),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::AIExpansionServer,
        label: "AI Expansion Server (4 NQP + 4 SupOsc + 100 EPM -> 4 + 100 DMR)",
        building: BuildingKind::QuantumEncoder,
        inputs: &[
            (ItemId::NeuralQuantumProcessor, 4.0),
            (ItemId::SuperpositionOscillator, 4.0),
            (ItemId::ExcitedPhotonicMatter, 100.0),
        ],
        output: (ItemId::AIExpansionServer, 4.0),
        byproduct: Some((ItemId::DarkMatterResidue, 100.0)),
        is_alternate: false,
    },
];

pub fn recipe_by_id(id: RecipeId) -> &'static RecipeDef {
    ALL_RECIPES
        .iter()
        .find(|r| r.id == id)
        .expect("RecipeId always exists in ALL_RECIPES")
}

pub fn recipes_for_building(kind: BuildingKind) -> Vec<&'static RecipeDef> {
    let lookup_kind = match kind {
        BuildingKind::MinerMk2 | BuildingKind::MinerMk3 => BuildingKind::MinerMk1,
        other => other,
    };
    ALL_RECIPES
        .iter()
        .filter(|r| r.building == lookup_kind)
        .collect()
}

pub fn default_recipe_for_item(item: ItemId, use_cast_screw: bool) -> Option<&'static RecipeDef> {
    if item == ItemId::Screw && use_cast_screw {
        return Some(recipe_by_id(RecipeId::CastScrew));
    }
    ALL_RECIPES
        .iter()
        .find(|r| r.output.0 == item && !r.is_alternate)
}

impl BuildingKind {
    pub const EXTRACTION_BUILDINGS: [BuildingKind; 7] = [
        BuildingKind::MinerMk1,
        BuildingKind::MinerMk2,
        BuildingKind::MinerMk3,
        BuildingKind::WaterExtractor,
        BuildingKind::OilExtractor,
        BuildingKind::ResourceWellPressurizer,
        BuildingKind::ResourceWellExtractor,
    ];

    pub const PRODUCTION_BUILDINGS: [BuildingKind; 11] = [
        BuildingKind::Smelter,
        BuildingKind::Foundry,
        BuildingKind::Constructor,
        BuildingKind::Assembler,
        BuildingKind::Manufacturer,
        BuildingKind::Packager,
        BuildingKind::Refinery,
        BuildingKind::Blender,
        BuildingKind::ParticleAccelerator,
        BuildingKind::Converter,
        BuildingKind::QuantumEncoder,
    ];

    pub const BELT_LOGISTICS_BUILDINGS: [BuildingKind; 4] = [
        BuildingKind::Splitter,
        BuildingKind::Merger,
        BuildingKind::StorageContainer,
        BuildingKind::IndustrialStorageContainer,
    ];

    pub const PIPE_LOGISTICS_BUILDINGS: [BuildingKind; 5] = [
        BuildingKind::PipelineJunctionCross,
        BuildingKind::PipelinePumpMk1,
        BuildingKind::PipelinePumpMk2,
        BuildingKind::FluidBuffer,
        BuildingKind::IndustrialFluidBuffer,
    ];

    pub const POWER_BUILDINGS: [BuildingKind; 2] = [
        BuildingKind::BiomassBurner,
        BuildingKind::PowerPoleMk1,
    ];

    pub const OPTIMIZER_EXTRACTION: [BuildingKind; 6] = [
        BuildingKind::MinerMk1,
        BuildingKind::MinerMk2,
        BuildingKind::MinerMk3,
        BuildingKind::WaterExtractor,
        BuildingKind::OilExtractor,
        BuildingKind::ResourceWellExtractor,
    ];

    pub const OPTIMIZER_MACHINES: [BuildingKind; 17] = [
        BuildingKind::MinerMk1,
        BuildingKind::MinerMk2,
        BuildingKind::MinerMk3,
        BuildingKind::WaterExtractor,
        BuildingKind::OilExtractor,
        BuildingKind::ResourceWellExtractor,
        BuildingKind::Smelter,
        BuildingKind::Foundry,
        BuildingKind::Constructor,
        BuildingKind::Assembler,
        BuildingKind::Manufacturer,
        BuildingKind::Packager,
        BuildingKind::Refinery,
        BuildingKind::Blender,
        BuildingKind::ParticleAccelerator,
        BuildingKind::Converter,
        BuildingKind::QuantumEncoder,
    ];

    pub fn is_miner(self) -> bool {
        matches!(
            self,
            BuildingKind::MinerMk1 | BuildingKind::MinerMk2 | BuildingKind::MinerMk3
        )
    }

    pub fn is_extractor(self) -> bool {
        matches!(
            self,
            BuildingKind::MinerMk1
                | BuildingKind::MinerMk2
                | BuildingKind::MinerMk3
                | BuildingKind::WaterExtractor
                | BuildingKind::OilExtractor
                | BuildingKind::ResourceWellPressurizer
                | BuildingKind::ResourceWellExtractor
        )
    }

    pub fn uses_node_purity(self) -> bool {
        matches!(
            self,
            BuildingKind::MinerMk1
                | BuildingKind::MinerMk2
                | BuildingKind::MinerMk3
                | BuildingKind::OilExtractor
                | BuildingKind::ResourceWellExtractor
        )
    }

    pub fn miner_tier_multiplier(self) -> f32 {
        match self {
            BuildingKind::MinerMk1 => 1.0,
            BuildingKind::MinerMk2 => 2.0,
            BuildingKind::MinerMk3 => 4.0,
            _ => 1.0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            BuildingKind::MinerMk1 => "Miner Mk.1",
            BuildingKind::MinerMk2 => "Miner Mk.2",
            BuildingKind::MinerMk3 => "Miner Mk.3",
            BuildingKind::WaterExtractor => "Water Extractor",
            BuildingKind::OilExtractor => "Oil Extractor",
            BuildingKind::ResourceWellPressurizer => "Resource Well Pressurizer",
            BuildingKind::ResourceWellExtractor => "Resource Well Extractor",
            BuildingKind::Smelter => "Smelter",
            BuildingKind::Foundry => "Foundry",
            BuildingKind::Constructor => "Constructor",
            BuildingKind::Assembler => "Assembler",
            BuildingKind::Manufacturer => "Manufacturer",
            BuildingKind::Packager => "Packager",
            BuildingKind::Refinery => "Refinery",
            BuildingKind::Blender => "Blender",
            BuildingKind::ParticleAccelerator => "Particle Accelerator",
            BuildingKind::Converter => "Converter",
            BuildingKind::QuantumEncoder => "Quantum Encoder",
            BuildingKind::Splitter => "Splitter",
            BuildingKind::Merger => "Merger",
            BuildingKind::StorageContainer => "Storage Container",
            BuildingKind::IndustrialStorageContainer => "Industrial Storage",
            BuildingKind::PipelineJunctionCross => "Pipeline Junction Cross",
            BuildingKind::PipelinePumpMk1 => "Pipeline Pump Mk.1",
            BuildingKind::PipelinePumpMk2 => "Pipeline Pump Mk.2",
            BuildingKind::FluidBuffer => "Fluid Buffer",
            BuildingKind::IndustrialFluidBuffer => "Industrial Fluid Buffer",
            BuildingKind::BiomassBurner => "Biomass Burner",
            BuildingKind::PowerPoleMk1 => "Power Pole Mk.1",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            BuildingKind::MinerMk1 => "Miner Mk.1",
            BuildingKind::MinerMk2 => "Miner Mk.2",
            BuildingKind::MinerMk3 => "Miner Mk.3",
            BuildingKind::WaterExtractor => "Water Ext",
            BuildingKind::OilExtractor => "Oil Ext",
            BuildingKind::ResourceWellPressurizer => "Well Press",
            BuildingKind::ResourceWellExtractor => "Well Ext",
            BuildingKind::Smelter => "Smelter",
            BuildingKind::Foundry => "Foundry",
            BuildingKind::Constructor => "Constructor",
            BuildingKind::Assembler => "Assembler",
            BuildingKind::Manufacturer => "Manuf.",
            BuildingKind::Packager => "Packager",
            BuildingKind::Refinery => "Refinery",
            BuildingKind::Blender => "Blender",
            BuildingKind::ParticleAccelerator => "Part. Accel",
            BuildingKind::Converter => "Converter",
            BuildingKind::QuantumEncoder => "Q-Encoder",
            BuildingKind::Splitter => "SPL",
            BuildingKind::Merger => "MRG",
            BuildingKind::StorageContainer => "Storage",
            BuildingKind::IndustrialStorageContainer => "Ind.Stor",
            BuildingKind::PipelineJunctionCross => "JUNC",
            BuildingKind::PipelinePumpMk1 => "Pump 1",
            BuildingKind::PipelinePumpMk2 => "Pump 2",
            BuildingKind::FluidBuffer => "Buffer",
            BuildingKind::IndustrialFluidBuffer => "Ind.Buf",
            BuildingKind::BiomassBurner => "Biomass",
            BuildingKind::PowerPoleMk1 => "Pole",
        }
    }

    /// Width and length in meters (at 0° rotation facing +Y / South).
    pub fn size_m(self) -> (f32, f32) {
        match self {
            BuildingKind::MinerMk1 | BuildingKind::MinerMk2 | BuildingKind::MinerMk3 => (6.0, 14.0),
            BuildingKind::WaterExtractor => (20.0, 20.0),
            BuildingKind::OilExtractor => (10.0, 20.0),
            BuildingKind::ResourceWellPressurizer => (20.0, 20.0),
            BuildingKind::ResourceWellExtractor => (8.0, 8.0),
            BuildingKind::Smelter => (6.0, 10.0),
            BuildingKind::Foundry => (10.0, 10.0),
            BuildingKind::Constructor => (8.0, 10.0),
            BuildingKind::Assembler => (10.0, 16.0),
            BuildingKind::Manufacturer => (18.0, 20.0),
            BuildingKind::Packager => (8.0, 8.0),
            BuildingKind::Refinery => (10.0, 20.0),
            BuildingKind::Blender => (18.0, 16.0),
            BuildingKind::ParticleAccelerator => (24.0, 38.0),
            BuildingKind::Converter => (16.0, 16.0),
            BuildingKind::QuantumEncoder => (22.0, 50.0),
            BuildingKind::Splitter | BuildingKind::Merger => (4.0, 4.0),
            BuildingKind::StorageContainer | BuildingKind::IndustrialStorageContainer => {
                (6.0, 10.0)
            }
            BuildingKind::PipelineJunctionCross
            | BuildingKind::PipelinePumpMk1
            | BuildingKind::PipelinePumpMk2 => (4.0, 4.0),
            BuildingKind::FluidBuffer => (6.0, 6.0),
            BuildingKind::IndustrialFluidBuffer => (14.0, 14.0),
            BuildingKind::BiomassBurner => (8.0, 8.0),
            BuildingKind::PowerPoleMk1 => (2.0, 2.0),
        }
    }

    /// Base power consumption in MW (negative = generates power).
    pub fn base_power_mw(self) -> f32 {
        match self {
            BuildingKind::MinerMk1 => 5.0,
            BuildingKind::MinerMk2 => 15.0,
            BuildingKind::MinerMk3 => 45.0,
            BuildingKind::WaterExtractor => 20.0,
            BuildingKind::OilExtractor => 40.0,
            BuildingKind::ResourceWellPressurizer => 150.0,
            BuildingKind::ResourceWellExtractor => 0.0,
            BuildingKind::Smelter => 4.0,
            BuildingKind::Foundry => 16.0,
            BuildingKind::Constructor => 4.0,
            BuildingKind::Assembler => 15.0,
            BuildingKind::Manufacturer => 55.0,
            BuildingKind::Packager => 10.0,
            BuildingKind::Refinery => 30.0,
            BuildingKind::Blender => 75.0,
            BuildingKind::ParticleAccelerator => 500.0,
            BuildingKind::Converter => 250.0,
            BuildingKind::QuantumEncoder => 1000.0,
            BuildingKind::Splitter
            | BuildingKind::Merger
            | BuildingKind::StorageContainer
            | BuildingKind::IndustrialStorageContainer
            | BuildingKind::PipelineJunctionCross
            | BuildingKind::FluidBuffer
            | BuildingKind::IndustrialFluidBuffer
            | BuildingKind::PowerPoleMk1 => 0.0,
            BuildingKind::PipelinePumpMk1 => 4.0,
            BuildingKind::PipelinePumpMk2 => 8.0,
            BuildingKind::BiomassBurner => -30.0,
        }
    }

    pub fn supports_recipes(self) -> bool {
        matches!(
            self,
            BuildingKind::MinerMk1
                | BuildingKind::MinerMk2
                | BuildingKind::MinerMk3
                | BuildingKind::WaterExtractor
                | BuildingKind::OilExtractor
                | BuildingKind::ResourceWellExtractor
                | BuildingKind::Smelter
                | BuildingKind::Foundry
                | BuildingKind::Constructor
                | BuildingKind::Assembler
                | BuildingKind::Manufacturer
                | BuildingKind::Packager
                | BuildingKind::Refinery
                | BuildingKind::Blender
                | BuildingKind::ParticleAccelerator
                | BuildingKind::Converter
                | BuildingKind::QuantumEncoder
        )
    }

    pub fn ports(self) -> &'static [PortDef] {
        use PortKind::{Bidirectional, Input, Output};
        use PortMedium::{Belt, Pipe};
        match self {
            BuildingKind::MinerMk1 | BuildingKind::MinerMk2 | BuildingKind::MinerMk3 => &[PortDef {
                kind: Output,
                medium: Belt,
                local_x: 0.0,
                local_y: 7.0,
                dir_x: 0.0,
                dir_y: 1.0,
            }],
            BuildingKind::WaterExtractor | BuildingKind::OilExtractor => &[PortDef {
                kind: Output,
                medium: Pipe,
                local_x: 0.0,
                local_y: 10.0,
                dir_x: 0.0,
                dir_y: 1.0,
            }],
            BuildingKind::ResourceWellPressurizer => &[],
            BuildingKind::ResourceWellExtractor => &[PortDef {
                kind: Output,
                medium: Pipe,
                local_x: 0.0,
                local_y: 4.0,
                dir_x: 0.0,
                dir_y: 1.0,
            }],
            BuildingKind::Smelter
            | BuildingKind::Constructor
            | BuildingKind::StorageContainer => &[
                PortDef {
                    kind: Input,
                    medium: Belt,
                    local_x: 0.0,
                    local_y: -5.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Output,
                    medium: Belt,
                    local_x: 0.0,
                    local_y: 5.0,
                    dir_x: 0.0,
                    dir_y: 1.0,
                },
            ],
            BuildingKind::IndustrialStorageContainer => &[
                PortDef {
                    kind: Input,
                    medium: Belt,
                    local_x: -2.0,
                    local_y: -5.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Input,
                    medium: Belt,
                    local_x: 2.0,
                    local_y: -5.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Output,
                    medium: Belt,
                    local_x: -2.0,
                    local_y: 5.0,
                    dir_x: 0.0,
                    dir_y: 1.0,
                },
                PortDef {
                    kind: Output,
                    medium: Belt,
                    local_x: 2.0,
                    local_y: 5.0,
                    dir_x: 0.0,
                    dir_y: 1.0,
                },
            ],
            BuildingKind::Foundry => &[
                PortDef {
                    kind: Input,
                    medium: Belt,
                    local_x: -2.0,
                    local_y: -5.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Input,
                    medium: Belt,
                    local_x: 2.0,
                    local_y: -5.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Output,
                    medium: Belt,
                    local_x: 0.0,
                    local_y: 5.0,
                    dir_x: 0.0,
                    dir_y: 1.0,
                },
            ],
            BuildingKind::Assembler => &[
                PortDef {
                    kind: Input,
                    medium: Belt,
                    local_x: -2.0,
                    local_y: -8.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Input,
                    medium: Belt,
                    local_x: 2.0,
                    local_y: -8.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Output,
                    medium: Belt,
                    local_x: 0.0,
                    local_y: 8.0,
                    dir_x: 0.0,
                    dir_y: 1.0,
                },
            ],
            BuildingKind::Manufacturer => &[
                PortDef {
                    kind: Input,
                    medium: Belt,
                    local_x: -6.0,
                    local_y: -10.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Input,
                    medium: Belt,
                    local_x: -2.0,
                    local_y: -10.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Input,
                    medium: Belt,
                    local_x: 2.0,
                    local_y: -10.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Input,
                    medium: Belt,
                    local_x: 6.0,
                    local_y: -10.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Output,
                    medium: Belt,
                    local_x: 0.0,
                    local_y: 10.0,
                    dir_x: 0.0,
                    dir_y: 1.0,
                },
            ],
            BuildingKind::Packager => &[
                PortDef {
                    kind: Input,
                    medium: Belt,
                    local_x: -2.0,
                    local_y: -4.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Input,
                    medium: Pipe,
                    local_x: 2.0,
                    local_y: -4.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Output,
                    medium: Belt,
                    local_x: -2.0,
                    local_y: 4.0,
                    dir_x: 0.0,
                    dir_y: 1.0,
                },
                PortDef {
                    kind: Output,
                    medium: Pipe,
                    local_x: 2.0,
                    local_y: 4.0,
                    dir_x: 0.0,
                    dir_y: 1.0,
                },
            ],
            BuildingKind::Refinery => &[
                PortDef {
                    kind: Input,
                    medium: Belt,
                    local_x: -2.0,
                    local_y: -10.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Input,
                    medium: Pipe,
                    local_x: 2.0,
                    local_y: -10.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Output,
                    medium: Belt,
                    local_x: -2.0,
                    local_y: 10.0,
                    dir_x: 0.0,
                    dir_y: 1.0,
                },
                PortDef {
                    kind: Output,
                    medium: Pipe,
                    local_x: 2.0,
                    local_y: 10.0,
                    dir_x: 0.0,
                    dir_y: 1.0,
                },
            ],
            BuildingKind::Blender => &[
                PortDef {
                    kind: Input,
                    medium: Belt,
                    local_x: -6.0,
                    local_y: -8.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Input,
                    medium: Belt,
                    local_x: -2.0,
                    local_y: -8.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Input,
                    medium: Pipe,
                    local_x: 2.0,
                    local_y: -8.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Input,
                    medium: Pipe,
                    local_x: 6.0,
                    local_y: -8.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Output,
                    medium: Belt,
                    local_x: -2.0,
                    local_y: 8.0,
                    dir_x: 0.0,
                    dir_y: 1.0,
                },
                PortDef {
                    kind: Output,
                    medium: Pipe,
                    local_x: 2.0,
                    local_y: 8.0,
                    dir_x: 0.0,
                    dir_y: 1.0,
                },
            ],
            BuildingKind::ParticleAccelerator => &[
                PortDef {
                    kind: Input,
                    medium: Belt,
                    local_x: -6.0,
                    local_y: -19.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Input,
                    medium: Belt,
                    local_x: 0.0,
                    local_y: -19.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Input,
                    medium: Pipe,
                    local_x: 6.0,
                    local_y: -19.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Output,
                    medium: Belt,
                    local_x: 0.0,
                    local_y: 19.0,
                    dir_x: 0.0,
                    dir_y: 1.0,
                },
            ],
            BuildingKind::Converter => &[
                PortDef {
                    kind: Input,
                    medium: Belt,
                    local_x: -4.0,
                    local_y: -8.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Input,
                    medium: Belt,
                    local_x: 4.0,
                    local_y: -8.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Output,
                    medium: Belt,
                    local_x: -4.0,
                    local_y: 8.0,
                    dir_x: 0.0,
                    dir_y: 1.0,
                },
                PortDef {
                    kind: Output,
                    medium: Pipe,
                    local_x: 4.0,
                    local_y: 8.0,
                    dir_x: 0.0,
                    dir_y: 1.0,
                },
            ],
            BuildingKind::QuantumEncoder => &[
                PortDef {
                    kind: Input,
                    medium: Belt,
                    local_x: -6.0,
                    local_y: -25.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Input,
                    medium: Belt,
                    local_x: -2.0,
                    local_y: -25.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Input,
                    medium: Belt,
                    local_x: 2.0,
                    local_y: -25.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Input,
                    medium: Pipe,
                    local_x: 6.0,
                    local_y: -25.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Output,
                    medium: Belt,
                    local_x: -4.0,
                    local_y: 25.0,
                    dir_x: 0.0,
                    dir_y: 1.0,
                },
                PortDef {
                    kind: Output,
                    medium: Pipe,
                    local_x: 4.0,
                    local_y: 25.0,
                    dir_x: 0.0,
                    dir_y: 1.0,
                },
            ],
            BuildingKind::Splitter => &[
                PortDef {
                    kind: Input,
                    medium: Belt,
                    local_x: 0.0,
                    local_y: -2.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Output,
                    medium: Belt,
                    local_x: -2.0,
                    local_y: 0.0,
                    dir_x: -1.0,
                    dir_y: 0.0,
                },
                PortDef {
                    kind: Output,
                    medium: Belt,
                    local_x: 0.0,
                    local_y: 2.0,
                    dir_x: 0.0,
                    dir_y: 1.0,
                },
                PortDef {
                    kind: Output,
                    medium: Belt,
                    local_x: 2.0,
                    local_y: 0.0,
                    dir_x: 1.0,
                    dir_y: 0.0,
                },
            ],
            BuildingKind::Merger => &[
                PortDef {
                    kind: Input,
                    medium: Belt,
                    local_x: -2.0,
                    local_y: 0.0,
                    dir_x: -1.0,
                    dir_y: 0.0,
                },
                PortDef {
                    kind: Input,
                    medium: Belt,
                    local_x: 0.0,
                    local_y: -2.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Input,
                    medium: Belt,
                    local_x: 2.0,
                    local_y: 0.0,
                    dir_x: 1.0,
                    dir_y: 0.0,
                },
                PortDef {
                    kind: Output,
                    medium: Belt,
                    local_x: 0.0,
                    local_y: 2.0,
                    dir_x: 0.0,
                    dir_y: 1.0,
                },
            ],
            BuildingKind::PipelineJunctionCross => &[
                PortDef {
                    kind: Bidirectional,
                    medium: Pipe,
                    local_x: 0.0,
                    local_y: -2.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Bidirectional,
                    medium: Pipe,
                    local_x: -2.0,
                    local_y: 0.0,
                    dir_x: -1.0,
                    dir_y: 0.0,
                },
                PortDef {
                    kind: Bidirectional,
                    medium: Pipe,
                    local_x: 0.0,
                    local_y: 2.0,
                    dir_x: 0.0,
                    dir_y: 1.0,
                },
                PortDef {
                    kind: Bidirectional,
                    medium: Pipe,
                    local_x: 2.0,
                    local_y: 0.0,
                    dir_x: 1.0,
                    dir_y: 0.0,
                },
            ],
            BuildingKind::PipelinePumpMk1 | BuildingKind::PipelinePumpMk2 => &[
                PortDef {
                    kind: Input,
                    medium: Pipe,
                    local_x: 0.0,
                    local_y: -2.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Output,
                    medium: Pipe,
                    local_x: 0.0,
                    local_y: 2.0,
                    dir_x: 0.0,
                    dir_y: 1.0,
                },
            ],
            BuildingKind::FluidBuffer => &[
                PortDef {
                    kind: Input,
                    medium: Pipe,
                    local_x: 0.0,
                    local_y: -3.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Output,
                    medium: Pipe,
                    local_x: 0.0,
                    local_y: 3.0,
                    dir_x: 0.0,
                    dir_y: 1.0,
                },
            ],
            BuildingKind::IndustrialFluidBuffer => &[
                PortDef {
                    kind: Input,
                    medium: Pipe,
                    local_x: 0.0,
                    local_y: -7.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: Output,
                    medium: Pipe,
                    local_x: 0.0,
                    local_y: 7.0,
                    dir_x: 0.0,
                    dir_y: 1.0,
                },
            ],
            BuildingKind::BiomassBurner => &[PortDef {
                kind: Input,
                medium: Belt,
                local_x: 0.0,
                local_y: -4.0,
                dir_x: 0.0,
                dir_y: -1.0,
            }],
            BuildingKind::PowerPoleMk1 => &[],
        }
    }

    pub fn build_cost(self) -> &'static [(&'static str, u32)] {
        match self {
            BuildingKind::MinerMk1 => &[
                ("Portable Miner", 1),
                ("Iron Plate", 10),
                ("Concrete", 10),
            ],
            BuildingKind::MinerMk2 => &[
                ("Portable Miner", 2),
                ("Encased Industrial Beam", 10),
                ("Steel Pipe", 20),
                ("Modular Frame", 10),
            ],
            BuildingKind::MinerMk3 => &[
                ("Portable Miner", 3),
                ("Steel Pipe", 50),
                ("Supercomputer", 5),
                ("Fused Modular Frame", 10),
                ("Turbo Motor", 3),
            ],
            BuildingKind::WaterExtractor => &[
                ("Copper Sheet", 20),
                ("Reinforced Iron Plate", 10),
                ("Rotor", 10),
            ],
            BuildingKind::OilExtractor => &[
                ("Motor", 15),
                ("Encased Industrial Beam", 20),
                ("Cable", 60),
            ],
            BuildingKind::ResourceWellPressurizer => &[
                ("Wire", 200),
                ("Rubber", 50),
                ("Encased Industrial Beam", 50),
                ("Motor", 50),
                ("Alclad Aluminum Sheet", 50),
            ],
            BuildingKind::ResourceWellExtractor => &[
                ("Steel Beam", 10),
                ("Plastic", 10),
            ],
            BuildingKind::Smelter => &[("Iron Rod", 5), ("Wire", 8)],
            BuildingKind::Foundry => &[
                ("Modular Frame", 10),
                ("Rotor", 4),
                ("Concrete", 20),
            ],
            BuildingKind::Constructor => &[("Reinforced Iron Plate", 2), ("Cable", 8)],
            BuildingKind::Assembler => &[
                ("Reinforced Iron Plate", 8),
                ("Rotor", 4),
                ("Cable", 10),
            ],
            BuildingKind::Manufacturer => &[
                ("Motor", 10),
                ("Heavy Modular Frame", 10),
                ("Cable", 50),
                ("Plastic", 50),
            ],
            BuildingKind::Packager => &[
                ("Steel Beam", 20),
                ("Rubber", 10),
                ("Plastic", 10),
            ],
            BuildingKind::Refinery => &[
                ("Motor", 10),
                ("Encased Industrial Beam", 10),
                ("Steel Pipe", 30),
                ("Copper Sheet", 20),
            ],
            BuildingKind::Blender => &[
                ("Motor", 20),
                ("Heavy Modular Frame", 10),
                ("Aluminum Casing", 50),
                ("Radio Control Unit", 5),
            ],
            BuildingKind::ParticleAccelerator => &[
                ("Radio Control Unit", 25),
                ("Electromagnetic Control Rod", 100),
                ("Supercomputer", 10),
                ("Cooling System", 50),
                ("Fused Modular Frame", 20),
                ("Turbo Motor", 10),
            ],
            BuildingKind::Converter => &[
                ("Fused Modular Frame", 10),
                ("Cooling System", 25),
                ("Radio Control Unit", 50),
                ("SAM Fluctuator", 100),
            ],
            BuildingKind::QuantumEncoder => &[
                ("Turbo Motor", 20),
                ("Supercomputer", 20),
                ("Cooling System", 50),
                ("Time Crystal", 50),
                ("Ficsite Trigon", 100),
            ],
            BuildingKind::Splitter => &[("Iron Plate", 2), ("Cable", 2)],
            BuildingKind::Merger => &[("Iron Plate", 2), ("Iron Rod", 2)],
            BuildingKind::StorageContainer => &[("Iron Plate", 10), ("Iron Rod", 10)],
            BuildingKind::IndustrialStorageContainer => &[("Steel Beam", 20), ("Steel Pipe", 20)],
            BuildingKind::PipelineJunctionCross => &[("Copper Sheet", 5)],
            BuildingKind::PipelinePumpMk1 => &[("Copper Sheet", 2), ("Rotor", 2)],
            BuildingKind::PipelinePumpMk2 => &[
                ("Motor", 2),
                ("Encased Industrial Beam", 4),
                ("Plastic", 8),
            ],
            BuildingKind::FluidBuffer => &[("Copper Sheet", 10), ("Modular Frame", 5)],
            BuildingKind::IndustrialFluidBuffer => &[
                ("Plastic", 30),
                ("Heavy Modular Frame", 12),
            ],
            BuildingKind::BiomassBurner => &[
                ("Iron Plate", 15),
                ("Iron Rod", 15),
                ("Wire", 25),
            ],
            BuildingKind::PowerPoleMk1 => &[("Wire", 3), ("Iron Rod", 1), ("Concrete", 1)],
        }
    }
}

/// Computes actual power draw or generation for a given clock percentage in Satisfactory 1.0.
pub fn power_at_clock(kind: BuildingKind, clock_pct: f32) -> f32 {
    let base = kind.base_power_mw();
    if base == 0.0 {
        return 0.0;
    }
    let ratio = (clock_pct / 100.0).clamp(0.01, 2.5);
    if base < 0.0 {
        base * ratio
    } else {
        base * ratio.powf(1.321928)
    }
}

pub fn power_shards_for_clock(clock_pct: f32) -> u32 {
    if clock_pct <= 100.01 {
        0
    } else {
        (((clock_pct - 100.0 - 0.005).max(0.0)) / 50.0)
            .ceil()
            .clamp(1.0, 3.0) as u32
    }
}

pub fn add_foundation_cost(totals: &mut BTreeMap<String, u32>, foundation_count: usize) {
    if foundation_count > 0 {
        *totals.entry("Concrete".to_string()).or_insert(0) += (foundation_count as u32) * 5;
    }
}
