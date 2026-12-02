pub use crate::anvil::biomes::{biome_id_to_name, biome_name_to_id};
pub use crate::anvil::bitpack::{pack_bit_indices, unpack_bit_indices};
pub use crate::anvil::legacy_map::normalize_post113_block_state;

use crate::anvil::bitpack::{unpack_and_remap_section, unpack_bit_indices_into};
use crate::anvil::common::{
    RegionCacheMap, VERSION_ANVIL, acquire_session_lock, check_session_lock, compounds_to_nbt_list,
    delete_player_from_root, extract_compounds, get_cached_region, list_chunks_in_dir,
    list_regions_in_dir, load_players_from_root, now_millis, read_cached_chunk_nbt,
    repair_region_dirs, resolve_world_dir, save_level_metadata, save_player_to_dir,
};
use ahash::AHashMap;
use glam::IVec3;
use mcedit_core::profiler::{self, Counter, Stage};
use mcedit_core::section::{LIGHT_BYTES, SECTION_VOLUME};
use mcedit_core::{
    BiomeStorage, BlockRegistry, BlockState, BlockStateId, Chunk, ChunkPos, ChunkSection,
    DimensionId, FormatError, FormatResult, LodChunkVoxels, PlayerData, RepairReport, WorldFormat,
    WorldMetadata, vote_lod_subcube,
};
use mcedit_nbt::{
    Compression, Endianness, NbtCompound, NbtList, NbtTag, read_nbt, read_nbt_filtered, write_nbt,
};
use parking_lot::{Mutex, RwLock};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Java 1.13 snapshots start at DataVersion 1451 (1.13 release is 1519).
pub const MIN_POST113_DATA_VERSION: i32 = 1451;
/// Java 1.15 (19w36a) switched `Level.Biomes` from 256 2D ints to 1024 3D (`4x4x64`) ints.
pub const BIOMES_3D_1024_DATA_VERSION: i32 = 2203;
/// Java 1.16 (20w17a) switched section `BlockStates` `LongArray` from unpadded to padded.
pub const PADDED_BITPACK_DATA_VERSION: i32 = 2529;
/// Java 1.17 moved chunk entities into separate `entities/r.<rx>.<rz>.mca` region files.
pub const SEPARATE_ENTITIES_DATA_VERSION: i32 = 2724;
/// Java 1.18 removed the `Level` wrapper compound and expanded Overworld height to `Y = -64..320`.
pub const CAVES_AND_CLIFFS_DATA_VERSION: i32 = 2844;
/// Minecraft 26.3+ (`DataVersion >= 5000`) encodes `sections[].block_states.palette` using
/// `Codec.either(String, Compound)`.
pub const PALETTE_26_3_DATA_VERSION: i32 = 5000;
/// Default DataVersion when creating a new modern post-1.13 Anvil world (Java 1.20.4).
pub const DEFAULT_MODERN_DATA_VERSION: i32 = 3700;

const POST113_PLAYER_DIRS: &[&str] = &["players/data", "playerdata", "players"];

pub struct AnvilPost113Format {
    root: PathBuf,
    data_version: i32,
    min_sec_y: i32,
    max_sec_y: i32,
    region_cache: RwLock<RegionCacheMap>,
    entity_region_cache: RwLock<RegionCacheMap>,
    session_timestamp: Mutex<i64>,
}

impl AnvilPost113Format {
    pub(crate) fn from_root_and_version(root: PathBuf, data_version: i32) -> Self {
        let (min_sec_y, max_sec_y) = if data_version >= CAVES_AND_CLIFFS_DATA_VERSION {
            (-4, 19) // Y = -64..320 (384 blocks tall)
        } else {
            (0, 15) // Y = 0..256 (256 blocks tall)
        };
        Self {
            root,
            data_version,
            min_sec_y,
            max_sec_y,
            region_cache: RwLock::new(AHashMap::new()),
            entity_region_cache: RwLock::new(AHashMap::new()),
            session_timestamp: Mutex::new(0),
        }
    }

    pub fn open(path: impl AsRef<Path>, _reg: &BlockRegistry) -> FormatResult<Self> {
        let root = resolve_world_dir(path.as_ref())?;
        let level_dat = root.join("level.dat");
        if !level_dat.exists() || root.join("chunks.dat").exists() || root.join("db").is_dir() {
            return Err(FormatError::UnsupportedFormat(root.display().to_string()));
        }

        let (_, root_nbt) = mcedit_nbt::read_nbt_file(&level_dat, Endianness::Big)?;
        let data = root_nbt
            .get_compound("Data")
            .ok_or_else(|| FormatError::Corrupt("level.dat missing Data compound".to_string()))?;

        let version = data.get_int("version").unwrap_or(VERSION_ANVIL);
        if version != VERSION_ANVIL {
            return Err(FormatError::UnsupportedVersion(format!(
                "expected Anvil version {VERSION_ANVIL}, found {version}"
            )));
        }

        let data_version = data
            .get_compound("Version")
            .and_then(|v| v.get_int("Id"))
            .or_else(|| data.get_int("DataVersion"))
            .unwrap_or(0);

        if data_version <= MIN_POST113_DATA_VERSION {
            return Err(FormatError::UnsupportedVersion(format!(
                "DataVersion {data_version} is pre-1.13; use AnvilPre113Format"
            )));
        }

        Ok(Self::from_root_and_version(root, data_version))
    }

    pub fn create_new(
        path: impl AsRef<Path>,
        level_name: &str,
        seed: i64,
        game_type: i32,
        spawn_pos: IVec3,
        data_version: i32,
        reg: &BlockRegistry,
    ) -> FormatResult<Self> {
        let dv = data_version.max(MIN_POST113_DATA_VERSION + 1);
        let root = path.as_ref().to_path_buf();
        fs::create_dir_all(root.join("region"))?;
        if dv >= SEPARATE_ENTITIES_DATA_VERSION {
            fs::create_dir_all(root.join("entities"))?;
        }

        let mut data = NbtCompound::new();
        data.insert("LevelName", level_name.to_string());
        data.insert("RandomSeed", seed);
        data.insert("DataVersion", dv);
        data.insert("Time", 0i64);
        data.insert("DayTime", 1000i64);
        data.insert("GameType", game_type);
        data.insert("SpawnX", spawn_pos.x);
        data.insert("SpawnY", spawn_pos.y);
        data.insert("SpawnZ", spawn_pos.z);
        data.insert("version", VERSION_ANVIL);
        data.insert("initialized", 1i8);
        data.insert("LastPlayed", now_millis());

        let mut wgs = NbtCompound::new();
        wgs.insert("seed", seed);
        wgs.insert("generate_features", 1i8);
        data.insert("WorldGenSettings", wgs);

        let mut ver = NbtCompound::new();
        ver.insert("Id", dv);
        ver.insert(
            "Name",
            if dv >= CAVES_AND_CLIFFS_DATA_VERSION {
                "1.20.4".to_string()
            } else {
                "1.16.5".to_string()
            },
        );
        ver.insert("Snapshot", 0i8);
        data.insert("Version", ver);

        let mut root_nbt = NbtCompound::new();
        root_nbt.insert("Data", data);

        mcedit_nbt::write_nbt_file(
            root.join("level.dat"),
            "",
            &root_nbt,
            Endianness::Big,
            Compression::Gzip,
        )?;

        let fmt = Self::open(&root, reg)?;
        fmt.acquire_session_lock()?;
        Ok(fmt)
    }

