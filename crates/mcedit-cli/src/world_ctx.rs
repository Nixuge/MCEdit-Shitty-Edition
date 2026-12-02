use ahash::{AHashMap, AHashSet};
use glam::{IVec3, Vec3};
use mcedit_core::{BlockRegistry, BoundingBox, Chunk, ChunkPos, DimensionId, World};
use mcedit_formats::FormatRegistry;
use mcedit_nbt::NbtCompound;
use mcedit_render::ChunkNeighborSnapshot;
use parking_lot::RwLock;
use rayon::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Read-only world handle with parallel chunk decoding and warm in-memory caches
/// shared across queries, offscreen renders, and persistent JSONL sessions.
pub struct WorldContext {
    pub path: PathBuf,
    pub world: World,
    pub registry: Arc<RwLock<BlockRegistry>>,
    pub chunks: AHashMap<(DimensionId, ChunkPos), Arc<Chunk>>,
    separate_entities: AHashMap<(DimensionId, ChunkPos), Vec<NbtCompound>>,
}

impl WorldContext {
    pub fn open(path: &Path) -> Result<Self, String> {
        let registry = Arc::new(RwLock::new(BlockRegistry::with_pre113_defaults()));
        let fmt = {
            let reg = registry.read();
            FormatRegistry::open_world(path, &reg)
                .map_err(|e| format!("failed to open world '{}': {e}", path.display()))?
        };
        let world = World::open(fmt, registry.clone(), 1)
            .map_err(|e| format!("failed to load world '{}': {e}", path.display()))?;
        Ok(Self {
            path: path.to_path_buf(),
            world,
            registry,
            chunks: AHashMap::new(),
            separate_entities: AHashMap::new(),
        })
    }

    pub fn existing_chunks(&self, dim: DimensionId) -> Vec<ChunkPos> {
        let mut out: Vec<ChunkPos> = self
            .world
            .known_chunks
            .get(&dim)
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default();
        out.sort_unstable_by_key(|c| (c.cx(), c.cz()));
        out
    }

    pub fn chunks_in_box(&self, dim: DimensionId, b: BoundingBox) -> Vec<ChunkPos> {
        if b.is_empty() {
            return Vec::new();
        }
        let min_cx = b.min.x.div_euclid(16);
        let max_cx = (b.max.x - 1).div_euclid(16);
        let min_cz = b.min.z.div_euclid(16);
        let max_cz = (b.max.z - 1).div_euclid(16);
        let mut out = Vec::new();
        for cz in min_cz..=max_cz {
            for cx in min_cx..=max_cx {
                let cp = ChunkPos::new(cx, cz);
                if self.world.chunk_exists(dim, cp) {
                    out.push(cp);
                }
            }
        }
        out
    }

    pub fn chunks_in_radius(&self, dim: DimensionId, center_cp: ChunkPos, radius: i32) -> Vec<ChunkPos> {
        let r2 = (radius as i64) * (radius as i64);
        let Some(known) = self.world.known_chunks.get(&dim) else {
            return Vec::new();
        };
        let mut out: Vec<(i64, ChunkPos)> = known
            .iter()
            .copied()
            .filter_map(|cp| {
                let dx = (cp.cx() - center_cp.cx()) as i64;
                let dz = (cp.cz() - center_cp.cz()) as i64;
                let d2 = dx * dx + dz * dz;
                (d2 <= r2).then_some((d2, cp))
            })
            .collect();
        out.sort_unstable_by_key(|&(d2, cp)| (d2, cp.cx(), cp.cz()));
        out.into_iter().map(|(_, cp)| cp).collect()
    }

