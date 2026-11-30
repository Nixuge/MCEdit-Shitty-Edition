use crate::block::{BlockRegistry, BlockState, BlockStateId};
use crate::chunk::Chunk;
use crate::format::FormatResult;
use crate::math::{BoundingBox, ChunkPos};
use crate::undo::EditTransaction;
use crate::world::{DimensionId, SchematicVolume, World};
use ahash::AHashMap;
use glam::{IVec3, UVec3};
use mcedit_nbt::{NbtCompound, NbtList, NbtTag};

/// Zero-allocation helper extracting a 3-element `"Pos"` list of `Double` or `Float` tags from NBT.
#[inline]
pub fn read_nbt_pos3(nbt: &NbtCompound) -> Option<[f64; 3]> {
    let items = nbt.get_list("Pos")?.items();
    let [a, b, c] = items else {
        return None;
    };
    let to_f64 = |t: &NbtTag| match t {
        NbtTag::Double(v) => Some(*v),
        NbtTag::Float(v) => Some(*v as f64),
        _ => None,
    };
    Some([to_f64(a)?, to_f64(b)?, to_f64(c)?])
}

#[derive(Debug, Clone)]
pub struct CopyOptions {
    pub copy_air: bool,
    pub copy_water: bool,
    pub copy_biomes: bool,
    pub update_spawner_coords: bool,
    pub regenerate_entity_uuids: bool,
}