    fn is_padded_bitpack(&self, chunk_dv: i32) -> bool {
        chunk_dv >= PADDED_BITPACK_DATA_VERSION
    }

    fn is_118_layout(&self, chunk_dv: i32, root: &NbtCompound) -> bool {
        chunk_dv >= CAVES_AND_CLIFFS_DATA_VERSION || !root.contains_key("Level")
    }

    fn uses_separate_entities(&self, chunk_dv: i32) -> bool {
        chunk_dv >= SEPARATE_ENTITIES_DATA_VERSION
    }

    fn dim_root_dir(&self, dim: DimensionId) -> PathBuf {
        let modern_dim = match dim {
            DimensionId::Overworld => self.root.join("dimensions").join("minecraft").join("overworld"),
            DimensionId::Nether => self.root.join("dimensions").join("minecraft").join("the_nether"),
            DimensionId::End => self.root.join("dimensions").join("minecraft").join("the_end"),
            DimensionId::Custom(id) => self
                .root
                .join("dimensions")
                .join("minecraft")
                .join(format!("dim_{id}")),
        };
        if modern_dim.is_dir() || self.root.join("dimensions").join("minecraft").is_dir() {
            return modern_dim;
        }
        match dim {
            DimensionId::Overworld => self.root.clone(),
            DimensionId::Nether => self.root.join("DIM-1"),
            DimensionId::End => self.root.join("DIM1"),
            DimensionId::Custom(id) => self.root.join(format!("DIM{id}")),
        }
    }

    fn region_dir(&self, dim: DimensionId) -> PathBuf {
        self.dim_root_dir(dim).join("region")
    }

    fn entities_dir(&self, dim: DimensionId) -> PathBuf {
        self.dim_root_dir(dim).join("entities")
    }

    fn region_path(&self, dim: DimensionId, rx: i32, rz: i32) -> PathBuf {
        self.region_dir(dim).join(format!("r.{rx}.{rz}.mca"))
    }

    fn entity_region_path(&self, dim: DimensionId, rx: i32, rz: i32) -> PathBuf {
        self.entities_dir(dim).join(format!("r.{rx}.{rz}.mca"))
    }

    fn load_separate_entities(
        &self,
        dim: DimensionId,
        pos: ChunkPos,
    ) -> FormatResult<Vec<NbtCompound>> {
        let (rx, rz) = pos.region_pos();
        let Some(raw) = read_cached_chunk_nbt(
            &self.entity_region_cache,
            dim,
            pos,
            self.entity_region_path(dim, rx, rz),
        )?
        else {
            return Ok(Vec::new());
        };
        let (_, mut root) = read_nbt(&raw, Endianness::Big)?;
        if let Some(NbtTag::List(ents)) = root.remove("Entities") {
            return Ok(extract_compounds(ents));
        }
        Ok(Vec::new())
    }

    fn save_separate_entities(
        &self,
        dim: DimensionId,
        pos: ChunkPos,
        entities: &[NbtCompound],
        save_dv: i32,
    ) -> FormatResult<()> {
        let (rx, rz) = pos.region_pos();
        let create = !entities.is_empty();
        let Some(erf_arc) = get_cached_region(
            &self.entity_region_cache,
            dim,
            rx,
            rz,
            self.entity_region_path(dim, rx, rz),
            create,
        )?
        else {
            return Ok(());
        };
        let mut root = NbtCompound::new();
        root.insert("DataVersion", save_dv);
        root.insert("Position", NbtTag::IntArray(vec![pos.cx(), pos.cz()]));
        root.insert("Entities", compounds_to_nbt_list(entities)?);
        let raw = write_nbt("", &root, Endianness::Big, Compression::None)?;
        let (lx, lz) = pos.region_local();
        erf_arc.write().write_chunk_nbt(lx, lz, &raw)?;
        Ok(())
    }

