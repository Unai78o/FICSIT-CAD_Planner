use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Tamaño estándar de un cimiento de Satisfactory en metros (8m × 8m).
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
    /// Desplazamiento local respecto al centro del edificio en metros (Rotation::Deg0 = mirando hacia +Y / Sur).
    pub local_x: f32,
    pub local_y: f32,
    /// Vector unitario saliente del puerto en coordenadas locales.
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
            BeltTier::Mk1 => "Cinta Mk.1 (60/m)",
            BeltTier::Mk2 => "Cinta Mk.2 (120/m)",
            BeltTier::Mk3 => "Cinta Mk.3 (270/m)",
            BeltTier::Mk4 => "Cinta Mk.4 (480/m)",
            BeltTier::Mk5 => "Cinta Mk.5 (780/m)",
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
            NodePurity::Impure => "Impuro (30/m)",
            NodePurity::Normal => "Normal (60/m)",
            NodePurity::Pure => "Puro (120/m)",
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
            ItemId::IronOre => "Mena de Hierro",
            ItemId::CopperOre => "Mena de Cobre",
            ItemId::Limestone => "Caliza",
            ItemId::Coal => "Carbón",
            ItemId::IronIngot => "Lingote de Hierro",
            ItemId::CopperIngot => "Lingote de Cobre",
            ItemId::SteelIngot => "Lingote de Acero",
            ItemId::Concrete => "Hormigón",
            ItemId::IronPlate => "Placa de Hierro",
            ItemId::IronRod => "Barra de Hierro",
            ItemId::Screw => "Tornillo",
            ItemId::Wire => "Alambre",
            ItemId::Cable => "Cable",
            ItemId::CopperSheet => "Lámina de Cobre",
            ItemId::SteelBeam => "Viga de Acero",
            ItemId::SteelPipe => "Tubo de Acero",
            ItemId::ReinforcedIronPlate => "Placa Reforzada",
            ItemId::Rotor => "Rotor",
            ItemId::ModularFrame => "Marco Modular",
            ItemId::SmartPlating => "Revestimiento Intel.",
            ItemId::Stator => "Estator",
            ItemId::Motor => "Motor",
            ItemId::EncasedIndustrialBeam => "Viga Industrial",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            ItemId::IronOre => "M.Hierro",
            ItemId::CopperOre => "M.Cobre",
            ItemId::Limestone => "Caliza",
            ItemId::Coal => "Carbón",
            ItemId::IronIngot => "L.Hierro",
            ItemId::CopperIngot => "L.Cobre",
            ItemId::SteelIngot => "L.Acero",
            ItemId::Concrete => "Hormigón",
            ItemId::IronPlate => "Placas",
            ItemId::IronRod => "Barras",
            ItemId::Screw => "Tornillos",
            ItemId::Wire => "Alambre",
            ItemId::Cable => "Cable",
            ItemId::CopperSheet => "Lám.Cobre",
            ItemId::SteelBeam => "Vigas",
            ItemId::SteelPipe => "Tubos",
            ItemId::ReinforcedIronPlate => "P.Reforz.",
            ItemId::Rotor => "Rotor",
            ItemId::ModularFrame => "M.Modular",
            ItemId::SmartPlating => "Rev.Intel",
            ItemId::Stator => "Estator",
            ItemId::Motor => "Motor",
            ItemId::EncasedIndustrialBeam => "V.Industr",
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
    // Extractores (base 60/min = nodo Normal en Miner Mk.1)
    RecipeDef {
        id: RecipeId::MineIron,
        label: "Extraer Hierro (Normal 60/m)",
        building: BuildingKind::MinerMk1,
        inputs: &[],
        output: (ItemId::IronOre, 60.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::MineCopper,
        label: "Extraer Cobre (Normal 60/m)",
        building: BuildingKind::MinerMk1,
        inputs: &[],
        output: (ItemId::CopperOre, 60.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::MineLimestone,
        label: "Extraer Caliza (Normal 60/m)",
        building: BuildingKind::MinerMk1,
        inputs: &[],
        output: (ItemId::Limestone, 60.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::MineCoal,
        label: "Extraer Carbón (Normal 60/m)",
        building: BuildingKind::MinerMk1,
        inputs: &[],
        output: (ItemId::Coal, 60.0),
        is_alternate: false,
    },
    // Smelter
    RecipeDef {
        id: RecipeId::IronIngot,
        label: "Lingote de Hierro (30 → 30)",
        building: BuildingKind::Smelter,
        inputs: &[(ItemId::IronOre, 30.0)],
        output: (ItemId::IronIngot, 30.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::CopperIngot,
        label: "Lingote de Cobre (30 → 30)",
        building: BuildingKind::Smelter,
        inputs: &[(ItemId::CopperOre, 30.0)],
        output: (ItemId::CopperIngot, 30.0),
        is_alternate: false,
    },
    // Foundry
    RecipeDef {
        id: RecipeId::SteelIngot,
        label: "Lingote de Acero (45+45 → 45)",
        building: BuildingKind::Foundry,
        inputs: &[(ItemId::IronOre, 45.0), (ItemId::Coal, 45.0)],
        output: (ItemId::SteelIngot, 45.0),
        is_alternate: false,
    },
    // Constructor
    RecipeDef {
        id: RecipeId::Concrete,
        label: "Hormigón (45 → 15)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::Limestone, 45.0)],
        output: (ItemId::Concrete, 15.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::IronPlate,
        label: "Placa de Hierro (30 → 20)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::IronIngot, 30.0)],
        output: (ItemId::IronPlate, 20.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::IronRod,
        label: "Barra de Hierro (15 → 15)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::IronIngot, 15.0)],
        output: (ItemId::IronRod, 15.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::Screw,
        label: "Tornillo (10 → 40)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::IronRod, 10.0)],
        output: (ItemId::Screw, 40.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::CastScrew,
        label: "[Alt] Tornillo Fundido (12.5 → 50)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::IronIngot, 12.5)],
        output: (ItemId::Screw, 50.0),
        is_alternate: true,
    },
    RecipeDef {
        id: RecipeId::Wire,
        label: "Alambre (15 → 30)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::CopperIngot, 15.0)],
        output: (ItemId::Wire, 30.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::Cable,
        label: "Cable (60 → 30)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::Wire, 60.0)],
        output: (ItemId::Cable, 30.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::CopperSheet,
        label: "Lámina de Cobre (20 → 10)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::CopperIngot, 20.0)],
        output: (ItemId::CopperSheet, 10.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::SteelBeam,
        label: "Viga de Acero (60 → 15)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::SteelIngot, 60.0)],
        output: (ItemId::SteelBeam, 15.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::SteelPipe,
        label: "Tubo de Acero (30 → 20)",
        building: BuildingKind::Constructor,
        inputs: &[(ItemId::SteelIngot, 30.0)],
        output: (ItemId::SteelPipe, 20.0),
        is_alternate: false,
    },
    // Assembler
    RecipeDef {
        id: RecipeId::ReinforcedIronPlate,
        label: "Placa Reforzada (30+60 → 5)",
        building: BuildingKind::Assembler,
        inputs: &[(ItemId::IronPlate, 30.0), (ItemId::Screw, 60.0)],
        output: (ItemId::ReinforcedIronPlate, 5.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::Rotor,
        label: "Rotor (20+100 → 4)",
        building: BuildingKind::Assembler,
        inputs: &[(ItemId::IronRod, 20.0), (ItemId::Screw, 100.0)],
        output: (ItemId::Rotor, 4.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::ModularFrame,
        label: "Marco Modular (3+12 → 2)",
        building: BuildingKind::Assembler,
        inputs: &[(ItemId::ReinforcedIronPlate, 3.0), (ItemId::IronRod, 12.0)],
        output: (ItemId::ModularFrame, 2.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::SmartPlating,
        label: "Revest. Inteligente (2+2 → 2)",
        building: BuildingKind::Assembler,
        inputs: &[(ItemId::ReinforcedIronPlate, 2.0), (ItemId::Rotor, 2.0)],
        output: (ItemId::SmartPlating, 2.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::Stator,
        label: "Estator (15+40 → 5)",
        building: BuildingKind::Assembler,
        inputs: &[(ItemId::SteelPipe, 15.0), (ItemId::Wire, 40.0)],
        output: (ItemId::Stator, 5.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::Motor,
        label: "Motor (10+10 → 5)",
        building: BuildingKind::Assembler,
        inputs: &[(ItemId::Rotor, 10.0), (ItemId::Stator, 10.0)],
        output: (ItemId::Motor, 5.0),
        is_alternate: false,
    },
    RecipeDef {
        id: RecipeId::EncasedIndustrialBeam,
        label: "Viga Industrial (24+30 → 6)",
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
        .expect("RecipeId siempre existe en ALL_RECIPES")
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
            BuildingKind::Smelter => "Fundidor (Smelter)",
            BuildingKind::Foundry => "Fundición (Foundry)",
            BuildingKind::Constructor => "Constructor",
            BuildingKind::Assembler => "Ensambladora",
            BuildingKind::Splitter => "Divisor (Splitter)",
            BuildingKind::Merger => "Unión (Merger)",
            BuildingKind::StorageContainer => "Contenedor",
            BuildingKind::BiomassBurner => "Quemador Biomasa",
            BuildingKind::PowerPoleMk1 => "Poste Eléctrico Mk.1",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            BuildingKind::MinerMk1 => "Miner Mk.1",
            BuildingKind::Smelter => "Smelter",
            BuildingKind::Foundry => "Foundry",
            BuildingKind::Constructor => "Constructor",
            BuildingKind::Assembler => "Assembler",
            BuildingKind::Splitter => "DIV",
            BuildingKind::Merger => "UNI",
            BuildingKind::StorageContainer => "Contenedor",
            BuildingKind::BiomassBurner => "Biomasa",
            BuildingKind::PowerPoleMk1 => "Poste",
        }
    }

    /// Ancho y largo en metros (con rotación 0° mirando hacia +Y / Sur).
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

    /// Consumo eléctrico base en MW (negativo = genera electricidad).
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
                ("Minero Portátil", 1),
                ("Placa de Hierro", 10),
                ("Hormigón", 10),
            ],
            BuildingKind::Smelter => &[("Barra de Hierro", 5), ("Alambre", 8)],
            BuildingKind::Foundry => &[
                ("Marco Modular", 10),
                ("Rotor", 4),
                ("Hormigón", 20),
            ],
            BuildingKind::Constructor => &[("Placa Reforzada", 2), ("Cable", 8)],
            BuildingKind::Assembler => &[
                ("Placa Reforzada", 8),
                ("Rotor", 4),
                ("Cable", 10),
            ],
            BuildingKind::Splitter => &[("Placa de Hierro", 2), ("Cable", 2)],
            BuildingKind::Merger => &[("Placa de Hierro", 2), ("Barra de Hierro", 2)],
            BuildingKind::StorageContainer => &[("Placa de Hierro", 10), ("Barra de Hierro", 10)],
            BuildingKind::BiomassBurner => &[
                ("Placa de Hierro", 15),
                ("Barra de Hierro", 15),
                ("Alambre", 25),
            ],
            BuildingKind::PowerPoleMk1 => &[
                ("Alambre", 3),
                ("Barra de Hierro", 1),
                ("Hormigón", 1),
            ],
        }
    }
}

/// Calcula el consumo o generación real según el porcentaje de reloj en Satisfactory 1.0.
pub fn power_at_clock(kind: BuildingKind, clock_pct: f32) -> f32 {
    let base = kind.base_power_mw();
    if base == 0.0 {
        return 0.0;
    }
    let ratio = (clock_pct / 100.0).clamp(0.01, 2.5);
    if base < 0.0 {
        // Generadores: escala linealmente (en Satisfactory 1.0 los generadores escalan lineal)
        base * ratio
    } else {
        // Máquinas de producción: P = base * (clock / 100)^1.321928
        base * ratio.powf(1.321928)
    }
}

pub fn add_foundation_cost(totals: &mut BTreeMap<String, u32>, foundation_count: usize) {
    if foundation_count > 0 {
        *totals.entry("Hormigón".to_string()).or_insert(0) += (foundation_count as u32) * 5;
    }
}