impl Default for CopyOptions {
    fn default() -> Self {
        Self {
            copy_air: true,
            copy_water: true,
            copy_biomes: false,
            update_spawner_coords: true,
            regenerate_entity_uuids: false,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct CopyFromFormatOptions {
    pub block_offset: [i32; 3],
    pub only_differing: bool,
    pub ignore_properties: bool,
}

impl Default for CopyFromFormatOptions {
    fn default() -> Self {
        Self {
            block_offset: [0, 0, 0],
            only_differing: true,
            ignore_properties: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AnalysisResult {
    pub total_blocks: u64,
    pub block_counts: Vec<(BlockStateId, u64)>,
    pub entity_counts: Vec<(String, u64)>,
    pub block_entity_counts: Vec<(String, u64)>,
}

impl AnalysisResult {
    pub fn to_csv(&self, reg: &BlockRegistry) -> String {
        let mut out = String::from("Category,ID,Name,Count\n");
        for &(id, count) in &self.block_counts {
            let state = reg.get_state(id);
            let meta = reg.get_meta(id);
            out.push_str(&format!(
                "Block,\"{}\",\"{}\",{}\n",
                state,
                meta.display_name.replace('"', "\"\""),
                count
            ));
        }
        for (name, count) in &self.entity_counts {
            out.push_str(&format!("Entity,\"{name}\",\"{name}\",{count}\n"));
        }
        for (name, count) in &self.block_entity_counts {
            out.push_str(&format!("BlockEntity,\"{name}\",\"{name}\",{count}\n"));
        }
        out
    }
}

pub fn fill_blocks(
    world: &mut World,
    dim: DimensionId,
    box_: BoundingBox,
    fill_with: BlockStateId,
    replace_target: Option<BlockStateId>,
    match_base_only: bool,
    tx: &mut EditTransaction,
) -> u64 {
    let min_y = world.min_y();
    let max_y = world.max_y();
    let clamped = BoundingBox {
        min: IVec3::new(box_.min.x, box_.min.y.max(min_y), box_.min.z),
        max: IVec3::new(box_.max.x, box_.max.y.min(max_y), box_.max.z),
    };
    if clamped.is_empty() {
        return 0;
    }

    let chunks: Vec<ChunkPos> = clamped.iter_chunks().collect();
    let mut changed = 0u64;
    let reg_arc = replace_target.map(|_| world.registry.clone());

    for cp in chunks {
        if !world.chunk_exists(dim, cp) {
            continue;
        }
        tx.record_chunk_if_needed(world, cp);
        let origin = cp.world_origin();
        let x0 = (clamped.min.x - origin.x).clamp(0, 15) as usize;
        let x1 = (clamped.max.x - 1 - origin.x).clamp(0, 15) as usize;
        let z0 = (clamped.min.z - origin.z).clamp(0, 15) as usize;
        let z1 = (clamped.max.z - 1 - origin.z).clamp(0, 15) as usize;

        if let Ok(Some(chunk)) = world.get_chunk_mut(dim, cp) {
            if let (Some(target), Some(reg_arc)) = (replace_target, reg_arc.as_ref()) {
                let reg_r = reg_arc.read();
                for y in clamped.min.y..clamped.max.y {
                    for z in z0..=z1 {
                        for x in x0..=x1 {
                            let cur = chunk.get_block(x, y, z);
                            if reg_r.matches(cur, target, match_base_only)
                                && chunk.set_block(x, y, z, fill_with)
                            {
                                changed += 1;
                            }
                        }
                    }
                }
            } else {
                for y in clamped.min.y..clamped.max.y {
                    for z in z0..=z1 {
                        for x in x0..=x1 {
                            if chunk.set_block(x, y, z, fill_with) {
                                changed += 1;
                            }
                        }
                    }
                }
            }
            // Remove overwritten block entities inside selection
            chunk.block_entities.retain(|be| {
                if let (Some(bx), Some(by), Some(bz)) =
                    (be.get_int("x"), be.get_int("y"), be.get_int("z"))
                {
                    let p = IVec3::new(bx, by, bz);
                    if clamped.contains(p) {
                        return replace_target.is_some();
                    }
                }
                true
            });
        }
    }

    tx.expand_dirty_box(clamped);
    changed
}

pub fn extract_volume(
    world: &mut World,
    dim: DimensionId,
    box_: BoundingBox,
) -> SchematicVolume {
    let size = box_.size();
    let mut vol = SchematicVolume::new(UVec3::new(size.x as u32, size.y as u32, size.z as u32));
    if box_.is_empty() {
        return vol;
    }

    let mut biomes = vec![1u8; (size.x as usize) * (size.z as usize)];
    let chunks: Vec<ChunkPos> = box_.iter_chunks().collect();
    let y_start = box_.min.y.max(world.min_y());
    let y_end = box_.max.y.min(world.max_y());

    for cp in chunks {
        let Ok(Some(chunk)) = world.get_chunk(dim, cp) else {
            continue;
        };
        let origin = cp.world_origin();
        let x0 = (box_.min.x - origin.x).clamp(0, 15);
        let x1 = (box_.max.x - 1 - origin.x).clamp(0, 15);
        let z0 = (box_.min.z - origin.z).clamp(0, 15);
        let z1 = (box_.max.z - 1 - origin.z).clamp(0, 15);

        for z in z0..=z1 {
            let rz = (origin.z + z - box_.min.z) as usize;
            for x in x0..=x1 {
                let rx = (origin.x + x - box_.min.x) as usize;
                biomes[rz * (size.x as usize) + rx] =
                    chunk.biomes.get(x as usize, box_.min.y, z as usize);
            }
        }
        // Y-outer, Z-middle, X-inner matches YZX section & volume storage layout
        let sy_start = y_start.div_euclid(16);
        let sy_end = (y_end - 1).div_euclid(16);
        for sy in sy_start..=sy_end {
            let Some(sec) = chunk.sections.get(&sy) else {
                continue;
            };
            if sec.is_all_air() {
                continue;
            }
            let wy0 = (sy * 16).max(y_start);
            let wy1 = (sy * 16 + 16).min(y_end);
            for wy in wy0..wy1 {
                let ly = (wy - sy * 16) as usize;
                let ry = (wy - box_.min.y) as u32;
                for z in z0..=z1 {
                    let rz = (origin.z + z - box_.min.z) as u32;
                    for x in x0..=x1 {
                        let rx = (origin.x + x - box_.min.x) as u32;
                        let b = sec.get_block(x as usize, ly, z as usize);
                        if b != BlockStateId::AIR {
                            vol.set_block(rx, ry, rz, b);
                        }
                    }
                }
            }
        }

        for be in &chunk.block_entities {
            if let (Some(bx), Some(by), Some(bz)) = (be.get_int("x"), be.get_int("y"), be.get_int("z"))
                && box_.contains(IVec3::new(bx, by, bz))
            {
                let mut cloned = be.clone();
                cloned.insert("x", bx - box_.min.x);
                cloned.insert("y", by - box_.min.y);
                cloned.insert("z", bz - box_.min.z);
                vol.block_entities.push(cloned);
            }
        }

        for ent in &chunk.entities {
            if let Some(coords) = read_nbt_pos3(ent) {
                let ipos = IVec3::new(
                    coords[0].floor() as i32,
                    coords[1].floor() as i32,
                    coords[2].floor() as i32,
                );
                if box_.contains(ipos) {
                    let mut cloned = ent.clone();
                    let new_pos = NbtList::from_items(vec![
                        NbtTag::Double(coords[0] - box_.min.x as f64),
                        NbtTag::Double(coords[1] - box_.min.y as f64),
                        NbtTag::Double(coords[2] - box_.min.z as f64),
                    ])
                    .unwrap();
                    cloned.insert("Pos", new_pos);
                    vol.entities.push(cloned);
                }
            }
        }
    }

    vol.biomes = Some(biomes);
    vol
}

pub fn paste_volume(
    world: &mut World,
    dim: DimensionId,
    vol: &SchematicVolume,
    dest_origin: IVec3,
    options: &CopyOptions,
    tx: &mut EditTransaction,
) {
    let dest_box = BoundingBox::from_origin_size(
        dest_origin,
        IVec3::new(vol.size.x as i32, vol.size.y as i32, vol.size.z as i32),
    );
    let min_y = world.min_y();
    let max_y = world.max_y();
    let clamped = BoundingBox {
        min: IVec3::new(dest_box.min.x, dest_box.min.y.max(min_y), dest_box.min.z),
        max: IVec3::new(dest_box.max.x, dest_box.max.y.min(max_y), dest_box.max.z),
    };
    if clamped.is_empty() {
        return;
    }

    let reg_arc = world.registry.clone();
    let chunks: Vec<ChunkPos> = clamped.iter_chunks().collect();

    for cp in chunks {
        if !world.chunk_exists(dim, cp) {
            continue;
        }
        tx.record_chunk_if_needed(world, cp);
        let origin = cp.world_origin();
        let x0 = (clamped.min.x - origin.x).clamp(0, 15);
        let x1 = (clamped.max.x - 1 - origin.x).clamp(0, 15);
        let z0 = (clamped.min.z - origin.z).clamp(0, 15);
        let z1 = (clamped.max.z - 1 - origin.z).clamp(0, 15);

        if let Ok(Some(chunk)) = world.get_chunk_mut(dim, cp) {
            if options.copy_biomes
                && let Some(biomes) = &vol.biomes
            {
                for z in z0..=z1 {
                    let sz = (origin.z + z - dest_origin.z) as usize;
                    for x in x0..=x1 {
                        let sx = (origin.x + x - dest_origin.x) as usize;
                        let b = biomes[sz * (vol.size.x as usize) + sx];
                        chunk.biomes.set(x as usize, clamped.min.y, z as usize, b);
                    }
                }
            }
            let reg = reg_arc.read();
            for wy in clamped.min.y..clamped.max.y {
                let sy = (wy - dest_origin.y) as u32;
                for z in z0..=z1 {
                    let sz = (origin.z + z - dest_origin.z) as u32;
                    for x in x0..=x1 {
                        let sx = (origin.x + x - dest_origin.x) as u32;
                        let id = vol.get_block(sx, sy, sz);
                        if !options.copy_air && id == BlockStateId::AIR {
                            continue;
                        }
                        if !options.copy_water && reg.get_meta(id).is_liquid {
                            continue;
                        }
                        chunk.set_block(x as usize, wy, z as usize, id);
                    }
                }
            }

            // Clear overwritten block entities inside pasted region
            chunk.block_entities.retain(|be| {
                if let (Some(bx), Some(by), Some(bz)) =
                    (be.get_int("x"), be.get_int("y"), be.get_int("z"))
                {
                    !clamped.contains(IVec3::new(bx, by, bz))
                } else {
                    true
                }
            });
        }
    }

    // Paste block entities with coordinate offsetting
    for be in &vol.block_entities {
        if let (Some(rx), Some(ry), Some(rz)) = (be.get_int("x"), be.get_int("y"), be.get_int("z")) {
            let wx = dest_origin.x + rx;
            let wy = dest_origin.y + ry;
            let wz = dest_origin.z + rz;
            if !clamped.contains(IVec3::new(wx, wy, wz)) {
                continue;
            }
            let cp = ChunkPos::new(wx.div_euclid(16), wz.div_euclid(16));
            if let Ok(Some(chunk)) = world.get_chunk_mut(dim, cp) {
                let mut cloned = be.clone();
                cloned.insert("x", wx);
                cloned.insert("y", wy);
                cloned.insert("z", wz);
                if options.update_spawner_coords
                    && let Some(spawn_data) = cloned.get_compound_mut("SpawnData")
                    && let Some(pos_list) = spawn_data.get_list_mut("Pos")
                    && pos_list.len() == 3
                {
                    offset_double_list(pos_list, dest_origin);
                }
                chunk.block_entities.push(cloned);
            }
        }
    }

    // Paste entities
    for ent in &vol.entities {
        if let Some(coords) = read_nbt_pos3(ent) {
            let wx = coords[0] + dest_origin.x as f64;
            let wy = coords[1] + dest_origin.y as f64;
            let wz = coords[2] + dest_origin.z as f64;
            let cp = ChunkPos::new((wx.floor() as i32).div_euclid(16), (wz.floor() as i32).div_euclid(16));
            if let Ok(Some(chunk)) = world.get_chunk_mut(dim, cp) {
                let mut cloned = ent.clone();
                let new_pos = NbtList::from_items(vec![
                    NbtTag::Double(wx),
                    NbtTag::Double(wy),
                    NbtTag::Double(wz),
                ])
                .unwrap();
                cloned.insert("Pos", new_pos);
                if options.regenerate_entity_uuids {
                    cloned.remove("UUIDMost");
                    cloned.remove("UUIDLeast");
                }
                chunk.entities.push(cloned);
            }
        }
    }

    tx.expand_dirty_box(clamped);
}

fn offset_double_list(list: &mut NbtList, delta: IVec3) {
    let items = list.items_mut();
    if items.len() == 3 {
        if let NbtTag::Double(v) = &mut items[0] {
            *v += delta.x as f64;
        }
        if let NbtTag::Double(v) = &mut items[1] {
            *v += delta.y as f64;
        }
        if let NbtTag::Double(v) = &mut items[2] {
            *v += delta.z as f64;
        }
    }
}

pub fn analyze_box(world: &mut World, dim: DimensionId, box_: BoundingBox) -> AnalysisResult {
    let mut blocks_map: AHashMap<BlockStateId, u64> = AHashMap::new();
    let mut entity_map: AHashMap<String, u64> = AHashMap::new();
    let mut be_map: AHashMap<String, u64> = AHashMap::new();
    let mut total_blocks = 0u64;

    let min_y = world.min_y();
    let max_y = world.max_y();
    let clamped = BoundingBox {
        min: IVec3::new(box_.min.x, box_.min.y.max(min_y), box_.min.z),
        max: IVec3::new(box_.max.x, box_.max.y.min(max_y), box_.max.z),
    };

    for cp in clamped.iter_chunks() {
        let Ok(Some(chunk)) = world.get_chunk(dim, cp) else {
            continue;
        };
        let origin = cp.world_origin();
        let x0 = (clamped.min.x - origin.x).clamp(0, 15) as usize;
        let x1 = (clamped.max.x - 1 - origin.x).clamp(0, 15) as usize;
        let z0 = (clamped.min.z - origin.z).clamp(0, 15) as usize;
        let z1 = (clamped.max.z - 1 - origin.z).clamp(0, 15) as usize;

        let cols = ((x1 - x0 + 1) * (z1 - z0 + 1)) as u64;
        let sy_start = clamped.min.y.div_euclid(16);
        let sy_end = (clamped.max.y - 1).div_euclid(16);
        for sy in sy_start..=sy_end {
            let wy0 = (sy * 16).max(clamped.min.y);
            let wy1 = (sy * 16 + 16).min(clamped.max.y);
            let rows = (wy1 - wy0) as u64;
            let sec_blocks = rows * cols;
            total_blocks += sec_blocks;
            let Some(sec) = chunk.sections.get(&sy) else {
                *blocks_map.entry(BlockStateId::AIR).or_insert(0) += sec_blocks;
                continue;
            };
            if sec.is_all_air() {
                *blocks_map.entry(BlockStateId::AIR).or_insert(0) += sec_blocks;
                continue;
            }
            let mut local_counts = vec![0u64; sec.palette.len()];
            let ly0 = (wy0 - sy * 16) as usize;
            let ly1 = (wy1 - sy * 16) as usize;
            for ly in ly0..ly1 {
                let y_off = ly << 8;
                for z in z0..=z1 {
                    let yz_off = y_off | (z << 4);
                    for x in x0..=x1 {
                        let pidx = sec.indices[yz_off | x] as usize;
                        if let Some(c) = local_counts.get_mut(pidx) {
                            *c += 1;
                        }
                    }
                }
            }
            for (pidx, cnt) in local_counts.into_iter().enumerate() {
                if cnt > 0 {
                    let id = sec.palette.get(pidx).copied().unwrap_or(BlockStateId::AIR);
                    *blocks_map.entry(id).or_insert(0) += cnt;
                }
            }
        }

        for be in &chunk.block_entities {
            if let (Some(bx), Some(by), Some(bz)) = (be.get_int("x"), be.get_int("y"), be.get_int("z"))
                && clamped.contains(IVec3::new(bx, by, bz))
            {
                let id = be.get_string("id").unwrap_or("unknown").to_string();
                *be_map.entry(id).or_insert(0) += 1;
            }
        }

        for ent in &chunk.entities {
            if let Some(coords) = read_nbt_pos3(ent) {
                let ipos = IVec3::new(
                    coords[0].floor() as i32,
                    coords[1].floor() as i32,
                    coords[2].floor() as i32,
                );
                if clamped.contains(ipos) {
                    let id = ent.get_string("id").unwrap_or("unknown").to_string();
                    *entity_map.entry(id).or_insert(0) += 1;
                }
            }
        }
    }

    let mut block_counts: Vec<_> = blocks_map.into_iter().collect();
    block_counts.sort_by_key(|b| std::cmp::Reverse(b.1));
    let mut entity_counts: Vec<_> = entity_map.into_iter().collect();
    entity_counts.sort_by_key(|b| std::cmp::Reverse(b.1));
    let mut block_entity_counts: Vec<_> = be_map.into_iter().collect();
    block_entity_counts.sort_by_key(|b| std::cmp::Reverse(b.1));

    AnalysisResult {
        total_blocks,
        block_counts,
        entity_counts,
        block_entity_counts,
    }
}

pub fn delete_entities_in_box(
    world: &mut World,
    dim: DimensionId,
    box_: BoundingBox,
    tx: &mut EditTransaction,
) -> usize {
    let mut removed = 0usize;
    let chunks: Vec<ChunkPos> = box_.iter_chunks().collect();
    for cp in chunks {
        if !world.chunk_exists(dim, cp) {
            continue;
        }
        tx.record_chunk_if_needed(world, cp);
        if let Ok(Some(chunk)) = world.get_chunk_mut(dim, cp) {
            let before = chunk.entities.len();
            chunk.entities.retain(|ent| {
                if let Some(coords) = read_nbt_pos3(ent) {
                    let ipos = IVec3::new(
                        coords[0].floor() as i32,
                        coords[1].floor() as i32,
                        coords[2].floor() as i32,
                    );
                    return !box_.contains(ipos);
                }
                true
            });
            removed += before - chunk.entities.len();
            if before != chunk.entities.len() {
                chunk.dirty = true;
            }
        }
    }
    tx.expand_dirty_box(box_);
    removed
}

pub fn delete_tile_ticks_in_box(
    world: &mut World,
    dim: DimensionId,
    box_: BoundingBox,
    tx: &mut EditTransaction,
) -> usize {
    let mut removed = 0usize;
    let chunks: Vec<ChunkPos> = box_.iter_chunks().collect();
    for cp in chunks {
        if !world.chunk_exists(dim, cp) {
            continue;
        }
        tx.record_chunk_if_needed(world, cp);
        if let Ok(Some(chunk)) = world.get_chunk_mut(dim, cp) {
            let before = chunk.tile_ticks.len();
            chunk.tile_ticks.retain(|tt| {
                if let (Some(x), Some(y), Some(z)) =
                    (tt.get_int("x"), tt.get_int("y"), tt.get_int("z"))
                {
                    !box_.contains(IVec3::new(x, y, z))
                } else {
                    true
                }
            });
            removed += before - chunk.tile_ticks.len();
            if before != chunk.tile_ticks.len() {
                chunk.dirty = true;
            }
        }
    }
    tx.expand_dirty_box(box_);
    removed
}

#[derive(Debug, Clone)]
pub struct FlatlandLayer {
    pub block: BlockState,
    pub height: i32,
}

pub fn default_flatland_layers() -> Vec<FlatlandLayer> {
    vec![
        FlatlandLayer {
            block: BlockState::new("minecraft:bedrock"),
            height: 1,
        },
        FlatlandLayer {
            block: BlockState::new("minecraft:dirt"),
            height: 2,
        },
        FlatlandLayer {
            block: BlockState::new("minecraft:grass").with_prop("snowy", "false"),
            height: 1,
        },
    ]
}

pub fn create_flatland_chunk(
    pos: ChunkPos,
    min_section_y: i32,
    max_section_y: i32,
    layers: &[FlatlandLayer],
    reg: &mut BlockRegistry,
) -> Chunk {
    let mut chunk = Chunk::new(pos, min_section_y, max_section_y);
    let mut y = min_section_y * 16;
    for layer in layers {
        let block_id = reg.intern(layer.block.clone());
        for _ in 0..layer.height.max(0) {
            if y >= (max_section_y + 1) * 16 {
                break;
            }
            for z in 0..16 {
                for x in 0..16 {
                    chunk.set_block(x, y, z, block_id);
                }
            }
            y += 1;
        }
    }
    chunk.recompute_heightmap(reg);
    chunk.terrain_populated = true;
    chunk.dirty = true;
    chunk
}

/// Copies blocks (and block entities) inside `box_` from a read-only comparison `format_b`
/// into `world_a`, recording every modified or newly created chunk in `tx` for full Undo/Redo.
pub fn copy_from_format_in_box(
    world_a: &mut World,
    dim: DimensionId,
    format_b: &dyn crate::format::WorldFormat,
    box_: BoundingBox,
    options: CopyFromFormatOptions,
    tx: &mut EditTransaction,
) -> FormatResult<u64> {
    let min_y = world_a.min_y();
    let max_y = world_a.max_y();
    let clamped = BoundingBox {
        min: IVec3::new(box_.min.x, box_.min.y.max(min_y), box_.min.z),
        max: IVec3::new(box_.max.x, box_.max.y.min(max_y), box_.max.z),
    };
    if clamped.is_empty() {
        return Ok(0);
    }

    let min_sec_y = world_a.format.min_section_y();
    let max_sec_y = world_a.format.max_section_y();
    let chunks: Vec<ChunkPos> = clamped.iter_chunks().collect();
    let mut changed = 0u64;
    let [dx, dy, dz] = options.block_offset;
    let mut b_cache: AHashMap<ChunkPos, Option<Chunk>> = AHashMap::new();

    for cp_a in chunks {
        let origin = cp_a.world_origin();
        let x0 = (clamped.min.x - origin.x).clamp(0, 15) as usize;
        let x1 = (clamped.max.x - 1 - origin.x).clamp(0, 15) as usize;
        let z0 = (clamped.min.z - origin.z).clamp(0, 15) as usize;
        let z1 = (clamped.max.z - 1 - origin.z).clamp(0, 15) as usize;

        let min_bx = (origin.x + x0 as i32 + dx).div_euclid(16);
        let max_bx = (origin.x + x1 as i32 + dx).div_euclid(16);
        let min_bz = (origin.z + z0 as i32 + dz).div_euclid(16);
        let max_bz = (origin.z + z1 as i32 + dz).div_euclid(16);

        let mut any_b_present = false;
        for bz in min_bz..=max_bz {
            for bx in min_bx..=max_bx {
                let cp_b = ChunkPos::new(bx, bz);
                if !b_cache.contains_key(&cp_b) {
                    let loaded = format_b.load_chunk_with_registry(dim, cp_b, &world_a.registry)?;
                    b_cache.insert(cp_b, loaded);
                }
                if b_cache.get(&cp_b).and_then(|o| o.as_ref()).is_some() {
                    any_b_present = true;
                }
            }
        }

        let a_exists = world_a.chunk_exists(dim, cp_a);
        if !a_exists {
            if !any_b_present {
                continue;
            }
            tx.record_chunk_if_needed(world_a, cp_a);
            let mut empty_chunk = Chunk::new(cp_a, min_sec_y, max_sec_y);
            empty_chunk.terrain_populated = true;
            world_a.insert_chunk(dim, empty_chunk);
        } else {
            tx.record_chunk_if_needed(world_a, cp_a);
        }

        // Hoist the <= 2x2 overlapping World B chunk refs outside the inner voxel loop
        let b_grid: [[Option<&Chunk>; 2]; 2] = [
            [
                b_cache.get(&ChunkPos::new(min_bx, min_bz)).and_then(|o| o.as_ref()),
                if max_bx > min_bx {
                    b_cache.get(&ChunkPos::new(max_bx, min_bz)).and_then(|o| o.as_ref())
                } else {
                    None
                },
            ],
            [
                if max_bz > min_bz {
                    b_cache.get(&ChunkPos::new(min_bx, max_bz)).and_then(|o| o.as_ref())
                } else {
                    None
                },
                if max_bx > min_bx && max_bz > min_bz {
                    b_cache.get(&ChunkPos::new(max_bx, max_bz)).and_then(|o| o.as_ref())
                } else {
                    None
                },
            ],
        ];

        let reg_arc = world_a.registry.clone();
        if let Ok(Some(chunk_a)) = world_a.get_chunk_mut(dim, cp_a) {
            let reg_r = reg_arc.read();
            let mut chunk_changed = false;
            for y in clamped.min.y..clamped.max.y {
                let wy_b = y + dy;
                let sy_b = wy_b.div_euclid(16);
                let ly_b = wy_b.rem_euclid(16) as usize;
                let b_secs = [
                    [
                        b_grid[0][0].and_then(|c| c.sections.get(&sy_b)),
                        b_grid[0][1].and_then(|c| c.sections.get(&sy_b)),
                    ],
                    [
                        b_grid[1][0].and_then(|c| c.sections.get(&sy_b)),
                        b_grid[1][1].and_then(|c| c.sections.get(&sy_b)),
                    ],
                ];
                for z in z0..=z1 {
                    let wz_b = origin.z + z as i32 + dz;
                    let gz = (wz_b.div_euclid(16) - min_bz) as usize;
                    let lz_b = wz_b.rem_euclid(16) as usize;
                    for x in x0..=x1 {
                        let wx_b = origin.x + x as i32 + dx;
                        let gx = (wx_b.div_euclid(16) - min_bx) as usize;
                        let lx_b = wx_b.rem_euclid(16) as usize;
                        let b_id = b_secs[gz][gx]
                            .map(|s| s.get_block(lx_b, ly_b, lz_b))
                            .unwrap_or(BlockStateId::AIR);
                        if options.only_differing {
                            let a_id = chunk_a.get_block(x, y, z);
                            if reg_r.matches(a_id, b_id, options.ignore_properties) {
                                continue;
                            }
                        }
                        if chunk_a.set_block(x, y, z, b_id) {
                            changed += 1;
                            chunk_changed = true;
                        }
                    }
                }
            }
            // Replace block entities inside clamped box with those from overlapping World B chunks
            let before_be = chunk_a.block_entities.len();
            chunk_a.block_entities.retain(|be| {
                if let (Some(bx), Some(by), Some(bz)) =
                    (be.get_int("x"), be.get_int("y"), be.get_int("z"))
                {
                    !clamped.contains(IVec3::new(bx, by, bz))
                } else {
                    true
                }
            });
            if chunk_a.block_entities.len() != before_be {
                chunk_changed = true;
            }
            for row in &b_grid {
                for cb in row.iter().flatten() {
                    for be in &cb.block_entities {
                        if let (Some(ex), Some(ey), Some(ez)) =
                            (be.get_int("x"), be.get_int("y"), be.get_int("z"))
                        {
                            let target_pos = IVec3::new(ex - dx, ey - dy, ez - dz);
                            if clamped.contains(target_pos)
                                && ChunkPos::new(
                                    target_pos.x.div_euclid(16),
                                    target_pos.z.div_euclid(16),
                                ) == cp_a
                            {
                                let mut cloned = be.clone();
                                cloned.insert("x", target_pos.x);
                                cloned.insert("y", target_pos.y);
                                cloned.insert("z", target_pos.z);
                                chunk_a.block_entities.push(cloned);
                                chunk_changed = true;
                            }
                        }
                    }
                }
            }
            if chunk_changed {
                chunk_a.recompute_heightmap(&reg_r);
                chunk_a.prune_empty_sections();
                chunk_a.dirty = true;
            }
        }
    }

    if changed > 0 {
        tx.expand_dirty_box(clamped);
    }
    Ok(changed)
}