    fn decode_chunk_nbt<F>(
        &self,
        dim: DimensionId,
        pos: ChunkPos,
        mut root: NbtCompound,
        readonly_fast: bool,
        mut resolve_palette: F,
    ) -> FormatResult<Chunk>
    where
        F: FnMut(&NbtList, &mut Vec<BlockStateId>),
    {
        let chunk_dv = root.get_int("DataVersion").unwrap_or(self.data_version);
        let padded = self.is_padded_bitpack(chunk_dv);
        let is_118 = self.is_118_layout(chunk_dv, &root);

        let mut container = if is_118 {
            root
        } else {
            match root.remove("Level") {
                Some(NbtTag::Compound(l)) => l,
                _ => {
                    return Err(FormatError::Corrupt(
                        "chunk missing Level compound".to_string(),
                    ));
                }
            }
        };

        let y_pos = container.get_int("yPos").unwrap_or(self.min_sec_y);
        let min_sy = self.min_sec_y.min(y_pos);
        let mut chunk = Chunk::new(pos, min_sy, self.max_sec_y);
        chunk.terrain_populated = true;

        // 1. Biomes (skip during readonly background meshing)
        if !readonly_fast {
            decode_legacy_biomes(&mut container, &mut chunk);
        }

        // 2. Entities (inline 1.13–1.16.5 or separate 1.17+ entities/*.mca)
        let inline_ents = container
            .remove("Entities")
            .or_else(|| container.remove("entities"));
        if let Some(NbtTag::List(ents)) = inline_ents {
            chunk.entities = extract_compounds(ents);
        }
        if !readonly_fast && chunk.entities.is_empty() && self.uses_separate_entities(chunk_dv) {
            chunk.entities = self.load_separate_entities(dim, pos)?;
        }

        // 3. Block Entities (`block_entities` in 1.18+, `TileEntities` in 1.13–1.17)
        let bes_tag = container
            .remove("block_entities")
            .or_else(|| container.remove("TileEntities"));
        if let Some(NbtTag::List(bes)) = bes_tag {
            chunk.block_entities = extract_compounds(bes);
        }

        // 4. Tile Ticks (`block_ticks` in 1.18+, `TileTicks` in 1.13–1.17)
        if !readonly_fast {
            let tts_tag = container
                .remove("block_ticks")
                .or_else(|| container.remove("TileTicks"));
            if let Some(NbtTag::List(tts)) = tts_tag {
                chunk.tile_ticks = extract_compounds(tts);
            }
        }

        // 5. Sections (`sections` in 1.18+, `Sections` in 1.13–1.17)
        let secs_tag = container
            .remove("sections")
            .or_else(|| container.remove("Sections"));
        let mut cells_3d_biomes: BTreeMap<i32, [u8; 64]> = if readonly_fast {
            BTreeMap::new()
        } else {
            match &chunk.biomes {
                BiomeStorage::Cells3D(m) => m.clone(),
                _ => BTreeMap::new(),
            }
        };
        let mut has_118_biomes = false;
        let mut pal_ids: Vec<BlockStateId> = Vec::new();

        if let Some(NbtTag::List(sec_list)) = secs_tag {
            for item in sec_list.items() {
                let NbtTag::Compound(sec_nbt) = item else {
                    continue;
                };
                let sy = parse_section_y(sec_nbt);
                if sy < chunk.min_section_y {
                    chunk.min_section_y = sy;
                }
                if sy > chunk.max_section_y {
                    chunk.max_section_y = sy;
                }

                if !readonly_fast
                    && let Some(sec_biomes) = decode_118_section_biomes(sec_nbt)
                {
                    has_118_biomes = true;
                    cells_3d_biomes.insert(sy, sec_biomes);
                }

                let (pal_opt, data_opt) = extract_section_palette_and_data(sec_nbt);
                let mut section = ChunkSection::new_empty();
                let mut has_blocks = false;

                if let Some(pal_list) = pal_opt {
                    pal_ids.clear();
                    resolve_palette(pal_list, &mut pal_ids);

                    if pal_ids.len() == 1 {
                        let single = pal_ids[0];
                        if single != BlockStateId::AIR {
                            has_blocks = true;
                            section.palette = vec![BlockStateId::AIR, single];
                            section.indices.fill(1u16);
                            section.non_air_count = SECTION_VOLUME as u16;
                        }
                    } else if pal_ids.len() > 1
                        && let Some(longs) = data_opt
                    {
                        let mut section_pal = vec![BlockStateId::AIR];
                        let mut pal_remap = vec![0u16; pal_ids.len()];
                        for (pi, &bid) in pal_ids.iter().enumerate() {
                            if bid == BlockStateId::AIR {
                                pal_remap[pi] = 0;
                            } else if let Some(existing) =
                                section_pal.iter().position(|&b| b == bid)
                            {
                                pal_remap[pi] = existing as u16;
                            } else {
                                let new_idx = section_pal.len() as u16;
                                section_pal.push(bid);
                                pal_remap[pi] = new_idx;
                            }
                        }

                        if section_pal.len() > 1 {
                            let non_air = unpack_and_remap_section(
                                longs,
                                &pal_remap,
                                &mut section.indices,
                                pal_ids.len(),
                                padded,
                            );
                            section.palette = section_pal;
                            section.non_air_count = non_air;
                            has_blocks = non_air > 0;
                        }
                    }
                }

                let mut has_light = false;
                if let Some(bl) = sec_nbt.get_byte_array("BlockLight")
                    && bl.len() == LIGHT_BYTES
                {
                    for (i, &v) in bl.iter().enumerate() {
                        section.block_light[i] = v as u8;
                    }
                    has_light = true;
                }
                if let Some(sl) = sec_nbt.get_byte_array("SkyLight")
                    && sl.len() == LIGHT_BYTES
                {
                    for (i, &v) in sl.iter().enumerate() {
                        section.sky_light[i] = v as u8;
                    }
                    has_light = true;
                }

                if has_blocks || has_light {
                    chunk.sections.insert(sy, section);
                }
            }
        }

        if has_118_biomes {
            chunk.biomes = BiomeStorage::Cells3D(cells_3d_biomes);
        }

        if !readonly_fast {
            chunk.extra_nbt = container;
        }
        chunk.dirty = false;
        Ok(chunk)
    }
}

