use crate::block::{BlockMeta, BlockRegistry, BlockShape, BlockState, BlockStateId, TintKind};

/// Maps a dense modern tile index (`0..2047`) into rows `32..63` of the 64x64 atlas
/// (completely disjoint from the 32x32 legacy grid and from `[63, 63]` clear-glass border).
pub const fn modern_slot(idx: usize) -> [u8; 2] {
    [(idx % 64) as u8, (32 + (idx / 64)) as u8]
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TilePattern {
    /// 2x2 beveled cut tiles (cut copper, polished blocks).
    CutGrid,
    /// Alpha-cutout metal grate lattice (copper grates).
    Grate,
    /// Riveted metal frame with center lamp (copper bulbs).
    Bulb,
    /// Concentric carved square rings (chiseled stones/copper/bricks).
    Chiseled,
    /// Woven parquet pattern (bamboo mosaic).
    Mosaic,
    /// Hexagonal honeycomb cells.
    Honeycomb,
    /// Translucent honey block with inner golden border.
    Honey,
    /// Horizontal planks with dark bee slits (beehive / bee nest front).
    BeehiveFront,
    /// Vertical barrel staves with dark iron hoops.
    BarrelSide,
    /// Round wooden lid with handle (barrel top).
    BarrelTop,
    /// Dark stone frame with front vent/slot (blast furnace, smoker, crafter).
    MachineFront,
    /// Top surface with grid/tool accents (workstations).
    WorkstationTop,
    /// Bookshelf frame with 6 recessed book slots.
    BookshelfSlots,
    /// Crisp concentric red/white target bullseye.
    Target,
    /// Luminous glowing core with soft border (froglights, shroomlight).
    GlowBlock,
    /// Horizontal metallic plates (ancient debris side).
    DebrisSide,
    /// Concentric dark metallic spiral (ancient debris top).
    DebrisTop,
    /// Alpha-cutout branching veins with glowing cyan speckles (sculk vein, glow lichen).
    Vein,
    /// Dark frame with glowing swirling purple core (respawn anchor top).
    PortalCore,
    /// Chiseled light stone frame with dark center (lodestone).
    Lodestone,
    /// Iron frame around glowing core (lantern / soul lantern).
    Lantern,
    /// Alpha-cutout vertical interlocking chain links.
    Chain,
    /// Dark copper/iron spawner cage with glowing core (trial spawner / vault).
    TrialCage,
    /// Smooth box shell with subtle horizontal seam (shulker boxes).
    Shulker,
    /// Dark bark with glowing orange eye slits (creaking heart).
    CreakingHeart,
    /// Wood/copper door panel with upper window cutouts.
    Door,
    /// Wood/copper trapdoor frame with interior cutouts.
    Trapdoor,
    /// Alpha-cutout plant/flower/coral/cluster silhouette.
    Plant,
    /// Wax candle cylinder with top wick.
    Candle,
    /// Decorated terracotta pot vessel.
    Pot,
    /// Concentric dark metallic heavy core.
    HeavyCore,
    /// Iconic 16x16 mob/player head front face (player, skeleton, zombie, creeper, etc.).
    MobHead,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TileSynth {
    /// Recolor a base 16x16 template tile from `terrain.png` using its luminance pattern.
    Recolor {
        template: [u8; 2],
        tint: [u8; 3],
        contrast: f32,
        brightness: f32,
    },
    /// Composite ore/speckle pixels from `ore_mask` onto a recolored `base` template.
    Ore {
        base: [u8; 2],
        base_tint: [u8; 3],
        ore_mask: [u8; 2],
        ore_color: [u8; 3],
    },
    /// Recolor `base` and overlay an organic wavy crust along the top rows (nylium, sculk sides).
    TopBand {
        base: [u8; 2],
        base_tint: [u8; 3],
        top_tint: [u8; 3],
        rows: u8,
    },
    /// Procedural 16x16 Minecraft-style pixel pattern.
    Pattern {
        base: [u8; 3],
        accent: [u8; 3],
        detail: [u8; 3],
        kind: TilePattern,
    },
}

#[derive(Debug, Clone, Copy)]
pub struct ModernTileSpec {
    pub slot: [u8; 2],
    /// Exact modern Minecraft resource-pack texture filename stem (`assets/minecraft/textures/block/<stem>.png`).
    pub pack_stem: &'static str,
    pub synth: TileSynth,
}

// Template tile coordinates in `terrain.png`
const T_STONE: [u8; 2] = [1, 0];
const T_COBBLE: [u8; 2] = [0, 1];
const T_PLANKS: [u8; 2] = [4, 0];
const T_LOG: [u8; 2] = [4, 1];
const T_LOG_TOP: [u8; 2] = [5, 1];
const T_BRICKS: [u8; 2] = [6, 3]; // stonebrick
const T_CRACKED_BRICKS: [u8; 2] = [5, 6]; // cracked stonebrick
const T_IRON_BLK: [u8; 2] = [6, 1];
const T_LEAVES: [u8; 2] = [4, 3];
const T_WOOL: [u8; 2] = [0, 4];
const T_SAND: [u8; 2] = [2, 1];
const T_GRAVEL: [u8; 2] = [3, 1];
const T_DIRT: [u8; 2] = [2, 0];
const T_ICE: [u8; 2] = [3, 4];
const T_OBSIDIAN: [u8; 2] = [5, 2];
const T_NETHERRACK: [u8; 2] = [7, 6];
const T_GOLD_ORE: [u8; 2] = [0, 2];
const T_IRON_ORE: [u8; 2] = [1, 2];
const T_COAL_ORE: [u8; 2] = [2, 2];
const T_DIAMOND_ORE: [u8; 2] = [2, 3];
const T_REDSTONE_ORE: [u8; 2] = [3, 3];
const T_LAPIS_ORE: [u8; 2] = [0, 10];
const T_EMERALD_ORE: [u8; 2] = [11, 10];
const T_MOSS_TOP: [u8; 2] = [0, 0]; // grass top grayscale
const T_SPONGE: [u8; 2] = [0, 3];
const T_SOUL_SAND: [u8; 2] = [8, 6];

macro_rules! define_modern_tiles {
    (
        $( $ident:ident : $stem:literal => $synth:expr ),* $(,)?
    ) => {
        #[allow(non_camel_case_types)]
        #[repr(usize)]
        enum ModernTileId {
            $( $ident, )*
        }

        $(
            const $ident: [u8; 2] = modern_slot(ModernTileId::$ident as usize);
        )*

        pub const MODERN_TILE_SPECS: &[ModernTileSpec] = &[
            $(
                ModernTileSpec {
                    slot: $ident,
                    pack_stem: $stem,
                    synth: $synth,
                },
            )*
        ];
    };
}

define_modern_tiles! {
    // --- Deepslate & Tuff & Cave Stones (1.17–1.21) ---
    MT_DEEPSLATE: "deepslate" => TileSynth::Recolor { template: T_STONE, tint: [82, 82, 90], contrast: 1.25, brightness: 0.92 },
    MT_DEEPSLATE_TOP: "deepslate_top" => TileSynth::Recolor { template: T_COBBLE, tint: [86, 86, 94], contrast: 0.95, brightness: 0.92 },
    MT_COBBLED_DEEPSLATE: "cobbled_deepslate" => TileSynth::Recolor { template: T_COBBLE, tint: [78, 78, 86], contrast: 1.15, brightness: 0.88 },
    MT_POLISHED_DEEPSLATE: "polished_deepslate" => TileSynth::Pattern { base: [74, 74, 82], accent: [58, 58, 66], detail: [94, 94, 104], kind: TilePattern::CutGrid },
    MT_DEEPSLATE_BRICKS: "deepslate_bricks" => TileSynth::Recolor { template: T_BRICKS, tint: [74, 74, 82], contrast: 1.15, brightness: 0.88 },
    MT_CRACKED_DEEPSLATE_BRICKS: "cracked_deepslate_bricks" => TileSynth::Recolor { template: T_CRACKED_BRICKS, tint: [68, 68, 76], contrast: 1.2, brightness: 0.86 },
    MT_DEEPSLATE_TILES: "deepslate_tiles" => TileSynth::Recolor { template: T_BRICKS, tint: [60, 60, 68], contrast: 1.35, brightness: 0.84 },
    MT_CRACKED_DEEPSLATE_TILES: "cracked_deepslate_tiles" => TileSynth::Recolor { template: T_CRACKED_BRICKS, tint: [56, 56, 64], contrast: 1.35, brightness: 0.82 },
    MT_CHISELED_DEEPSLATE: "chiseled_deepslate" => TileSynth::Pattern { base: [64, 64, 72], accent: [46, 46, 54], detail: [88, 88, 98], kind: TilePattern::Chiseled },
    MT_REINFORCED_DEEPSLATE_SIDE: "reinforced_deepslate_side" => TileSynth::Pattern { base: [82, 86, 84], accent: [46, 52, 54], detail: [120, 126, 118], kind: TilePattern::Lodestone },
    MT_REINFORCED_DEEPSLATE_TOP: "reinforced_deepslate_top" => TileSynth::Pattern { base: [74, 80, 78], accent: [44, 48, 50], detail: [110, 116, 108], kind: TilePattern::Chiseled },

    MT_TUFF: "tuff" => TileSynth::Recolor { template: T_STONE, tint: [114, 118, 108], contrast: 1.2, brightness: 0.96 },
    MT_POLISHED_TUFF: "polished_tuff" => TileSynth::Pattern { base: [108, 114, 106], accent: [84, 90, 82], detail: [132, 138, 128], kind: TilePattern::CutGrid },
    MT_TUFF_BRICKS: "tuff_bricks" => TileSynth::Recolor { template: T_BRICKS, tint: [108, 114, 106], contrast: 1.15, brightness: 0.96 },
    MT_CHISELED_TUFF: "chiseled_tuff" => TileSynth::Pattern { base: [106, 112, 104], accent: [78, 84, 76], detail: [134, 140, 130], kind: TilePattern::Chiseled },
    MT_CHISELED_TUFF_BRICKS: "chiseled_tuff_bricks" => TileSynth::Pattern { base: [102, 108, 100], accent: [74, 80, 72], detail: [130, 136, 126], kind: TilePattern::Chiseled },
    MT_CALCITE: "calcite" => TileSynth::Recolor { template: T_STONE, tint: [228, 229, 224], contrast: 0.85, brightness: 1.05 },
    MT_DRIPSTONE: "dripstone_block" => TileSynth::Recolor { template: T_STONE, tint: [138, 112, 94], contrast: 1.25, brightness: 0.96 },
    MT_POINTED_DRIPSTONE: "pointed_dripstone_down_tip" => TileSynth::Pattern { base: [136, 108, 92], accent: [108, 84, 70], detail: [164, 136, 116], kind: TilePattern::Plant },

    // --- Deepslate & Modern Ores + Raw Ore Blocks ---
    MT_COPPER_ORE: "copper_ore" => TileSynth::Ore { base: T_STONE, base_tint: [132, 132, 132], ore_mask: T_IRON_ORE, ore_color: [206, 118, 82] },
    MT_DS_COAL_ORE: "deepslate_coal_ore" => TileSynth::Ore { base: T_STONE, base_tint: [80, 80, 88], ore_mask: T_COAL_ORE, ore_color: [32, 32, 36] },
    MT_DS_IRON_ORE: "deepslate_iron_ore" => TileSynth::Ore { base: T_STONE, base_tint: [80, 80, 88], ore_mask: T_IRON_ORE, ore_color: [216, 175, 147] },
    MT_DS_COPPER_ORE: "deepslate_copper_ore" => TileSynth::Ore { base: T_STONE, base_tint: [80, 80, 88], ore_mask: T_IRON_ORE, ore_color: [206, 118, 82] },
    MT_DS_GOLD_ORE: "deepslate_gold_ore" => TileSynth::Ore { base: T_STONE, base_tint: [80, 80, 88], ore_mask: T_GOLD_ORE, ore_color: [248, 214, 72] },
    MT_DS_REDSTONE_ORE: "deepslate_redstone_ore" => TileSynth::Ore { base: T_STONE, base_tint: [80, 80, 88], ore_mask: T_REDSTONE_ORE, ore_color: [224, 34, 34] },
    MT_DS_EMERALD_ORE: "deepslate_emerald_ore" => TileSynth::Ore { base: T_STONE, base_tint: [80, 80, 88], ore_mask: T_EMERALD_ORE, ore_color: [44, 218, 104] },
    MT_DS_LAPIS_ORE: "deepslate_lapis_ore" => TileSynth::Ore { base: T_STONE, base_tint: [80, 80, 88], ore_mask: T_LAPIS_ORE, ore_color: [44, 88, 212] },
    MT_DS_DIAMOND_ORE: "deepslate_diamond_ore" => TileSynth::Ore { base: T_STONE, base_tint: [80, 80, 88], ore_mask: T_DIAMOND_ORE, ore_color: [78, 232, 224] },
    MT_NETHER_GOLD_ORE: "nether_gold_ore" => TileSynth::Ore { base: T_NETHERRACK, base_tint: [116, 54, 54], ore_mask: T_GOLD_ORE, ore_color: [248, 210, 68] },
    MT_RAW_IRON_BLK: "raw_iron_block" => TileSynth::Recolor { template: T_COBBLE, tint: [188, 152, 126], contrast: 1.15, brightness: 1.0 },
    MT_RAW_GOLD_BLK: "raw_gold_block" => TileSynth::Recolor { template: T_COBBLE, tint: [232, 184, 54], contrast: 1.15, brightness: 1.02 },
    MT_RAW_COPPER_BLK: "raw_copper_block" => TileSynth::Recolor { template: T_COBBLE, tint: [176, 114, 86], contrast: 1.2, brightness: 0.98 },

    // --- Copper (4 Oxidation Stages x Block/Cut/Chiseled/Grate/Bulb/Door/Trapdoor) ---
    MT_COPPER_BLK: "copper_block" => TileSynth::Recolor { template: T_IRON_BLK, tint: [198, 112, 82], contrast: 1.1, brightness: 0.98 },
    MT_EXPOSED_COPPER: "exposed_copper" => TileSynth::Recolor { template: T_IRON_BLK, tint: [164, 128, 106], contrast: 1.1, brightness: 0.96 },
    MT_WEATHERED_COPPER: "weathered_copper" => TileSynth::Recolor { template: T_IRON_BLK, tint: [108, 156, 126], contrast: 1.1, brightness: 0.96 },
    MT_OXIDIZED_COPPER: "oxidized_copper" => TileSynth::Recolor { template: T_IRON_BLK, tint: [82, 164, 134], contrast: 1.1, brightness: 0.96 },

    MT_CUT_COPPER: "cut_copper" => TileSynth::Pattern { base: [194, 108, 78], accent: [148, 78, 56], detail: [224, 140, 108], kind: TilePattern::CutGrid },
    MT_EXPOSED_CUT_COPPER: "exposed_cut_copper" => TileSynth::Pattern { base: [160, 124, 104], accent: [122, 94, 78], detail: [188, 152, 130], kind: TilePattern::CutGrid },
    MT_WEATHERED_CUT_COPPER: "weathered_cut_copper" => TileSynth::Pattern { base: [108, 154, 124], accent: [78, 118, 94], detail: [136, 180, 152], kind: TilePattern::CutGrid },
    MT_OXIDIZED_CUT_COPPER: "oxidized_cut_copper" => TileSynth::Pattern { base: [82, 162, 132], accent: [58, 124, 100], detail: [112, 192, 162], kind: TilePattern::CutGrid },

    MT_CHISELED_COPPER: "chiseled_copper" => TileSynth::Pattern { base: [194, 108, 78], accent: [144, 74, 52], detail: [226, 144, 112], kind: TilePattern::Chiseled },
    MT_EXPOSED_CHISELED_COPPER: "exposed_chiseled_copper" => TileSynth::Pattern { base: [160, 124, 104], accent: [118, 90, 74], detail: [190, 154, 132], kind: TilePattern::Chiseled },
    MT_WEATHERED_CHISELED_COPPER: "weathered_chiseled_copper" => TileSynth::Pattern { base: [108, 154, 124], accent: [76, 116, 92], detail: [138, 182, 154], kind: TilePattern::Chiseled },
    MT_OXIDIZED_CHISELED_COPPER: "oxidized_chiseled_copper" => TileSynth::Pattern { base: [82, 162, 132], accent: [56, 122, 98], detail: [114, 194, 164], kind: TilePattern::Chiseled },

    MT_COPPER_GRATE: "copper_grate" => TileSynth::Pattern { base: [194, 108, 78], accent: [144, 74, 52], detail: [224, 140, 108], kind: TilePattern::Grate },
    MT_EXPOSED_COPPER_GRATE: "exposed_copper_grate" => TileSynth::Pattern { base: [160, 124, 104], accent: [118, 90, 74], detail: [188, 152, 130], kind: TilePattern::Grate },
    MT_WEATHERED_COPPER_GRATE: "weathered_copper_grate" => TileSynth::Pattern { base: [108, 154, 124], accent: [76, 116, 92], detail: [136, 180, 152], kind: TilePattern::Grate },
    MT_OXIDIZED_COPPER_GRATE: "oxidized_copper_grate" => TileSynth::Pattern { base: [82, 162, 132], accent: [56, 122, 98], detail: [112, 192, 162], kind: TilePattern::Grate },

    MT_COPPER_BULB: "copper_bulb" => TileSynth::Pattern { base: [186, 102, 74], accent: [122, 64, 46], detail: [252, 206, 110], kind: TilePattern::Bulb },
    MT_EXPOSED_COPPER_BULB: "exposed_copper_bulb" => TileSynth::Pattern { base: [154, 120, 100], accent: [104, 80, 66], detail: [238, 190, 104], kind: TilePattern::Bulb },
    MT_WEATHERED_COPPER_BULB: "weathered_copper_bulb" => TileSynth::Pattern { base: [104, 148, 120], accent: [68, 104, 82], detail: [212, 174, 96], kind: TilePattern::Bulb },
    MT_OXIDIZED_COPPER_BULB: "oxidized_copper_bulb" => TileSynth::Pattern { base: [78, 156, 126], accent: [52, 110, 88], detail: [188, 158, 90], kind: TilePattern::Bulb },

    MT_COPPER_DOOR: "copper_door_top" => TileSynth::Pattern { base: [192, 106, 76], accent: [138, 72, 50], detail: [226, 146, 114], kind: TilePattern::Door },
    MT_EXPOSED_COPPER_DOOR: "exposed_copper_door_top" => TileSynth::Pattern { base: [158, 122, 102], accent: [114, 86, 70], detail: [188, 152, 130], kind: TilePattern::Door },
    MT_WEATHERED_COPPER_DOOR: "weathered_copper_door_top" => TileSynth::Pattern { base: [106, 152, 122], accent: [74, 112, 88], detail: [138, 180, 152], kind: TilePattern::Door },
    MT_OXIDIZED_COPPER_DOOR: "oxidized_copper_door_top" => TileSynth::Pattern { base: [80, 160, 130], accent: [54, 118, 94], detail: [112, 190, 160], kind: TilePattern::Door },

    MT_COPPER_TRAPDOOR: "copper_trapdoor" => TileSynth::Pattern { base: [192, 106, 76], accent: [138, 72, 50], detail: [226, 146, 114], kind: TilePattern::Trapdoor },
    MT_EXPOSED_COPPER_TRAPDOOR: "exposed_copper_trapdoor" => TileSynth::Pattern { base: [158, 122, 102], accent: [114, 86, 70], detail: [188, 152, 130], kind: TilePattern::Trapdoor },
    MT_WEATHERED_COPPER_TRAPDOOR: "weathered_copper_trapdoor" => TileSynth::Pattern { base: [106, 152, 122], accent: [74, 112, 88], detail: [138, 180, 152], kind: TilePattern::Trapdoor },
    MT_OXIDIZED_COPPER_TRAPDOOR: "oxidized_copper_trapdoor" => TileSynth::Pattern { base: [80, 160, 130], accent: [54, 118, 94], detail: [112, 190, 160], kind: TilePattern::Trapdoor },

    // --- Nether Update (1.16) ---
    MT_BLACKSTONE: "blackstone" => TileSynth::Recolor { template: T_COBBLE, tint: [48, 44, 52], contrast: 1.25, brightness: 0.85 },
    MT_BLACKSTONE_TOP: "blackstone_top" => TileSynth::Recolor { template: T_STONE, tint: [52, 48, 56], contrast: 1.2, brightness: 0.86 },
    MT_POLISHED_BLACKSTONE: "polished_blackstone" => TileSynth::Pattern { base: [56, 52, 62], accent: [40, 36, 46], detail: [76, 72, 84], kind: TilePattern::CutGrid },
    MT_POLISHED_BLACKSTONE_BRICKS: "polished_blackstone_bricks" => TileSynth::Recolor { template: T_BRICKS, tint: [54, 50, 60], contrast: 1.2, brightness: 0.86 },
    MT_CRACKED_BLACKSTONE_BRICKS: "cracked_polished_blackstone_bricks" => TileSynth::Recolor { template: T_CRACKED_BRICKS, tint: [50, 46, 56], contrast: 1.25, brightness: 0.84 },
    MT_CHISELED_BLACKSTONE: "chiseled_polished_blackstone" => TileSynth::Pattern { base: [56, 52, 62], accent: [36, 32, 42], detail: [80, 76, 88], kind: TilePattern::Chiseled },
    MT_GILDED_BLACKSTONE: "gilded_blackstone" => TileSynth::Ore { base: T_COBBLE, base_tint: [48, 44, 52], ore_mask: T_GOLD_ORE, ore_color: [246, 206, 62] },
    MT_BASALT_SIDE: "basalt_side" => TileSynth::Recolor { template: T_LOG, tint: [86, 86, 92], contrast: 1.15, brightness: 0.92 },
    MT_BASALT_TOP: "basalt_top" => TileSynth::Recolor { template: T_LOG_TOP, tint: [90, 90, 96], contrast: 1.1, brightness: 0.92 },
    MT_POLISHED_BASALT_SIDE: "polished_basalt_side" => TileSynth::Recolor { template: T_LOG, tint: [104, 104, 112], contrast: 0.95, brightness: 0.96 },
    MT_SMOOTH_BASALT: "smooth_basalt" => TileSynth::Recolor { template: T_STONE, tint: [74, 72, 80], contrast: 0.9, brightness: 0.9 },
    MT_NETHERITE_BLK: "netherite_block" => TileSynth::Recolor { template: T_IRON_BLK, tint: [68, 64, 70], contrast: 1.2, brightness: 0.88 },
    MT_ANCIENT_DEBRIS_SIDE: "ancient_debris_side" => TileSynth::Pattern { base: [104, 78, 70], accent: [68, 48, 42], detail: [138, 108, 96], kind: TilePattern::DebrisSide },
    MT_ANCIENT_DEBRIS_TOP: "ancient_debris_top" => TileSynth::Pattern { base: [102, 76, 68], accent: [64, 44, 38], detail: [134, 104, 92], kind: TilePattern::DebrisTop },
    MT_CRYING_OBSIDIAN: "crying_obsidian" => TileSynth::Ore { base: T_OBSIDIAN, base_tint: [36, 26, 54], ore_mask: T_DIAMOND_ORE, ore_color: [168, 52, 248] },
    MT_RESPAWN_ANCHOR_TOP: "respawn_anchor_top" => TileSynth::Pattern { base: [34, 24, 50], accent: [148, 42, 232], detail: [212, 134, 255], kind: TilePattern::PortalCore },
    MT_LODESTONE: "lodestone_side" => TileSynth::Pattern { base: [152, 152, 158], accent: [96, 96, 104], detail: [192, 192, 198], kind: TilePattern::Lodestone },
    MT_SOUL_SOIL: "soul_soil" => TileSynth::Recolor { template: T_SOUL_SAND, tint: [82, 64, 54], contrast: 1.15, brightness: 0.94 },
    MT_CRIMSON_NYLIUM_TOP: "crimson_nylium" => TileSynth::Recolor { template: T_NETHERRACK, tint: [158, 36, 46], contrast: 1.15, brightness: 0.98 },
    MT_CRIMSON_NYLIUM_SIDE: "crimson_nylium_side" => TileSynth::TopBand { base: T_NETHERRACK, base_tint: [112, 52, 52], top_tint: [164, 36, 46], rows: 5 },
    MT_WARPED_NYLIUM_TOP: "warped_nylium" => TileSynth::Recolor { template: T_NETHERRACK, tint: [36, 138, 128], contrast: 1.15, brightness: 0.98 },
    MT_WARPED_NYLIUM_SIDE: "warped_nylium_side" => TileSynth::TopBand { base: T_NETHERRACK, base_tint: [112, 52, 52], top_tint: [36, 144, 132], rows: 5 },
    MT_WARPED_WART: "warped_wart_block" => TileSynth::Recolor { template: T_SPONGE, tint: [22, 132, 128], contrast: 1.15, brightness: 0.96 },
    MT_SHROOMLIGHT: "shroomlight" => TileSynth::Pattern { base: [242, 152, 62], accent: [196, 94, 36], detail: [255, 224, 138], kind: TilePattern::GlowBlock },
    MT_QUARTZ_BRICKS: "quartz_bricks" => TileSynth::Recolor { template: T_BRICKS, tint: [236, 230, 222], contrast: 0.75, brightness: 1.06 },
    MT_CHISELED_NETHER_BRICKS: "chiseled_nether_bricks" => TileSynth::Pattern { base: [56, 30, 36], accent: [36, 18, 22], detail: [78, 44, 52], kind: TilePattern::Chiseled },
    MT_CRACKED_NETHER_BRICKS: "cracked_nether_bricks" => TileSynth::Recolor { template: T_CRACKED_BRICKS, tint: [56, 30, 36], contrast: 1.25, brightness: 0.88 },

    // --- Modern Wood Families (Crimson, Warped, Mangrove, Cherry, Bamboo, Pale Oak) ---
    MT_CRIMSON_STEM: "crimson_stem" => TileSynth::Recolor { template: T_LOG, tint: [116, 44, 68], contrast: 1.2, brightness: 0.95 },
    MT_CRIMSON_STEM_TOP: "crimson_stem_top" => TileSynth::Recolor { template: T_LOG_TOP, tint: [128, 52, 76], contrast: 1.1, brightness: 0.96 },
    MT_STRIPPED_CRIMSON: "stripped_crimson_stem" => TileSynth::Recolor { template: T_PLANKS, tint: [142, 58, 92], contrast: 0.8, brightness: 0.96 },
    MT_CRIMSON_PLANKS: "crimson_planks" => TileSynth::Recolor { template: T_PLANKS, tint: [124, 56, 84], contrast: 1.05, brightness: 0.96 },
    MT_CRIMSON_DOOR: "crimson_door_top" => TileSynth::Pattern { base: [124, 56, 84], accent: [84, 34, 56], detail: [156, 80, 112], kind: TilePattern::Door },
    MT_CRIMSON_TRAPDOOR: "crimson_trapdoor" => TileSynth::Pattern { base: [124, 56, 84], accent: [84, 34, 56], detail: [156, 80, 112], kind: TilePattern::Trapdoor },

    MT_WARPED_STEM: "warped_stem" => TileSynth::Recolor { template: T_LOG, tint: [46, 108, 108], contrast: 1.2, brightness: 0.95 },
    MT_WARPED_STEM_TOP: "warped_stem_top" => TileSynth::Recolor { template: T_LOG_TOP, tint: [54, 122, 120], contrast: 1.1, brightness: 0.96 },
    MT_STRIPPED_WARPED: "stripped_warped_stem" => TileSynth::Recolor { template: T_PLANKS, tint: [56, 144, 140], contrast: 0.8, brightness: 0.96 },
    MT_WARPED_PLANKS: "warped_planks" => TileSynth::Recolor { template: T_PLANKS, tint: [44, 124, 122], contrast: 1.05, brightness: 0.96 },
    MT_WARPED_DOOR: "warped_door_top" => TileSynth::Pattern { base: [44, 124, 122], accent: [28, 86, 86], detail: [72, 158, 154], kind: TilePattern::Door },
    MT_WARPED_TRAPDOOR: "warped_trapdoor" => TileSynth::Pattern { base: [44, 124, 122], accent: [28, 86, 86], detail: [72, 158, 154], kind: TilePattern::Trapdoor },

    MT_MANGROVE_LOG: "mangrove_log" => TileSynth::Recolor { template: T_LOG, tint: [92, 74, 62], contrast: 1.15, brightness: 0.94 },
    MT_MANGROVE_LOG_TOP: "mangrove_log_top" => TileSynth::Recolor { template: T_LOG_TOP, tint: [118, 56, 54], contrast: 1.1, brightness: 0.95 },
    MT_STRIPPED_MANGROVE: "stripped_mangrove_log" => TileSynth::Recolor { template: T_PLANKS, tint: [122, 54, 54], contrast: 0.8, brightness: 0.95 },
    MT_MANGROVE_PLANKS: "mangrove_planks" => TileSynth::Recolor { template: T_PLANKS, tint: [124, 56, 52], contrast: 1.05, brightness: 0.96 },
    MT_MANGROVE_DOOR: "mangrove_door_top" => TileSynth::Pattern { base: [124, 56, 52], accent: [86, 36, 34], detail: [154, 80, 74], kind: TilePattern::Door },
    MT_MANGROVE_TRAPDOOR: "mangrove_trapdoor" => TileSynth::Pattern { base: [124, 56, 52], accent: [86, 36, 34], detail: [154, 80, 74], kind: TilePattern::Trapdoor },
    MT_MANGROVE_ROOTS: "mangrove_roots_side" => TileSynth::Pattern { base: [84, 66, 48], accent: [56, 42, 30], detail: [106, 84, 62], kind: TilePattern::Grate },

    MT_CHERRY_LOG: "cherry_log" => TileSynth::Recolor { template: T_LOG, tint: [66, 46, 56], contrast: 1.15, brightness: 0.92 },
    MT_CHERRY_LOG_TOP: "cherry_log_top" => TileSynth::Recolor { template: T_LOG_TOP, tint: [224, 178, 174], contrast: 1.0, brightness: 1.0 },
    MT_STRIPPED_CHERRY: "stripped_cherry_log" => TileSynth::Recolor { template: T_PLANKS, tint: [220, 152, 150], contrast: 0.8, brightness: 1.0 },
    MT_CHERRY_PLANKS: "cherry_planks" => TileSynth::Recolor { template: T_PLANKS, tint: [232, 182, 178], contrast: 0.95, brightness: 1.02 },
    MT_CHERRY_LEAVES: "cherry_leaves" => TileSynth::Recolor { template: T_LEAVES, tint: [242, 168, 198], contrast: 0.9, brightness: 1.06 },
    MT_CHERRY_DOOR: "cherry_door_top" => TileSynth::Pattern { base: [232, 182, 178], accent: [184, 130, 128], detail: [248, 210, 206], kind: TilePattern::Door },
    MT_CHERRY_TRAPDOOR: "cherry_trapdoor" => TileSynth::Pattern { base: [232, 182, 178], accent: [184, 130, 128], detail: [248, 210, 206], kind: TilePattern::Trapdoor },

    MT_BAMBOO_BLK: "bamboo_block" => TileSynth::Recolor { template: T_LOG, tint: [132, 152, 64], contrast: 1.1, brightness: 0.98 },
    MT_STRIPPED_BAMBOO: "stripped_bamboo_block" => TileSynth::Recolor { template: T_LOG, tint: [204, 182, 92], contrast: 0.9, brightness: 1.02 },
    MT_BAMBOO_PLANKS: "bamboo_planks" => TileSynth::Recolor { template: T_PLANKS, tint: [208, 184, 94], contrast: 1.0, brightness: 1.02 },
    MT_BAMBOO_MOSAIC: "bamboo_mosaic" => TileSynth::Pattern { base: [206, 182, 90], accent: [164, 140, 62], detail: [232, 210, 124], kind: TilePattern::Mosaic },
    MT_BAMBOO_DOOR: "bamboo_door_top" => TileSynth::Pattern { base: [208, 184, 94], accent: [162, 138, 62], detail: [232, 212, 128], kind: TilePattern::Door },
    MT_BAMBOO_TRAPDOOR: "bamboo_trapdoor" => TileSynth::Pattern { base: [208, 184, 94], accent: [162, 138, 62], detail: [232, 212, 128], kind: TilePattern::Trapdoor },

    MT_PALE_OAK_LOG: "pale_oak_log" => TileSynth::Recolor { template: T_LOG, tint: [98, 94, 92], contrast: 1.15, brightness: 0.96 },
    MT_PALE_OAK_LOG_TOP: "pale_oak_log_top" => TileSynth::Recolor { template: T_LOG_TOP, tint: [222, 216, 212], contrast: 0.9, brightness: 1.02 },
    MT_STRIPPED_PALE_OAK: "stripped_pale_oak_log" => TileSynth::Recolor { template: T_PLANKS, tint: [228, 222, 218], contrast: 0.75, brightness: 1.04 },
    MT_PALE_OAK_PLANKS: "pale_oak_planks" => TileSynth::Recolor { template: T_PLANKS, tint: [232, 226, 222], contrast: 0.9, brightness: 1.04 },
    MT_PALE_OAK_LEAVES: "pale_oak_leaves" => TileSynth::Recolor { template: T_LEAVES, tint: [134, 140, 132], contrast: 0.95, brightness: 1.0 },
    MT_PALE_OAK_DOOR: "pale_oak_door_top" => TileSynth::Pattern { base: [232, 226, 222], accent: [182, 176, 172], detail: [248, 244, 242], kind: TilePattern::Door },
    MT_PALE_OAK_TRAPDOOR: "pale_oak_trapdoor" => TileSynth::Pattern { base: [232, 226, 222], accent: [182, 176, 172], detail: [248, 244, 242], kind: TilePattern::Trapdoor },
    MT_PALE_MOSS: "pale_moss_block" => TileSynth::Recolor { template: T_MOSS_TOP, tint: [132, 138, 128], contrast: 1.0, brightness: 1.02 },
    MT_CREAKING_HEART: "creaking_heart_awake" => TileSynth::Pattern { base: [82, 78, 76], accent: [52, 48, 46], detail: [248, 124, 34], kind: TilePattern::CreakingHeart },

    // --- Stripped Classic Logs (1.13) ---
    MT_STRIPPED_OAK: "stripped_oak_log" => TileSynth::Recolor { template: T_PLANKS, tint: [178, 146, 94], contrast: 0.75, brightness: 1.0 },
    MT_STRIPPED_SPRUCE: "stripped_spruce_log" => TileSynth::Recolor { template: T_PLANKS, tint: [118, 88, 56], contrast: 0.75, brightness: 0.96 },
    MT_STRIPPED_BIRCH: "stripped_birch_log" => TileSynth::Recolor { template: T_PLANKS, tint: [204, 188, 130], contrast: 0.75, brightness: 1.02 },
    MT_STRIPPED_JUNGLE: "stripped_jungle_log" => TileSynth::Recolor { template: T_PLANKS, tint: [174, 132, 88], contrast: 0.75, brightness: 0.98 },
    MT_STRIPPED_ACACIA: "stripped_acacia_log" => TileSynth::Recolor { template: T_PLANKS, tint: [178, 96, 58], contrast: 0.75, brightness: 0.98 },
    MT_STRIPPED_DARK_OAK: "stripped_dark_oak_log" => TileSynth::Recolor { template: T_PLANKS, tint: [78, 60, 40], contrast: 0.75, brightness: 0.94 },

    // --- Mud, Moss, Lush Caves, Amethyst, Sculk, Resin (1.17–1.21.4) ---
    MT_MUD: "mud" => TileSynth::Recolor { template: T_DIRT, tint: [66, 60, 64], contrast: 0.9, brightness: 0.9 },
    MT_PACKED_MUD: "packed_mud" => TileSynth::Recolor { template: T_DIRT, tint: [144, 108, 82], contrast: 1.05, brightness: 0.98 },
    MT_MUD_BRICKS: "mud_bricks" => TileSynth::Recolor { template: T_BRICKS, tint: [142, 106, 82], contrast: 1.05, brightness: 0.98 },
    MT_MUDDY_ROOTS: "muddy_mangrove_roots_side" => TileSynth::TopBand { base: T_DIRT, base_tint: [66, 60, 64], top_tint: [98, 76, 58], rows: 6 },
    MT_MOSS: "moss_block" => TileSynth::Recolor { template: T_MOSS_TOP, tint: [96, 128, 48], contrast: 1.0, brightness: 1.02 },
    MT_AZALEA_LEAVES: "azalea_leaves" => TileSynth::Recolor { template: T_LEAVES, tint: [98, 136, 52], contrast: 1.0, brightness: 1.02 },
    MT_FLOWERING_AZALEA_LEAVES: "flowering_azalea_leaves" => TileSynth::Ore { base: T_LEAVES, base_tint: [98, 136, 52], ore_mask: T_DIAMOND_ORE, ore_color: [204, 96, 198] },
    MT_ROOTED_DIRT: "rooted_dirt" => TileSynth::Ore { base: T_DIRT, base_tint: [138, 98, 70], ore_mask: T_COAL_ORE, ore_color: [164, 126, 88] },
    MT_AMETHYST_BLK: "amethyst_block" => TileSynth::Recolor { template: T_IRON_BLK, tint: [148, 102, 204], contrast: 1.3, brightness: 1.02 },
    MT_BUDDING_AMETHYST: "budding_amethyst" => TileSynth::Ore { base: T_IRON_BLK, base_tint: [138, 92, 198], ore_mask: T_DIAMOND_ORE, ore_color: [224, 174, 255] },
    MT_AMETHYST_CLUSTER: "amethyst_cluster" => TileSynth::Pattern { base: [166, 114, 226], accent: [120, 74, 182], detail: [232, 192, 255], kind: TilePattern::Plant },

    MT_SCULK: "sculk" => TileSynth::Ore { base: T_OBSIDIAN, base_tint: [14, 34, 42], ore_mask: T_DIAMOND_ORE, ore_color: [28, 192, 196] },
    MT_SCULK_VEIN: "sculk_vein" => TileSynth::Pattern { base: [14, 42, 50], accent: [18, 118, 126], detail: [56, 224, 222], kind: TilePattern::Vein },
    MT_SCULK_CATALYST_SIDE: "sculk_catalyst_side" => TileSynth::TopBand { base: T_STONE, base_tint: [16, 40, 48], top_tint: [212, 204, 172], rows: 4 },
    MT_SCULK_CATALYST_TOP: "sculk_catalyst_top" => TileSynth::Ore { base: T_STONE, base_tint: [212, 204, 172], ore_mask: T_COAL_ORE, ore_color: [20, 148, 152] },
    MT_SCULK_SHRIEKER_SIDE: "sculk_shrieker_side" => TileSynth::TopBand { base: T_STONE, base_tint: [14, 36, 44], top_tint: [194, 188, 156], rows: 5 },
    MT_SCULK_SENSOR_TOP: "sculk_sensor_top" => TileSynth::Pattern { base: [16, 56, 68], accent: [12, 34, 44], detail: [48, 224, 224], kind: TilePattern::WorkstationTop },

    MT_RESIN_BLK: "resin_block" => TileSynth::Recolor { template: T_COBBLE, tint: [224, 108, 34], contrast: 1.15, brightness: 1.02 },
    MT_RESIN_BRICKS: "resin_bricks" => TileSynth::Recolor { template: T_BRICKS, tint: [216, 102, 30], contrast: 1.15, brightness: 1.0 },
    MT_CHISELED_RESIN: "chiseled_resin_bricks" => TileSynth::Pattern { base: [214, 100, 28], accent: [154, 62, 16], detail: [244, 144, 58], kind: TilePattern::Chiseled },

    // --- Aquatic & Coral (1.13) ---
    MT_BLUE_ICE: "blue_ice" => TileSynth::Recolor { template: T_ICE, tint: [118, 174, 252], contrast: 0.9, brightness: 1.05 },
    MT_DRIED_KELP: "dried_kelp_side" => TileSynth::Recolor { template: T_WOOL, tint: [54, 68, 44], contrast: 1.2, brightness: 0.9 },
    MT_TUBE_CORAL_BLK: "tube_coral_block" => TileSynth::Recolor { template: T_SPONGE, tint: [52, 92, 214], contrast: 1.2, brightness: 1.02 },
    MT_BRAIN_CORAL_BLK: "brain_coral_block" => TileSynth::Recolor { template: T_SPONGE, tint: [216, 94, 162], contrast: 1.2, brightness: 1.02 },
    MT_BUBBLE_CORAL_BLK: "bubble_coral_block" => TileSynth::Recolor { template: T_SPONGE, tint: [176, 44, 174], contrast: 1.2, brightness: 1.02 },
    MT_FIRE_CORAL_BLK: "fire_coral_block" => TileSynth::Recolor { template: T_SPONGE, tint: [188, 38, 52], contrast: 1.2, brightness: 1.02 },
    MT_HORN_CORAL_BLK: "horn_coral_block" => TileSynth::Recolor { template: T_SPONGE, tint: [228, 204, 56], contrast: 1.2, brightness: 1.04 },
    MT_DEAD_CORAL_BLK: "dead_tube_coral_block" => TileSynth::Recolor { template: T_SPONGE, tint: [132, 128, 126], contrast: 1.15, brightness: 0.96 },
    MT_TUBE_CORAL: "tube_coral" => TileSynth::Pattern { base: [56, 102, 224], accent: [36, 68, 168], detail: [112, 152, 248], kind: TilePattern::Plant },
    MT_BRAIN_CORAL: "brain_coral" => TileSynth::Pattern { base: [220, 98, 166], accent: [168, 62, 122], detail: [246, 154, 206], kind: TilePattern::Plant },
    MT_BUBBLE_CORAL: "bubble_coral" => TileSynth::Pattern { base: [182, 48, 180], accent: [132, 30, 134], detail: [224, 114, 224], kind: TilePattern::Plant },
    MT_FIRE_CORAL: "fire_coral" => TileSynth::Pattern { base: [196, 42, 56], accent: [142, 24, 36], detail: [238, 102, 108], kind: TilePattern::Plant },
    MT_HORN_CORAL: "horn_coral" => TileSynth::Pattern { base: [234, 210, 62], accent: [178, 154, 34], detail: [252, 236, 126], kind: TilePattern::Plant },
    MT_DEAD_CORAL: "dead_tube_coral" => TileSynth::Pattern { base: [134, 130, 128], accent: [96, 92, 90], detail: [168, 164, 162], kind: TilePattern::Plant },
    MT_SEA_PICKLE: "sea_pickle" => TileSynth::Pattern { base: [92, 116, 56], accent: [62, 82, 36], detail: [196, 236, 134], kind: TilePattern::Candle },

    // --- Village, Bees, Workstations, Froglights, Trials (1.14–1.21) ---
    MT_HONEY_BLK: "honey_block_side" => TileSynth::Pattern { base: [242, 164, 36], accent: [212, 124, 18], detail: [255, 214, 96], kind: TilePattern::Honey },
    MT_HONEYCOMB_BLK: "honeycomb_block" => TileSynth::Pattern { base: [234, 152, 38], accent: [196, 112, 18], detail: [252, 194, 72], kind: TilePattern::Honeycomb },
    MT_BEEHIVE_SIDE: "beehive_side" => TileSynth::Recolor { template: T_PLANKS, tint: [184, 148, 92], contrast: 1.0, brightness: 1.0 },
    MT_BEEHIVE_FRONT: "beehive_front" => TileSynth::Pattern { base: [184, 148, 92], accent: [46, 34, 22], detail: [144, 110, 64], kind: TilePattern::BeehiveFront },
    MT_BEE_NEST_FRONT: "bee_nest_front" => TileSynth::Pattern { base: [214, 168, 68], accent: [52, 38, 18], detail: [176, 128, 42], kind: TilePattern::BeehiveFront },
    MT_BARREL_SIDE: "barrel_side" => TileSynth::Pattern { base: [148, 108, 66], accent: [68, 68, 72], detail: [116, 82, 48], kind: TilePattern::BarrelSide },
    MT_BARREL_TOP: "barrel_top" => TileSynth::Pattern { base: [144, 104, 62], accent: [74, 52, 32], detail: [172, 130, 82], kind: TilePattern::BarrelTop },
    MT_BLAST_FURNACE: "blast_furnace_front" => TileSynth::Pattern { base: [92, 92, 98], accent: [44, 44, 48], detail: [146, 146, 152], kind: TilePattern::MachineFront },
    MT_SMOKER: "smoker_front" => TileSynth::Pattern { base: [118, 96, 72], accent: [46, 42, 40], detail: [152, 148, 142], kind: TilePattern::MachineFront },
    MT_CRAFTER: "crafter_front" => TileSynth::Pattern { base: [128, 126, 132], accent: [54, 48, 52], detail: [198, 86, 56], kind: TilePattern::MachineFront },
    MT_LOOM: "loom_front" => TileSynth::Pattern { base: [164, 126, 84], accent: [96, 70, 44], detail: [212, 198, 174], kind: TilePattern::WorkstationTop },
    MT_CARTOGRAPHY_TOP: "cartography_table_top" => TileSynth::Pattern { base: [104, 72, 48], accent: [216, 198, 158], detail: [94, 146, 98], kind: TilePattern::WorkstationTop },
    MT_FLETCHING_TOP: "fletching_table_top" => TileSynth::Pattern { base: [198, 180, 132], accent: [126, 102, 68], detail: [232, 232, 232], kind: TilePattern::WorkstationTop },
    MT_SMITHING_TOP: "smithing_table_top" => TileSynth::Pattern { base: [56, 56, 68], accent: [36, 36, 46], detail: [132, 134, 146], kind: TilePattern::WorkstationTop },
    MT_STONECUTTER: "stonecutter_side" => TileSynth::Pattern { base: [132, 128, 122], accent: [84, 82, 78], detail: [196, 198, 204], kind: TilePattern::MachineFront },
    MT_COMPOSTER: "composter_side" => TileSynth::Pattern { base: [142, 98, 54], accent: [96, 64, 34], detail: [168, 122, 72], kind: TilePattern::BarrelSide },
    MT_CHISELED_BOOKSHELF: "chiseled_bookshelf_empty" => TileSynth::Pattern { base: [176, 140, 88], accent: [54, 42, 28], detail: [136, 104, 62], kind: TilePattern::BookshelfSlots },
    MT_TARGET: "target_side" => TileSynth::Pattern { base: [236, 224, 208], accent: [208, 44, 44], detail: [248, 240, 232], kind: TilePattern::Target },
    MT_SCAFFOLDING: "scaffolding_side" => TileSynth::Pattern { base: [194, 156, 78], accent: [142, 108, 48], detail: [224, 188, 104], kind: TilePattern::Grate },

    MT_OCHRE_FROGLIGHT: "ochre_froglight_side" => TileSynth::Pattern { base: [248, 236, 178], accent: [232, 198, 118], detail: [255, 252, 224], kind: TilePattern::GlowBlock },
    MT_VERDANT_FROGLIGHT: "verdant_froglight_side" => TileSynth::Pattern { base: [204, 242, 204], accent: [148, 214, 156], detail: [236, 255, 236], kind: TilePattern::GlowBlock },
    MT_PEARLESCENT_FROGLIGHT: "pearlescent_froglight_side" => TileSynth::Pattern { base: [242, 218, 242], accent: [212, 172, 224], detail: [255, 242, 255], kind: TilePattern::GlowBlock },

    MT_LANTERN: "lantern" => TileSynth::Pattern { base: [64, 68, 76], accent: [236, 156, 56], detail: [255, 232, 148], kind: TilePattern::Lantern },
    MT_SOUL_LANTERN: "soul_lantern" => TileSynth::Pattern { base: [64, 68, 76], accent: [56, 208, 216], detail: [164, 248, 252], kind: TilePattern::Lantern },
    MT_CHAIN: "chain" => TileSynth::Pattern { base: [56, 62, 72], accent: [38, 42, 50], detail: [98, 108, 122], kind: TilePattern::Chain },
    MT_TRIAL_SPAWNER: "trial_spawner_side_active" => TileSynth::Pattern { base: [62, 86, 86], accent: [36, 44, 52], detail: [244, 142, 46], kind: TilePattern::TrialCage },
    MT_VAULT: "vault_front_on" => TileSynth::Pattern { base: [56, 78, 84], accent: [34, 42, 50], detail: [246, 172, 54], kind: TilePattern::TrialCage },
    MT_HEAVY_CORE: "heavy_core" => TileSynth::Pattern { base: [82, 88, 96], accent: [46, 50, 58], detail: [126, 134, 144], kind: TilePattern::HeavyCore },
    MT_DECORATED_POT: "decorated_pot_side" => TileSynth::Pattern { base: [152, 88, 66], accent: [110, 60, 44], detail: [182, 112, 86], kind: TilePattern::Pot },
    MT_SUSPICIOUS_SAND: "suspicious_sand_0" => TileSynth::Ore { base: T_SAND, base_tint: [222, 208, 162], ore_mask: T_COAL_ORE, ore_color: [176, 156, 114] },
    MT_SUSPICIOUS_GRAVEL: "suspicious_gravel_0" => TileSynth::Ore { base: T_GRAVEL, base_tint: [136, 132, 130], ore_mask: T_COAL_ORE, ore_color: [96, 92, 92] },

    // --- Flora, Shulker, Candles, Misc ---
    MT_GLOW_LICHEN: "glow_lichen" => TileSynth::Pattern { base: [108, 132, 116], accent: [134, 164, 144], detail: [186, 224, 198], kind: TilePattern::Vein },
    MT_CRIMSON_FUNGUS: "crimson_fungus" => TileSynth::Pattern { base: [164, 38, 46], accent: [112, 24, 32], detail: [218, 142, 96], kind: TilePattern::Plant },
    MT_WARPED_FUNGUS: "warped_fungus" => TileSynth::Pattern { base: [34, 154, 144], accent: [22, 102, 98], detail: [214, 116, 48], kind: TilePattern::Plant },
    MT_SWEET_BERRY: "sweet_berry_bush_stage3" => TileSynth::Pattern { base: [44, 102, 54], accent: [28, 68, 36], detail: [198, 28, 44], kind: TilePattern::Plant },
    MT_TORCHFLOWER: "torchflower" => TileSynth::Pattern { base: [64, 114, 62], accent: [232, 112, 34], detail: [255, 212, 72], kind: TilePattern::Plant },
    MT_PINK_PETALS: "pink_petals" => TileSynth::Pattern { base: [86, 134, 58], accent: [242, 152, 196], detail: [255, 204, 228], kind: TilePattern::Vein },
    MT_CANDLE_DEFAULT: "candle" => TileSynth::Pattern { base: [224, 202, 158], accent: [182, 158, 116], detail: [42, 36, 32], kind: TilePattern::Candle },
    MT_SHULKER_DEFAULT: "shulker_box" => TileSynth::Pattern { base: [152, 104, 152], accent: [114, 74, 116], detail: [186, 136, 186], kind: TilePattern::Shulker },
    MT_LIGHTNING_ROD: "lightning_rod" => TileSynth::Recolor { template: T_IRON_BLK, tint: [204, 118, 86], contrast: 1.05, brightness: 1.0 },
    MT_SOUL_TORCH: "soul_torch" => TileSynth::Pattern { base: [118, 86, 54], accent: [56, 216, 226], detail: [182, 252, 255], kind: TilePattern::Candle },
    MT_POWDER_SNOW: "powder_snow" => TileSynth::Recolor { template: T_WOOL, tint: [242, 250, 252], contrast: 0.6, brightness: 1.06 },
    MT_CAMPFIRE: "campfire_log" => TileSynth::Recolor { template: T_LOG, tint: [114, 78, 48], contrast: 1.15, brightness: 0.94 },
    MT_BELL: "bell_side" => TileSynth::Recolor { template: T_IRON_BLK, tint: [244, 204, 64], contrast: 1.1, brightness: 1.04 },
    MT_DRIED_GHAST: "dried_ghast_hydration_0_north" => TileSynth::Pattern { base: [204, 198, 194], accent: [148, 142, 138], detail: [84, 78, 76], kind: TilePattern::MachineFront },

    // --- 1.21.9+ Copper Age & 26.x Releases ---
    MT_POPLAR_LOG: "poplar_log" => TileSynth::Recolor { template: T_LOG, tint: [194, 188, 174], contrast: 1.15, brightness: 1.02 },
    MT_POPLAR_LOG_TOP: "poplar_log_top" => TileSynth::Recolor { template: T_LOG_TOP, tint: [188, 168, 128], contrast: 1.05, brightness: 1.02 },
    MT_STRIPPED_POPLAR: "stripped_poplar_log" => TileSynth::Recolor { template: T_LOG, tint: [198, 178, 136], contrast: 0.95, brightness: 1.04 },
    MT_POPLAR_PLANKS: "poplar_planks" => TileSynth::Recolor { template: T_PLANKS, tint: [204, 184, 142], contrast: 1.0, brightness: 1.04 },
    MT_POPLAR_DOOR: "poplar_door_top" => TileSynth::Pattern { base: [204, 184, 142], accent: [152, 134, 98], detail: [228, 210, 172], kind: TilePattern::Door },
    MT_POPLAR_TRAPDOOR: "poplar_trapdoor" => TileSynth::Pattern { base: [204, 184, 142], accent: [152, 134, 98], detail: [228, 210, 172], kind: TilePattern::Trapdoor },
    MT_RED_POPLAR_LEAVES: "red_poplar_leaves" => TileSynth::Recolor { template: T_LEAVES, tint: [196, 62, 46], contrast: 1.1, brightness: 1.02 },
    MT_ORANGE_POPLAR_LEAVES: "orange_poplar_leaves" => TileSynth::Recolor { template: T_LEAVES, tint: [224, 126, 44], contrast: 1.1, brightness: 1.04 },
    MT_YELLOW_POPLAR_LEAVES: "yellow_poplar_leaves" => TileSynth::Recolor { template: T_LEAVES, tint: [232, 198, 58], contrast: 1.1, brightness: 1.06 },

    MT_POLISHED_CALCITE: "polished_calcite" => TileSynth::Pattern { base: [230, 230, 224], accent: [196, 196, 190], detail: [246, 246, 240], kind: TilePattern::CutGrid },
    MT_POLISHED_CALCITE_BRICKS: "polished_calcite_bricks" => TileSynth::Recolor { template: T_BRICKS, tint: [226, 226, 220], contrast: 0.95, brightness: 1.04 },
    MT_CALCITE_PILLAR: "calcite_pillar" => TileSynth::Recolor { template: T_LOG, tint: [228, 228, 222], contrast: 0.9, brightness: 1.04 },

    MT_CINNABAR: "cinnabar" => TileSynth::Recolor { template: T_STONE, tint: [168, 64, 58], contrast: 1.15, brightness: 0.98 },
    MT_POLISHED_CINNABAR: "polished_cinnabar" => TileSynth::Pattern { base: [176, 70, 62], accent: [132, 46, 42], detail: [212, 102, 92], kind: TilePattern::CutGrid },
    MT_CINNABAR_BRICKS: "cinnabar_bricks" => TileSynth::Recolor { template: T_BRICKS, tint: [164, 62, 56], contrast: 1.15, brightness: 0.98 },
    MT_CHISELED_CINNABAR: "chiseled_cinnabar" => TileSynth::Pattern { base: [168, 64, 58], accent: [124, 42, 38], detail: [204, 96, 86], kind: TilePattern::Chiseled },

    MT_SULFUR: "sulfur" => TileSynth::Recolor { template: T_STONE, tint: [214, 198, 86], contrast: 1.12, brightness: 1.04 },
    MT_POLISHED_SULFUR: "polished_sulfur" => TileSynth::Pattern { base: [220, 204, 92], accent: [174, 156, 62], detail: [244, 232, 134], kind: TilePattern::CutGrid },
    MT_SULFUR_BRICKS: "sulfur_bricks" => TileSynth::Recolor { template: T_BRICKS, tint: [210, 194, 84], contrast: 1.12, brightness: 1.02 },
    MT_CHISELED_SULFUR: "chiseled_sulfur" => TileSynth::Pattern { base: [214, 198, 86], accent: [168, 150, 58], detail: [242, 228, 128], kind: TilePattern::Chiseled },
    MT_POTENT_SULFUR: "potent_sulfur" => TileSynth::Pattern { base: [226, 214, 72], accent: [182, 158, 42], detail: [255, 248, 148], kind: TilePattern::GlowBlock },

    MT_PACKED_ICE_BRICKS: "packed_ice_bricks" => TileSynth::Recolor { template: T_BRICKS, tint: [148, 184, 236], contrast: 0.95, brightness: 1.05 },
    MT_CHISELED_PACKED_ICE: "chiseled_packed_ice" => TileSynth::Pattern { base: [148, 184, 236], accent: [112, 148, 206], detail: [192, 220, 252], kind: TilePattern::Chiseled },
    MT_BRITTLE_ICE: "brittle_ice" => TileSynth::Recolor { template: T_ICE, tint: [162, 202, 248], contrast: 1.2, brightness: 1.04 },
    MT_SNOW_BRICKS: "snow_bricks" => TileSynth::Recolor { template: T_BRICKS, tint: [238, 246, 248], contrast: 0.85, brightness: 1.06 },
    MT_CHISELED_SOULSHALE: "chiseled_soulshale" => TileSynth::Pattern { base: [82, 74, 72], accent: [52, 46, 46], detail: [116, 108, 104], kind: TilePattern::Chiseled },

    MT_COPPER_LANTERN: "copper_lantern" => TileSynth::Pattern { base: [198, 112, 82], accent: [114, 234, 174], detail: [212, 255, 224], kind: TilePattern::Lantern },
    MT_EXPOSED_COPPER_LANTERN: "exposed_copper_lantern" => TileSynth::Pattern { base: [164, 128, 106], accent: [114, 234, 174], detail: [212, 255, 224], kind: TilePattern::Lantern },
    MT_WEATHERED_COPPER_LANTERN: "weathered_copper_lantern" => TileSynth::Pattern { base: [108, 156, 126], accent: [114, 234, 174], detail: [212, 255, 224], kind: TilePattern::Lantern },
    MT_OXIDIZED_COPPER_LANTERN: "oxidized_copper_lantern" => TileSynth::Pattern { base: [82, 164, 134], accent: [114, 234, 174], detail: [212, 255, 224], kind: TilePattern::Lantern },

    MT_COPPER_CHAIN: "copper_chain" => TileSynth::Pattern { base: [198, 112, 82], accent: [142, 74, 52], detail: [232, 154, 122], kind: TilePattern::Chain },
    MT_EXPOSED_COPPER_CHAIN: "exposed_copper_chain" => TileSynth::Pattern { base: [164, 128, 106], accent: [118, 88, 72], detail: [198, 164, 142], kind: TilePattern::Chain },
    MT_WEATHERED_COPPER_CHAIN: "weathered_copper_chain" => TileSynth::Pattern { base: [108, 156, 126], accent: [76, 114, 92], detail: [144, 192, 162], kind: TilePattern::Chain },
    MT_OXIDIZED_COPPER_CHAIN: "oxidized_copper_chain" => TileSynth::Pattern { base: [82, 164, 134], accent: [54, 118, 96], detail: [118, 202, 172], kind: TilePattern::Chain },

    MT_COPPER_BARS: "copper_bars" => TileSynth::Pattern { base: [198, 112, 82], accent: [142, 74, 52], detail: [232, 154, 122], kind: TilePattern::Grate },
    MT_EXPOSED_COPPER_BARS: "exposed_copper_bars" => TileSynth::Pattern { base: [164, 128, 106], accent: [118, 88, 72], detail: [198, 164, 142], kind: TilePattern::Grate },
    MT_WEATHERED_COPPER_BARS: "weathered_copper_bars" => TileSynth::Pattern { base: [108, 156, 126], accent: [76, 114, 92], detail: [144, 192, 162], kind: TilePattern::Grate },
    MT_OXIDIZED_COPPER_BARS: "oxidized_copper_bars" => TileSynth::Pattern { base: [82, 164, 134], accent: [54, 118, 96], detail: [118, 202, 172], kind: TilePattern::Grate },
    MT_COPPER_TORCH: "copper_torch" => TileSynth::Pattern { base: [148, 96, 62], accent: [86, 224, 156], detail: [192, 255, 212], kind: TilePattern::Candle },
    MT_SHELF: "oak_shelf" => TileSynth::Pattern { base: [166, 132, 82], accent: [118, 88, 48], detail: [198, 164, 110], kind: TilePattern::BookshelfSlots },
    MT_STRAW_BED: "straw_bed_foot_up" => TileSynth::Recolor { template: T_WOOL, tint: [212, 186, 98], contrast: 1.1, brightness: 1.02 },

    MT_PLAYER_HEAD: "entity_head_player_front" => TileSynth::Pattern { base: [194, 146, 114], accent: [74, 52, 34], detail: [64, 88, 178], kind: TilePattern::MobHead },
    MT_SKELETON_SKULL: "entity_head_skeleton_front" => TileSynth::Pattern { base: [198, 198, 194], accent: [148, 148, 144], detail: [56, 56, 56], kind: TilePattern::MobHead },
    MT_WITHER_SKULL: "entity_head_wither_skeleton_front" => TileSynth::Pattern { base: [64, 62, 64], accent: [44, 42, 44], detail: [122, 120, 122], kind: TilePattern::MobHead },
    MT_ZOMBIE_HEAD: "entity_head_zombie_front" => TileSynth::Pattern { base: [92, 132, 74], accent: [66, 98, 52], detail: [36, 46, 32], kind: TilePattern::MobHead },
    MT_CREEPER_HEAD: "entity_head_creeper_front" => TileSynth::Pattern { base: [104, 178, 92], accent: [74, 142, 64], detail: [24, 28, 22], kind: TilePattern::MobHead },
    MT_DRAGON_HEAD: "entity_head_dragon_front" => TileSynth::Pattern { base: [38, 36, 42], accent: [24, 22, 28], detail: [198, 72, 232], kind: TilePattern::MobHead },
    MT_PIGLIN_HEAD: "entity_head_piglin_front" => TileSynth::Pattern { base: [212, 152, 126], accent: [174, 110, 88], detail: [244, 238, 222], kind: TilePattern::MobHead },
}

fn cube_meta(display: &str, name: &str, tile: [u8; 2], map_color: [u8; 3]) -> BlockMeta {
    BlockMeta {
        display_name: display.to_string(),
        opacity: 15,
        light_emission: 0,
        is_air: false,
        is_barrier: false,
        is_glass: false,
        is_liquid: false,
        is_translucent: false,
        is_alpha_cutout: false,
        is_full_opaque_cube: true,
        shape: BlockShape::Cube,
        map_color: [map_color[0], map_color[1], map_color[2], 255],
        face_tiles: [tile; 6],
        tint: TintKind::None,
        legacy_id: None,
        visual_base_id: None,
        search_text: format!("{} {}", display.to_lowercase(), name.to_lowercase()),
    }
}

fn pillar_meta(
    display: &str,
    name: &str,
    side: [u8; 2],
    top: [u8; 2],
    map_color: [u8; 3],
) -> BlockMeta {
    let mut m = cube_meta(display, name, side, map_color);
    // Face::index(): 0=East, 1=West, 2=Up, 3=Down, 4=South, 5=North
    m.face_tiles = [side, side, top, top, side, side];
    m
}

fn top_bottom_side_meta(
    display: &str,
    name: &str,
    side: [u8; 2],
    top: [u8; 2],
    bottom: [u8; 2],
    map_color: [u8; 3],
) -> BlockMeta {
    let mut m = cube_meta(display, name, side, map_color);
    m.face_tiles = [side, side, top, bottom, side, side];
    m
}

fn front_side_top_meta(
    display: &str,
    name: &str,
    front: [u8; 2],
    side: [u8; 2],
    top: [u8; 2],
    map_color: [u8; 3],
) -> BlockMeta {
    let mut m = cube_meta(display, name, side, map_color);
    m.face_tiles = [side, side, top, top, side, front];
    m
}

fn shaped_meta(
    display: &str,
    name: &str,
    shape: BlockShape,
    tiles: [[u8; 2]; 6],
    map_color: [u8; 3],
    light: u8,
) -> BlockMeta {
    let is_air = shape == BlockShape::Air;
    let is_liquid = shape == BlockShape::Liquid;
    let is_glass = matches!(shape, BlockShape::Glass);
    let is_translucent = is_liquid;
    let is_alpha_cutout = !is_air && !is_translucent && shape != BlockShape::Cube;
    let is_full_opaque_cube = shape == BlockShape::Cube && !is_translucent && !is_alpha_cutout;
    BlockMeta {
        display_name: display.to_string(),
        opacity: if is_full_opaque_cube { 15 } else { 0 },
        light_emission: light,
        is_air,
        is_barrier: false,
        is_glass,
        is_liquid,
        is_translucent,
        is_alpha_cutout,
        is_full_opaque_cube,
        shape,
        map_color: [map_color[0], map_color[1], map_color[2], 255],
        face_tiles: tiles,
        tint: TintKind::None,
        legacy_id: None,
        visual_base_id: None,
        search_text: format!("{} {}", display.to_lowercase(), name.to_lowercase()),
    }
}

fn reg_if_missing(reg: &mut BlockRegistry, name: &str, meta: BlockMeta) {
    if !reg.has_name(name) {
        reg.intern_with_meta(BlockState::new(name), meta);
    }
}

fn reg_alias(reg: &mut BlockRegistry, name: &str, leg_id: u16, leg_data: u8, display: &str) {
    if reg.has_name(name) {
        return;
    }
    if let Some(src_id) = reg.find_by_legacy(leg_id, leg_data) {
        let mut meta = reg.get_meta(src_id).clone();
        meta.display_name = display.to_string();
        meta.visual_base_id = Some(src_id);
        meta.search_text = format!("{} {}", display.to_lowercase(), name.to_lowercase());
        reg.intern_with_meta(BlockState::new(name), meta);
    }
}

/// Registers a full wood family (logs/stems, stripped, wood/hyphae, planks, slab, stairs, fence,
/// fence gate, door, trapdoor, button, pressure plate, signs, hanging signs, leaves, sapling).
#[allow(clippy::too_many_arguments)]
fn register_wood_set(
    reg: &mut BlockRegistry,
    slug: &str,
    display: &str,
    is_nether_stem: bool,
    log_side: [u8; 2],
    log_top: [u8; 2],
    stripped_side: [u8; 2],
    planks: [u8; 2],
    door: [u8; 2],
    trapdoor: [u8; 2],
    leaves: Option<([u8; 2], TintKind, [u8; 3])>,
    color: [u8; 3],
) {
    let (log_sfx, wood_sfx, log_lbl, wood_lbl) = if is_nether_stem {
        ("stem", "hyphae", "Stem", "Hyphae")
    } else {
        ("log", "wood", "Log", "Wood")
    };

    if slug == "bamboo" {
        let blk = "minecraft:bamboo_block";
        reg_if_missing(reg, blk, pillar_meta("Block of Bamboo", blk, log_side, log_top, color));
        let sblk = "minecraft:stripped_bamboo_block";
        reg_if_missing(
            reg,
            sblk,
            pillar_meta("Stripped Block of Bamboo", sblk, stripped_side, stripped_side, color),
        );
    } else {
        let log_n = format!("minecraft:{slug}_{log_sfx}");
        reg_if_missing(
            reg,
            &log_n,
            pillar_meta(&format!("{display} {log_lbl}"), &log_n, log_side, log_top, color),
        );
        let slog_n = format!("minecraft:stripped_{slug}_{log_sfx}");
        reg_if_missing(
            reg,
            &slog_n,
            pillar_meta(
                &format!("Stripped {display} {log_lbl}"),
                &slog_n,
                stripped_side,
                stripped_side,
                color,
            ),
        );
        let wood_n = format!("minecraft:{slug}_{wood_sfx}");
        reg_if_missing(
            reg,
            &wood_n,
            cube_meta(&format!("{display} {wood_lbl}"), &wood_n, log_side, color),
        );
        let swood_n = format!("minecraft:stripped_{slug}_{wood_sfx}");
        reg_if_missing(
            reg,
            &swood_n,
            cube_meta(
                &format!("Stripped {display} {wood_lbl}"),
                &swood_n,
                stripped_side,
                color,
            ),
        );
    }

    let planks_n = format!("minecraft:{slug}_planks");
    reg_if_missing(reg, &planks_n, cube_meta(&format!("{display} Planks"), &planks_n, planks, color));

    let variants: &[(&str, &str, BlockShape, [u8; 2])] = &[
        ("slab", "Slab", BlockShape::Slab, planks),
        ("stairs", "Stairs", BlockShape::Stairs, planks),
        ("fence", "Fence", BlockShape::Fence, planks),
        ("fence_gate", "Fence Gate", BlockShape::FenceGate, planks),
        ("door", "Door", BlockShape::Door, door),
        ("trapdoor", "Trapdoor", BlockShape::Trapdoor, trapdoor),
        ("button", "Button", BlockShape::Button, planks),
        ("pressure_plate", "Pressure Plate", BlockShape::PressurePlate, planks),
        ("sign", "Sign", BlockShape::SignPost, planks),
        ("wall_sign", "Wall Sign", BlockShape::WallSign, planks),
        ("hanging_sign", "Hanging Sign", BlockShape::SignPost, stripped_side),
        ("wall_hanging_sign", "Wall Hanging Sign", BlockShape::WallSign, stripped_side),
        ("shelf", "Shelf", BlockShape::Cube, MT_SHELF),
    ];
    for &(sfx, lbl, shape, tile) in variants {
        let n = format!("minecraft:{slug}_{sfx}");
        reg_if_missing(
            reg,
            &n,
            shaped_meta(&format!("{display} {lbl}"), &n, shape, [tile; 6], color, 0),
        );
    }

    if let Some((leaf_tile, leaf_tint, leaf_color)) = leaves {
        let leaf_n = format!("minecraft:{slug}_leaves");
        let mut lm = shaped_meta(
            &format!("{display} Leaves"),
            &leaf_n,
            BlockShape::Leaves,
            [leaf_tile; 6],
            leaf_color,
            0,
        );
        lm.tint = leaf_tint;
        reg_if_missing(reg, &leaf_n, lm);

        let sap_sfx = if slug == "mangrove" { "propagule" } else { "sapling" };
        let sap_lbl = if slug == "mangrove" { "Propagule" } else { "Sapling" };
        let sap_n = format!("minecraft:{slug}_{sap_sfx}");
        reg_if_missing(
            reg,
            &sap_n,
            shaped_meta(
                &format!("{display} {sap_lbl}"),
                &sap_n,
                BlockShape::CrossPlant,
                [[15, 0]; 6],
                leaf_color,
                0,
            ),
        );
    }
}

/// Registers a masonry family (`base_name`, `{stem}_slab`, `{stem}_stairs`, optional `{stem}_wall`).
#[allow(clippy::too_many_arguments)]
fn register_masonry_set(
    reg: &mut BlockRegistry,
    base_name: &str,
    stem: &str,
    display: &str,
    tiles: [[u8; 2]; 6],
    color: [u8; 3],
    has_wall: bool,
) {
    let full_base = format!("minecraft:{base_name}");
    if !reg.has_name(&full_base) {
        let mut m = cube_meta(display, &full_base, tiles[0], color);
        m.face_tiles = tiles;
        reg.intern_with_meta(BlockState::new(&full_base), m);
    }
    let slab_n = format!("minecraft:{stem}_slab");
    reg_if_missing(
        reg,
        &slab_n,
        shaped_meta(&format!("{display} Slab"), &slab_n, BlockShape::Slab, tiles, color, 0),
    );
    let stairs_n = format!("minecraft:{stem}_stairs");
    reg_if_missing(
        reg,
        &stairs_n,
        shaped_meta(&format!("{display} Stairs"), &stairs_n, BlockShape::Stairs, tiles, color, 0),
    );
    if has_wall {
        let wall_n = format!("minecraft:{stem}_wall");
        reg_if_missing(
            reg,
            &wall_n,
            shaped_meta(&format!("{display} Wall"), &wall_n, BlockShape::Wall, tiles, color, 0),
        );
    }
}

/// Registers all 1.9–1.21.5 modern Minecraft blocks into `BlockRegistry`.
pub fn register_modern_blocks(reg: &mut BlockRegistry) {
    // 1. Essential pre-1.13 -> 1.13+ renamed vanilla aliases (inherits exact legacy tiles/tints)
    let legacy_aliases: &[(&str, u16, u8, &str)] = &[
        ("minecraft:cave_air", 0, 0, "Cave Air"),
        ("minecraft:void_air", 0, 0, "Void Air"),
        ("minecraft:light", 0, 0, "Light"),
        ("minecraft:tinted_glass", 95, 15, "Tinted Glass"),
        ("minecraft:grass_block", 2, 0, "Grass Block"),
        ("minecraft:coarse_dirt", 3, 1, "Coarse Dirt"),
        ("minecraft:podzol", 3, 2, "Podzol"),
        ("minecraft:dirt_path", 208, 0, "Dirt Path"),
        ("minecraft:granite", 1, 1, "Granite"),
        ("minecraft:polished_granite", 1, 2, "Polished Granite"),
        ("minecraft:diorite", 1, 3, "Diorite"),
        ("minecraft:polished_diorite", 1, 4, "Polished Diorite"),
        ("minecraft:andesite", 1, 5, "Andesite"),
        ("minecraft:polished_andesite", 1, 6, "Polished Andesite"),
        ("minecraft:red_sand", 12, 1, "Red Sand"),
        ("minecraft:short_grass", 31, 1, "Short Grass"),
        ("minecraft:grass", 31, 1, "Grass"),
        ("minecraft:tall_grass", 31, 1, "Tall Grass"),
        ("minecraft:fern", 31, 2, "Fern"),
        ("minecraft:large_fern", 31, 2, "Large Fern"),
        ("minecraft:dead_bush", 32, 0, "Dead Bush"),
        ("minecraft:seagrass", 31, 1, "Seagrass"),
        ("minecraft:tall_seagrass", 31, 1, "Tall Seagrass"),
        ("minecraft:kelp", 31, 1, "Kelp"),
        ("minecraft:kelp_plant", 31, 1, "Kelp Plant"),
        ("minecraft:dandelion", 37, 0, "Dandelion"),
        ("minecraft:poppy", 38, 0, "Poppy"),
        ("minecraft:blue_orchid", 38, 1, "Blue Orchid"),
        ("minecraft:allium", 38, 2, "Allium"),
        ("minecraft:azure_bluet", 38, 3, "Azure Bluet"),
        ("minecraft:red_tulip", 38, 4, "Red Tulip"),
        ("minecraft:orange_tulip", 38, 5, "Orange Tulip"),
        ("minecraft:white_tulip", 38, 6, "White Tulip"),
        ("minecraft:pink_tulip", 38, 7, "Pink Tulip"),
        ("minecraft:oxeye_daisy", 38, 8, "Oxeye Daisy"),
        ("minecraft:cornflower", 38, 1, "Cornflower"),
        ("minecraft:lily_of_the_valley", 38, 6, "Lily of the Valley"),
        ("minecraft:wither_rose", 38, 0, "Wither Rose"),
        ("minecraft:sunflower", 175, 0, "Sunflower"),
        ("minecraft:lilac", 175, 1, "Lilac"),
        ("minecraft:rose_bush", 175, 4, "Rose Bush"),
        ("minecraft:peony", 175, 5, "Peony"),
        ("minecraft:lily_pad", 111, 0, "Lily Pad"),
        ("minecraft:sugar_cane", 83, 0, "Sugar Cane"),
        ("minecraft:cobweb", 30, 0, "Cobweb"),
        ("minecraft:bricks", 45, 0, "Bricks"),
        ("minecraft:stone_bricks", 98, 0, "Stone Bricks"),
        ("minecraft:mossy_stone_bricks", 98, 1, "Mossy Stone Bricks"),
        ("minecraft:cracked_stone_bricks", 98, 2, "Cracked Stone Bricks"),
        ("minecraft:chiseled_stone_bricks", 98, 3, "Chiseled Stone Bricks"),
        ("minecraft:smooth_stone", 43, 8, "Smooth Stone"),
        ("minecraft:smooth_sandstone", 24, 2, "Smooth Sandstone"),
        ("minecraft:chiseled_sandstone", 24, 1, "Chiseled Sandstone"),
        ("minecraft:cut_sandstone", 24, 2, "Cut Sandstone"),
        ("minecraft:smooth_red_sandstone", 179, 2, "Smooth Red Sandstone"),
        ("minecraft:chiseled_red_sandstone", 179, 1, "Chiseled Red Sandstone"),
        ("minecraft:cut_red_sandstone", 179, 2, "Cut Red Sandstone"),
        ("minecraft:terracotta", 172, 0, "Terracotta"),
        ("minecraft:snow", 78, 0, "Snow"),
        ("minecraft:snow_block", 80, 0, "Snow Block"),
        ("minecraft:magma_block", 213, 0, "Magma Block"),
        ("minecraft:nether_bricks", 112, 0, "Nether Bricks"),
        ("minecraft:red_nether_bricks", 215, 0, "Red Nether Bricks"),
        ("minecraft:end_stone_bricks", 206, 0, "End Stone Bricks"),
        ("minecraft:nether_quartz_ore", 153, 0, "Nether Quartz Ore"),
        ("minecraft:quartz_pillar", 155, 2, "Quartz Pillar"),
        ("minecraft:chiseled_quartz_block", 155, 1, "Chiseled Quartz Block"),
        ("minecraft:smooth_quartz", 155, 0, "Smooth Quartz"),
        ("minecraft:prismarine_bricks", 168, 1, "Prismarine Bricks"),
        ("minecraft:dark_prismarine", 168, 2, "Dark Prismarine"),
        ("minecraft:wet_sponge", 19, 1, "Wet Sponge"),
        ("minecraft:spawner", 52, 0, "Monster Spawner"),
        ("minecraft:wall_torch", 50, 1, "Wall Torch"),
        ("minecraft:redstone_wall_torch", 76, 1, "Redstone Wall Torch"),
        ("minecraft:bubble_column", 9, 0, "Bubble Column"),
        ("minecraft:water_cauldron", 118, 3, "Water Cauldron"),
        ("minecraft:lava_cauldron", 118, 3, "Lava Cauldron"),
        ("minecraft:powder_snow_cauldron", 118, 3, "Powder Snow Cauldron"),
        ("minecraft:carved_pumpkin", 86, 0, "Carved Pumpkin"),
        ("minecraft:jack_o_lantern", 91, 0, "Jack o'Lantern"),
        ("minecraft:melon", 103, 0, "Melon"),
        ("minecraft:repeater", 93, 0, "Redstone Repeater"),
        ("minecraft:comparator", 149, 0, "Redstone Comparator"),
        ("minecraft:piston_head", 34, 0, "Piston Head"),
        ("minecraft:moving_piston", 36, 0, "Moving Piston"),
        ("minecraft:nether_portal", 90, 0, "Nether Portal"),
        ("minecraft:end_portal", 119, 0, "End Portal"),
        ("minecraft:nether_brick_fence", 113, 0, "Nether Brick Fence"),
        ("minecraft:mossy_cobblestone_wall", 139, 1, "Mossy Cobblestone Wall"),
        ("minecraft:petrified_oak_slab", 126, 0, "Petrified Oak Slab"),
        ("minecraft:infested_stone", 1, 0, "Infested Stone"),
        ("minecraft:infested_cobblestone", 4, 0, "Infested Cobblestone"),
        ("minecraft:infested_stone_bricks", 98, 0, "Infested Stone Bricks"),
        ("minecraft:infested_mossy_stone_bricks", 98, 1, "Infested Mossy Stone Bricks"),
        ("minecraft:infested_cracked_stone_bricks", 98, 2, "Infested Cracked Stone Bricks"),
        ("minecraft:infested_chiseled_stone_bricks", 98, 3, "Infested Chiseled Stone Bricks"),
        ("minecraft:oak_fence", 85, 0, "Oak Fence"),
        ("minecraft:oak_fence_gate", 107, 0, "Oak Fence Gate"),
        ("minecraft:oak_door", 64, 0, "Oak Door"),
        ("minecraft:oak_trapdoor", 96, 0, "Oak Trapdoor"),
        ("minecraft:oak_sign", 63, 0, "Oak Sign"),
        ("minecraft:oak_wall_sign", 68, 0, "Oak Wall Sign"),
        ("minecraft:oak_pressure_plate", 72, 0, "Oak Pressure Plate"),
        ("minecraft:stone_pressure_plate", 70, 0, "Stone Pressure Plate"),
        ("minecraft:oak_button", 143, 0, "Oak Button"),
        ("minecraft:attached_pumpkin_stem", 104, 0, "Attached Pumpkin Stem"),
        ("minecraft:attached_melon_stem", 105, 0, "Attached Melon Stem"),
        ("minecraft:mushroom_stem", 99, 10, "Mushroom Stem"),
        ("minecraft:red_mushroom_block", 100, 14, "Red Mushroom Block"),
        ("minecraft:brown_mushroom_block", 99, 14, "Brown Mushroom Block"),
        ("minecraft:potted_oak_sapling", 140, 0, "Potted Oak Sapling"),
        ("minecraft:potted_spruce_sapling", 140, 0, "Potted Spruce Sapling"),
        ("minecraft:potted_birch_sapling", 140, 0, "Potted Birch Sapling"),
        ("minecraft:potted_jungle_sapling", 140, 0, "Potted Jungle Sapling"),
        ("minecraft:potted_acacia_sapling", 140, 0, "Potted Acacia Sapling"),
        ("minecraft:potted_dark_oak_sapling", 140, 0, "Potted Dark Oak Sapling"),
        ("minecraft:potted_mangrove_propagule", 140, 0, "Potted Mangrove Propagule"),
        ("minecraft:potted_cherry_sapling", 140, 0, "Potted Cherry Sapling"),
        ("minecraft:potted_pale_oak_sapling", 140, 0, "Potted Pale Oak Sapling"),
        ("minecraft:potted_fern", 140, 0, "Potted Fern"),
        ("minecraft:potted_dandelion", 140, 0, "Potted Dandelion"),
        ("minecraft:potted_poppy", 140, 0, "Potted Poppy"),
        ("minecraft:potted_blue_orchid", 140, 0, "Potted Blue Orchid"),
        ("minecraft:potted_allium", 140, 0, "Potted Allium"),
        ("minecraft:potted_azure_bluet", 140, 0, "Potted Azure Bluet"),
        ("minecraft:potted_red_tulip", 140, 0, "Potted Red Tulip"),
        ("minecraft:potted_orange_tulip", 140, 0, "Potted Orange Tulip"),
        ("minecraft:potted_white_tulip", 140, 0, "Potted White Tulip"),
        ("minecraft:potted_pink_tulip", 140, 0, "Potted Pink Tulip"),
        ("minecraft:potted_oxeye_daisy", 140, 0, "Potted Oxeye Daisy"),
        ("minecraft:potted_cornflower", 140, 0, "Potted Cornflower"),
        ("minecraft:potted_lily_of_the_valley", 140, 0, "Potted Lily of the Valley"),
        ("minecraft:potted_wither_rose", 140, 0, "Potted Wither Rose"),
        ("minecraft:potted_torchflower", 140, 0, "Potted Torchflower"),
        ("minecraft:potted_red_mushroom", 140, 0, "Potted Red Mushroom"),
        ("minecraft:potted_brown_mushroom", 140, 0, "Potted Brown Mushroom"),
        ("minecraft:potted_dead_bush", 140, 0, "Potted Dead Bush"),
        ("minecraft:potted_cactus", 140, 0, "Potted Cactus"),
        ("minecraft:potted_bamboo", 140, 0, "Potted Bamboo"),
        ("minecraft:potted_crimson_fungus", 140, 0, "Potted Crimson Fungus"),
        ("minecraft:potted_warped_fungus", 140, 0, "Potted Warped Fungus"),
        ("minecraft:potted_crimson_roots", 140, 0, "Potted Crimson Roots"),
        ("minecraft:potted_warped_roots", 140, 0, "Potted Warped Roots"),
        ("minecraft:potted_azalea_bush", 140, 0, "Potted Azalea"),
        ("minecraft:potted_flowering_azalea_bush", 140, 0, "Potted Flowering Azalea"),
        ("minecraft:potted_open_eyeblossom", 140, 0, "Potted Open Eyeblossom"),
        ("minecraft:potted_closed_eyeblossom", 140, 0, "Potted Closed Eyeblossom"),
    ];
    for &(name, leg_id, leg_data, display) in legacy_aliases {
        reg_alias(reg, name, leg_id, leg_data, display);
    }

    // 1b. Mob & Player Heads / Skulls (dedicated 3D 8x8x8 head shapes + distinct per-mob face tiles)
    let head_defs = [
        ("minecraft:player_head", "minecraft:player_wall_head", "Player Head", "Player Wall Head", MT_PLAYER_HEAD, [194, 146, 114]),
        ("minecraft:skeleton_skull", "minecraft:skeleton_wall_skull", "Skeleton Skull", "Skeleton Wall Skull", MT_SKELETON_SKULL, [198, 198, 194]),
        ("minecraft:wither_skeleton_skull", "minecraft:wither_skeleton_wall_skull", "Wither Skeleton Skull", "Wither Skeleton Wall Skull", MT_WITHER_SKULL, [64, 62, 64]),
        ("minecraft:zombie_head", "minecraft:zombie_wall_head", "Zombie Head", "Zombie Wall Head", MT_ZOMBIE_HEAD, [92, 132, 74]),
        ("minecraft:creeper_head", "minecraft:creeper_wall_head", "Creeper Head", "Creeper Wall Head", MT_CREEPER_HEAD, [104, 178, 92]),
        ("minecraft:dragon_head", "minecraft:dragon_wall_head", "Dragon Head", "Dragon Wall Head", MT_DRAGON_HEAD, [38, 36, 42]),
        ("minecraft:piglin_head", "minecraft:piglin_wall_head", "Piglin Head", "Piglin Wall Head", MT_PIGLIN_HEAD, [212, 152, 126]),
    ];
    for (floor_name, wall_name, floor_disp, wall_disp, tile, rgb) in head_defs {
        reg_if_missing(
            reg,
            floor_name,
            shaped_meta(floor_disp, floor_name, BlockShape::Head, [tile; 6], rgb, 0),
        );
        reg_if_missing(
            reg,
            wall_name,
            shaped_meta(wall_disp, wall_name, BlockShape::WallHead, [tile; 6], rgb, 0),
        );
    }

    // 2. Classic 6 Wood Sets (complete 1.13–1.20 stripped logs, wood, doors, trapdoors, buttons, pressure plates, signs, hanging signs)
    let tile_of = |reg: &BlockRegistry, id: u16, data: u8, face: usize| -> [u8; 2] {
        reg.find_by_legacy(id, data)
            .map(|bid| reg.get_meta(bid).face_tiles[face])
            .unwrap_or([4, 0])
    };
    let oak_log_s = tile_of(reg, 17, 0, 0);
    let oak_log_t = tile_of(reg, 17, 0, 2);
    let oak_planks = tile_of(reg, 5, 0, 0);
    let oak_door = tile_of(reg, 64, 0, 0);
    let oak_trap = tile_of(reg, 96, 0, 0);
    let oak_leaf = tile_of(reg, 18, 0, 0);
    register_wood_set(
        reg, "oak", "Oak", false, oak_log_s, oak_log_t, MT_STRIPPED_OAK, oak_planks, oak_door, oak_trap,
        Some((oak_leaf, TintKind::FoliageOak, [72, 148, 56])), [162, 130, 78],
    );

    let spr_log_s = tile_of(reg, 17, 1, 0);
    let spr_log_t = tile_of(reg, 17, 1, 2);
    let spr_planks = tile_of(reg, 5, 1, 0);
    let spr_door = tile_of(reg, 193, 0, 0);
    let spr_leaf = tile_of(reg, 18, 1, 0);
    register_wood_set(
        reg, "spruce", "Spruce", false, spr_log_s, spr_log_t, MT_STRIPPED_SPRUCE, spr_planks, spr_door, oak_trap,
        Some((spr_leaf, TintKind::FoliageSpruce, [64, 108, 64])), [114, 84, 48],
    );

    let bir_log_s = tile_of(reg, 17, 2, 0);
    let bir_log_t = tile_of(reg, 17, 2, 2);
    let bir_planks = tile_of(reg, 5, 2, 0);
    let bir_door = tile_of(reg, 194, 0, 0);
    let bir_leaf = tile_of(reg, 18, 2, 0);
    register_wood_set(
        reg, "birch", "Birch", false, bir_log_s, bir_log_t, MT_STRIPPED_BIRCH, bir_planks, bir_door, oak_trap,
        Some((bir_leaf, TintKind::FoliageBirch, [118, 152, 82])), [196, 179, 123],
    );

    let jun_log_s = tile_of(reg, 17, 3, 0);
    let jun_log_t = tile_of(reg, 17, 3, 2);
    let jun_planks = tile_of(reg, 5, 3, 0);
    let jun_door = tile_of(reg, 195, 0, 0);
    let jun_leaf = tile_of(reg, 18, 3, 0);
    register_wood_set(
        reg, "jungle", "Jungle", false, jun_log_s, jun_log_t, MT_STRIPPED_JUNGLE, jun_planks, jun_door, oak_trap,
        Some((jun_leaf, TintKind::FoliageOak, [72, 148, 56])), [160, 115, 80],
    );

    let aca_log_s = tile_of(reg, 162, 0, 0);
    let aca_log_t = tile_of(reg, 162, 0, 2);
    let aca_planks = tile_of(reg, 5, 4, 0);
    let aca_door = tile_of(reg, 196, 0, 0);
    let aca_leaf = tile_of(reg, 161, 0, 0);
    register_wood_set(
        reg, "acacia", "Acacia", false, aca_log_s, aca_log_t, MT_STRIPPED_ACACIA, aca_planks, aca_door, oak_trap,
        Some((aca_leaf, TintKind::FoliageOak, [72, 148, 56])), [168, 90, 50],
    );

    let dok_log_s = tile_of(reg, 162, 1, 0);
    let dok_log_t = tile_of(reg, 162, 1, 2);
    let dok_planks = tile_of(reg, 5, 5, 0);
    let dok_door = tile_of(reg, 197, 0, 0);
    let dok_leaf = tile_of(reg, 161, 1, 0);
    register_wood_set(
        reg, "dark_oak", "Dark Oak", false, dok_log_s, dok_log_t, MT_STRIPPED_DARK_OAK, dok_planks, dok_door, oak_trap,
        Some((dok_leaf, TintKind::FoliageOak, [64, 128, 48])), [66, 43, 20],
    );

    // 3. Modern 6 Wood Sets (1.16 Crimson/Warped, 1.19 Mangrove, 1.20 Cherry/Bamboo, 1.21.4 Pale Oak)
    register_wood_set(
        reg, "crimson", "Crimson", true, MT_CRIMSON_STEM, MT_CRIMSON_STEM_TOP, MT_STRIPPED_CRIMSON,
        MT_CRIMSON_PLANKS, MT_CRIMSON_DOOR, MT_CRIMSON_TRAPDOOR, None, [124, 56, 84],
    );
    register_wood_set(
        reg, "warped", "Warped", true, MT_WARPED_STEM, MT_WARPED_STEM_TOP, MT_STRIPPED_WARPED,
        MT_WARPED_PLANKS, MT_WARPED_DOOR, MT_WARPED_TRAPDOOR, None, [44, 124, 122],
    );
    register_wood_set(
        reg, "mangrove", "Mangrove", false, MT_MANGROVE_LOG, MT_MANGROVE_LOG_TOP, MT_STRIPPED_MANGROVE,
        MT_MANGROVE_PLANKS, MT_MANGROVE_DOOR, MT_MANGROVE_TRAPDOOR,
        Some((oak_leaf, TintKind::FoliageOak, [78, 134, 52])), [124, 56, 52],
    );
    register_wood_set(
        reg, "cherry", "Cherry", false, MT_CHERRY_LOG, MT_CHERRY_LOG_TOP, MT_STRIPPED_CHERRY,
        MT_CHERRY_PLANKS, MT_CHERRY_DOOR, MT_CHERRY_TRAPDOOR,
        Some((MT_CHERRY_LEAVES, TintKind::None, [242, 168, 198])), [232, 182, 178],
    );
    register_wood_set(
        reg, "bamboo", "Bamboo", false, MT_BAMBOO_BLK, MT_BAMBOO_BLK, MT_STRIPPED_BAMBOO,
        MT_BAMBOO_PLANKS, MT_BAMBOO_DOOR, MT_BAMBOO_TRAPDOOR, None, [208, 184, 94],
    );
    register_masonry_set(
        reg, "bamboo_mosaic", "bamboo_mosaic", "Bamboo Mosaic", [MT_BAMBOO_MOSAIC; 6], [206, 182, 90], false,
    );
    register_wood_set(
        reg, "pale_oak", "Pale Oak", false, MT_PALE_OAK_LOG, MT_PALE_OAK_LOG_TOP, MT_STRIPPED_PALE_OAK,
        MT_PALE_OAK_PLANKS, MT_PALE_OAK_DOOR, MT_PALE_OAK_TRAPDOOR,
        Some((MT_PALE_OAK_LEAVES, TintKind::None, [134, 140, 132])), [232, 226, 222],
    );
    register_wood_set(
        reg, "poplar", "Poplar", false, MT_POPLAR_LOG, MT_POPLAR_LOG_TOP, MT_STRIPPED_POPLAR,
        MT_POPLAR_PLANKS, MT_POPLAR_DOOR, MT_POPLAR_TRAPDOOR,
        None, [204, 184, 142],
    );
    reg_if_missing(
        reg,
        "minecraft:poplar_sapling",
        shaped_meta("Poplar Sapling", "minecraft:poplar_sapling", BlockShape::CrossPlant, [[15, 0]; 6], [198, 168, 68], 0),
    );
    reg_if_missing(
        reg,
        "minecraft:potted_poplar_sapling",
        shaped_meta("Potted Poplar Sapling", "minecraft:potted_poplar_sapling", BlockShape::Cake, [[15, 0]; 6], [198, 168, 68], 0),
    );
    for &(lname, ldisp, ltile, lcol) in &[
        ("minecraft:red_poplar_leaves", "Red Poplar Leaves", MT_RED_POPLAR_LEAVES, [196, 62, 46]),
        ("minecraft:orange_poplar_leaves", "Orange Poplar Leaves", MT_ORANGE_POPLAR_LEAVES, [224, 126, 44]),
        ("minecraft:yellow_poplar_leaves", "Yellow Poplar Leaves", MT_YELLOW_POPLAR_LEAVES, [232, 198, 58]),
    ] {
        reg_if_missing(reg, lname, shaped_meta(ldisp, lname, BlockShape::Leaves, [ltile; 6], lcol, 0));
    }

    // 4. All Classic & Modern Stone / Brick / Masonry Sets (base + slab + stairs + wall)
    let tiles_of_legacy = |reg: &BlockRegistry, id: u16, data: u8| -> [[u8; 2]; 6] {
        reg.find_by_legacy(id, data)
            .map(|bid| reg.get_meta(bid).face_tiles)
            .unwrap_or([[1, 0]; 6])
    };
    type LegacyMasonryRow = (&'static str, &'static str, &'static str, u16, u8, [u8; 3], bool);
    let legacy_masonry: &[LegacyMasonryRow] = &[
        ("stone", "stone", "Stone", 1, 0, [125, 125, 125], false),
        ("smooth_stone", "smooth_stone", "Smooth Stone", 43, 8, [160, 160, 160], false),
        ("cobblestone", "cobblestone", "Cobblestone", 4, 0, [122, 122, 122], true),
        ("mossy_cobblestone", "mossy_cobblestone", "Mossy Cobblestone", 48, 0, [104, 124, 96], true),
        ("stone_bricks", "stone_brick", "Stone Brick", 98, 0, [122, 122, 122], true),
        ("mossy_stone_bricks", "mossy_stone_brick", "Mossy Stone Brick", 98, 1, [108, 120, 102], true),
        ("granite", "granite", "Granite", 1, 1, [152, 106, 88], true),
        ("polished_granite", "polished_granite", "Polished Granite", 1, 2, [156, 110, 92], false),
        ("diorite", "diorite", "Diorite", 1, 3, [190, 190, 194], true),
        ("polished_diorite", "polished_diorite", "Polished Diorite", 1, 4, [196, 196, 200], false),
        ("andesite", "andesite", "Andesite", 1, 5, [136, 136, 138], true),
        ("polished_andesite", "polished_andesite", "Polished Andesite", 1, 6, [138, 138, 142], false),
        ("sandstone", "sandstone", "Sandstone", 24, 0, [218, 208, 160], true),
        ("smooth_sandstone", "smooth_sandstone", "Smooth Sandstone", 24, 2, [222, 212, 166], false),
        ("cut_sandstone", "cut_sandstone", "Cut Sandstone", 24, 2, [220, 210, 164], false),
        ("red_sandstone", "red_sandstone", "Red Sandstone", 179, 0, [186, 102, 42], true),
        ("smooth_red_sandstone", "smooth_red_sandstone", "Smooth Red Sandstone", 179, 2, [190, 106, 46], false),
        ("cut_red_sandstone", "cut_red_sandstone", "Cut Red Sandstone", 179, 2, [188, 104, 44], false),
        ("bricks", "brick", "Brick", 45, 0, [152, 92, 76], true),
        ("nether_bricks", "nether_brick", "Nether Brick", 112, 0, [52, 28, 34], true),
        ("red_nether_bricks", "red_nether_brick", "Red Nether Brick", 215, 0, [74, 20, 24], true),
        ("end_stone_bricks", "end_stone_brick", "End Stone Brick", 206, 0, [218, 224, 162], true),
        ("prismarine", "prismarine", "Prismarine", 168, 0, [100, 156, 152], true),
        ("prismarine_bricks", "prismarine_brick", "Prismarine Brick", 168, 1, [98, 170, 158], false),
        ("dark_prismarine", "dark_prismarine", "Dark Prismarine", 168, 2, [54, 92, 82], false),
        ("quartz_block", "quartz", "Quartz", 155, 0, [236, 232, 224], false),
        ("smooth_quartz", "smooth_quartz", "Smooth Quartz", 155, 0, [238, 234, 228], false),
        ("purpur_block", "purpur", "Purpur", 201, 0, [170, 124, 170], false),
    ];
    for &(base_n, stem, lbl, leg_id, leg_data, col, has_wall) in legacy_masonry {
        let tiles = tiles_of_legacy(reg, leg_id, leg_data);
        register_masonry_set(reg, base_n, stem, lbl, tiles, col, has_wall);
    }

    // Modern Deepslate / Tuff / Blackstone / Mud / Resin masonry sets (dedicated modern tiles!)
    register_masonry_set(reg, "cobbled_deepslate", "cobbled_deepslate", "Cobbled Deepslate", [MT_COBBLED_DEEPSLATE; 6], [78, 78, 86], true);
    register_masonry_set(reg, "polished_deepslate", "polished_deepslate", "Polished Deepslate", [MT_POLISHED_DEEPSLATE; 6], [74, 74, 82], true);
    register_masonry_set(reg, "deepslate_bricks", "deepslate_brick", "Deepslate Brick", [MT_DEEPSLATE_BRICKS; 6], [74, 74, 82], true);
    register_masonry_set(reg, "deepslate_tiles", "deepslate_tile", "Deepslate Tile", [MT_DEEPSLATE_TILES; 6], [60, 60, 68], true);
    register_masonry_set(reg, "tuff", "tuff", "Tuff", [MT_TUFF; 6], [114, 118, 108], true);
    register_masonry_set(reg, "polished_tuff", "polished_tuff", "Polished Tuff", [MT_POLISHED_TUFF; 6], [108, 114, 106], true);
    register_masonry_set(reg, "tuff_bricks", "tuff_brick", "Tuff Brick", [MT_TUFF_BRICKS; 6], [108, 114, 106], true);
    register_masonry_set(
        reg,
        "blackstone",
        "blackstone",
        "Blackstone",
        [MT_BLACKSTONE, MT_BLACKSTONE, MT_BLACKSTONE_TOP, MT_BLACKSTONE_TOP, MT_BLACKSTONE, MT_BLACKSTONE],
        [48, 44, 52],
        true,
    );
    register_masonry_set(reg, "polished_blackstone", "polished_blackstone", "Polished Blackstone", [MT_POLISHED_BLACKSTONE; 6], [56, 52, 62], true);
    register_masonry_set(reg, "polished_blackstone_bricks", "polished_blackstone_brick", "Polished Blackstone Brick", [MT_POLISHED_BLACKSTONE_BRICKS; 6], [54, 50, 60], true);
    register_masonry_set(reg, "mud_bricks", "mud_brick", "Mud Brick", [MT_MUD_BRICKS; 6], [142, 106, 82], true);
    register_masonry_set(reg, "resin_bricks", "resin_brick", "Resin Brick", [MT_RESIN_BRICKS; 6], [216, 102, 30], true);
    register_masonry_set(reg, "calcite", "calcite", "Calcite", [MT_CALCITE; 6], [228, 228, 222], true);
    register_masonry_set(reg, "polished_calcite", "polished_calcite", "Polished Calcite", [MT_POLISHED_CALCITE; 6], [230, 230, 224], true);
    register_masonry_set(reg, "polished_calcite_bricks", "polished_calcite_brick", "Polished Calcite Brick", [MT_POLISHED_CALCITE_BRICKS; 6], [226, 226, 220], true);
    register_masonry_set(reg, "cinnabar", "cinnabar", "Cinnabar", [MT_CINNABAR; 6], [168, 64, 58], true);
    register_masonry_set(reg, "polished_cinnabar", "polished_cinnabar", "Polished Cinnabar", [MT_POLISHED_CINNABAR; 6], [176, 70, 62], true);
    register_masonry_set(reg, "cinnabar_bricks", "cinnabar_brick", "Cinnabar Brick", [MT_CINNABAR_BRICKS; 6], [164, 62, 56], true);
    register_masonry_set(reg, "sulfur", "sulfur", "Sulfur", [MT_SULFUR; 6], [214, 198, 86], true);
    register_masonry_set(reg, "polished_sulfur", "polished_sulfur", "Polished Sulfur", [MT_POLISHED_SULFUR; 6], [220, 204, 92], true);
    register_masonry_set(reg, "sulfur_bricks", "sulfur_brick", "Sulfur Brick", [MT_SULFUR_BRICKS; 6], [210, 194, 84], true);
    register_masonry_set(reg, "packed_ice_bricks", "packed_ice_brick", "Packed Ice Brick", [MT_PACKED_ICE_BRICKS; 6], [148, 184, 236], true);
    register_masonry_set(reg, "snow_bricks", "snow_brick", "Snow Brick", [MT_SNOW_BRICKS; 6], [238, 246, 248], true);

    // Polished blackstone button & pressure plate
    reg_if_missing(
        reg,
        "minecraft:polished_blackstone_button",
        shaped_meta("Polished Blackstone Button", "minecraft:polished_blackstone_button", BlockShape::Button, [MT_POLISHED_BLACKSTONE; 6], [56, 52, 62], 0),
    );
    reg_if_missing(
        reg,
        "minecraft:polished_blackstone_pressure_plate",
        shaped_meta("Polished Blackstone Pressure Plate", "minecraft:polished_blackstone_pressure_plate", BlockShape::PressurePlate, [MT_POLISHED_BLACKSTONE; 6], [56, 52, 62], 0),
    );

    // 5. Full Copper Family (4 oxidation stages x waxed/unwaxed x 15 variants = 120 blocks)
    struct CopperStage {
        ox_pfx: &'static str,
        ox_lbl: &'static str,
        blk: [u8; 2],
        cut: [u8; 2],
        chiseled: [u8; 2],
        grate: [u8; 2],
        bulb: [u8; 2],
        door: [u8; 2],
        trapdoor: [u8; 2],
        lantern: [u8; 2],
        chain: [u8; 2],
        bars: [u8; 2],
        color: [u8; 3],
    }
    let copper_stages: &[CopperStage] = &[
        CopperStage { ox_pfx: "", ox_lbl: "", blk: MT_COPPER_BLK, cut: MT_CUT_COPPER, chiseled: MT_CHISELED_COPPER, grate: MT_COPPER_GRATE, bulb: MT_COPPER_BULB, door: MT_COPPER_DOOR, trapdoor: MT_COPPER_TRAPDOOR, lantern: MT_COPPER_LANTERN, chain: MT_COPPER_CHAIN, bars: MT_COPPER_BARS, color: [198, 112, 82] },
        CopperStage { ox_pfx: "exposed_", ox_lbl: "Exposed ", blk: MT_EXPOSED_COPPER, cut: MT_EXPOSED_CUT_COPPER, chiseled: MT_EXPOSED_CHISELED_COPPER, grate: MT_EXPOSED_COPPER_GRATE, bulb: MT_EXPOSED_COPPER_BULB, door: MT_EXPOSED_COPPER_DOOR, trapdoor: MT_EXPOSED_COPPER_TRAPDOOR, lantern: MT_EXPOSED_COPPER_LANTERN, chain: MT_EXPOSED_COPPER_CHAIN, bars: MT_EXPOSED_COPPER_BARS, color: [164, 128, 106] },
        CopperStage { ox_pfx: "weathered_", ox_lbl: "Weathered ", blk: MT_WEATHERED_COPPER, cut: MT_WEATHERED_CUT_COPPER, chiseled: MT_WEATHERED_CHISELED_COPPER, grate: MT_WEATHERED_COPPER_GRATE, bulb: MT_WEATHERED_COPPER_BULB, door: MT_WEATHERED_COPPER_DOOR, trapdoor: MT_WEATHERED_COPPER_TRAPDOOR, lantern: MT_WEATHERED_COPPER_LANTERN, chain: MT_WEATHERED_COPPER_CHAIN, bars: MT_WEATHERED_COPPER_BARS, color: [108, 156, 126] },
        CopperStage { ox_pfx: "oxidized_", ox_lbl: "Oxidized ", blk: MT_OXIDIZED_COPPER, cut: MT_OXIDIZED_CUT_COPPER, chiseled: MT_OXIDIZED_CHISELED_COPPER, grate: MT_OXIDIZED_COPPER_GRATE, bulb: MT_OXIDIZED_COPPER_BULB, door: MT_OXIDIZED_COPPER_DOOR, trapdoor: MT_OXIDIZED_COPPER_TRAPDOOR, lantern: MT_OXIDIZED_COPPER_LANTERN, chain: MT_OXIDIZED_COPPER_CHAIN, bars: MT_OXIDIZED_COPPER_BARS, color: [82, 164, 134] },
    ];
    for &(wax_pfx, wax_lbl) in &[("", ""), ("waxed_", "Waxed ")] {
        for st in copper_stages {
            let (ox_pfx, ox_lbl, col) = (st.ox_pfx, st.ox_lbl, st.color);
            let blk_name = if ox_pfx.is_empty() {
                format!("minecraft:{wax_pfx}copper_block")
            } else {
                format!("minecraft:{wax_pfx}{ox_pfx}copper")
            };
            let blk_disp = if ox_pfx.is_empty() {
                format!("{wax_lbl}Block of Copper")
            } else {
                format!("{wax_lbl}{ox_lbl}Copper")
            };
            reg_if_missing(reg, &blk_name, cube_meta(&blk_disp, &blk_name, st.blk, col));

            let cut_stem = format!("{wax_pfx}{ox_pfx}cut_copper");
            register_masonry_set(
                reg,
                &cut_stem,
                &cut_stem,
                &format!("{wax_lbl}{ox_lbl}Cut Copper"),
                [st.cut; 6],
                col,
                false,
            );

            let chis_n = format!("minecraft:{wax_pfx}{ox_pfx}chiseled_copper");
            reg_if_missing(reg, &chis_n, cube_meta(&format!("{wax_lbl}{ox_lbl}Chiseled Copper"), &chis_n, st.chiseled, col));

            let grate_n = format!("minecraft:{wax_pfx}{ox_pfx}copper_grate");
            let mut gm = cube_meta(&format!("{wax_lbl}{ox_lbl}Copper Grate"), &grate_n, st.grate, col);
            gm.opacity = 0;
            gm.is_alpha_cutout = true;
            gm.is_full_opaque_cube = false;
            reg_if_missing(reg, &grate_n, gm);

            let bulb_n = format!("minecraft:{wax_pfx}{ox_pfx}copper_bulb");
            let mut bm = cube_meta(&format!("{wax_lbl}{ox_lbl}Copper Bulb"), &bulb_n, st.bulb, col);
            bm.light_emission = 12;
            reg_if_missing(reg, &bulb_n, bm);

            let door_n = format!("minecraft:{wax_pfx}{ox_pfx}copper_door");
            reg_if_missing(
                reg,
                &door_n,
                shaped_meta(&format!("{wax_lbl}{ox_lbl}Copper Door"), &door_n, BlockShape::Door, [st.door; 6], col, 0),
            );
            let trap_n = format!("minecraft:{wax_pfx}{ox_pfx}copper_trapdoor");
            reg_if_missing(
                reg,
                &trap_n,
                shaped_meta(&format!("{wax_lbl}{ox_lbl}Copper Trapdoor"), &trap_n, BlockShape::Trapdoor, [st.trapdoor; 6], col, 0),
            );
            let chain_n = format!("minecraft:{wax_pfx}{ox_pfx}copper_chain");
            reg_if_missing(
                reg,
                &chain_n,
                shaped_meta(&format!("{wax_lbl}{ox_lbl}Copper Chain"), &chain_n, BlockShape::Chain, [st.chain; 6], col, 0),
            );
            let bars_n = format!("minecraft:{wax_pfx}{ox_pfx}copper_bars");
            reg_if_missing(
                reg,
                &bars_n,
                shaped_meta(&format!("{wax_lbl}{ox_lbl}Copper Bars"), &bars_n, BlockShape::Pane, [st.bars; 6], col, 0),
            );
            let chest_n = format!("minecraft:{wax_pfx}{ox_pfx}copper_chest");
            reg_if_missing(
                reg,
                &chest_n,
                shaped_meta(&format!("{wax_lbl}{ox_lbl}Copper Chest"), &chest_n, BlockShape::Chest, [st.blk; 6], col, 0),
            );
            let golem_n = format!("minecraft:{wax_pfx}{ox_pfx}copper_golem_statue");
            reg_if_missing(
                reg,
                &golem_n,
                shaped_meta(&format!("{wax_lbl}{ox_lbl}Copper Golem Statue"), &golem_n, BlockShape::Lantern, [st.blk; 6], col, 0),
            );
            let lantern_n = format!("minecraft:{wax_pfx}{ox_pfx}copper_lantern");
            reg_if_missing(
                reg,
                &lantern_n,
                shaped_meta(&format!("{wax_lbl}{ox_lbl}Copper Lantern"), &lantern_n, BlockShape::Lantern, [st.lantern; 6], col, 15),
            );
            let rod_n = format!("minecraft:{wax_pfx}{ox_pfx}lightning_rod");
            reg_if_missing(
                reg,
                &rod_n,
                shaped_meta(&format!("{wax_lbl}{ox_lbl}Lightning Rod"), &rod_n, BlockShape::Rod, [st.blk; 6], col, 0),
            );
        }
    }

    // 6. All 5 Coral Types (alive + dead x block / coral / fan / wall fan = 40 blocks)
    type CoralRow = (&'static str, &'static str, [u8; 2], [u8; 2], [u8; 3]);
    let corals: &[CoralRow] = &[
        ("tube", "Tube", MT_TUBE_CORAL_BLK, MT_TUBE_CORAL, [52, 92, 214]),
        ("brain", "Brain", MT_BRAIN_CORAL_BLK, MT_BRAIN_CORAL, [216, 94, 162]),
        ("bubble", "Bubble", MT_BUBBLE_CORAL_BLK, MT_BUBBLE_CORAL, [176, 44, 174]),
        ("fire", "Fire", MT_FIRE_CORAL_BLK, MT_FIRE_CORAL, [188, 38, 52]),
        ("horn", "Horn", MT_HORN_CORAL_BLK, MT_HORN_CORAL, [228, 204, 56]),
    ];
    for &(slug, lbl, blk_t, plant_t, col) in corals {
        let bn = format!("minecraft:{slug}_coral_block");
        reg_if_missing(reg, &bn, cube_meta(&format!("{lbl} Coral Block"), &bn, blk_t, col));
        let dbn = format!("minecraft:dead_{slug}_coral_block");
        reg_if_missing(reg, &dbn, cube_meta(&format!("Dead {lbl} Coral Block"), &dbn, MT_DEAD_CORAL_BLK, [132, 128, 126]));
        for &(sfx, slbl) in &[("coral", "Coral"), ("coral_fan", "Coral Fan"), ("coral_wall_fan", "Coral Wall Fan")] {
            let n = format!("minecraft:{slug}_{sfx}");
            reg_if_missing(reg, &n, shaped_meta(&format!("{lbl} {slbl}"), &n, BlockShape::CrossPlant, [plant_t; 6], col, 0));
            let dn = format!("minecraft:dead_{slug}_{sfx}");
            reg_if_missing(reg, &dn, shaped_meta(&format!("Dead {lbl} {slbl}"), &dn, BlockShape::CrossPlant, [MT_DEAD_CORAL; 6], [132, 128, 126], 0));
        }
    }

    // 7. All 16 Colored Families (wool, stained glass/pane, terracotta, glazed terracotta, concrete, concrete powder, carpet, bed, shulker box, banner, candle)
    let dye_colors: [(u8, &str, &str, [u8; 3]); 16] = [
        (0, "white", "White", [236, 240, 240]),
        (1, "orange", "Orange", [240, 124, 24]),
        (2, "magenta", "Magenta", [194, 74, 184]),
        (3, "light_blue", "Light Blue", [72, 178, 224]),
        (4, "yellow", "Yellow", [248, 210, 48]),
        (5, "lime", "Lime", [124, 198, 34]),
        (6, "pink", "Pink", [242, 144, 174]),
        (7, "gray", "Gray", [72, 78, 82]),
        (8, "light_gray", "Light Gray", [156, 156, 150]),
        (9, "cyan", "Cyan", [24, 148, 158]),
        (10, "purple", "Purple", [134, 52, 184]),
        (11, "blue", "Blue", [56, 68, 168]),
        (12, "brown", "Brown", [128, 82, 48]),
        (13, "green", "Green", [92, 124, 34]),
        (14, "red", "Red", [176, 44, 38]),
        (15, "black", "Black", [32, 32, 36]),
    ];
    let colored_legacy_families: &[(u16, &str, &str)] = &[
        (35, "wool", "Wool"),
        (95, "stained_glass", "Stained Glass"),
        (160, "stained_glass_pane", "Stained Glass Pane"),
        (159, "terracotta", "Terracotta"),
        (251, "concrete", "Concrete"),
        (252, "concrete_powder", "Concrete Powder"),
        (171, "carpet", "Carpet"),
        (26, "bed", "Bed"),
    ];
    for &(leg_id, suffix, family_display) in colored_legacy_families {
        for (data, col_slug, col_display, _) in dye_colors {
            let name = format!("minecraft:{col_slug}_{suffix}");
            if reg.has_name(&name) {
                continue;
            }
            if let Some(src_id) = reg.find_by_legacy(leg_id, data).or_else(|| reg.find_by_legacy(leg_id, 0)) {
                let mut meta = reg.get_meta(src_id).clone();
                meta.display_name = format!("{col_display} {family_display}");
                meta.visual_base_id = Some(src_id);
                meta.search_text = format!("{} {}", meta.display_name.to_lowercase(), name.to_lowercase());
                reg.intern_with_meta(BlockState::new(name), meta);
            }
        }
    }
    // Uncolored + 16 Colored Shulker Boxes (including 1.11–1.12 legacy IDs 219..=234!)
    reg_if_missing(
        reg,
        "minecraft:shulker_box",
        cube_meta("Shulker Box", "minecraft:shulker_box", MT_SHULKER_DEFAULT, [152, 104, 152]),
    );
    reg_if_missing(
        reg,
        "minecraft:candle",
        shaped_meta("Candle", "minecraft:candle", BlockShape::Candle, [MT_CANDLE_DEFAULT; 6], [224, 202, 158], 3),
    );
    reg_if_missing(
        reg,
        "minecraft:candle_cake",
        shaped_meta("Cake with Candle", "minecraft:candle_cake", BlockShape::Cake, tiles_of_legacy(reg, 92, 0), [240, 232, 224], 3),
    );
    for (data, col_slug, col_display, rgb) in dye_colors {
        // Shulker box: uses matching terracotta/concrete color tile with legacy ID 219 + data
        let sh_name = format!("minecraft:{col_slug}_shulker_box");
        let sh_tile = tile_of(reg, 251, data, 0);
        let mut sh_meta = cube_meta(&format!("{col_display} Shulker Box"), &sh_name, sh_tile, rgb);
        sh_meta.legacy_id = Some((219 + data as u16, 0));
        reg_if_missing(reg, &sh_name, sh_meta);

        // Banners (standing & wall)
        let wool_tile = tile_of(reg, 35, data, 0);
        let banner_tiles = [wool_tile, wool_tile, oak_planks, oak_planks, wool_tile, wool_tile];
        let bn = format!("minecraft:{col_slug}_banner");
        reg_if_missing(
            reg,
            &bn,
            shaped_meta(&format!("{col_display} Banner"), &bn, BlockShape::StandingBanner, banner_tiles, rgb, 0),
        );
        let wbn = format!("minecraft:{col_slug}_wall_banner");
        reg_if_missing(
            reg,
            &wbn,
            shaped_meta(&format!("{col_display} Wall Banner"), &wbn, BlockShape::WallBanner, banner_tiles, rgb, 0),
        );

        // Candles & candle cakes (1.17)
        let cn = format!("minecraft:{col_slug}_candle");
        reg_if_missing(
            reg,
            &cn,
            shaped_meta(&format!("{col_display} Candle"), &cn, BlockShape::Candle, [wool_tile; 6], rgb, 3),
        );
        let ccn = format!("minecraft:{col_slug}_candle_cake");
        reg_if_missing(
            reg,
            &ccn,
            shaped_meta(&format!("Cake with {col_display} Candle"), &ccn, BlockShape::Cake, tiles_of_legacy(reg, 92, 0), rgb, 3),
        );

        // Wool & Concrete Slabs / Stairs (26.x)
        let conc_tile = tile_of(reg, 251, data, 0);
        for &(base_sfx, base_lbl, tile) in &[("wool", "Wool", wool_tile), ("concrete", "Concrete", conc_tile)] {
            let slab_n = format!("minecraft:{col_slug}_{base_sfx}_slab");
            reg_if_missing(
                reg,
                &slab_n,
                shaped_meta(&format!("{col_display} {base_lbl} Slab"), &slab_n, BlockShape::Slab, [tile; 6], rgb, 0),
            );
            let stairs_n = format!("minecraft:{col_slug}_{base_sfx}_stairs");
            reg_if_missing(
                reg,
                &stairs_n,
                shaped_meta(&format!("{col_display} {base_lbl} Stairs"), &stairs_n, BlockShape::Stairs, [tile; 6], rgb, 0),
            );
        }
    }

    // 8. All Standalone Modern Blocks (1.13–1.21.5) with dedicated modern tiles & accurate shapes!
    let standalone: &[(&str, BlockMeta)] = &[
        // Deepslate, Tuff, Cave Stones & Ores
        ("minecraft:deepslate", pillar_meta("Deepslate", "minecraft:deepslate", MT_DEEPSLATE, MT_DEEPSLATE_TOP, [82, 82, 90])),
        ("minecraft:infested_deepslate", pillar_meta("Infested Deepslate", "minecraft:infested_deepslate", MT_DEEPSLATE, MT_DEEPSLATE_TOP, [82, 82, 90])),
        ("minecraft:cracked_deepslate_bricks", cube_meta("Cracked Deepslate Bricks", "minecraft:cracked_deepslate_bricks", MT_CRACKED_DEEPSLATE_BRICKS, [68, 68, 76])),
        ("minecraft:cracked_deepslate_tiles", cube_meta("Cracked Deepslate Tiles", "minecraft:cracked_deepslate_tiles", MT_CRACKED_DEEPSLATE_TILES, [56, 56, 64])),
        ("minecraft:chiseled_deepslate", cube_meta("Chiseled Deepslate", "minecraft:chiseled_deepslate", MT_CHISELED_DEEPSLATE, [64, 64, 72])),
        ("minecraft:reinforced_deepslate", pillar_meta("Reinforced Deepslate", "minecraft:reinforced_deepslate", MT_REINFORCED_DEEPSLATE_SIDE, MT_REINFORCED_DEEPSLATE_TOP, [82, 86, 84])),
        ("minecraft:chiseled_tuff", cube_meta("Chiseled Tuff", "minecraft:chiseled_tuff", MT_CHISELED_TUFF, [106, 112, 104])),
        ("minecraft:chiseled_tuff_bricks", cube_meta("Chiseled Tuff Bricks", "minecraft:chiseled_tuff_bricks", MT_CHISELED_TUFF_BRICKS, [102, 108, 100])),
        ("minecraft:calcite", cube_meta("Calcite", "minecraft:calcite", MT_CALCITE, [228, 229, 224])),
        ("minecraft:dripstone_block", cube_meta("Dripstone Block", "minecraft:dripstone_block", MT_DRIPSTONE, [138, 112, 94])),
        ("minecraft:pointed_dripstone", shaped_meta("Pointed Dripstone", "minecraft:pointed_dripstone", BlockShape::CrossPlant, [MT_POINTED_DRIPSTONE; 6], [136, 108, 92], 0)),
        ("minecraft:copper_ore", cube_meta("Copper Ore", "minecraft:copper_ore", MT_COPPER_ORE, [142, 126, 116])),
        ("minecraft:deepslate_coal_ore", cube_meta("Deepslate Coal Ore", "minecraft:deepslate_coal_ore", MT_DS_COAL_ORE, [72, 72, 78])),
        ("minecraft:deepslate_iron_ore", cube_meta("Deepslate Iron Ore", "minecraft:deepslate_iron_ore", MT_DS_IRON_ORE, [96, 92, 94])),
        ("minecraft:deepslate_copper_ore", cube_meta("Deepslate Copper Ore", "minecraft:deepslate_copper_ore", MT_DS_COPPER_ORE, [98, 88, 86])),
        ("minecraft:deepslate_gold_ore", cube_meta("Deepslate Gold Ore", "minecraft:deepslate_gold_ore", MT_DS_GOLD_ORE, [108, 102, 84])),
        ("minecraft:deepslate_redstone_ore", cube_meta("Deepslate Redstone Ore", "minecraft:deepslate_redstone_ore", MT_DS_REDSTONE_ORE, [104, 72, 78])),
        ("minecraft:deepslate_emerald_ore", cube_meta("Deepslate Emerald Ore", "minecraft:deepslate_emerald_ore", MT_DS_EMERALD_ORE, [74, 104, 88])),
        ("minecraft:deepslate_lapis_ore", cube_meta("Deepslate Lapis Ore", "minecraft:deepslate_lapis_ore", MT_DS_LAPIS_ORE, [74, 82, 112])),
        ("minecraft:deepslate_diamond_ore", cube_meta("Deepslate Diamond Ore", "minecraft:deepslate_diamond_ore", MT_DS_DIAMOND_ORE, [78, 110, 114])),
        ("minecraft:nether_gold_ore", cube_meta("Nether Gold Ore", "minecraft:nether_gold_ore", MT_NETHER_GOLD_ORE, [140, 82, 54])),
        ("minecraft:raw_iron_block", cube_meta("Block of Raw Iron", "minecraft:raw_iron_block", MT_RAW_IRON_BLK, [188, 152, 126])),
        ("minecraft:raw_gold_block", cube_meta("Block of Raw Gold", "minecraft:raw_gold_block", MT_RAW_GOLD_BLK, [232, 184, 54])),
        ("minecraft:raw_copper_block", cube_meta("Block of Raw Copper", "minecraft:raw_copper_block", MT_RAW_COPPER_BLK, [176, 114, 86])),

        // Nether 1.16
        ("minecraft:cracked_polished_blackstone_bricks", cube_meta("Cracked Polished Blackstone Bricks", "minecraft:cracked_polished_blackstone_bricks", MT_CRACKED_BLACKSTONE_BRICKS, [50, 46, 56])),
        ("minecraft:chiseled_polished_blackstone", cube_meta("Chiseled Polished Blackstone", "minecraft:chiseled_polished_blackstone", MT_CHISELED_BLACKSTONE, [56, 52, 62])),
        ("minecraft:gilded_blackstone", cube_meta("Gilded Blackstone", "minecraft:gilded_blackstone", MT_GILDED_BLACKSTONE, [72, 64, 54])),
        ("minecraft:basalt", pillar_meta("Basalt", "minecraft:basalt", MT_BASALT_SIDE, MT_BASALT_TOP, [86, 86, 92])),
        ("minecraft:polished_basalt", pillar_meta("Polished Basalt", "minecraft:polished_basalt", MT_POLISHED_BASALT_SIDE, MT_BASALT_TOP, [104, 104, 112])),
        ("minecraft:smooth_basalt", cube_meta("Smooth Basalt", "minecraft:smooth_basalt", MT_SMOOTH_BASALT, [74, 72, 80])),
        ("minecraft:netherite_block", cube_meta("Block of Netherite", "minecraft:netherite_block", MT_NETHERITE_BLK, [68, 64, 70])),
        ("minecraft:ancient_debris", pillar_meta("Ancient Debris", "minecraft:ancient_debris", MT_ANCIENT_DEBRIS_SIDE, MT_ANCIENT_DEBRIS_TOP, [104, 78, 70])),
        ("minecraft:crying_obsidian", {
            let mut m = cube_meta("Crying Obsidian", "minecraft:crying_obsidian", MT_CRYING_OBSIDIAN, [42, 28, 68]);
            m.light_emission = 10;
            m
        }),
        ("minecraft:respawn_anchor", {
            let mut m = top_bottom_side_meta("Respawn Anchor", "minecraft:respawn_anchor", MT_CRYING_OBSIDIAN, MT_RESPAWN_ANCHOR_TOP, T_OBSIDIAN, [58, 32, 92]);
            m.light_emission = 11;
            m
        }),
        ("minecraft:lodestone", cube_meta("Lodestone", "minecraft:lodestone", MT_LODESTONE, [152, 152, 158])),
        ("minecraft:soul_soil", cube_meta("Soul Soil", "minecraft:soul_soil", MT_SOUL_SOIL, [82, 64, 54])),
        ("minecraft:crimson_nylium", top_bottom_side_meta("Crimson Nylium", "minecraft:crimson_nylium", MT_CRIMSON_NYLIUM_SIDE, MT_CRIMSON_NYLIUM_TOP, T_NETHERRACK, [158, 36, 46])),
        ("minecraft:warped_nylium", top_bottom_side_meta("Warped Nylium", "minecraft:warped_nylium", MT_WARPED_NYLIUM_SIDE, MT_WARPED_NYLIUM_TOP, T_NETHERRACK, [36, 138, 128])),
        ("minecraft:warped_wart_block", cube_meta("Warped Wart Block", "minecraft:warped_wart_block", MT_WARPED_WART, [22, 132, 128])),
        ("minecraft:shroomlight", {
            let mut m = cube_meta("Shroomlight", "minecraft:shroomlight", MT_SHROOMLIGHT, [242, 152, 62]);
            m.light_emission = 15;
            m
        }),
        ("minecraft:quartz_bricks", cube_meta("Quartz Bricks", "minecraft:quartz_bricks", MT_QUARTZ_BRICKS, [236, 230, 222])),
        ("minecraft:chiseled_nether_bricks", cube_meta("Chiseled Nether Bricks", "minecraft:chiseled_nether_bricks", MT_CHISELED_NETHER_BRICKS, [56, 30, 36])),
        ("minecraft:cracked_nether_bricks", cube_meta("Cracked Nether Bricks", "minecraft:cracked_nether_bricks", MT_CRACKED_NETHER_BRICKS, [56, 30, 36])),
        ("minecraft:crimson_fungus", shaped_meta("Crimson Fungus", "minecraft:crimson_fungus", BlockShape::CrossPlant, [MT_CRIMSON_FUNGUS; 6], [164, 38, 46], 0)),
        ("minecraft:warped_fungus", shaped_meta("Warped Fungus", "minecraft:warped_fungus", BlockShape::CrossPlant, [MT_WARPED_FUNGUS; 6], [34, 154, 144], 0)),
        ("minecraft:crimson_roots", shaped_meta("Crimson Roots", "minecraft:crimson_roots", BlockShape::CrossPlant, [MT_CRIMSON_FUNGUS; 6], [148, 32, 42], 0)),
        ("minecraft:warped_roots", shaped_meta("Warped Roots", "minecraft:warped_roots", BlockShape::CrossPlant, [MT_WARPED_FUNGUS; 6], [28, 132, 124], 0)),
        ("minecraft:nether_sprouts", shaped_meta("Nether Sprouts", "minecraft:nether_sprouts", BlockShape::CrossPlant, [MT_WARPED_FUNGUS; 6], [28, 132, 124], 0)),
        ("minecraft:weeping_vines", shaped_meta("Weeping Vines", "minecraft:weeping_vines", BlockShape::CrossPlant, [MT_CRIMSON_FUNGUS; 6], [154, 28, 36], 0)),
        ("minecraft:weeping_vines_plant", shaped_meta("Weeping Vines Plant", "minecraft:weeping_vines_plant", BlockShape::CrossPlant, [MT_CRIMSON_FUNGUS; 6], [154, 28, 36], 0)),
        ("minecraft:twisting_vines", shaped_meta("Twisting Vines", "minecraft:twisting_vines", BlockShape::CrossPlant, [MT_WARPED_FUNGUS; 6], [28, 146, 136], 0)),
        ("minecraft:twisting_vines_plant", shaped_meta("Twisting Vines Plant", "minecraft:twisting_vines_plant", BlockShape::CrossPlant, [MT_WARPED_FUNGUS; 6], [28, 146, 136], 0)),
        ("minecraft:soul_torch", shaped_meta("Soul Torch", "minecraft:soul_torch", BlockShape::Torch, [MT_SOUL_TORCH; 6], [56, 216, 226], 10)),
        ("minecraft:soul_wall_torch", shaped_meta("Soul Wall Torch", "minecraft:soul_wall_torch", BlockShape::Torch, [MT_SOUL_TORCH; 6], [56, 216, 226], 10)),
        ("minecraft:soul_fire", shaped_meta("Soul Fire", "minecraft:soul_fire", BlockShape::CrossPlant, [MT_SOUL_TORCH; 6], [56, 216, 226], 10)),
        ("minecraft:soul_lantern", shaped_meta("Soul Lantern", "minecraft:soul_lantern", BlockShape::Lantern, [MT_SOUL_LANTERN; 6], [56, 208, 216], 10)),
        ("minecraft:soul_campfire", shaped_meta("Soul Campfire", "minecraft:soul_campfire", BlockShape::Campfire, [MT_CAMPFIRE, MT_CAMPFIRE, MT_SOUL_LANTERN, MT_CAMPFIRE, MT_CAMPFIRE, MT_CAMPFIRE], [56, 208, 216], 10)),
        ("minecraft:chain", shaped_meta("Chain", "minecraft:chain", BlockShape::Chain, [MT_CHAIN; 6], [64, 70, 82], 0)),

        // Lush Caves, Mud, Amethyst, Sculk, Pale Garden, Resin
        ("minecraft:mud", cube_meta("Mud", "minecraft:mud", MT_MUD, [66, 60, 64])),
        ("minecraft:packed_mud", cube_meta("Packed Mud", "minecraft:packed_mud", MT_PACKED_MUD, [144, 108, 82])),
        ("minecraft:muddy_mangrove_roots", pillar_meta("Muddy Mangrove Roots", "minecraft:muddy_mangrove_roots", MT_MUDDY_ROOTS, MT_MUD, [74, 64, 60])),
        ("minecraft:mangrove_roots", {
            let mut m = cube_meta("Mangrove Roots", "minecraft:mangrove_roots", MT_MANGROVE_ROOTS, [84, 66, 48]);
            m.opacity = 0;
            m.is_alpha_cutout = true;
            m.is_full_opaque_cube = false;
            m
        }),
        ("minecraft:moss_block", cube_meta("Moss Block", "minecraft:moss_block", MT_MOSS, [96, 128, 48])),
        ("minecraft:moss_carpet", shaped_meta("Moss Carpet", "minecraft:moss_carpet", BlockShape::Carpet, [MT_MOSS; 6], [96, 128, 48], 0)),
        ("minecraft:azalea_leaves", shaped_meta("Azalea Leaves", "minecraft:azalea_leaves", BlockShape::Leaves, [MT_AZALEA_LEAVES; 6], [98, 136, 52], 0)),
        ("minecraft:flowering_azalea_leaves", shaped_meta("Flowering Azalea Leaves", "minecraft:flowering_azalea_leaves", BlockShape::Leaves, [MT_FLOWERING_AZALEA_LEAVES; 6], [134, 126, 118], 0)),
        ("minecraft:azalea", shaped_meta("Azalea", "minecraft:azalea", BlockShape::CrossPlant, [MT_AZALEA_LEAVES; 6], [98, 136, 52], 0)),
        ("minecraft:flowering_azalea", shaped_meta("Flowering Azalea", "minecraft:flowering_azalea", BlockShape::CrossPlant, [MT_FLOWERING_AZALEA_LEAVES; 6], [164, 118, 148], 0)),
        ("minecraft:rooted_dirt", cube_meta("Rooted Dirt", "minecraft:rooted_dirt", MT_ROOTED_DIRT, [138, 98, 70])),
        ("minecraft:hanging_roots", shaped_meta("Hanging Roots", "minecraft:hanging_roots", BlockShape::CrossPlant, [MT_ROOTED_DIRT; 6], [148, 112, 78], 0)),
        ("minecraft:spore_blossom", shaped_meta("Spore Blossom", "minecraft:spore_blossom", BlockShape::CrossPlant, [MT_PINK_PETALS; 6], [218, 124, 178], 0)),
        ("minecraft:big_dripleaf", shaped_meta("Big Dripleaf", "minecraft:big_dripleaf", BlockShape::CrossPlant, [MT_MOSS; 6], [96, 136, 54], 0)),
        ("minecraft:big_dripleaf_stem", shaped_meta("Big Dripleaf Stem", "minecraft:big_dripleaf_stem", BlockShape::CrossPlant, [MT_MOSS; 6], [82, 118, 46], 0)),
        ("minecraft:small_dripleaf", shaped_meta("Small Dripleaf", "minecraft:small_dripleaf", BlockShape::CrossPlant, [MT_MOSS; 6], [96, 136, 54], 0)),
        ("minecraft:glow_lichen", shaped_meta("Glow Lichen", "minecraft:glow_lichen", BlockShape::Carpet, [MT_GLOW_LICHEN; 6], [134, 164, 144], 7)),
        ("minecraft:cave_vines", shaped_meta("Cave Vines", "minecraft:cave_vines", BlockShape::CrossPlant, [MT_MOSS; 6], [108, 138, 56], 10)),
        ("minecraft:cave_vines_plant", shaped_meta("Cave Vines Plant", "minecraft:cave_vines_plant", BlockShape::CrossPlant, [MT_MOSS; 6], [108, 138, 56], 10)),
        ("minecraft:powder_snow", cube_meta("Powder Snow", "minecraft:powder_snow", MT_POWDER_SNOW, [242, 250, 252])),

        ("minecraft:amethyst_block", cube_meta("Block of Amethyst", "minecraft:amethyst_block", MT_AMETHYST_BLK, [148, 102, 204])),
        ("minecraft:budding_amethyst", cube_meta("Budding Amethyst", "minecraft:budding_amethyst", MT_BUDDING_AMETHYST, [156, 108, 212])),
        ("minecraft:amethyst_cluster", shaped_meta("Amethyst Cluster", "minecraft:amethyst_cluster", BlockShape::CrossPlant, [MT_AMETHYST_CLUSTER; 6], [176, 124, 236], 5)),
        ("minecraft:large_amethyst_bud", shaped_meta("Large Amethyst Bud", "minecraft:large_amethyst_bud", BlockShape::CrossPlant, [MT_AMETHYST_CLUSTER; 6], [172, 120, 230], 4)),
        ("minecraft:medium_amethyst_bud", shaped_meta("Medium Amethyst Bud", "minecraft:medium_amethyst_bud", BlockShape::CrossPlant, [MT_AMETHYST_CLUSTER; 6], [166, 114, 224], 2)),
        ("minecraft:small_amethyst_bud", shaped_meta("Small Amethyst Bud", "minecraft:small_amethyst_bud", BlockShape::CrossPlant, [MT_AMETHYST_CLUSTER; 6], [160, 108, 218], 1)),

        ("minecraft:sculk", cube_meta("Sculk", "minecraft:sculk", MT_SCULK, [16, 44, 52])),
        ("minecraft:sculk_vein", shaped_meta("Sculk Vein", "minecraft:sculk_vein", BlockShape::Carpet, [MT_SCULK_VEIN; 6], [22, 92, 102], 0)),
        ("minecraft:sculk_catalyst", {
            let mut m = top_bottom_side_meta("Sculk Catalyst", "minecraft:sculk_catalyst", MT_SCULK_CATALYST_SIDE, MT_SCULK_CATALYST_TOP, MT_SCULK, [28, 72, 78]);
            m.light_emission = 6;
            m
        }),
        ("minecraft:sculk_shrieker", shaped_meta("Sculk Shrieker", "minecraft:sculk_shrieker", BlockShape::Slab, [MT_SCULK_SHRIEKER_SIDE, MT_SCULK_SHRIEKER_SIDE, MT_SCULK_CATALYST_TOP, MT_SCULK, MT_SCULK_SHRIEKER_SIDE, MT_SCULK_SHRIEKER_SIDE], [28, 68, 76], 0)),
        ("minecraft:sculk_sensor", shaped_meta("Sculk Sensor", "minecraft:sculk_sensor", BlockShape::Slab, [MT_SCULK, MT_SCULK, MT_SCULK_SENSOR_TOP, MT_SCULK, MT_SCULK, MT_SCULK], [22, 86, 98], 1)),
        ("minecraft:calibrated_sculk_sensor", shaped_meta("Calibrated Sculk Sensor", "minecraft:calibrated_sculk_sensor", BlockShape::Slab, [MT_SCULK, MT_SCULK, MT_SCULK_SENSOR_TOP, MT_SCULK, MT_SCULK, MT_SCULK], [106, 92, 152], 1)),

        ("minecraft:pale_moss_block", cube_meta("Pale Moss Block", "minecraft:pale_moss_block", MT_PALE_MOSS, [132, 138, 128])),
        ("minecraft:pale_moss_carpet", shaped_meta("Pale Moss Carpet", "minecraft:pale_moss_carpet", BlockShape::Carpet, [MT_PALE_MOSS; 6], [132, 138, 128], 0)),
        ("minecraft:pale_hanging_moss", shaped_meta("Pale Hanging Moss", "minecraft:pale_hanging_moss", BlockShape::CrossPlant, [MT_PALE_MOSS; 6], [132, 138, 128], 0)),
        ("minecraft:creaking_heart", pillar_meta("Creaking Heart", "minecraft:creaking_heart", MT_CREAKING_HEART, MT_PALE_OAK_LOG_TOP, [112, 86, 68])),
        ("minecraft:open_eyeblossom", shaped_meta("Open Eyeblossom", "minecraft:open_eyeblossom", BlockShape::CrossPlant, [MT_TORCHFLOWER; 6], [244, 146, 48], 0)),
        ("minecraft:closed_eyeblossom", shaped_meta("Closed Eyeblossom", "minecraft:closed_eyeblossom", BlockShape::CrossPlant, [MT_PALE_MOSS; 6], [118, 122, 120], 0)),
        ("minecraft:resin_block", cube_meta("Block of Resin", "minecraft:resin_block", MT_RESIN_BLK, [224, 108, 34])),
        ("minecraft:resin_clump", shaped_meta("Resin Clump", "minecraft:resin_clump", BlockShape::Carpet, [MT_RESIN_BLK; 6], [224, 108, 34], 0)),
        ("minecraft:chiseled_resin_bricks", cube_meta("Chiseled Resin Bricks", "minecraft:chiseled_resin_bricks", MT_CHISELED_RESIN, [214, 100, 28])),

        // Aquatic 1.13
        ("minecraft:blue_ice", cube_meta("Blue Ice", "minecraft:blue_ice", MT_BLUE_ICE, [118, 174, 252])),
        ("minecraft:dried_kelp_block", cube_meta("Dried Kelp Block", "minecraft:dried_kelp_block", MT_DRIED_KELP, [54, 68, 44])),
        ("minecraft:sea_pickle", shaped_meta("Sea Pickle", "minecraft:sea_pickle", BlockShape::Candle, [MT_SEA_PICKLE; 6], [92, 116, 56], 6)),
        ("minecraft:turtle_egg", shaped_meta("Turtle Egg", "minecraft:turtle_egg", BlockShape::Candle, [MT_CALCITE; 6], [226, 224, 206], 0)),
        ("minecraft:conduit", shaped_meta("Conduit", "minecraft:conduit", BlockShape::Lantern, [MT_PEARLESCENT_FROGLIGHT; 6], [136, 208, 208], 15)),

        // Village, Bees, Workstations, Froglights, Trials, Spring to Life (1.14–1.21.5)
        ("minecraft:honey_block", {
            let mut m = cube_meta("Honey Block", "minecraft:honey_block", MT_HONEY_BLK, [242, 164, 36]);
            m.opacity = 1;
            m.is_translucent = true;
            m.is_full_opaque_cube = false;
            m
        }),
        ("minecraft:honeycomb_block", cube_meta("Honeycomb Block", "minecraft:honeycomb_block", MT_HONEYCOMB_BLK, [234, 152, 38])),
        ("minecraft:beehive", front_side_top_meta("Beehive", "minecraft:beehive", MT_BEEHIVE_FRONT, MT_BEEHIVE_SIDE, MT_BEEHIVE_SIDE, [184, 148, 92])),
        ("minecraft:bee_nest", front_side_top_meta("Bee Nest", "minecraft:bee_nest", MT_BEE_NEST_FRONT, MT_HONEYCOMB_BLK, MT_HONEYCOMB_BLK, [214, 168, 68])),
        ("minecraft:barrel", pillar_meta("Barrel", "minecraft:barrel", MT_BARREL_SIDE, MT_BARREL_TOP, [148, 108, 66])),
        ("minecraft:blast_furnace", front_side_top_meta("Blast Furnace", "minecraft:blast_furnace", MT_BLAST_FURNACE, MT_DEEPSLATE, MT_POLISHED_DEEPSLATE, [92, 92, 98])),
        ("minecraft:smoker", front_side_top_meta("Smoker", "minecraft:smoker", MT_SMOKER, MT_BARREL_SIDE, MT_POLISHED_DEEPSLATE, [118, 96, 72])),
        ("minecraft:crafter", front_side_top_meta("Crafter", "minecraft:crafter", MT_CRAFTER, MT_POLISHED_TUFF, MT_FLETCHING_TOP, [128, 126, 132])),
        ("minecraft:loom", front_side_top_meta("Loom", "minecraft:loom", MT_LOOM, MT_BEEHIVE_SIDE, MT_LOOM, [164, 126, 84])),
        ("minecraft:cartography_table", top_bottom_side_meta("Cartography Table", "minecraft:cartography_table", MT_BARREL_SIDE, MT_CARTOGRAPHY_TOP, T_PLANKS, [104, 72, 48])),
        ("minecraft:fletching_table", top_bottom_side_meta("Fletching Table", "minecraft:fletching_table", MT_BEEHIVE_SIDE, MT_FLETCHING_TOP, T_PLANKS, [198, 180, 132])),
        ("minecraft:smithing_table", top_bottom_side_meta("Smithing Table", "minecraft:smithing_table", MT_BARREL_SIDE, MT_SMITHING_TOP, MT_POLISHED_BLACKSTONE, [56, 56, 68])),
        ("minecraft:stonecutter", shaped_meta("Stonecutter", "minecraft:stonecutter", BlockShape::Slab, [MT_STONECUTTER; 6], [132, 128, 122], 0)),
        ("minecraft:grindstone", shaped_meta("Grindstone", "minecraft:grindstone", BlockShape::Lantern, [MT_STONECUTTER; 6], [136, 136, 140], 0)),
        ("minecraft:lectern", shaped_meta("Lectern", "minecraft:lectern", BlockShape::EnchantTable, [MT_BEEHIVE_SIDE, MT_BEEHIVE_SIDE, MT_FLETCHING_TOP, T_PLANKS, MT_BEEHIVE_SIDE, MT_BEEHIVE_SIDE], [164, 126, 76], 0)),
        ("minecraft:composter", pillar_meta("Composter", "minecraft:composter", MT_COMPOSTER, MT_BARREL_TOP, [142, 98, 54])),
        ("minecraft:bell", shaped_meta("Bell", "minecraft:bell", BlockShape::Lantern, [MT_BELL; 6], [244, 204, 64], 0)),
        ("minecraft:lantern", shaped_meta("Lantern", "minecraft:lantern", BlockShape::Lantern, [MT_LANTERN; 6], [236, 156, 56], 15)),
        ("minecraft:campfire", shaped_meta("Campfire", "minecraft:campfire", BlockShape::Campfire, [MT_CAMPFIRE, MT_CAMPFIRE, MT_LANTERN, MT_CAMPFIRE, MT_CAMPFIRE, MT_CAMPFIRE], [236, 136, 46], 15)),
        ("minecraft:scaffolding", {
            let mut m = cube_meta("Scaffolding", "minecraft:scaffolding", MT_SCAFFOLDING, [194, 156, 78]);
            m.opacity = 0;
            m.is_alpha_cutout = true;
            m.is_full_opaque_cube = false;
            m
        }),
        ("minecraft:bamboo", shaped_meta("Bamboo", "minecraft:bamboo", BlockShape::Rod, [MT_BAMBOO_BLK; 6], [116, 154, 52], 0)),
        ("minecraft:bamboo_sapling", shaped_meta("Bamboo Shoot", "minecraft:bamboo_sapling", BlockShape::CrossPlant, [MT_BAMBOO_BLK; 6], [116, 154, 52], 0)),
        ("minecraft:sweet_berry_bush", shaped_meta("Sweet Berry Bush", "minecraft:sweet_berry_bush", BlockShape::CrossPlant, [MT_SWEET_BERRY; 6], [44, 102, 54], 0)),
        ("minecraft:jigsaw", cube_meta("Jigsaw Block", "minecraft:jigsaw", MT_CHISELED_DEEPSLATE, [82, 74, 92])),
        ("minecraft:target", cube_meta("Target", "minecraft:target", MT_TARGET, [224, 122, 118])),
        ("minecraft:lightning_rod", shaped_meta("Lightning Rod", "minecraft:lightning_rod", BlockShape::Rod, [MT_LIGHTNING_ROD; 6], [204, 118, 86], 0)),

        ("minecraft:ochre_froglight", {
            let mut m = cube_meta("Ochre Froglight", "minecraft:ochre_froglight", MT_OCHRE_FROGLIGHT, [248, 236, 178]);
            m.light_emission = 15;
            m
        }),
        ("minecraft:verdant_froglight", {
            let mut m = cube_meta("Verdant Froglight", "minecraft:verdant_froglight", MT_VERDANT_FROGLIGHT, [204, 242, 204]);
            m.light_emission = 15;
            m
        }),
        ("minecraft:pearlescent_froglight", {
            let mut m = cube_meta("Pearlescent Froglight", "minecraft:pearlescent_froglight", MT_PEARLESCENT_FROGLIGHT, [242, 218, 242]);
            m.light_emission = 15;
            m
        }),
        ("minecraft:frogspawn", shaped_meta("Frogspawn", "minecraft:frogspawn", BlockShape::Carpet, [MT_MUD; 6], [96, 86, 76], 0)),

        ("minecraft:chiseled_bookshelf", front_side_top_meta("Chiseled Bookshelf", "minecraft:chiseled_bookshelf", MT_CHISELED_BOOKSHELF, MT_BEEHIVE_SIDE, MT_BEEHIVE_SIDE, [176, 140, 88])),
        ("minecraft:decorated_pot", shaped_meta("Decorated Pot", "minecraft:decorated_pot", BlockShape::Cake, [MT_DECORATED_POT; 6], [152, 88, 66], 0)),
        ("minecraft:suspicious_sand", cube_meta("Suspicious Sand", "minecraft:suspicious_sand", MT_SUSPICIOUS_SAND, [222, 208, 162])),
        ("minecraft:suspicious_gravel", cube_meta("Suspicious Gravel", "minecraft:suspicious_gravel", MT_SUSPICIOUS_GRAVEL, [136, 132, 130])),
        ("minecraft:sniffer_egg", shaped_meta("Sniffer Egg", "minecraft:sniffer_egg", BlockShape::Lantern, [MT_MUD_BRICKS; 6], [164, 72, 68], 0)),
        ("minecraft:torchflower", shaped_meta("Torchflower", "minecraft:torchflower", BlockShape::CrossPlant, [MT_TORCHFLOWER; 6], [232, 112, 34], 0)),
        ("minecraft:torchflower_crop", shaped_meta("Torchflower Crop", "minecraft:torchflower_crop", BlockShape::CrossPlant, [MT_TORCHFLOWER; 6], [84, 136, 56], 0)),
        ("minecraft:pitcher_plant", shaped_meta("Pitcher Plant", "minecraft:pitcher_plant", BlockShape::CrossPlant, [MT_TUBE_CORAL; 6], [92, 128, 188], 0)),
        ("minecraft:pitcher_crop", shaped_meta("Pitcher Crop", "minecraft:pitcher_crop", BlockShape::CrossPlant, [MT_MOSS; 6], [84, 136, 56], 0)),
        ("minecraft:pink_petals", shaped_meta("Pink Petals", "minecraft:pink_petals", BlockShape::Carpet, [MT_PINK_PETALS; 6], [242, 152, 196], 0)),

        ("minecraft:trial_spawner", {
            let mut m = cube_meta("Trial Spawner", "minecraft:trial_spawner", MT_TRIAL_SPAWNER, [62, 86, 86]);
            m.light_emission = 8;
            m
        }),
        ("minecraft:vault", {
            let mut m = cube_meta("Vault", "minecraft:vault", MT_VAULT, [56, 78, 84]);
            m.light_emission = 12;
            m
        }),
        ("minecraft:heavy_core", shaped_meta("Heavy Core", "minecraft:heavy_core", BlockShape::Lantern, [MT_HEAVY_CORE; 6], [82, 88, 96], 0)),

        // Spring to Life & Chase the Skies (1.21.5+)
        ("minecraft:leaf_litter", shaped_meta("Leaf Litter", "minecraft:leaf_litter", BlockShape::Carpet, [MT_PACKED_MUD; 6], [148, 102, 58], 0)),
        ("minecraft:wildflowers", shaped_meta("Wildflowers", "minecraft:wildflowers", BlockShape::Carpet, [MT_PINK_PETALS; 6], [234, 212, 92], 0)),
        ("minecraft:bush", shaped_meta("Bush", "minecraft:bush", BlockShape::CrossPlant, [MT_AZALEA_LEAVES; 6], [82, 128, 48], 0)),
        ("minecraft:firefly_bush", shaped_meta("Firefly Bush", "minecraft:firefly_bush", BlockShape::CrossPlant, [MT_SWEET_BERRY; 6], [96, 144, 58], 2)),
        ("minecraft:short_dry_grass", shaped_meta("Short Dry Grass", "minecraft:short_dry_grass", BlockShape::CrossPlant, [MT_PACKED_MUD; 6], [176, 152, 92], 0)),
        ("minecraft:tall_dry_grass", shaped_meta("Tall Dry Grass", "minecraft:tall_dry_grass", BlockShape::CrossPlant, [MT_PACKED_MUD; 6], [176, 152, 92], 0)),
        ("minecraft:cactus_flower", shaped_meta("Cactus Flower", "minecraft:cactus_flower", BlockShape::CrossPlant, [MT_PINK_PETALS; 6], [236, 118, 168], 0)),
        ("minecraft:dried_ghast", shaped_meta("Dried Ghast", "minecraft:dried_ghast", BlockShape::Cake, [MT_DRIED_GHAST; 6], [204, 198, 194], 0)),
        ("minecraft:test_block", cube_meta("Test Block", "minecraft:test_block", MT_LODESTONE, [132, 132, 146])),
        ("minecraft:test_instance_block", cube_meta("Test Instance Block", "minecraft:test_instance_block", MT_CHISELED_DEEPSLATE, [96, 92, 116])),

        // 1.21.9+ Copper Age & 26.x Standalone Blocks
        ("minecraft:iron_chain", shaped_meta("Iron Chain", "minecraft:iron_chain", BlockShape::Chain, [MT_CHAIN; 6], [62, 68, 78], 0)),
        ("minecraft:copper_torch", shaped_meta("Copper Torch", "minecraft:copper_torch", BlockShape::Torch, [MT_COPPER_TORCH; 6], [86, 224, 156], 14)),
        ("minecraft:copper_wall_torch", shaped_meta("Copper Wall Torch", "minecraft:copper_wall_torch", BlockShape::Torch, [MT_COPPER_TORCH; 6], [86, 224, 156], 14)),
        ("minecraft:calcite_pillar", pillar_meta("Calcite Pillar", "minecraft:calcite_pillar", MT_CALCITE_PILLAR, MT_POLISHED_CALCITE, [228, 228, 222])),
        ("minecraft:chiseled_cinnabar", cube_meta("Chiseled Cinnabar", "minecraft:chiseled_cinnabar", MT_CHISELED_CINNABAR, [168, 64, 58])),
        ("minecraft:chiseled_sulfur", cube_meta("Chiseled Sulfur", "minecraft:chiseled_sulfur", MT_CHISELED_SULFUR, [214, 198, 86])),
        ("minecraft:potent_sulfur", {
            let mut m = cube_meta("Potent Sulfur", "minecraft:potent_sulfur", MT_POTENT_SULFUR, [226, 214, 72]);
            m.light_emission = 10;
            m
        }),
        ("minecraft:sulfur_spike", shaped_meta("Sulfur Spike", "minecraft:sulfur_spike", BlockShape::CrossPlant, [MT_SULFUR; 6], [214, 198, 86], 0)),
        ("minecraft:chiseled_packed_ice", cube_meta("Chiseled Packed Ice", "minecraft:chiseled_packed_ice", MT_CHISELED_PACKED_ICE, [148, 184, 236])),
        ("minecraft:brittle_ice", {
            let mut m = cube_meta("Brittle Ice", "minecraft:brittle_ice", MT_BRITTLE_ICE, [162, 202, 248]);
            m.opacity = 1;
            m.is_translucent = true;
            m.is_full_opaque_cube = false;
            m
        }),
        ("minecraft:ice_crystal", shaped_meta("Ice Crystal", "minecraft:ice_crystal", BlockShape::CrossPlant, [MT_BRITTLE_ICE; 6], [172, 214, 252], 4)),
        ("minecraft:icicle", shaped_meta("Icicle", "minecraft:icicle", BlockShape::CrossPlant, [MT_BRITTLE_ICE; 6], [162, 202, 248], 0)),
        ("minecraft:chiseled_soulshale", cube_meta("Chiseled Soulshale", "minecraft:chiseled_soulshale", MT_CHISELED_SOULSHALE, [82, 74, 72])),
        ("minecraft:golden_dandelion", shaped_meta("Golden Dandelion", "minecraft:golden_dandelion", BlockShape::CrossPlant, [MT_TORCHFLOWER; 6], [244, 214, 56], 0)),
        ("minecraft:potted_golden_dandelion", shaped_meta("Potted Golden Dandelion", "minecraft:potted_golden_dandelion", BlockShape::Cake, [MT_TORCHFLOWER; 6], [244, 214, 56], 0)),
        ("minecraft:red_shrub", shaped_meta("Red Shrub", "minecraft:red_shrub", BlockShape::CrossPlant, [MT_RED_POPLAR_LEAVES; 6], [186, 56, 44], 0)),
        ("minecraft:shelf_mushroom", shaped_meta("Shelf Mushroom", "minecraft:shelf_mushroom", BlockShape::Vine, [MT_PACKED_MUD; 6], [174, 134, 96], 0)),
        ("minecraft:straw_bed", shaped_meta("Straw Bed", "minecraft:straw_bed", BlockShape::Bed, [MT_STRAW_BED; 6], [212, 186, 98], 0)),
        ("minecraft:chipped_anvil", shaped_meta("Chipped Anvil", "minecraft:chipped_anvil", BlockShape::Cake, tiles_of_legacy(reg, 145, 0), [72, 72, 76], 0)),
        ("minecraft:damaged_anvil", shaped_meta("Damaged Anvil", "minecraft:damaged_anvil", BlockShape::Cake, tiles_of_legacy(reg, 145, 0), [68, 68, 72], 0)),
        ("minecraft:note_block", cube_meta("Note Block", "minecraft:note_block", tile_of(reg, 25, 0, 0), [104, 68, 52])),
        ("minecraft:powered_rail", shaped_meta("Powered Rail", "minecraft:powered_rail", BlockShape::Rail, tiles_of_legacy(reg, 27, 0), [182, 146, 54], 0)),
        ("minecraft:slime_block", {
            let mut m = cube_meta("Slime Block", "minecraft:slime_block", tile_of(reg, 165, 0, 0), [118, 198, 92]);
            m.opacity = 1;
            m.is_translucent = true;
            m.is_full_opaque_cube = false;
            m
        }),
        ("minecraft:item_frame", shaped_meta("Item Frame", "minecraft:item_frame", BlockShape::WallSign, [oak_planks; 6], [148, 108, 64], 0)),
        ("minecraft:glow_item_frame", shaped_meta("Glow Item Frame", "minecraft:glow_item_frame", BlockShape::WallSign, [MT_GLOW_LICHEN; 6], [116, 188, 162], 0)),
    ];
    for (name, meta) in standalone {
        reg_if_missing(reg, name, meta.clone());
    }
}

/// Smarter family fallback for any future / modded block names not explicitly registered.
pub fn fallback_modern_base(reg: &BlockRegistry, name: &str) -> Option<BlockStateId> {
    let slug = name.strip_prefix("minecraft:").unwrap_or(name);
    if slug.ends_with("_leaves") {
        return reg.find_by_name("minecraft:oak_leaves");
    }
    if slug.ends_with("_log") || slug.ends_with("_wood") || slug.ends_with("_stem") || slug.ends_with("_hyphae") {
        return reg.find_by_name("minecraft:oak_log");
    }
    if slug.ends_with("_planks") {
        return reg.find_by_name("minecraft:oak_planks");
    }
    if slug.ends_with("_slab") {
        return reg.find_by_name("minecraft:stone_slab");
    }
    if slug.ends_with("_stairs") {
        return reg.find_by_name("minecraft:cobblestone_stairs");
    }
    if slug.ends_with("_wall") {
        return reg.find_by_name("minecraft:cobblestone_wall");
    }
    if slug.ends_with("_fence") || slug.ends_with("_fence_gate") {
        return reg.find_by_name("minecraft:oak_fence");
    }
    if slug.ends_with("_door") {
        return reg.find_by_name("minecraft:oak_door");
    }
    if slug.ends_with("_trapdoor") {
        return reg.find_by_name("minecraft:oak_trapdoor");
    }
    if slug.ends_with("_button") {
        return reg.find_by_name("minecraft:oak_button");
    }
    if slug.ends_with("_pressure_plate") {
        return reg.find_by_name("minecraft:oak_pressure_plate");
    }
    if slug.ends_with("_wall_sign") || slug.ends_with("_wall_hanging_sign") {
        return reg.find_by_name("minecraft:oak_wall_sign");
    }
    if slug.ends_with("_sign") {
        return reg.find_by_name("minecraft:oak_sign");
    }
    if slug.ends_with("_carpet") {
        return reg.find_by_name("minecraft:white_carpet");
    }
    if slug.ends_with("_banner") {
        return reg.find_by_name("minecraft:white_banner");
    }
    if slug.ends_with("_candle") {
        return reg.find_by_name("minecraft:candle");
    }
    if slug.ends_with("_lantern") {
        return reg.find_by_name("minecraft:lantern");
    }
    if slug.ends_with("_shulker_box") {
        return reg.find_by_name("minecraft:shulker_box");
    }
    if slug.starts_with("potted_") {
        return reg.find_by_name("minecraft:potted_oak_sapling");
    }
    if slug.ends_with("_roots") || slug.ends_with("_sprouts") || slug.ends_with("_bush") || slug.ends_with("_grass") || slug.ends_with("_sapling") {
        return reg.find_by_name("minecraft:short_grass");
    }
    if slug.ends_with("_ore") {
        return reg.find_by_name("minecraft:iron_ore");
    }
    if slug.contains("copper") {
        if slug.contains("oxidized") {
            return reg.find_by_name("minecraft:oxidized_copper");
        }
        if slug.contains("weathered") {
            return reg.find_by_name("minecraft:weathered_copper");
        }
        if slug.contains("exposed") {
            return reg.find_by_name("minecraft:exposed_copper");
        }
        return reg.find_by_name("minecraft:copper_block");
    }
    if slug.contains("tuff") {
        return reg.find_by_name("minecraft:tuff");
    }
    if slug.contains("deepslate") {
        return reg.find_by_name("minecraft:deepslate");
    }
    if slug.contains("blackstone") {
        return reg.find_by_name("minecraft:blackstone");
    }
    if slug.contains("resin") {
        return reg.find_by_name("minecraft:resin_block");
    }
    if slug.contains("sculk") {
        return reg.find_by_name("minecraft:sculk");
    }
    None
}
