use ahash::AHashMap;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

pub const DEFAULT_PRE113_JSON: &str =
    include_str!("../../../assets/definitions/java_pre113_blocks.json");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BlockStateId(pub u32);

impl BlockStateId {
    pub const AIR: BlockStateId = BlockStateId(0);
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BlockState {
    pub name: String,
    pub properties: BTreeMap<String, String>,
}

impl BlockState {
    pub fn new(name: impl Into<String>) -> Self {
        let mut name = name.into();
        if !name.contains(':') {
            name = format!("minecraft:{name}");
        }
        Self {
            name,
            properties: BTreeMap::new(),
        }
    }

    pub fn with_prop(mut self, k: impl Into<String>, v: impl Into<String>) -> Self {
        self.properties.insert(k.into(), v.into());
        self
    }

    pub fn parse(input: &str) -> Self {
        let s = input.trim();
        if let Some((base, rest)) = s.split_once('[') {
            let props_str = rest.trim_end_matches(']');
            let mut properties = BTreeMap::new();
            for pair in props_str.split(',').filter(|p| !p.trim().is_empty()) {
                if let Some((k, v)) = pair.split_once('=') {
                    properties.insert(k.trim().to_string(), v.trim().to_string());
                }
            }
            let mut bs = Self::new(base.trim());
            bs.properties = properties;
            bs
        } else {
            Self::new(s)
        }
    }
}

impl fmt::Display for BlockState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.name)?;
        if !self.properties.is_empty() {
            write!(f, "[")?;
            for (i, (k, v)) in self.properties.iter().enumerate() {
                if i > 0 {
                    write!(f, ",")?;
                }
                write!(f, "{k}={v}")?;
            }
            write!(f, "]")?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BlockShape {
    Air,
    Cube,
    Liquid,
    Leaves,
    Glass,
    Slab,
    Stairs,
    Torch,
    CrossPlant,
    Fence,
    FenceGate,
    Wall,
    Door,
    Trapdoor,
    Rail,
    Redstone,
    Pane,
    Carpet,
    SnowLayer,
    Ladder,
    Vine,
    SignPost,
    WallSign,
    StandingBanner,
    WallBanner,
    Head,
    WallHead,
    Button,
    Lever,
    PressurePlate,
    Bed,
    Cactus,
    Cake,
    EnchantTable,
    EndPortalFrame,
    PistonBody,
    PistonHead,
    Chest,
    Lantern,
    Chain,
    Rod,
    Candle,
    Campfire,
}

impl BlockShape {
    pub fn from_block_type(bt: &str, name: &str) -> Self {
        if name == "minecraft:air" || bt == "AIR" {
            return BlockShape::Air;
        }
        match bt {
            "WATER" => BlockShape::Liquid,
            "LEAVES" => BlockShape::Leaves,
            "GLASS" => BlockShape::Glass,
            "HALFHEIGHT" => BlockShape::Slab,
            "STAIRS" => BlockShape::Stairs,
            "TORCH" => BlockShape::Torch,
            "DECORATION_CROSS" | "CROPS" | "NETHER_WART" | "STEM" => BlockShape::CrossPlant,
            "FENCE" => {
                if name.ends_with("_wall") {
                    BlockShape::Wall
                } else {
                    BlockShape::Fence
                }
            }
            "FENCE_GATE" => BlockShape::FenceGate,
            "WALL" => BlockShape::Wall,
            "END_ROD" => BlockShape::Rod,
            "DOOR" => BlockShape::Door,
            "TRAPDOOR" => BlockShape::Trapdoor,
            "SIMPLE_RAIL" => BlockShape::Rail,
            "SOLID_PANE" => BlockShape::Pane,
            "THINSLICE" => {
                if name.contains("snow") {
                    BlockShape::SnowLayer
                } else {
                    BlockShape::Carpet
                }
            }
            "LADDER" => BlockShape::Ladder,
            "VINE" => BlockShape::Vine,
            "SIGNPOST" => BlockShape::SignPost,
            "WALLSIGN" => BlockShape::WallSign,
            "BUTTON" => BlockShape::Button,
            "LEVER" => BlockShape::Lever,
            "PRESSURE_PLATE" => BlockShape::PressurePlate,
            "BED" => BlockShape::Bed,
            "CAKE" => BlockShape::Cake,
            "ENCHANTMENT_TABLE" => BlockShape::EnchantTable,
            "ENDER_PORTAL_FRAME" => BlockShape::EndPortalFrame,
            "PISTON_BODY" => BlockShape::PistonBody,
            "PISTON_HEAD" => BlockShape::PistonHead,
            "CHEST" => BlockShape::Chest,
            _ => {
                if name == "minecraft:cactus" {
                    BlockShape::Cactus
                } else if name == "minecraft:redstone_wire" {
                    BlockShape::Redstone
                } else if name == "minecraft:lava" || name == "minecraft:flowing_lava" {
                    BlockShape::Liquid
                } else if name == "minecraft:end_rod" {
                    BlockShape::Rod
                } else if name == "minecraft:standing_banner"
                    || (name.ends_with("_banner") && !name.ends_with("_wall_banner"))
                {
                    BlockShape::StandingBanner
                } else if name == "minecraft:wall_banner" || name.ends_with("_wall_banner") {
                    BlockShape::WallBanner
                } else if name.ends_with("_wall_skull") || name.ends_with("_wall_head") {
                    BlockShape::WallHead
                } else if name == "minecraft:skull"
                    || name.ends_with("_skull")
                    || (name.ends_with("_head") && name != "minecraft:piston_head")
                {
                    BlockShape::Head
                } else if name.ends_with("_wall") {
                    BlockShape::Wall
                } else if (name.ends_with("_slab") || name.ends_with("_slab2"))
                    && !name.contains("double")
                {
                    BlockShape::Slab
                } else {
                    BlockShape::Cube
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TintKind {
    None,
    Grass,
    FoliageOak,
    FoliageSpruce,
    FoliageBirch,
    Redstone(u8),
}

impl TintKind {
    pub fn rgb_multiplier(self) -> [f32; 3] {
        match self {
            TintKind::None => [1.0, 1.0, 1.0],
            TintKind::Grass => [0.47, 0.75, 0.35],
            TintKind::FoliageOak => [0.39, 0.71, 0.23],
            TintKind::FoliageSpruce => [0.38, 0.60, 0.38],
            TintKind::FoliageBirch => [0.50, 0.66, 0.33],
            TintKind::Redstone(power) => {
                let p = (power as f32) / 15.0;
                [0.3 + 0.7 * p, 0.05 * p, 0.02]
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlockMeta {
    pub display_name: String,
    pub opacity: u8,
    pub light_emission: u8,
    pub is_air: bool,
    pub is_barrier: bool,
    pub is_glass: bool,
    pub is_liquid: bool,
    pub is_translucent: bool,
    pub is_alpha_cutout: bool,
    pub is_full_opaque_cube: bool,
    pub shape: BlockShape,
    pub map_color: [u8; 4],
    pub face_tiles: [[u8; 2]; 6],
    pub tint: TintKind,
    pub legacy_id: Option<(u16, u8)>,
    pub visual_base_id: Option<BlockStateId>,
    pub search_text: String,
}

impl Default for BlockMeta {
    fn default() -> Self {
        Self {
            display_name: "Unknown Block".to_string(),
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
            map_color: [201, 119, 240, 255],
            face_tiles: [[0, 21]; 6],
            tint: TintKind::None,
            legacy_id: None,
            visual_base_id: None,
            search_text: String::new(),
        }
    }
}

#[derive(Debug, Deserialize)]
struct JsonBlockDefFile {
    blocks: Vec<JsonBlockDef>,
}

#[derive(Debug, Deserialize)]
struct JsonBlockDef {
    id: u16,
    data: u8,
    name: String,
    properties: BTreeMap<String, String>,
    display_name: String,
    opacity: u8,
    brightness: u8,
    mapcolor: [u8; 3],
    block_type: String,
    face_tiles: [[u8; 2]; 6],
    #[serde(default)]
    aka: String,
    #[serde(default)]
    search: String,
}

/// Per-block visual metadata extracted dynamically from an official Minecraft `client.jar`
/// (or cached asset archive) at runtime.
#[derive(Debug, Clone)]
pub struct DynamicBlockVisual {
    /// Block name without namespace (e.g. `"iron_chain"`, `"grass_block"`).
    pub name: String,
    /// Optional localized display name from `assets/minecraft/lang/en_us.json`.
    pub display_name: Option<String>,
    /// Assigned 64x64 atlas tile coordinates per `Face::index()` (`[East, West, Up, Down, South, North]`).
    pub face_tiles: [[u8; 2]; 6],
    /// Average RGB color sampled from the resolved texture pixels.
    pub map_color: [u8; 3],
    /// True if the block texture has semi-transparent pixels (`force_translucent` or alpha in `16..240`).
    pub is_translucent: bool,
    /// True if the block texture has transparent alpha-cutout pixels.
    pub is_alpha_cutout: bool,
}

#[derive(Debug, Clone)]
pub struct BlockRegistry {
    states: Vec<BlockState>,
    metas: Vec<BlockMeta>,
    by_state: AHashMap<BlockState, BlockStateId>,
    by_legacy: AHashMap<(u16, u8), BlockStateId>,
    default_by_name: AHashMap<String, BlockStateId>,
    /// Original fallback `face_tiles` saved before any dynamic Mojang JAR overlay is applied,
    /// allowing clean reset back to offline fallback tiles if the asset cache is cleared.
    fallback_face_tiles: Option<Vec<[[u8; 2]; 6]>>,
}

impl Default for BlockRegistry {
    fn default() -> Self {
        Self::with_pre113_defaults()
    }
}

impl BlockRegistry {
    pub fn new_empty() -> Self {
        let mut reg = Self {
            states: Vec::new(),
            metas: Vec::new(),
            by_state: AHashMap::new(),
            by_legacy: AHashMap::new(),
            default_by_name: AHashMap::new(),
            fallback_face_tiles: None,
        };
        let air = BlockState::new("minecraft:air");
        let air_meta = BlockMeta {
            display_name: "Air".to_string(),
            opacity: 0,
            light_emission: 0,
            is_air: true,
            is_barrier: false,
            is_glass: false,
            is_liquid: false,
            is_translucent: true,
            is_alpha_cutout: false,
            is_full_opaque_cube: false,
            shape: BlockShape::Air,
            map_color: [0, 0, 0, 0],
            face_tiles: [[0, 21]; 6],
            tint: TintKind::None,
            legacy_id: Some((0, 0)),
            visual_base_id: Some(BlockStateId::AIR),
            search_text: "air minecraft:air 0:0".to_string(),
        };
        let id = reg.intern_with_meta(air, air_meta);
        debug_assert_eq!(id, BlockStateId::AIR);
        reg
    }

    pub fn with_pre113_defaults() -> Self {
        Self::from_json_str(DEFAULT_PRE113_JSON).expect("embedded java_pre113_blocks.json must parse")
    }

    pub fn from_json_str(json_str: &str) -> Result<Self, serde_json::Error> {
        let parsed: JsonBlockDefFile = serde_json::from_str(json_str)?;
        let mut reg = Self::new_empty();

        for def in parsed.blocks {
            if def.id == 0 && def.data == 0 {
                continue;
            }
            let state = BlockState {
                name: def.name.clone(),
                properties: def.properties,
            };
            let shape = BlockShape::from_block_type(&def.block_type, &def.name);
            let is_air = shape == BlockShape::Air;
            let is_liquid = shape == BlockShape::Liquid;
            let is_translucent = is_liquid
                || def.name == "minecraft:ice"
                || def.name == "minecraft:stained_glass"
                || def.name == "minecraft:stained_glass_pane"
                || def.name == "minecraft:portal"
                || def.name == "minecraft:slime";
            let is_alpha_cutout = !is_air
                && !is_translucent
                && (def.opacity < 15 || !matches!(shape, BlockShape::Cube));
            let is_full_opaque_cube =
                shape == BlockShape::Cube && def.opacity >= 15 && !is_translucent && !is_alpha_cutout;

            let tint = determine_tint(&def.name, def.data, &state);
            let search_text = format!(
                "{} {} {} {} {}:{}",
                def.display_name.to_lowercase(),
                state.to_string().to_lowercase(),
                def.aka.to_lowercase(),
                def.search.to_lowercase(),
                def.id,
                def.data
            );

            let meta = BlockMeta {
                display_name: def.display_name,
                opacity: def.opacity,
                light_emission: def.brightness,
                is_air,
                is_barrier: def.name == "minecraft:barrier",
                is_glass: (def.block_type == "GLASS" && def.name != "minecraft:barrier")
                    || def.name == "minecraft:glass_pane"
                    || def.name == "minecraft:stained_glass_pane",
                is_liquid,
                is_translucent,
                is_alpha_cutout,
                is_full_opaque_cube,
                shape,
                map_color: [def.mapcolor[0], def.mapcolor[1], def.mapcolor[2], 255],
                face_tiles: def.face_tiles,
                tint,
                legacy_id: Some((def.id, def.data)),
                visual_base_id: None,
                search_text,
            };

            let id = reg.intern_with_meta(state, meta);
            reg.by_legacy.entry((def.id, def.data)).or_insert(id);
        }

        crate::modern_blocks::register_modern_blocks(&mut reg);
        Ok(reg)
    }

    pub fn has_name(&self, name: &str) -> bool {
        self.default_by_name.contains_key(name)
    }

    pub fn intern(&mut self, state: BlockState) -> BlockStateId {
        if let Some(&id) = self.by_state.get(&state) {
            return id;
        }
        if state.properties.is_empty()
            && let Some(&id) = self.default_by_name.get(&state.name)
        {
            return id;
        }
        // Inherit visual metadata from the base block name if known (essential for 1.13+
        // property variants like `minecraft:grass_block[snowy=false]` or `minecraft:oak_leaves[distance=3]`)
        if let Some(base_id) = self
            .default_by_name
            .get(&state.name)
            .copied()
            .or_else(|| self.fallback_base_for_name(&state.name))
        {
            let mut meta = self.metas[base_id.0 as usize].clone();
            let display_name = format!("{} ({})", meta.display_name, state);
            meta.search_text = format!(
                "{} {}",
                meta.display_name.to_lowercase(),
                state.to_string().to_lowercase()
            );
            meta.display_name = display_name;
            meta.visual_base_id = Some(meta.visual_base_id.unwrap_or(base_id));
            return self.intern_with_meta(state, meta);
        }
        let display_name = state.to_string();
        let search_text = display_name.to_lowercase();
        let meta = BlockMeta {
            display_name,
            search_text,
            ..Default::default()
        };
        self.intern_with_meta(state, meta)
    }

    pub fn intern_with_meta(&mut self, state: BlockState, meta: BlockMeta) -> BlockStateId {
        if let Some(&existing) = self.by_state.get(&state) {
            return existing;
        }
        let id = BlockStateId(self.states.len() as u32);
        if let Some(leg) = meta.legacy_id {
            self.by_legacy.entry(leg).or_insert(id);
        }
        let is_data_zero = meta.legacy_id.is_some_and(|(_, d)| d == 0);
        if is_data_zero || !self.default_by_name.contains_key(&state.name) {
            self.default_by_name.insert(state.name.clone(), id);
        }
        self.by_state.insert(state.clone(), id);
        self.states.push(state);
        self.metas.push(meta);
        id
    }

    #[inline]
    pub fn get_state(&self, id: BlockStateId) -> &BlockState {
        self.states.get(id.0 as usize).unwrap_or(&self.states[0])
    }

    #[inline]
    pub fn get_meta(&self, id: BlockStateId) -> &BlockMeta {
        self.metas.get(id.0 as usize).unwrap_or(&self.metas[0])
    }

    pub fn find(&self, state: &BlockState) -> Option<BlockStateId> {
        self.by_state.get(state).copied()
    }

    pub fn find_by_name(&self, name: &str) -> Option<BlockStateId> {
        let normalized: std::borrow::Cow<'_, str> = if name.contains(':') {
            std::borrow::Cow::Borrowed(name)
        } else {
            std::borrow::Cow::Owned(format!("minecraft:{name}"))
        };
        self.default_by_name.get(normalized.as_ref()).copied()
    }

    /// Resolves a block name (without properties) using `default_by_name` or pattern-matched
    /// family fallback, with zero allocations when `name` already includes a namespace.
    pub fn resolve_name_readonly(&self, name: &str) -> Option<BlockStateId> {
        let normalized: std::borrow::Cow<'_, str> = if name.contains(':') {
            std::borrow::Cow::Borrowed(name)
        } else {
            std::borrow::Cow::Owned(format!("minecraft:{name}"))
        };
        self.default_by_name
            .get(normalized.as_ref())
            .copied()
            .or_else(|| self.fallback_base_for_name(normalized.as_ref()))
    }

    /// Resolves `state` without mutating the registry: returns the exact `BlockStateId` if
    /// already interned, or falls back to the base block name's default `BlockStateId`
    /// (or pattern-matched family visual base for newer 1.13-26.x blocks).
    #[inline]
    pub fn find_exact(&self, state: &BlockState) -> Option<BlockStateId> {
        if let Some(&id) = self.by_state.get(state) {
            return Some(id);
        }
        if state.properties.is_empty()
            && let Some(&id) = self.default_by_name.get(&state.name)
        {
            return Some(id);
        }
        None
    }

    pub fn resolve_readonly(&self, state: &BlockState) -> Option<BlockStateId> {
        self.by_state
            .get(state)
            .copied()
            .or_else(|| self.default_by_name.get(&state.name).copied())
            .or_else(|| self.fallback_base_for_name(&state.name))
    }

    fn fallback_base_for_name(&self, name: &str) -> Option<BlockStateId> {
        crate::modern_blocks::fallback_modern_base(self, name)
    }

    pub fn find_by_legacy(&self, id: u16, data: u8) -> Option<BlockStateId> {
        self.by_legacy.get(&(id, data)).copied()
    }

    pub fn len(&self) -> usize {
        self.states.len()
    }

    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
    }

    pub fn all_ids(&self) -> impl Iterator<Item = BlockStateId> {
        (0..self.states.len() as u32).map(BlockStateId)
    }

    pub fn search(&self, query: &str) -> Vec<BlockStateId> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return self.all_ids().collect();
        }
        let terms: Vec<&str> = q.split_whitespace().collect();
        self.metas
            .iter()
            .enumerate()
            .filter(|(_, m)| terms.iter().all(|t| m.search_text.contains(t)))
            .map(|(i, _)| BlockStateId(i as u32))
            .collect()
    }

    pub fn matches(&self, candidate: BlockStateId, target: BlockStateId, match_base_only: bool) -> bool {
        if !match_base_only {
            return candidate == target;
        }
        self.get_state(candidate).name == self.get_state(target).name
    }

    /// Applies dynamically extracted Mojang `client.jar` block visuals onto this registry:
    /// 1. Updates `face_tiles` in-place for every existing state (both pre-1.13 legacy and modern
    ///    1.13–26.x states, preserving all `BlockStateId`s so loaded chunks stay valid).
    /// 2. Registers any newly discovered block from the downloaded jar (e.g. future MC 27.x+ blocks)
    ///    with inferred `BlockShape`, opacity, tint, and official display name.
    pub fn apply_dynamic_atlas(&mut self, visuals: &AHashMap<String, DynamicBlockVisual>) {
        if visuals.is_empty() {
            return;
        }
        if self.fallback_face_tiles.is_none() {
            self.fallback_face_tiles = Some(self.metas.iter().map(|m| m.face_tiles).collect());
        }

        // 1. Update every already-registered state's face_tiles (preserving BlockStateId!).
        for idx in 0..self.states.len() {
            if self.metas[idx].is_air {
                continue;
            }
            let legacy_data = self.metas[idx].legacy_id.map(|(_, d)| d);
            let canonical = canonical_modern_block_name(&self.states[idx], legacy_data);
            if let Some(vis) = visuals.get(&canonical) {
                self.metas[idx].face_tiles = vis.face_tiles;
                if self.metas[idx].map_color == [201, 119, 240, 255] {
                    self.metas[idx].map_color =
                        [vis.map_color[0], vis.map_color[1], vis.map_color[2], 255];
                }
            }
        }

        // 2. Register any brand-new block from the downloaded MC jar that isn't known yet.
        let mut new_names: Vec<&String> = visuals
            .keys()
            .filter(|slug| {
                let full = format!("minecraft:{slug}");
                !self.default_by_name.contains_key(&full)
            })
            .collect();
        new_names.sort();
        for slug in new_names {
            let vis = &visuals[slug];
            let full = format!("minecraft:{slug}");
            let meta = infer_dynamic_block_meta(slug, vis);
            self.intern_with_meta(BlockState::new(full), meta);
        }
    }

    /// Restores the original fallback `face_tiles` (used when clearing cached Mojang assets).
    pub fn reset_to_fallback_tiles(&mut self) {
        if let Some(saved) = self.fallback_face_tiles.take() {
            for (i, tiles) in saved.into_iter().enumerate() {
                if let Some(m) = self.metas.get_mut(i) {
                    m.face_tiles = tiles;
                }
            }
        }
    }
}

fn pre113_dye_color_from_data(data: u8) -> &'static str {
    match data & 0x0F {
        0 => "white",
        1 => "orange",
        2 => "magenta",
        3 => "light_blue",
        4 => "yellow",
        5 => "lime",
        6 => "pink",
        7 => "gray",
        8 => "light_gray",
        9 => "cyan",
        10 => "purple",
        11 => "blue",
        12 => "brown",
        13 => "green",
        14 => "red",
        _ => "black",
    }
}

fn normalize_pre113_color(raw: &str) -> &str {
    if raw == "silver" { "light_gray" } else { raw }
}

/// Maps any pre-1.13 legacy or modern `BlockState` to its canonical post-1.13 blockstate slug
/// (without `minecraft:` prefix) so downloaded Mojang jar assets map accurately onto BOTH
/// legacy 1.7–1.12 worlds and modern 1.13–26.x worlds.
pub fn canonical_modern_block_name(state: &BlockState, legacy_data: Option<u8>) -> String {
    let raw = state.name.strip_prefix("minecraft:").unwrap_or(&state.name);
    let prop = |k: &str| state.properties.get(k).map(String::as_str);
    let dye = || {
        prop("color")
            .map(normalize_pre113_color)
            .unwrap_or_else(|| pre113_dye_color_from_data(legacy_data.unwrap_or(0)))
    };

    match raw {
        "stone" => match prop("variant") {
            Some("granite") => "granite".into(),
            Some("smooth_granite") => "polished_granite".into(),
            Some("diorite") => "diorite".into(),
            Some("smooth_diorite") => "polished_diorite".into(),
            Some("andesite") => "andesite".into(),
            Some("smooth_andesite") => "polished_andesite".into(),
            _ => "stone".into(),
        },
        "grass" => "grass_block".into(),
        "dirt" => match prop("variant") {
            Some("coarse_dirt") => "coarse_dirt".into(),
            Some("podzol") => "podzol".into(),
            _ => "dirt".into(),
        },
        "sand" => match prop("variant") {
            Some("red_sand") => "red_sand".into(),
            _ => "sand".into(),
        },
        "planks" => format!("{}_planks", prop("variant").unwrap_or("oak")),
        "log" | "log2" => {
            let v = prop("variant").unwrap_or(if raw == "log2" { "acacia" } else { "oak" });
            if prop("axis") == Some("none") {
                format!("{v}_wood")
            } else {
                format!("{v}_log")
            }
        }
        "leaves" | "leaves2" => {
            let v = prop("variant").unwrap_or(if raw == "leaves2" { "acacia" } else { "oak" });
            format!("{v}_leaves")
        }
        "sapling" => format!("{}_sapling", prop("type").or_else(|| prop("variant")).unwrap_or("oak")),
        "wool" => format!("{}_wool", dye()),
        "stained_glass" => format!("{}_stained_glass", dye()),
        "stained_glass_pane" => format!("{}_stained_glass_pane", dye()),
        "stained_hardened_clay" => format!("{}_terracotta", dye()),
        "hardened_clay" => "terracotta".into(),
        "carpet" => format!("{}_carpet", dye()),
        "concrete" => format!("{}_concrete", dye()),
        "concrete_powder" => format!("{}_concrete_powder", dye()),
        "bed" => "red_bed".into(),
        "sandstone" => match prop("type") {
            Some("chiseled_sandstone") => "chiseled_sandstone".into(),
            Some("smooth_sandstone") => "cut_sandstone".into(),
            _ => "sandstone".into(),
        },
        "red_sandstone" => match prop("type") {
            Some("chiseled_red_sandstone") => "chiseled_red_sandstone".into(),
            Some("smooth_red_sandstone") => "cut_red_sandstone".into(),
            _ => "red_sandstone".into(),
        },
        "tallgrass" => match prop("type") {
            Some("dead_bush") => "dead_bush".into(),
            Some("fern") => "fern".into(),
            _ => "short_grass".into(),
        },
        "deadbush" => "dead_bush".into(),
        "yellow_flower" => "dandelion".into(),
        "red_flower" => match prop("type") {
            Some("blue_orchid") => "blue_orchid".into(),
            Some("allium") => "allium".into(),
            Some("houstonia") => "azure_bluet".into(),
            Some("red_tulip") => "red_tulip".into(),
            Some("orange_tulip") => "orange_tulip".into(),
            Some("white_tulip") => "white_tulip".into(),
            Some("pink_tulip") => "pink_tulip".into(),
            Some("oxeye_daisy") => "oxeye_daisy".into(),
            _ => "poppy".into(),
        },
        "double_plant" => match prop("variant") {
            Some("syringa") => "lilac".into(),
            Some("double_grass") => "tall_grass".into(),
            Some("double_fern") => "large_fern".into(),
            Some("double_rose") => "rose_bush".into(),
            Some("paeonia") => "peony".into(),
            _ => "sunflower".into(),
        },
        "stonebrick" => match prop("variant") {
            Some("mossy_stonebrick") => "mossy_stone_bricks".into(),
            Some("cracked_stonebrick") => "cracked_stone_bricks".into(),
            Some("chiseled_stonebrick") => "chiseled_stone_bricks".into(),
            _ => "stone_bricks".into(),
        },
        "prismarine" => match prop("variant") {
            Some("prismarine_bricks") => "prismarine_bricks".into(),
            Some("dark_prismarine") => "dark_prismarine".into(),
            _ => "prismarine".into(),
        },
        "quartz_block" => match prop("variant") {
            Some("chiseled") => "chiseled_quartz_block".into(),
            Some("lines_y" | "lines_x" | "lines_z") => "quartz_pillar".into(),
            _ => "quartz_block".into(),
        },
        "stone_slab" => match prop("variant") {
            Some("sandstone") => "sandstone_slab".into(),
            Some("wood_old") => "petrified_oak_slab".into(),
            Some("cobblestone") => "cobblestone_slab".into(),
            Some("brick") => "brick_slab".into(),
            Some("stone_brick") => "stone_brick_slab".into(),
            Some("nether_brick") => "nether_brick_slab".into(),
            Some("quartz") => "quartz_slab".into(),
            _ => "smooth_stone_slab".into(),
        },
        "double_stone_slab" => match prop("variant") {
            Some("sandstone") => "sandstone".into(),
            Some("wood_old") => "oak_planks".into(),
            Some("cobblestone") => "cobblestone".into(),
            Some("brick") => "bricks".into(),
            Some("stone_brick") => "stone_bricks".into(),
            Some("nether_brick") => "nether_bricks".into(),
            Some("quartz") => "quartz_block".into(),
            _ => "smooth_stone".into(),
        },
        "stone_slab2" => "red_sandstone_slab".into(),
        "double_stone_slab2" => "red_sandstone".into(),
        "wooden_slab" => format!("{}_slab", prop("variant").unwrap_or("oak")),
        "double_wooden_slab" => format!("{}_planks", prop("variant").unwrap_or("oak")),
        "purpur_double_slab" => "purpur_block".into(),
        "sponge" => if prop("wet") == Some("true") { "wet_sponge".into() } else { "sponge".into() },
        "cobblestone_wall" => if prop("variant") == Some("mossy_cobblestone") {
            "mossy_cobblestone_wall".into()
        } else {
            "cobblestone_wall".into()
        },
        "monster_egg" => match prop("variant") {
            Some("cobblestone") => "infested_cobblestone".into(),
            Some("stone_brick") => "infested_stone_bricks".into(),
            Some("mossy_brick") => "infested_mossy_stone_bricks".into(),
            Some("cracked_brick") => "infested_cracked_stone_bricks".into(),
            Some("chiseled_brick") => "infested_chiseled_stone_bricks".into(),
            _ => "infested_stone".into(),
        },
        "anvil" => match prop("damage") {
            Some("1") => "chipped_anvil".into(),
            Some("2") => "damaged_anvil".into(),
            _ => "anvil".into(),
        },
        "brick_block" => "bricks".into(),
        "end_bricks" => "end_stone_bricks".into(),
        "nether_brick" => "nether_bricks".into(),
        "red_nether_brick" => "red_nether_bricks".into(),
        "quartz_ore" => "nether_quartz_ore".into(),
        "magma" => "magma_block".into(),
        "melon_block" => "melon".into(),
        "mob_spawner" => "spawner".into(),
        "noteblock" => "note_block".into(),
        "golden_rail" => "powered_rail".into(),
        "grass_path" => "dirt_path".into(),
        "reeds" => "sugar_cane".into(),
        "waterlily" => "lily_pad".into(),
        "web" => "cobweb".into(),
        "slime" => "slime_block".into(),
        "snow_layer" => "snow".into(),
        "snow" => "snow_block".into(),
        "flowing_water" => "water".into(),
        "flowing_lava" => "lava".into(),
        "portal" => "nether_portal".into(),
        "fence" => "oak_fence".into(),
        "fence_gate" => "oak_fence_gate".into(),
        "trapdoor" => "oak_trapdoor".into(),
        "wooden_door" => "oak_door".into(),
        "wooden_button" => "oak_button".into(),
        "wooden_pressure_plate" => "oak_pressure_plate".into(),
        "standing_sign" => "oak_sign".into(),
        "wall_sign" => "oak_wall_sign".into(),
        "standing_banner" => "white_banner".into(),
        "wall_banner" => "white_wall_banner".into(),
        "skull" => "player_head".into(),
        "lit_furnace" => "furnace".into(),
        "lit_pumpkin" => "jack_o_lantern".into(),
        "lit_redstone_lamp" => "redstone_lamp".into(),
        "lit_redstone_ore" => "redstone_ore".into(),
        "unlit_redstone_torch" => "redstone_torch".into(),
        "unpowered_repeater" | "powered_repeater" => "repeater".into(),
        "unpowered_comparator" | "powered_comparator" => "comparator".into(),
        "daylight_detector_inverted" => "daylight_detector".into(),
        "piston_extension" => "moving_piston".into(),
        "chain" => "iron_chain".into(),
        other => other.to_string(),
    }
}

fn infer_dynamic_block_meta(slug: &str, vis: &DynamicBlockVisual) -> BlockMeta {
    let shape = if slug == "air" || slug == "cave_air" || slug == "void_air" {
        BlockShape::Air
    } else if slug == "water" || slug == "lava" {
        BlockShape::Liquid
    } else if slug.ends_with("_leaves") {
        BlockShape::Leaves
    } else if slug == "glass" || slug.ends_with("_glass") {
        BlockShape::Glass
    } else if slug.ends_with("_glass_pane") || slug.ends_with("_bars") {
        BlockShape::Pane
    } else if slug.ends_with("_slab") {
        BlockShape::Slab
    } else if slug.ends_with("_stairs") {
        BlockShape::Stairs
    } else if slug.ends_with("_wall") {
        BlockShape::Wall
    } else if slug.ends_with("_fence") {
        BlockShape::Fence
    } else if slug.ends_with("_fence_gate") {
        BlockShape::FenceGate
    } else if slug.ends_with("_door") {
        BlockShape::Door
    } else if slug.ends_with("_trapdoor") {
        BlockShape::Trapdoor
    } else if slug.ends_with("_button") {
        BlockShape::Button
    } else if slug.ends_with("_pressure_plate") {
        BlockShape::PressurePlate
    } else if slug.ends_with("_wall_banner") {
        BlockShape::WallBanner
    } else if slug.ends_with("_banner") {
        BlockShape::StandingBanner
    } else if slug.ends_with("_wall_skull") || slug.ends_with("_wall_head") {
        BlockShape::WallHead
    } else if slug == "skull"
        || slug.ends_with("_skull")
        || (slug.ends_with("_head") && slug != "piston_head")
    {
        BlockShape::Head
    } else if slug.ends_with("_wall_sign") || slug.ends_with("_wall_hanging_sign") {
        BlockShape::WallSign
    } else if slug.ends_with("_sign") {
        BlockShape::SignPost
    } else if slug.ends_with("_carpet") || slug == "moss_carpet" || slug == "pale_moss_carpet" {
        BlockShape::Carpet
    } else if slug.ends_with("_torch") {
        BlockShape::Torch
    } else if slug.ends_with("_lantern") {
        BlockShape::Lantern
    } else if slug.ends_with("_chain") || slug == "chain" {
        BlockShape::Chain
    } else if slug.ends_with("_rod") || slug == "lightning_rod" {
        BlockShape::Rod
    } else if slug.ends_with("_candle") {
        BlockShape::Candle
    } else if slug.ends_with("_campfire") || slug == "campfire" {
        BlockShape::Campfire
    } else if slug.ends_with("_bed") {
        BlockShape::Bed
    } else if slug.ends_with("_chest") {
        BlockShape::Chest
    } else if slug.ends_with("_rail") || slug == "rail" {
        BlockShape::Rail
    } else if slug.ends_with("_sapling")
        || slug.ends_with("_flower")
        || slug.ends_with("_bush")
        || slug.ends_with("_grass")
        || slug.ends_with("_fern")
        || slug.ends_with("_roots")
        || slug.ends_with("_sprouts")
        || slug.ends_with("_fungus")
        || slug.ends_with("_mushroom")
        || slug.ends_with("_coral")
        || slug.ends_with("_coral_fan")
    {
        BlockShape::CrossPlant
    } else if slug.starts_with("potted_") || slug.ends_with("_cake") {
        BlockShape::Cake
    } else {
        BlockShape::Cube
    };

    let is_air = shape == BlockShape::Air;
    let is_liquid = shape == BlockShape::Liquid;
    let is_glass = matches!(shape, BlockShape::Glass)
        || slug.ends_with("_glass_pane")
        || slug == "glass_pane";
    let is_translucent = is_liquid || vis.is_translucent;
    let is_alpha_cutout =
        !is_air && !is_translucent && (shape != BlockShape::Cube || vis.is_alpha_cutout);
    let is_full_opaque_cube =
        shape == BlockShape::Cube && !is_translucent && !is_alpha_cutout;

    let display_name = vis.display_name.clone().unwrap_or_else(|| {
        slug.split('_')
            .map(|w| {
                let mut ch = w.chars();
                match ch.next() {
                    Some(c) => format!("{}{}", c.to_uppercase(), ch.as_str()),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    });
    let search_text = format!("{} minecraft:{slug}", display_name.to_lowercase());

    BlockMeta {
        display_name,
        opacity: if is_full_opaque_cube { 15 } else { 0 },
        light_emission: if slug.contains("lantern") || slug.contains("torch") || slug.contains("glow") {
            14
        } else {
            0
        },
        is_air,
        is_barrier: slug == "barrier",
        is_glass,
        is_liquid,
        is_translucent,
        is_alpha_cutout,
        is_full_opaque_cube,
        shape,
        map_color: [vis.map_color[0], vis.map_color[1], vis.map_color[2], 255],
        face_tiles: vis.face_tiles,
        tint: TintKind::None,
        legacy_id: None,
        visual_base_id: None,
        search_text,
    }
}

fn determine_tint(name: &str, data: u8, state: &BlockState) -> TintKind {
    match name {
        "minecraft:grass" | "minecraft:tallgrass" | "minecraft:double_plant" | "minecraft:vine" => {
            if name == "minecraft:double_plant" {
                let d = data & 0x07;
                if d == 2 || d == 3 {
                    TintKind::Grass
                } else {
                    TintKind::None
                }
            } else if name == "minecraft:tallgrass" && data == 0 {
                TintKind::None // dead bush
            } else {
                TintKind::Grass
            }
        }
        "minecraft:leaves" => match data & 0x03 {
            1 => TintKind::FoliageSpruce,
            2 => TintKind::FoliageBirch,
            _ => TintKind::FoliageOak,
        },
        "minecraft:leaves2" => TintKind::FoliageOak,
        "minecraft:redstone_wire" => {
            let p = state
                .properties
                .get("power")
                .and_then(|s| s.parse::<u8>().ok())
                .unwrap_or(data & 0x0f);
            TintKind::Redstone(p)
        }
        _ => TintKind::None,
    }
}