impl WorldFormat for AnvilPost113Format {
    fn format_name(&self) -> &'static str {
        if self.data_version >= CAVES_AND_CLIFFS_DATA_VERSION {
            "Java Anvil (1.18-1.21+)"
        } else {
            "Java Anvil (1.13-1.17.1)"
        }
    }

    fn root_path(&self) -> &Path {
        &self.root
    }

    fn min_section_y(&self) -> i32 {
        self.min_sec_y
    }

    fn max_section_y(&self) -> i32 {
        self.max_sec_y
    }

    fn dimensions(&self) -> Vec<DimensionId> {
        let mut dims = vec![DimensionId::Overworld];
        if self
            .root
            .join("dimensions")
            .join("minecraft")
            .join("the_nether")
            .is_dir()
        {
            dims.push(DimensionId::Nether);
        }
        if self
            .root
            .join("dimensions")
            .join("minecraft")
            .join("the_end")
            .is_dir()
        {
            dims.push(DimensionId::End);
        }
        if let Ok(entries) = fs::read_dir(&self.root) {
            for entry in entries.flatten() {
                if let Some(name) = entry.file_name().to_str()
                    && entry.path().is_dir()
                    && let Some(num_str) = name.strip_prefix("DIM")
                    && let Ok(id) = num_str.parse::<i32>()
                    && id != 0
                {
                    let d = DimensionId::from_id(id);
                    if !dims.contains(&d) {
                        dims.push(d);
                    }
                }
            }
        }
        dims
    }

    fn load_metadata(&self) -> FormatResult<WorldMetadata> {
        let (_, raw_nbt) =
            mcedit_nbt::read_nbt_file(self.root.join("level.dat"), Endianness::Big)?;
        let data = raw_nbt
            .get_compound("Data")
            .ok_or_else(|| FormatError::Corrupt("level.dat missing Data".to_string()))?;

        let data_version = data
            .get_compound("Version")
            .and_then(|v| v.get_int("Id"))
            .or_else(|| data.get_int("DataVersion"))
            .or(Some(self.data_version));

        let mut seed = data
            .get_long("RandomSeed")
            .or_else(|| {
                data.get_compound("WorldGenSettings")
                    .and_then(|w| w.get_long("seed"))
            })
            .unwrap_or(0);
        if seed == 0 {
            let wgs_path = self
                .root
                .join("data")
                .join("minecraft")
                .join("world_gen_settings.dat");
            if let Ok((_, wgs_nbt)) = mcedit_nbt::read_nbt_file(&wgs_path, Endianness::Big)
                && let Some(s) = wgs_nbt
                    .get_compound("data")
                    .and_then(|d| d.get_long("seed"))
            {
                seed = s;
            }
        }

        let spawn_pos = if let Some(spawn_comp) = data.get_compound("spawn")
            && let Some(pos_arr) = spawn_comp.get_int_array("pos")
            && pos_arr.len() >= 3
        {
            IVec3::new(pos_arr[0], pos_arr[1], pos_arr[2])
        } else {
            IVec3::new(
                data.get_int("SpawnX").unwrap_or(0),
                data.get_int("SpawnY").unwrap_or(64),
                data.get_int("SpawnZ").unwrap_or(0),
            )
        };

        let mut meta = WorldMetadata {
            level_name: data.get_string("LevelName").unwrap_or("World").to_string(),
            seed,
            time: data.get_long("Time").unwrap_or(0),
            day_time: data.get_long("DayTime").unwrap_or(0),
            game_type: data.get_int("GameType").unwrap_or(1),
            spawn_pos,
            data_version,
            format_name: self.format_name().to_string(),
            raw_nbt,
        };
        meta.sync_from_nbt();
        Ok(meta)
    }

    fn save_metadata(&self, meta: &WorldMetadata) -> FormatResult<()> {
        save_level_metadata(&self.root, meta)
    }

    fn list_chunks(&self, dim: DimensionId) -> FormatResult<Vec<ChunkPos>> {
        list_chunks_in_dir(&self.region_dir(dim))
    }

    fn list_regions(&self, dim: DimensionId) -> FormatResult<Vec<(i32, i32)>> {
        list_regions_in_dir(&self.region_dir(dim))
    }

    fn load_chunk(
        &self,
        dim: DimensionId,
        pos: ChunkPos,
        registry: &mut BlockRegistry,
    ) -> FormatResult<Option<Chunk>> {
        let (rx, rz) = pos.region_pos();
        let Some(raw) = read_cached_chunk_nbt(
            &self.region_cache,
            dim,
            pos,
            self.region_path(dim, rx, rz),
        )?
        else {
            return Ok(None);
        };
        profiler::add(Counter::UncompressedNbtBytes, raw.len() as u64);
        let (_, root) = {
            let _p = profiler::scope(Stage::NbtParse);
            read_nbt(&raw, Endianness::Big)?
        };
        profiler::add(Counter::ChunksDiskLoaded, 1);
        let _d = profiler::scope(Stage::ChunkDecode);
        let mut chunk = self.decode_chunk_nbt(dim, pos, root, false, |pal_list, out| {
            for entry in pal_list.items() {
                if let Some(st) = parse_palette_entry(entry) {
                    out.push(registry.intern(st));
                } else {
                    out.push(BlockStateId::AIR);
                }
            }
        })?;
        compute_fast_heightmap(&mut chunk, registry);
        Ok(Some(chunk))
    }

    fn load_chunk_readonly(
        &self,
        dim: DimensionId,
        pos: ChunkPos,
        registry: &BlockRegistry,
    ) -> FormatResult<Option<Chunk>> {
        let (rx, rz) = pos.region_pos();
        let Some(raw) = read_cached_chunk_nbt(
            &self.region_cache,
            dim,
            pos,
            self.region_path(dim, rx, rz),
        )?
        else {
            return Ok(None);
        };
        profiler::add(Counter::UncompressedNbtBytes, raw.len() as u64);
        let (_, root) = {
            let _p = profiler::scope(Stage::NbtParse);
            read_nbt_filtered(&raw, Endianness::Big, |k| {
                matches!(
                    k,
                    "DataVersion"
                        | "yPos"
                        | "Level"
                        | "sections"
                        | "Sections"
                        | "block_entities"
                        | "TileEntities"
                        | "Entities"
                        | "entities"
                )
            })?
        };
        profiler::add(Counter::ChunksDiskLoaded, 1);
        let _d = profiler::scope(Stage::ChunkDecode);
        let fallback_stone = registry.find_by_legacy(1, 0).unwrap_or(BlockStateId::AIR);
        let mut chunk = self.decode_chunk_nbt(dim, pos, root, true, |pal_list, out| {
            for entry in pal_list.items() {
                out.push(resolve_palette_entry_readonly(entry, registry, fallback_stone));
            }
        })?;
        compute_fast_heightmap(&mut chunk, registry);
        Ok(Some(chunk))
    }

    fn load_chunk_with_registry(
        &self,
        dim: DimensionId,
        pos: ChunkPos,
        registry: &RwLock<BlockRegistry>,
    ) -> FormatResult<Option<Chunk>> {
        let (rx, rz) = pos.region_pos();
        let Some(raw) = read_cached_chunk_nbt(
            &self.region_cache,
            dim,
            pos,
            self.region_path(dim, rx, rz),
        )?
        else {
            return Ok(None);
        };
        profiler::add(Counter::UncompressedNbtBytes, raw.len() as u64);
        let (_, root) = {
            let _p = profiler::scope(Stage::NbtParse);
            read_nbt_filtered(&raw, Endianness::Big, |k| {
                matches!(
                    k,
                    "DataVersion"
                        | "yPos"
                        | "Level"
                        | "sections"
                        | "Sections"
                        | "block_entities"
                        | "TileEntities"
                )
            })?
        };
        profiler::add(Counter::ChunksDiskLoaded, 1);
        let _d = profiler::scope(Stage::ChunkDecode);
        // Batch registry reads per section (1 read lock instead of 1 per palette entry)
        let mut chunk = self.decode_chunk_nbt(dim, pos, root, true, |pal_list, out| {
            let mut missing: Vec<(usize, BlockState)> = Vec::new();
            {
                let reg_r = registry.read();
                for (i, entry) in pal_list.items().iter().enumerate() {
                    if let Some(simple_name) = simple_palette_entry_name(entry) {
                        if let Some(id) = reg_r.find_by_name(simple_name) {
                            out.push(id);
                        } else {
                            out.push(BlockStateId::AIR);
                            missing.push((i, BlockState::new(simple_name)));
                        }
                    } else if let Some(st) = parse_palette_entry(entry) {
                        if let Some(id) = reg_r.find_exact(&st) {
                            out.push(id);
                        } else {
                            out.push(BlockStateId::AIR);
                            missing.push((i, st));
                        }
                    } else {
                        out.push(BlockStateId::AIR);
                    }
                }
            }
            if !missing.is_empty() {
                let mut reg_w = registry.write();
                for (i, st) in missing {
                    out[i] = reg_w.intern(st);
                }
            }
        })?;
        compute_fast_heightmap(&mut chunk, &registry.read());
        Ok(Some(chunk))
    }

    fn load_chunk_entities(
        &self,
        dim: DimensionId,
        pos: ChunkPos,
    ) -> FormatResult<Vec<NbtCompound>> {
        if self.uses_separate_entities(self.data_version) {
            self.load_separate_entities(dim, pos)
        } else {
            Ok(Vec::new())
        }
    }

    fn load_chunk_lod_voxels(
        &self,
        dim: DimensionId,
        pos: ChunkPos,
        step: u8,
        registry: &BlockRegistry,
    ) -> FormatResult<Option<LodChunkVoxels>> {
        let _prof = profiler::scope(Stage::LodVoxelLoad);
        let (rx, rz) = pos.region_pos();
        let Some(raw) = read_cached_chunk_nbt(
            &self.region_cache,
            dim,
            pos,
            self.region_path(dim, rx, rz),
        )?
        else {
            return Ok(None);
        };
        let (_, mut root) = read_nbt_filtered(&raw, Endianness::Big, |k| {
            matches!(k, "DataVersion" | "Level" | "sections" | "Sections")
        })?;
        let chunk_dv = root.get_int("DataVersion").unwrap_or(self.data_version);
        let padded = self.is_padded_bitpack(chunk_dv);
        let is_118 = self.is_118_layout(chunk_dv, &root);

        let mut container = if is_118 {
            root
        } else {
            let Some(NbtTag::Compound(l)) = root.remove("Level") else {
                return Ok(None);
            };
            l
        };

        let step = if step <= 2 { 2u8 } else { 4u8 };
        let s = step as usize;
        let xz_cells = 16 / s;
        let sub_y_per_sec = 16 / s;
        let min_y = self.min_sec_y * 16;
        let max_y = (self.max_sec_y + 1) * 16;
        let mut out = LodChunkVoxels::new_empty(pos, step, min_y, max_y);
        let fallback_stone = registry.find_by_legacy(1, 0).unwrap_or(BlockStateId::AIR);
        let hide_barriers = mcedit_core::hide_barriers();

        let secs_tag = container
            .remove("sections")
            .or_else(|| container.remove("Sections"));
        let mut unpacked = [0u16; SECTION_VOLUME];
        if let Some(NbtTag::List(sec_list)) = secs_tag {
            for item in sec_list.items() {
                let NbtTag::Compound(sec_nbt) = item else {
                    continue;
                };
                let sy = parse_section_y(sec_nbt);
                if sy < self.min_sec_y || sy > self.max_sec_y {
                    continue;
                }
                let (pal_opt, data_opt) = extract_section_palette_and_data(sec_nbt);
                let Some(pal_list) = pal_opt else {
                    continue;
                };
                if pal_list.is_empty() {
                    continue;
                }

                let mut pal_ids: Vec<BlockStateId> = Vec::with_capacity(pal_list.len());
                let mut any_non_air = false;
                for entry in pal_list.items() {
                    let bid = resolve_palette_entry_readonly(entry, registry, fallback_stone);
                    let vis_id = registry.get_meta(bid).visual_base_id.unwrap_or(bid);
                    let vis_meta = registry.get_meta(vis_id);
                    if vis_id != BlockStateId::AIR
                        && !vis_meta.is_air
                        && (!hide_barriers || !vis_meta.is_barrier)
                    {
                        any_non_air = true;
                        pal_ids.push(vis_id);
                    } else {
                        pal_ids.push(BlockStateId::AIR);
                    }
                }
                if !any_non_air {
                    continue;
                }

                let base_cy = ((sy - self.min_sec_y) as usize) * sub_y_per_sec;
                if pal_ids.len() == 1 {
                    let single = pal_ids[0];
                    for scy in 0..sub_y_per_sec {
                        let cy = base_cy + scy;
                        for cz in 0..xz_cells {
                            for cx in 0..xz_cells {
                                out.set_cell(cx, cy, cz, single);
                            }
                        }
                    }
                    continue;
                }

                let Some(longs) = data_opt else {
                    continue;
                };
                unpack_bit_indices_into(longs, &mut unpacked, pal_ids.len(), 4, padded);

                for scy in 0..sub_y_per_sec {
                    let cy = base_cy + scy;
                    let ly0 = scy * s;
                    for cz in 0..xz_cells {
                        let lz0 = cz * s;
                        for cx in 0..xz_cells {
                            let lx0 = cx * s;
                            let chosen =
                                vote_lod_subcube(s, registry, hide_barriers, |dx, dy, dz| {
                                    let i = ((ly0 + dy) << 8) | ((lz0 + dz) << 4) | (lx0 + dx);
                                    pal_ids
                                        .get(unpacked[i] as usize)
                                        .copied()
                                        .unwrap_or(BlockStateId::AIR)
                                });
                            if chosen != BlockStateId::AIR {
                                out.set_cell(cx, cy, cz, chosen);
                            }
                        }
                    }
                }
            }
        }
        Ok(Some(out))
    }

    fn save_chunk(
        &self,
        dim: DimensionId,
        chunk: &Chunk,
        registry: &BlockRegistry,
    ) -> FormatResult<()> {
        let (rx, rz) = chunk.pos.region_pos();
        let rf_arc = get_cached_region(
            &self.region_cache,
            dim,
            rx,
            rz,
            self.region_path(dim, rx, rz),
            true,
        )?
        .unwrap();

        let save_dv = chunk
            .extra_nbt
            .get_int("DataVersion")
            .unwrap_or(self.data_version)
            .max(self.data_version);
        let padded = self.is_padded_bitpack(save_dv);
        let is_118 = save_dv >= CAVES_AND_CLIFFS_DATA_VERSION;
        let use_26_3_palette = save_dv >= PALETTE_26_3_DATA_VERSION;
        let separate_ents = self.uses_separate_entities(save_dv);

        let mut container = chunk.extra_nbt.clone();
        container.remove("Heightmaps");
        container.insert("xPos", chunk.pos.cx());
        container.insert("zPos", chunk.pos.cz());
        if is_118 {
            container.insert("DataVersion", save_dv);
            container.insert("yPos", chunk.min_section_y);
            container.insert("Status", "minecraft:full".to_string());
            container.insert("isLightOn", 1i8);
        } else {
            container.insert("Status", "full".to_string());
            if !container.contains_key("LastUpdate") {
                container.insert("LastUpdate", 0i64);
            }
        }

        if separate_ents {
            container.remove("Entities");
            container.remove("entities");
            self.save_separate_entities(dim, chunk.pos, &chunk.entities, save_dv)?;
        } else {
            container.insert("Entities", compounds_to_nbt_list(&chunk.entities)?);
        }

        let bes = compounds_to_nbt_list(&chunk.block_entities)?;
        let tts = compounds_to_nbt_list(&chunk.tile_ticks)?;
        if is_118 {
            container.insert("block_entities", bes);
            container.insert("block_ticks", tts);
        } else {
            container.insert("TileEntities", bes);
            container.insert("TileTicks", tts);
        }

        if !is_118 {
            encode_legacy_biomes(chunk, save_dv, &mut container);
        }

        let min_sy = chunk.min_section_y.min(self.min_sec_y);
        let max_sy = chunk.max_section_y.max(self.max_sec_y);
        let mut sec_tags = Vec::new();
        let mut remapped_indices = vec![0u16; SECTION_VOLUME];

        for sy in min_sy..=max_sy {
            let sec_opt = chunk.sections.get(&sy);
            if !is_118 && sec_opt.is_none_or(|s| s.is_trivially_empty()) {
                continue;
            }

            let mut sec_nbt = NbtCompound::new();
            sec_nbt.insert("Y", sy as i8);

            let (pal_nbt_list, packed_longs) = if let Some(sec) = sec_opt
                && !sec.is_all_air()
            {
                encode_section_blocks(sec, registry, use_26_3_palette, padded, &mut remapped_indices)?
            } else {
                let air_state = BlockState::new("minecraft:air");
                let pal_list = encode_palette_list(&[&air_state], use_26_3_palette)?;
                (pal_list, Vec::new())
            };

            if is_118 {
                let mut bs_comp = NbtCompound::new();
                bs_comp.insert("palette", pal_nbt_list);
                if !packed_longs.is_empty() {
                    bs_comp.insert("data", NbtTag::LongArray(packed_longs));
                }
                sec_nbt.insert("block_states", bs_comp);
                sec_nbt.insert("biomes", encode_118_section_biomes(chunk, sy)?);
            } else {
                sec_nbt.insert("Palette", pal_nbt_list);
                if !packed_longs.is_empty() {
                    sec_nbt.insert("BlockStates", NbtTag::LongArray(packed_longs));
                }
            }

            if let Some(sec) = sec_opt {
                sec_nbt.insert(
                    "BlockLight",
                    NbtTag::ByteArray(sec.block_light.iter().map(|&b| b as i8).collect()),
                );
                sec_nbt.insert(
                    "SkyLight",
                    NbtTag::ByteArray(sec.sky_light.iter().map(|&b| b as i8).collect()),
                );
            }
            sec_tags.push(NbtTag::Compound(sec_nbt));
        }

        if is_118 {
            container.insert("sections", NbtList::from_items(sec_tags)?);
        } else {
            container.insert("Sections", NbtList::from_items(sec_tags)?);
        }

        let root = if is_118 {
            container
        } else {
            let mut r = NbtCompound::new();
            r.insert("DataVersion", save_dv);
            r.insert("Level", container);
            r
        };

        let raw_nbt = write_nbt("", &root, Endianness::Big, Compression::None)?;
        let (lx, lz) = chunk.pos.region_local();
        rf_arc.write().write_chunk_nbt(lx, lz, &raw_nbt)?;
        Ok(())
    }

    fn delete_chunk(&self, dim: DimensionId, pos: ChunkPos) -> FormatResult<()> {
        let (rx, rz) = pos.region_pos();
        let (lx, lz) = pos.region_local();
        if let Some(rf_arc) = get_cached_region(
            &self.region_cache,
            dim,
            rx,
            rz,
            self.region_path(dim, rx, rz),
            false,
        )? {
            rf_arc.write().delete_chunk(lx, lz)?;
        }
        if let Some(erf_arc) = get_cached_region(
            &self.entity_region_cache,
            dim,
            rx,
            rz,
            self.entity_region_path(dim, rx, rz),
            false,
        )? {
            erf_arc.write().delete_chunk(lx, lz)?;
        }
        Ok(())
    }

    fn load_players(&self) -> FormatResult<Vec<PlayerData>> {
        load_players_from_root(&self.root, POST113_PLAYER_DIRS)
    }

    fn save_player(&self, player: &PlayerData) -> FormatResult<()> {
        let pdir = if self.root.join("players").join("data").is_dir() {
            self.root.join("players").join("data")
        } else {
            self.root.join("playerdata")
        };
        save_player_to_dir(&pdir, player)
    }

    fn delete_player(&self, id: &str) -> FormatResult<()> {
        delete_player_from_root(&self.root, POST113_PLAYER_DIRS, id)
    }

    fn acquire_session_lock(&self) -> FormatResult<()> {
        acquire_session_lock(&self.root, &self.session_timestamp)
    }

    fn check_session_lock(&self) -> FormatResult<bool> {
        check_session_lock(&self.root, &self.session_timestamp)
    }

    fn repair_regions(&self, dim: DimensionId) -> FormatResult<RepairReport> {
        self.region_cache.write().retain(|(d, _, _), _| *d != dim);
        self.entity_region_cache
            .write()
            .retain(|(d, _, _), _| *d != dim);
        repair_region_dirs(&[self.region_dir(dim), self.entities_dir(dim)])
    }
}