    /// Loads any uncached chunks in `positions` in parallel and caches them both locally
    /// and in `self.world` (for `raycast_world` and `analyze_box`).
    pub fn ensure_chunks_loaded(&mut self, dim: DimensionId, positions: &[ChunkPos]) {
        let mut to_load: Vec<ChunkPos> = Vec::new();
        let mut seen: AHashSet<ChunkPos> = AHashSet::new();
        for &cp in positions {
            if !self.chunks.contains_key(&(dim, cp))
                && self.world.chunk_exists(dim, cp)
                && seen.insert(cp)
            {
                to_load.push(cp);
            }
        }
        if to_load.is_empty() {
            return;
        }
        let fmt = self.world.format.clone();
        let reg = self.registry.clone();
        let loaded: Vec<(ChunkPos, Chunk)> = to_load
            .into_par_iter()
            .filter_map(|cp| {
                fmt.load_chunk_with_registry(dim, cp, &reg)
                    .ok()
                    .flatten()
                    .map(|c| (cp, c))
            })
            .collect();

        for (cp, chunk) in loaded {
            let arc = Arc::new(chunk);
            self.chunks.insert((dim, cp), arc);
        }
    }

    pub fn get_chunk(&mut self, dim: DimensionId, cp: ChunkPos) -> Option<Arc<Chunk>> {
        if let Some(c) = self.chunks.get(&(dim, cp)) {
            return Some(Arc::clone(c));
        }
        if !self.world.chunk_exists(dim, cp) {
            return None;
        }
        let chunk = self
            .world
            .format
            .load_chunk_with_registry(dim, cp, &self.registry)
            .ok()
            .flatten()?;
        let arc = Arc::new(chunk);
        self.chunks.insert((dim, cp), Arc::clone(&arc));
        Some(arc)
    }

    /// Ensures chunks along a ray segment are loaded into `self.world`'s clean cache so
    /// `mcedit_render::raycast_world` can traverse them accurately.
    pub fn ensure_chunks_in_world_cache(&mut self, dim: DimensionId, positions: &[ChunkPos]) {
        self.ensure_chunks_loaded(dim, positions);
        for &cp in positions {
            if self.world.get_loaded_chunk(dim, cp).is_none()
                && let Some(arc) = self.chunks.get(&(dim, cp))
            {
                self.world.insert_loaded_clean_chunk(dim, (**arc).clone());
            }
        }
    }

    /// Returns entities in chunk `(dim, cp)`, transparently loading 1.17+ separate `entities/`
    /// region files when `chunk.entities` is empty.
    pub fn chunk_entities(&mut self, dim: DimensionId, cp: ChunkPos) -> Vec<NbtCompound> {
        let Some(chunk) = self.get_chunk(dim, cp) else {
            return Vec::new();
        };
        if !chunk.entities.is_empty() {
            return chunk.entities.clone();
        }
        if let Some(cached) = self.separate_entities.get(&(dim, cp)) {
            return cached.clone();
        }
        let loaded = self
            .world
            .format
            .load_chunk_entities(dim, cp)
            .unwrap_or_default();
        self.separate_entities.insert((dim, cp), loaded.clone());
        loaded
    }

    pub fn build_neighbor_snapshot(
        &self,
        dim: DimensionId,
        cp: ChunkPos,
    ) -> Option<ChunkNeighborSnapshot> {
        let center = self.chunks.get(&(dim, cp)).cloned()?;
        Some(ChunkNeighborSnapshot {
            center,
            east: self
                .chunks
                .get(&(dim, ChunkPos::new(cp.cx() + 1, cp.cz())))
                .cloned(),
            west: self
                .chunks
                .get(&(dim, ChunkPos::new(cp.cx() - 1, cp.cz())))
                .cloned(),
            south: self
                .chunks
                .get(&(dim, ChunkPos::new(cp.cx(), cp.cz() + 1)))
                .cloned(),
            north: self
                .chunks
                .get(&(dim, ChunkPos::new(cp.cx(), cp.cz() - 1)))
                .cloned(),
        })
    }

