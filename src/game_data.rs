use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Standard Satisfactory foundation size in meters (8m x 8m).
pub const FOUNDATION_SIZE_M: f32 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum BuildingKind {
    MinerMk1,
    Smelter,
    Foundry,
    Constructor,
    Assembler,
    Splitter,
    Merger,
    StorageContainer,
    BiomassBurner,
    PowerPoleMk1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortKind {
    Input,
    Output,
}

#[derive(Debug, Clone, Copy)]
pub struct PortDef {
    pub kind: PortKind,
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
}

impl BeltTier {
    pub const ALL: [BeltTier; 5] = [
        BeltTier::Mk1,
        BeltTier::Mk2,
        BeltTier::Mk3,
        BeltTier::Mk4,
        BeltTier::Mk5,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BeltTier::Mk1 => "Belt Mk.1 (60/m)",
            BeltTier::Mk2 => "Belt Mk.2 (120/m)",
            BeltTier::Mk3 => "Belt Mk.3 (270/m)",
            BeltTier::Mk4 => "Belt Mk.4 (480/m)",
            BeltTier::Mk5 => "Belt Mk.5 (780/m)",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            BeltTier::Mk1 => "Mk.1",
            BeltTier::Mk2 => "Mk.2",
            BeltTier::Mk3 => "Mk.3",
            BeltTier::Mk4 => "Mk.4",
            BeltTier::Mk5 => "Mk.5",
        }
    }

    pub fn capacity_per_min(self) -> f32 {
        match self {
            BeltTier::Mk1 => 60.0,
            BeltTier::Mk2 => 120.0,
            BeltTier::Mk3 => 270.0,
            BeltTier::Mk4 => 480.0,
            BeltTier::Mk5 => 780.0,
        }
    }

    pub fn min_for_rate(rate: f32) -> BeltTier {
        for tier in BeltTier::ALL {
            if rate <= tier.capacity_per_min() + 0.01 {
                return tier;
            }
        }
        BeltTier::Mk5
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
            NodePurity::Impure => "Impure (30/m)",
            NodePurity::Normal => "Normal (60/m)",
            NodePurity::Pure => "Pure (120/m)",
        }
    }

    pub fn miner_mk1_rate(self) -> f32 {
        match self {
            NodePurity::Impure => 30.0,
            NodePurity::Normal => 60.0,
            NodePurity::Pure => 120.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ItemId {
    IronOre,
    CopperOre,
    Limestone,
    Coal,
    IronIngot,
    CopperIngot,
    SteelIngot,
    Concrete,
    IronPlate,
    IronRod,
    Screw,
    Wire,
    Cable,
    CopperSheet,
    SteelBeam,
    SteelPipe,
    ReinforcedIronPlate,
    Rotor,
    ModularFrame,
    SmartPlating,
    Stator,
    Motor,
    EncasedIndustrialBeam,
}

impl ItemId {
    pub const ALL_CRAFTABLE: [ItemId; 19] = [
        ItemId::Concrete,
        ItemId::IronIngot,
        ItemId::CopperIngot,
        ItemId::SteelIngot,
        ItemId::IronPlate,
        ItemId::IronRod,
        ItemId::Screw,
        ItemId::Wire,
        ItemId::Cable,
        ItemId::CopperSheet,
        ItemId::SteelBeam,
        ItemId::SteelPipe,
        ItemId::ReinforcedIronPlate,
        ItemId::Rotor,
        ItemId::ModularFrame,
        ItemId::SmartPlating,
        ItemId::Stator,
        ItemId::Motor,
        ItemId::EncasedIndustrialBeam,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ItemId::IronOre => "Iron Ore",
            ItemId::CopperOre => "Copper Ore",
            ItemId::Limestone => "Limestone",
            ItemId::Coal => "Coal",
            ItemId::IronIngot => "Iron Ingot",
            ItemId::CopperIngot => "Copper Ingot",
            ItemId::SteelIngot => "Steel Ingot",
            ItemId::Concrete => "Concrete",
            ItemId::IronPlate => "Iron Plate",
            ItemId::IronRod => "Iron Rod",
            ItemId::Screw => "Screw",
            ItemId::Wire => "Wire",
            ItemId::Cable => "Cable",
            ItemId::CopperSheet => "Copper Sheet",
            ItemId::SteelBeam => "Steel Beam",
            ItemId::SteelPipe => "Steel Pipe",
            ItemId::ReinforcedIronPlate => "Reinforced Iron Plate",
            ItemId::Rotor => "Rotor",
            ItemId::ModularFrame => "Modular Frame",
            ItemId::SmartPlating => "Smart Plating",
            ItemId::Stator => "Stator",
            ItemId::Motor => "Motor",
            ItemId::EncasedIndustrialBeam => "Encased Industrial Beam",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            ItemId::IronOre => "IronOre",
            ItemId::CopperOre => "CopOre",
            ItemId::Limestone => "Limestone",
            ItemId::Coal => "Coal",
            ItemId::IronIngot => "IronIng",
            ItemId::CopperIngot => "CopIng",
            ItemId::SteelIngot => "SteelIng",
            ItemId::Concrete => "Concrete",
            ItemId::IronPlate => "Plates",
            ItemId::IronRod => "Rods",
            ItemId::Screw => "Screws",
            ItemId::Wire => "Wire",
            ItemId::Cable => "Cable",
            ItemId::CopperSheet => "CopSheet",
            ItemId::SteelBeam => "Beams",
            ItemId::SteelPipe => "Pipes",
            ItemId::ReinforcedIronPlate => "RIP",
            ItemId::Rotor => "Rotor",
            ItemId::ModularFrame => "ModFrame",
            ItemId::SmartPlating => "SmartPlt",
            ItemId::Stator => "Stator",
            ItemId::Motor => "Motor",
            ItemId::EncasedIndustrialBeam => "EncBeam",
        }
    }

    pub fn is_raw_ore(self) -> bool {
        matches!(
            self,
            ItemId::IronOre | ItemId::CopperOre | ItemId::Limestone | ItemId::Coal
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RecipeId {
    MineIron,
    MineCopper,
    MineLimestone,
    MineCoal,
    IronIngot,
    CopperIngot,
    SteelIngot,
    Concrete,
    IronPlate,
    IronRod,
    Screw,
    CastScrew,
    Wire,
    Cable,
    CopperSheet,
    SteelBeam,
    SteelPipe,
    ReinforcedIronPlate,
    Rotor,
    ModularFrame,
    SmartPlating,
    Stator,
    Motor,
    EncasedIndustrialBeam,
}

#[derive(Debug, Clone, Copy)]
pub struct RecipeDef {
    pub id: RecipeId,
    pub label: &'static str,
    pub building: BuildingKind,
    pub inputs: &'static [(ItemId, f32)],
    pub output: (ItemId, f32),
    pub is_alternate: bool,
}

pub const ALL_RECIPES: &[RecipeDef] = &[
    // Extractors (base 60/min = Normal node on Miner Mk.1)
    RecipeDef {
        id: RecipeId::MineIron,
        label: "Mine Iron Ore (Normal 60/m)",
        building: BuildingKind::MinerMk1,
        inputs: &[],
        output: (ItemId::IronOre, 60.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::MineCopper,
        label: "Mine Copper Ore (Normal 60/m)",
        building: BuildingKind::MinerMk1,
        inputs: &[],
        output: (ItemId::CopperOre, 60.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::MineLimestone,
        label: "Mine Limestone (Normal 60/m)",
        building: BuildingKind::MinerMk1,
        inputs: &[],
        output: (ItemId::Limestone, 60.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::MineCoal,
        label: "Mine Coal (Normal 60/m)",
        building: BuildingKind::MinerMk1,
        inputs: &[],
        output: (ItemId::Coal, 60.0),
        is_alternate: false,
    },
    // Smelter
    RecipeDef {
        id: RecipeId::IronIngot,
        label: "Iron Ingot (30 -> 30)",
        building: BuildingKind::Smelter,
        inputs: &[(ItemId::IronOre, 30.0)],
        output: (ItemId::IronIngot, 30.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::CopperIngot,
        label: "Copper Ingot (30 -> 30)",
        building: BuildingKind::Smelter,
        inputs: &[(ItemId::CopperOre, 30.0)],
        output: (ItemId::CopperIngot, 30.0),
        is_alternate: false,
    },
    // Foundry
    RecipeDef {
        id: RecipeId::SteelIngot,
        label: "Steel Ingot (45+45 -> 45)",
        building: BuildingKind::Foundry,
        inputs: &[(ItemId::IronOre, 45.0), (ItemId::Coal, 45.0)],
        output: (ItemId::SteelIngot, 45.0),
        is_alternate: false,
    },
    // Constructor
    RecipeDef {
        id: RecipeId::Concrete,
        label: "Concrete (45 -> 15)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::Limestone, 45.0)],
        output: (ItemId::Concrete, 15.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::IronPlate,
        label: "Iron Plate (30 -> 20)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::IronIngot, 30.0)],
        output: (ItemId::IronPlate, 20.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::IronRod,
        label: "Iron Rod (15 -> 15)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::IronIngot, 15.0)],
        output: (ItemId::IronRod, 15.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::Screw,
        label: "Screw (10 -> 40)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::IronRod, 10.0)],
        output: (ItemId::Screw, 40.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::CastScrew,
        label: "[Alt] Cast Screw (12.5 -> 50)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::IronIngot, 12.5)],
        output: (ItemId::Screw, 50.0),
        is_alternate: true,
    },
    RecipeDef {
        id: RecipeId::Wire,
        label: "Wire (15 -> 30)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::CopperIngot, 15.0)],
        output: (ItemId::Wire, 30.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::Cable,
        label: "Cable (60 -> 30)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::Wire, 60.0)],
        output: (ItemId::Cable, 30.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::CopperSheet,
        label: "Copper Sheet (20 -> 10)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::CopperIngot, 20.0)],
        output: (ItemId::CopperSheet, 10.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::SteelBeam,
        label: "Steel Beam (60 -> 15)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::SteelIngot, 60.0)],
        output: (ItemId::SteelBeam, 15.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::SteelPipe,
        label: "Steel Pipe (30 -> 20)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::SteelIngot, 30.0)],
        output: (ItemId::SteelPipe, 20.0),
        is_alternate: false,
    },
    // Assembler
    RecipeDef {
        id: RecipeId::ReinforcedIronPlate,
        label: "Reinforced Iron Plate (30+60 -> 5)",
        building: BuildingKind::Assembler,
        inputs: &[(ItemId::IronPlate, 30.0), (ItemId::Screw, 60.0)],
        output: (ItemId::ReinforcedIronPlate, 5.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::Rotor,
        label: "Rotor (20+100 -> 4)",
        building: BuildingKind::Assembler,
        inputs: &[(ItemId::IronRod, 20.0), (ItemId::Screw, 100.0)],
        output: (ItemId::Rotor, 4.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::ModularFrame,
        label: "Modular Frame (3+12 -> 2)",
        building: BuildingKind::Assembler,
        inputs: &[(ItemId::ReinforcedIronPlate, 3.0), (ItemId::IronRod, 12.0)],
        output: (ItemId::ModularFrame, 2.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::SmartPlating,
        label: "Smart Plating (2+2 -> 2)",
        building: BuildingKind::Assembler,
        inputs: &[(ItemId::ReinforcedIronPlate, 2.0), (ItemId::Rotor, 2.0)],
        output: (ItemId::SmartPlating, 2.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::Stator,
        label: "Stator (15+40 -> 5)",
        building: BuildingKind::Assembler,
        inputs: &[(ItemId::SteelPipe, 15.0), (ItemId::Wire, 40.0)],
        output: (ItemId::Stator, 5.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::Motor,
        label: "Motor (10+10 -> 5)",
        building: BuildingKind::Assembler,
        inputs: &[(ItemId::Rotor, 10.0), (ItemId::Stator, 10.0)],
        output: (ItemId::Motor, 5.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::EncasedIndustrialBeam,
        label: "Encased Ind. Beam (24+30 -> 6)",
        building: BuildingKind::Assembler,
        inputs: &[(ItemId::SteelBeam, 24.0), (ItemId::Concrete, 30.0)],
        output: (ItemId::EncasedIndustrialBeam, 6.0),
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
    ALL_RECIPES.iter().filter(|r| r.building == kind).collect()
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
    pub const ALL_PLACEABLE: [BuildingKind; 10] = [
        BuildingKind::MinerMk1,
        BuildingKind::Smelter,
        BuildingKind::Foundry,
        BuildingKind::Constructor,
        BuildingKind::Assembler,
        BuildingKind::Splitter,
        BuildingKind::Merger,
        BuildingKind::StorageContainer,
        BuildingKind::BiomassBurner,
        BuildingKind::PowerPoleMk1,
    ];

    pub const OPTIMIZER_MACHINES: [BuildingKind; 5] = [
        BuildingKind::MinerMk1,
        BuildingKind::Smelter,
        BuildingKind::Foundry,
        BuildingKind::Constructor,
        BuildingKind::Assembler,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BuildingKind::MinerMk1 => "Miner Mk.1",
            BuildingKind::Smelter => "Smelter",
            BuildingKind::Foundry => "Foundry",
            BuildingKind::Constructor => "Constructor",
            BuildingKind::Assembler => "Assembler",
            BuildingKind::Splitter => "Splitter",
            BuildingKind::Merger => "Merger",
            BuildingKind::StorageContainer => "Storage Container",
            BuildingKind::BiomassBurner => "Biomass Burner",
            BuildingKind::PowerPoleMk1 => "Power Pole Mk.1",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            BuildingKind::MinerMk1 => "Miner Mk.1",
            BuildingKind::Smelter => "Smelter",
            BuildingKind::Foundry => "Foundry",
            BuildingKind::Constructor => "Constructor",
            BuildingKind::Assembler => "Assembler",
            BuildingKind::Splitter => "SPL",
            BuildingKind::Merger => "MRG",
            BuildingKind::StorageContainer => "Storage",
            BuildingKind::BiomassBurner => "Biomass",
            BuildingKind::PowerPoleMk1 => "Pole",
        }
    }

    /// Width and length in meters (at 0° rotation facing +Y / South).
    pub fn size_m(self) -> (f32, f32) {
        match self {
            BuildingKind::MinerMk1 => (6.0, 14.0),
            BuildingKind::Smelter => (6.0, 10.0),
            BuildingKind::Foundry => (10.0, 10.0),
            BuildingKind::Constructor => (8.0, 10.0),
            BuildingKind::Assembler => (10.0, 16.0),
            BuildingKind::Splitter => (4.0, 4.0),
            BuildingKind::Merger => (4.0, 4.0),
            BuildingKind::StorageContainer => (6.0, 10.0),
            BuildingKind::BiomassBurner => (8.0, 8.0),
            BuildingKind::PowerPoleMk1 => (2.0, 2.0),
        }
    }

    /// Base power consumption in MW (negative = generates power).
    pub fn base_power_mw(self) -> f32 {
        match self {
            BuildingKind::MinerMk1 => 5.0,
            BuildingKind::Smelter => 4.0,
            BuildingKind::Foundry => 16.0,
            BuildingKind::Constructor => 4.0,
            BuildingKind::Assembler => 15.0,
            BuildingKind::Splitter => 0.0,
            BuildingKind::Merger => 0.0,
            BuildingKind::StorageContainer => 0.0,
            BuildingKind::BiomassBurner => -30.0,
            BuildingKind::PowerPoleMk1 => 0.0,
        }
    }

    pub fn supports_recipes(self) -> bool {
        matches!(
            self,
            BuildingKind::MinerMk1
                | BuildingKind::Smelter
                | BuildingKind::Foundry
                | BuildingKind::Constructor
                | BuildingKind::Assembler
        )
    }

    pub fn ports(self) -> &'static [PortDef] {
        match self {
            BuildingKind::MinerMk1 => &[PortDef {
                kind: PortKind::Output,
                local_x: 0.0,
                local_y: 7.0,
                dir_x: 0.0,
                dir_y: 1.0,
            }],
            BuildingKind::Smelter | BuildingKind::Constructor | BuildingKind::StorageContainer => &[
                PortDef {
                    kind: PortKind::Input,
                    local_x: 0.0,
                    local_y: -5.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: PortKind::Output,
                    local_x: 0.0,
                    local_y: 5.0,
                    dir_x: 0.0,
                    dir_y: 1.0,
                },
            ],
            BuildingKind::Foundry => &[
                PortDef {
                    kind: PortKind::Input,
                    local_x: -2.0,
                    local_y: -5.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: PortKind::Input,
                    local_x: 2.0,
                    local_y: -5.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: PortKind::Output,
                    local_x: 0.0,
                    local_y: 5.0,
                    dir_x: 0.0,
                    dir_y: 1.0,
                },
            ],
            BuildingKind::Assembler => &[
                PortDef {
                    kind: PortKind::Input,
                    local_x: -2.0,
                    local_y: -8.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: PortKind::Input,
                    local_x: 2.0,
                    local_y: -8.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: PortKind::Output,
                    local_x: 0.0,
                    local_y: 8.0,
                    dir_x: 0.0,
                    dir_y: 1.0,
                },
            ],
            BuildingKind::Splitter => &[
                PortDef {
                    kind: PortKind::Input,
                    local_x: 0.0,
                    local_y: -2.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: PortKind::Output,
                    local_x: -2.0,
                    local_y: 0.0,
                    dir_x: -1.0,
                    dir_y: 0.0,
                },
                PortDef {
                    kind: PortKind::Output,
                    local_x: 0.0,
                    local_y: 2.0,
                    dir_x: 0.0,
                    dir_y: 1.0,
                },
                PortDef {
                    kind: PortKind::Output,
                    local_x: 2.0,
                    local_y: 0.0,
                    dir_x: 1.0,
                    dir_y: 0.0,
                },
            ],
            BuildingKind::Merger => &[
                PortDef {
                    kind: PortKind::Input,
                    local_x: -2.0,
                    local_y: 0.0,
                    dir_x: -1.0,
                    dir_y: 0.0,
                },
                PortDef {
                    kind: PortKind::Input,
                    local_x: 0.0,
                    local_y: -2.0,
                    dir_x: 0.0,
                    dir_y: -1.0,
                },
                PortDef {
                    kind: PortKind::Input,
                    local_x: 2.0,
                    local_y: 0.0,
                    dir_x: 1.0,
                    dir_y: 0.0,
                },
                PortDef {
                    kind: PortKind::Output,
                    local_x: 0.0,
                    local_y: 2.0,
                    dir_x: 0.0,
                    dir_y: 1.0,
                },
            ],
            BuildingKind::BiomassBurner => &[PortDef {
                kind: PortKind::Input,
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
            BuildingKind::Splitter => &[("Iron Plate", 2), ("Cable", 2)],
            BuildingKind::Merger => &[("Iron Plate", 2), ("Iron Rod", 2)],
            BuildingKind::StorageContainer => &[("Iron Plate", 10), ("Iron Rod", 10)],
            BuildingKind::BiomassBurner => &[
                ("Iron Plate", 15),
                ("Iron Rod", 15),
                ("Wire", 25),
            ],
            BuildingKind::PowerPoleMk1 => &[
                ("Wire", 3),
                ("Iron Rod", 1),
                ("Concrete", 1),
            ],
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