fn decode_legacy_biomes(container: &mut NbtCompound, chunk: &mut Chunk) {
    if let Some(NbtTag::IntArray(biomes_int)) = container.remove("Biomes") {
        if biomes_int.len() >= 1024 {
            let mut map = BTreeMap::new();
            for sy in 0..16i32 {
                let mut cells = [1u8; 64];
                let base = (sy as usize) * 64;
                for (i, cell) in cells.iter_mut().enumerate() {
                    *cell = (biomes_int[base + i] & 0xFF) as u8;
                }
                map.insert(sy, cells);
            }
            chunk.biomes = BiomeStorage::Cells3D(map);
        } else if biomes_int.len() >= 256 {
            let mut cols = [1u8; 256];
            for (i, &b) in biomes_int[..256].iter().enumerate() {
                cols[i] = (b & 0xFF) as u8;
            }
            chunk.biomes = BiomeStorage::Columns2D(Box::new(cols));
        }
    } else if let Some(NbtTag::ByteArray(biomes_byte)) = container.remove("Biomes")
        && biomes_byte.len() >= 256
    {
        let mut cols = [1u8; 256];
        for (i, &b) in biomes_byte[..256].iter().enumerate() {
            cols[i] = b as u8;
        }
        chunk.biomes = BiomeStorage::Columns2D(Box::new(cols));
    }
}