    /// Finds the highest non-air Y coordinate at `(x, z)` if the chunk exists.
    pub fn surface_y_at(&mut self, dim: DimensionId, x: i32, z: i32) -> Option<i32> {
        let cp = ChunkPos::new(x.div_euclid(16), z.div_euclid(16));
        let chunk = self.get_chunk(dim, cp)?;
        let lx = x.rem_euclid(16) as usize;
        let lz = z.rem_euclid(16) as usize;
        let min_y = self.world.min_y();
        let max_y = self.world.max_y();
        for y in (min_y..max_y).rev() {
            let bid = chunk.get_block(lx, y, lz);
            if bid != mcedit_core::BlockStateId::AIR {
                return Some(y);
            }
        }
        None
    }

    /// Picks a smart default focal point for a dimension: player -> spawn (if in generated area) -> largest cluster center.
    pub fn default_focus_point(&mut self, dim: DimensionId) -> Vec3 {
        if let Some(p) = self.world.players.iter().find(|p| p.dimension == dim) {
            return Vec3::new(p.pos.x as f32, p.pos.y as f32 + 1.6, p.pos.z as f32);
        }
        let sp = self.world.metadata.spawn_pos;
        let sp_cp = ChunkPos::new(sp.x.div_euclid(16), sp.z.div_euclid(16));
        if self.world.chunk_exists(dim, sp_cp) {
            let y = self.surface_y_at(dim, sp.x, sp.z).unwrap_or(sp.y);
            return Vec3::new(sp.x as f32 + 0.5, y as f32 + 1.0, sp.z as f32 + 0.5);
        }
        if let Some(known) = self.world.known_chunks.get(&dim)
            && !known.is_empty()
        {
            let nearest = known
                .iter()
                .copied()
                .min_by_key(|cp| {
                    let dx = (cp.cx() - sp_cp.cx()) as i64;
                    let dz = (cp.cz() - sp_cp.cz()) as i64;
                    dx * dx + dz * dz
                })
                .unwrap();
            let wx = nearest.cx() * 16 + 8;
            let wz = nearest.cz() * 16 + 8;
            let wy = self.surface_y_at(dim, wx, wz).unwrap_or(64);
            return Vec3::new(wx as f32 + 0.5, wy as f32 + 1.0, wz as f32 + 0.5);
        }
        Vec3::new(sp.x as f32 + 0.5, sp.y as f32 + 1.0, sp.z as f32 + 0.5)
    }

    /// Resolves the spawn/player coordinate anchor if requested.
    pub fn player_eye_pos(&self, name: Option<&str>) -> Result<(DimensionId, Vec3, [f32; 2]), String> {
        let p = match name {
            Some(q) => self
                .world
                .players
                .iter()
                .find(|p| {
                    p.display_name.eq_ignore_ascii_case(q) || p.id.eq_ignore_ascii_case(q)
                })
                .ok_or_else(|| format!("player '{q}' not found in world"))?,
            None => self
                .world
                .players
                .first()
                .ok_or_else(|| "world has no player data".to_string())?,
        };
        Ok((
            p.dimension,
            Vec3::new(p.pos.x as f32, p.pos.y as f32 + 1.62, p.pos.z as f32),
            p.rotation,
        ))
    }

    pub fn sky_color(&self, dim: DimensionId, black_skybox: bool) -> [f32; 4] {
        if black_skybox {
            return [0.0, 0.0, 0.0, 1.0];
        }
        match dim {
            DimensionId::Nether => [0.22, 0.04, 0.04, 1.0],
            DimensionId::End => [0.08, 0.09, 0.11, 1.0],
            _ => [0.48, 0.68, 0.95, 1.0],
        }
    }

    pub fn block_entity_at(&mut self, dim: DimensionId, pos: IVec3) -> Option<NbtCompound> {
        let cp = ChunkPos::new(pos.x.div_euclid(16), pos.z.div_euclid(16));
        let chunk = self.get_chunk(dim, cp)?;
        chunk
            .block_entities
            .iter()
            .find(|be| {
                be.get_int("x") == Some(pos.x)
                    && be.get_int("y") == Some(pos.y)
                    && be.get_int("z") == Some(pos.z)
            })
            .cloned()
    }
}