fn decode_118_section_biomes(sec_nbt: &NbtCompound) -> Option<[u8; 64]> {
    let biomes_comp = sec_nbt.get_compound("biomes")?;
    let pal_list = biomes_comp.get_list("palette")?;
    let biome_ids: Vec<u8> = pal_list
        .items()
        .iter()
        .map(|t| match t {
            NbtTag::String(s) => biome_name_to_id(s),
            _ => 1,
        })
        .collect();
    if biome_ids.is_empty() {
        return None;
    }
    let mut sec_biomes = [biome_ids[0]; 64];
    if biome_ids.len() > 1
        && let Some(data) = biomes_comp.get_long_array("data")
    {
        let mut unpacked = [0u16; 64];
        unpack_bit_indices_into(data, &mut unpacked, biome_ids.len(), 1, true);
        for (i, &pidx) in unpacked.iter().enumerate() {
            sec_biomes[i] = biome_ids
                .get(pidx as usize)
                .copied()
                .unwrap_or(biome_ids[0]);
        }
    }
    Some(sec_biomes)
}

fn encode_legacy_biomes(chunk: &Chunk, save_dv: i32, container: &mut NbtCompound) {
    if save_dv >= BIOMES_3D_1024_DATA_VERSION {
        let mut biomes_1024 = vec![1i32; 1024];
        for sy in 0..16i32 {
            let base = (sy as usize) * 64;
            for cy in 0..4usize {
                for cz in 0..4usize {
                    for cx in 0..4usize {
                        let cell_i = (cy << 4) | (cz << 2) | cx;
                        let b = chunk
                            .biomes
                            .get(cx * 4, sy * 16 + (cy as i32) * 4, cz * 4);
                        biomes_1024[base + cell_i] = b as i32;
                    }
                }
            }
        }
        container.insert("Biomes", NbtTag::IntArray(biomes_1024));
    } else {
        let mut biomes_256 = vec![1i32; 256];
        for z in 0..16usize {
            for x in 0..16usize {
                biomes_256[(z << 4) | x] = chunk.biomes.get(x, 0, z) as i32;
            }
        }
        container.insert("Biomes", NbtTag::IntArray(biomes_256));
    }
}

fn encode_118_section_biomes(chunk: &Chunk, sy: i32) -> FormatResult<NbtCompound> {
    let mut biome_pal: Vec<u8> = Vec::new();
    let mut biome_indices = [0u16; 64];
    for cy in 0..4usize {
        for cz in 0..4usize {
            for cx in 0..4usize {
                let cell_i = (cy << 4) | (cz << 2) | cx;
                let bid = chunk
                    .biomes
                    .get(cx * 4, sy * 16 + (cy as i32) * 4, cz * 4);
                let pidx = if let Some(pos) = biome_pal.iter().position(|&b| b == bid) {
                    pos as u16
                } else {
                    let idx = biome_pal.len() as u16;
                    biome_pal.push(bid);
                    idx
                };
                biome_indices[cell_i] = pidx;
            }
        }
    }
    if biome_pal.is_empty() {
        biome_pal.push(1);
    }
    let biome_pal_tags: Vec<NbtTag> = biome_pal
        .iter()
        .map(|&b| NbtTag::String(biome_id_to_name(b).to_string()))
        .collect();
    let mut biomes_comp = NbtCompound::new();
    biomes_comp.insert("palette", NbtList::from_items(biome_pal_tags)?);
    if biome_pal.len() > 1 {
        let b_longs = pack_bit_indices(&biome_indices, biome_pal.len(), 1, true);
        biomes_comp.insert("data", NbtTag::LongArray(b_longs));
    }
    Ok(biomes_comp)
}

/// Compacts, normalizes, and bit-packs a section's blocks without cloning its 4 KB light arrays.
fn encode_section_blocks(
    sec: &ChunkSection,
    registry: &BlockRegistry,
    use_26_3_palette: bool,
    padded: bool,
    remapped_indices: &mut [u16],
) -> FormatResult<(NbtList, Vec<i64>)> {
    let mut used = vec![false; sec.palette.len()];
    for &idx in &sec.indices {
        if let Some(u) = used.get_mut(idx as usize) {
            *u = true;
        }
    }
    let mut norm_palette: Vec<BlockState> = Vec::with_capacity(sec.palette.len());
    let mut remap = vec![0u16; sec.palette.len()];
    for (old_i, (&bid, &is_used)) in sec.palette.iter().zip(used.iter()).enumerate() {
        if !is_used {
            continue;
        }
        let norm = normalize_post113_block_state(registry.get_state(bid));
        if let Some(existing_idx) = norm_palette.iter().position(|s| s == &norm) {
            remap[old_i] = existing_idx as u16;
        } else {
            let new_idx = norm_palette.len() as u16;
            norm_palette.push(norm);
            remap[old_i] = new_idx;
        }
    }
    if norm_palette.is_empty() {
        norm_palette.push(BlockState::new("minecraft:air"));
    }
    for (dst, &src) in remapped_indices.iter_mut().zip(sec.indices.iter()) {
        *dst = remap.get(src as usize).copied().unwrap_or(0);
    }
    let state_refs: Vec<&BlockState> = norm_palette.iter().collect();
    let pal_list = encode_palette_list(&state_refs, use_26_3_palette)?;
    let longs = if norm_palette.len() > 1 {
        pack_bit_indices(remapped_indices, norm_palette.len(), 4, padded)
    } else {
        Vec::new()
    };
    Ok((pal_list, longs))
}

fn compute_fast_heightmap(chunk: &mut Chunk, reg: &BlockRegistry) {
    let min_y = chunk.min_y();
    chunk.heightmap.fill(min_y);
    let mut found = [false; 256];
    let mut remaining = 256usize;
    let mut is_solid: Vec<bool> = Vec::new();
    for (&sy, sec) in chunk.sections.iter().rev() {
        if sec.is_all_air() {
            continue;
        }
        is_solid.clear();
        let mut any_solid = false;
        for &bid in &sec.palette {
            let solid = !reg.get_meta(bid).is_air;
            is_solid.push(solid);
            any_solid |= solid;
        }
        if !any_solid {
            continue;
        }
        let base_y = sy * 16;
        for ly in (0..16).rev() {
            let y_off = ly << 8;
            let wy = base_y + ly as i32 + 1;
            for z in 0..16 {
                let yz_off = y_off | (z << 4);
                let row = z << 4;
                for x in 0..16 {
                    let col = row | x;
                    if !found[col]
                        && is_solid
                            .get(sec.indices[yz_off | x] as usize)
                            .copied()
                            .unwrap_or(false)
                    {
                        chunk.heightmap[col] = wy;
                        found[col] = true;
                        remaining -= 1;
                        if remaining == 0 {
                            return;
                        }
                    }
                }
            }
        }
    }
}

fn parse_section_y(sec_nbt: &NbtCompound) -> i32 {
    sec_nbt
        .get_byte("Y")
        .map(|b| b as i32)
        .or_else(|| sec_nbt.get_int("Y"))
        .unwrap_or(0)
}

fn extract_section_palette_and_data(
    sec_nbt: &NbtCompound,
) -> (Option<&NbtList>, Option<&[i64]>) {
    if let Some(bs) = sec_nbt.get_compound("block_states") {
        (bs.get_list("palette"), bs.get_long_array("data"))
    } else {
        (sec_nbt.get_list("Palette"), sec_nbt.get_long_array("BlockStates"))
    }
}

/// Zero-allocation fast path returning the block name when a palette entry has no properties.
#[inline]
fn simple_palette_entry_name(entry: &NbtTag) -> Option<&str> {
    match entry {
        NbtTag::String(s) => Some(s.as_str()),
        NbtTag::Compound(c) => {
            if let Some(simple) = c.get_string("") {
                return Some(simple);
            }
            let has_props = c
                .get_compound("Properties")
                .or_else(|| c.get_compound("properties"))
                .is_some_and(|p| !p.is_empty());
            if !has_props {
                Some(
                    c.get_string("Name")
                        .or_else(|| c.get_string("id"))
                        .unwrap_or("minecraft:air"),
                )
            } else {
                None
            }
        }
        _ => None,
    }
}

#[inline]
fn resolve_palette_entry_readonly(
    entry: &NbtTag,
    registry: &BlockRegistry,
    fallback_stone: BlockStateId,
) -> BlockStateId {
    if let Some(name) = simple_palette_entry_name(entry) {
        return registry.resolve_name_readonly(name).unwrap_or_else(|| {
            if name.ends_with("air") {
                BlockStateId::AIR
            } else {
                fallback_stone
            }
        });
    }
    let Some(st) = parse_palette_entry(entry) else {
        return BlockStateId::AIR;
    };
    registry.resolve_readonly(&st).unwrap_or_else(|| {
        if st.name.ends_with("air") {
            BlockStateId::AIR
        } else {
            fallback_stone
        }
    })
}

/// Parses a single section `palette` entry across all post-flattening formats:
/// - **1.13–26.2 (`TAG_Compound`)**: `{ "Name": "minecraft:...", "Properties"?: { ... } }`
/// - **26.3+ simple (`TAG_String`)**: `"minecraft:..."`
/// - **26.3+ mixed (`TAG_Compound`)**: `{ "": "minecraft:..." }` or `{ "id": "minecraft:...", "properties": { ... } }`
fn parse_palette_entry(entry: &NbtTag) -> Option<BlockState> {
    match entry {
        NbtTag::String(s) => Some(BlockState::new(s.as_str())),
        NbtTag::Compound(c) => {
            if let Some(simple_name) = c.get_string("") {
                return Some(BlockState::new(simple_name));
            }
            let name = c
                .get_string("Name")
                .or_else(|| c.get_string("id"))
                .unwrap_or("minecraft:air");
            let mut properties = BTreeMap::new();
            if let Some(props) = c
                .get_compound("Properties")
                .or_else(|| c.get_compound("properties"))
            {
                for (k, v) in props.iter() {
                    let val_str = match v {
                        NbtTag::String(s) => s.clone(),
                        NbtTag::Byte(b) => b.to_string(),
                        NbtTag::Short(s) => s.to_string(),
                        NbtTag::Int(i) => i.to_string(),
                        NbtTag::Long(l) => l.to_string(),
                        _ => continue,
                    };
                    properties.insert(k.to_string(), val_str);
                }
            }
            Some(BlockState {
                name: name.to_string(),
                properties,
            })
        }
        _ => None,
    }
}

fn encode_palette_list(
    states: &[&BlockState],
    use_26_3_palette: bool,
) -> FormatResult<NbtList> {
    if use_26_3_palette {
        let any_has_props = states.iter().any(|s| !s.properties.is_empty());
        if !any_has_props {
            let items: Vec<NbtTag> = states
                .iter()
                .map(|s| NbtTag::String(s.name.clone()))
                .collect();
            return Ok(NbtList::from_items(items)?);
        }
        let items: Vec<NbtTag> = states
            .iter()
            .map(|s| {
                let mut c = NbtCompound::new();
                if s.properties.is_empty() {
                    c.insert("", s.name.clone());
                } else {
                    c.insert("id", s.name.clone());
                    let mut props = NbtCompound::new();
                    for (k, v) in &s.properties {
                        props.insert(k.clone(), v.clone());
                    }
                    c.insert("properties", props);
                }
                NbtTag::Compound(c)
            })
            .collect();
        Ok(NbtList::from_items(items)?)
    } else {
        let items: Vec<NbtTag> = states
            .iter()
            .map(|s| {
                let mut c = NbtCompound::new();
                c.insert("Name", s.name.clone());
                if !s.properties.is_empty() {
                    let mut props = NbtCompound::new();
                    for (k, v) in &s.properties {
                        props.insert(k.clone(), v.clone());
                    }
                    c.insert("Properties", props);
                }
                NbtTag::Compound(c)
            })
            .collect();
        Ok(NbtList::from_items(items)?)
    }
}
