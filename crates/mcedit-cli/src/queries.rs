use crate::args::{
    ArgCursor, dim_slug, glob_match, parse_box, parse_dim, parse_f32_pair, parse_ivec3,
    parse_vec3, parse_xz,
};
use crate::world_ctx::WorldContext;
use ahash::{AHashMap, AHashSet};
use glam::{IVec3, Vec2, Vec3};
use mcedit_core::{
    BlockStateId, BoundingBox, ChunkPos, DimensionId, SignClickCommand, analyze_box,
    extract_mc_styled_text, extract_sign_display, nbt_compound_to_json, read_nbt_pos3,
    spans_plain_text,
};
use mcedit_render::{CameraController, ViewMode, raycast_world};
use serde::Serialize;
use std::collections::{BTreeMap, VecDeque};

// ---------------------------------------------------------------------------
// `info` — World metadata, players, dimensions, chunk bounds & clusters
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct ChunkCluster {
    pub chunk_count: usize,
    pub min_chunk: [i32; 2],
    pub max_chunk: [i32; 2],
    pub block_min: [i32; 2],
    pub block_max: [i32; 2],
    pub center_block: [i32; 2],
}

#[derive(Debug, Serialize)]
pub struct PlayerSummary {
    pub id: String,
    pub name: String,
    pub dimension: String,
    pub pos: [f64; 3],
    pub rotation: [f32; 2],
}

#[derive(Debug, Serialize)]
pub struct DimensionSummary {
    pub id: i32,
    pub name: String,
    pub chunk_count: usize,
}

#[derive(Debug, Serialize)]
pub struct WorldInfoReport {
    pub path: String,
    pub level_name: String,
    pub format: String,
    pub data_version: Option<i32>,
    pub seed: i64,
    pub game_type: i32,
    pub time: i64,
    pub day_time: i64,
    pub spawn_pos: [i32; 3],
    pub y_bounds: [i32; 2],
    pub active_dimension: String,
    pub dimensions: Vec<DimensionSummary>,
    pub players: Vec<PlayerSummary>,
    pub chunk_count: usize,
    pub block_bounds_xz: Option<[i32; 4]>,
    pub clusters: Vec<ChunkCluster>,
}

pub fn build_world_info(ctx: &WorldContext, dim: DimensionId, max_clusters: usize) -> WorldInfoReport {
    let w = &ctx.world;
    let dims: Vec<DimensionSummary> = w
        .dimensions
        .iter()
        .map(|&d| DimensionSummary {
            id: d.as_i32(),
            name: dim_slug(d),
            chunk_count: w.known_chunks.get(&d).map_or(0, |s| s.len()),
        })
        .collect();
    let players: Vec<PlayerSummary> = w
        .players
        .iter()
        .map(|p| PlayerSummary {
            id: p.id.clone(),
            name: p.display_name.clone(),
            dimension: dim_slug(p.dimension),
            pos: [p.pos.x, p.pos.y, p.pos.z],
            rotation: p.rotation,
        })
        .collect();

    let known = w.known_chunks.get(&dim);
    let chunk_count = known.map_or(0, |s| s.len());
    let mut min_cx = i32::MAX;
    let mut max_cx = i32::MIN;
    let mut min_cz = i32::MAX;
    let mut max_cz = i32::MIN;
    if let Some(set) = known {
        for &cp in set {
            min_cx = min_cx.min(cp.cx());
            max_cx = max_cx.max(cp.cx());
            min_cz = min_cz.min(cp.cz());
            max_cz = max_cz.max(cp.cz());
        }
    }
    let block_bounds_xz = (chunk_count > 0).then_some([
        min_cx * 16,
        min_cz * 16,
        max_cx * 16 + 15,
        max_cz * 16 + 15,
    ]);
    let clusters = known
        .map(|s| compute_chunk_clusters(s, max_clusters))
        .unwrap_or_default();

    WorldInfoReport {
        path: ctx.path.display().to_string(),
        level_name: w.metadata.level_name.clone(),
        format: w.metadata.format_name.clone(),
        data_version: w.metadata.data_version,
        seed: w.metadata.seed,
        game_type: w.metadata.game_type,
        time: w.metadata.time,
        day_time: w.metadata.day_time,
        spawn_pos: w.metadata.spawn_pos.to_array(),
        y_bounds: [w.min_y(), w.max_y()],
        active_dimension: dim_slug(dim),
        dimensions: dims,
        players,
        chunk_count,
        block_bounds_xz,
        clusters,
    }
}

/// Groups populated chunks into 8-connected components (with a 2-chunk gap tolerance)
/// so AI agents immediately see distinct builds/islands instead of a giant world bounding box.
pub fn compute_chunk_clusters(chunks: &AHashSet<ChunkPos>, max_clusters: usize) -> Vec<ChunkCluster> {
    let mut unvisited: AHashSet<ChunkPos> = chunks.clone();
    let mut clusters = Vec::new();

    while let Some(&seed) = unvisited.iter().next() {
        unvisited.remove(&seed);
        let mut queue = VecDeque::new();
        queue.push_back(seed);
        let mut count = 0usize;
        let mut min_cx = seed.cx();
        let mut max_cx = seed.cx();
        let mut min_cz = seed.cz();
        let mut max_cz = seed.cz();
        let mut sum_x = 0i64;
        let mut sum_z = 0i64;

        while let Some(cur) = queue.pop_front() {
            count += 1;
            min_cx = min_cx.min(cur.cx());
            max_cx = max_cx.max(cur.cx());
            min_cz = min_cz.min(cur.cz());
            max_cz = max_cz.max(cur.cz());
            sum_x += (cur.cx() as i64) * 16 + 8;
            sum_z += (cur.cz() as i64) * 16 + 8;

            for dz in -2..=2 {
                for dx in -2..=2 {
                    if dx == 0 && dz == 0 {
                        continue;
                    }
                    let nb = ChunkPos::new(cur.cx() + dx, cur.cz() + dz);
                    if unvisited.remove(&nb) {
                        queue.push_back(nb);
                    }
                }
            }
        }

        clusters.push(ChunkCluster {
            chunk_count: count,
            min_chunk: [min_cx, min_cz],
            max_chunk: [max_cx, max_cz],
            block_min: [min_cx * 16, min_cz * 16],
            block_max: [max_cx * 16 + 15, max_cz * 16 + 15],
            center_block: [(sum_x / count as i64) as i32, (sum_z / count as i64) as i32],
        });
    }

    clusters.sort_by(|a, b| {
        b.chunk_count
            .cmp(&a.chunk_count)
            .then_with(|| a.min_chunk.cmp(&b.min_chunk))
    });
    clusters.truncate(max_clusters);
    clusters
}

pub fn run_info_cli(args: &[String]) -> Result<(), String> {
    let mut cur = ArgCursor::new(args);
    let mut world_path: Option<String> = None;
    let mut dim = DimensionId::Overworld;
    let mut json = false;
    let mut max_clusters = 10usize;

    while let Some(a) = cur.next() {
        match a {
            "-h" | "--help" => {
                println!(
                    "Usage: mcedit-cli info <world> [--dim overworld|nether|end|ID] [--clusters N] [--json]"
                );
                return Ok(());
            }
            "--dim" => dim = parse_dim(cur.next_value("--dim")?)?,
            "--clusters" => max_clusters = cur.parse_next("--clusters")?,
            "--json" => json = true,
            other if other.starts_with('-') => return Err(format!("unknown flag '{other}'")),
            other => {
                if world_path.is_some() {
                    return Err(format!("unexpected extra argument '{other}'"));
                }
                world_path = Some(other.to_string());
            }
        }
    }

    let path = world_path.ok_or("missing <world> path (see `mcedit-cli info --help`)")?;
    let ctx = WorldContext::open(std::path::Path::new(&path))?;
    let report = build_world_info(&ctx, dim, max_clusters);

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
        );
    } else {
        println!("World: {} ({})", report.level_name, report.format);
        if let Some(dv) = report.data_version {
            println!("DataVersion: {dv}");
        }
        println!(
            "Seed: {} | GameType: {} | Spawn: {:?} | Y: {}..{}",
            report.seed, report.game_type, report.spawn_pos, report.y_bounds[0], report.y_bounds[1]
        );
        println!(
            "Dimensions: {}",
            report
                .dimensions
                .iter()
                .map(|d| format!("{} ({} chunks)", d.name, d.chunk_count))
                .collect::<Vec<_>>()
                .join(", ")
        );
        if !report.players.is_empty() {
            println!("Players:");
            for p in &report.players {
                println!(
                    "  {} [{}] at ({:.1}, {:.1}, {:.1})",
                    p.name, p.dimension, p.pos[0], p.pos[1], p.pos[2]
                );
            }
        }
        println!(
            "Active dim '{}': {} chunks",
            report.active_dimension, report.chunk_count
        );
        if let Some(b) = report.block_bounds_xz {
            println!("  XZ block bounds: ({}, {}) .. ({}, {})", b[0], b[1], b[2], b[3]);
        }
        if !report.clusters.is_empty() {
            println!("Populated clusters:");
            for (i, c) in report.clusters.iter().enumerate() {
                println!(
                    "  #{}: {} chunks | blocks ({},{})..({},{}) | center ({},{})",
                    i + 1,
                    c.chunk_count,
                    c.block_min[0],
                    c.block_min[1],
                    c.block_max[0],
                    c.block_max[1],
                    c.center_block[0],
                    c.center_block[1]
                );
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// `find` — Discover blocks, signs (text + commands), and entities
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct FoundBlock {
    pub pos: [i32; 3],
    pub block: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub properties: BTreeMap<String, String>,
}

#[derive(Debug, Serialize)]
pub struct FoundSign {
    pub pos: [i32; 3],
    pub is_hanging: bool,
    pub front_lines: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub back_lines: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub click_commands: Vec<SignClickCommand>,
}

#[derive(Debug, Serialize)]
pub struct FoundEntity {
    pub id: String,
    pub pos: [f64; 3],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_name: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct FindBlocksReport {
    pub dimension: String,
    pub pattern: String,
    pub chunks_scanned: usize,
    pub total_found: usize,
    pub truncated: bool,
    pub matches: Vec<FoundBlock>,
}

#[derive(Debug, Serialize)]
pub struct FindSignsReport {
    pub dimension: String,
    pub chunks_scanned: usize,
    pub total_found: usize,
    pub truncated: bool,
    pub signs: Vec<FoundSign>,
}

#[derive(Debug, Serialize)]
pub struct FindEntitiesReport {
    pub dimension: String,
    pub chunks_scanned: usize,
    pub total_found: usize,
    pub truncated: bool,
    pub entities: Vec<FoundEntity>,
}

#[derive(Debug, Clone, Copy)]
pub struct SearchScope {
    pub dim: DimensionId,
    pub box_filter: Option<BoundingBox>,
    pub center_xz: Option<(i32, i32)>,
    pub radius_chunks: Option<i32>,
    pub limit: usize,
}

fn select_search_chunks(ctx: &WorldContext, scope: SearchScope) -> Vec<ChunkPos> {
    if let Some(b) = scope.box_filter {
        return ctx.chunks_in_box(scope.dim, b);
    }
    if let Some(r) = scope.radius_chunks {
        let (cx, cz) = scope
            .center_xz
            .map(|(x, z)| (x.div_euclid(16), z.div_euclid(16)))
            .unwrap_or_else(|| {
                let sp = ctx.world.metadata.spawn_pos;
                (sp.x.div_euclid(16), sp.z.div_euclid(16))
            });
        return ctx.chunks_in_radius(scope.dim, ChunkPos::new(cx, cz), r);
    }
    ctx.existing_chunks(scope.dim)
}

pub fn find_blocks(ctx: &mut WorldContext, scope: SearchScope, pattern: &str) -> FindBlocksReport {
    let dim = scope.dim;
    let box_filter = scope.box_filter;
    let limit = scope.limit;
    let chunks = select_search_chunks(ctx, scope);
    ctx.ensure_chunks_loaded(dim, &chunks);

    let reg = ctx.registry.read();
    // Precompute matching BlockStateIds once for O(1) section-palette skipping!
    let mut matching_ids: AHashSet<BlockStateId> = AHashSet::new();
    for raw_id in 0..reg.len() {
        let id = BlockStateId(raw_id as u32);
        let st = reg.get_state(id);
        let short = st.name.strip_prefix("minecraft:").unwrap_or(&st.name);
        if glob_match(pattern, &st.name) || glob_match(pattern, short) {
            matching_ids.insert(id);
        }
    }

    let mut matches = Vec::new();
    let mut total_found = 0usize;
    let mut truncated = false;

    for &cp in &chunks {
        let Some(chunk) = ctx.chunks.get(&(dim, cp)) else {
            continue;
        };
        let base_x = cp.cx() * 16;
        let base_z = cp.cz() * 16;
        for (&sy, sec) in &chunk.sections {
            let base_y = sy * 16;
            if let Some(b) = box_filter
                && (base_y + 15 < b.min.y || base_y >= b.max.y)
            {
                continue;
            }
            if !sec.palette.iter().any(|id| matching_ids.contains(id)) {
                continue;
            }
            for ly in 0..16 {
                let wy = base_y + ly as i32;
                if let Some(b) = box_filter
                    && (wy < b.min.y || wy >= b.max.y)
                {
                    continue;
                }
                for lz in 0..16 {
                    let wz = base_z + lz as i32;
                    if let Some(b) = box_filter
                        && (wz < b.min.z || wz >= b.max.z)
                    {
                        continue;
                    }
                    for lx in 0..16 {
                        let wx = base_x + lx as i32;
                        if let Some(b) = box_filter
                            && (wx < b.min.x || wx >= b.max.x)
                        {
                            continue;
                        }
                        let bid = sec.get_block(lx, ly, lz);
                        if matching_ids.contains(&bid) {
                            total_found += 1;
                            if matches.len() < limit {
                                let st = reg.get_state(bid);
                                matches.push(FoundBlock {
                                    pos: [wx, wy, wz],
                                    block: st.name.clone(),
                                    properties: st.properties.clone(),
                                });
                            } else {
                                truncated = true;
                            }
                        }
                    }
                }
            }
        }
    }

    FindBlocksReport {
        dimension: dim_slug(dim),
        pattern: pattern.to_string(),
        chunks_scanned: chunks.len(),
        total_found,
        truncated,
        matches,
    }
}

pub fn find_signs(
    ctx: &mut WorldContext,
    scope: SearchScope,
    contains: Option<&str>,
    commands_only: bool,
) -> FindSignsReport {
    let dim = scope.dim;
    let box_filter = scope.box_filter;
    let limit = scope.limit;
    let chunks = select_search_chunks(ctx, scope);
    ctx.ensure_chunks_loaded(dim, &chunks);
    let q_lower = contains.map(str::to_ascii_lowercase);

    let mut signs = Vec::new();
    let mut total_found = 0usize;
    let mut truncated = false;

    for &cp in &chunks {
        let Some(chunk) = ctx.chunks.get(&(dim, cp)) else {
            continue;
        };
        for be in &chunk.block_entities {
            let Some(sd) = extract_sign_display(be) else {
                continue;
            };
            if let Some(b) = box_filter
                && !b.contains(sd.block_pos)
            {
                continue;
            }
            if commands_only && sd.click_commands.is_empty() {
                continue;
            }
            let front_lines: Vec<String> = sd
                .front_lines
                .iter()
                .map(|l| spans_plain_text(l))
                .collect();
            let back_lines: Vec<String> = sd
                .back_lines
                .iter()
                .map(|l| spans_plain_text(l))
                .collect();
            if let Some(q) = &q_lower {
                let hit = front_lines.iter().any(|l| l.to_ascii_lowercase().contains(q))
                    || back_lines.iter().any(|l| l.to_ascii_lowercase().contains(q))
                    || sd
                        .click_commands
                        .iter()
                        .any(|c| c.value.to_ascii_lowercase().contains(q));
                if !hit {
                    continue;
                }
            }
            total_found += 1;
            if signs.len() < limit {
                signs.push(FoundSign {
                    pos: sd.block_pos.to_array(),
                    is_hanging: sd.is_hanging,
                    front_lines,
                    back_lines,
                    click_commands: sd.click_commands,
                });
            } else {
                truncated = true;
            }
        }
    }

    FindSignsReport {
        dimension: dim_slug(dim),
        chunks_scanned: chunks.len(),
        total_found,
        truncated,
        signs,
    }
}

pub fn find_entities(
    ctx: &mut WorldContext,
    scope: SearchScope,
    pattern: Option<&str>,
    named_only: bool,
) -> FindEntitiesReport {
    let dim = scope.dim;
    let box_filter = scope.box_filter;
    let limit = scope.limit;
    let chunks = select_search_chunks(ctx, scope);
    ctx.ensure_chunks_loaded(dim, &chunks);

    let mut entities = Vec::new();
    let mut total_found = 0usize;
    let mut truncated = false;

    for &cp in &chunks {
        let ents = ctx.chunk_entities(dim, cp);
        for ent in ents {
            let Some(pos) = read_nbt_pos3(&ent) else {
                continue;
            };
            let ipos = IVec3::new(pos[0].floor() as i32, pos[1].floor() as i32, pos[2].floor() as i32);
            if let Some(b) = box_filter
                && !b.contains(ipos)
            {
                continue;
            }
            let id = ent.get_string("id").unwrap_or("unknown").to_string();
            let short = id.strip_prefix("minecraft:").unwrap_or(&id);
            if let Some(pat) = pattern
                && !glob_match(pat, &id)
                && !glob_match(pat, short)
            {
                continue;
            }
            let custom_name = ent
                .get("CustomName")
                .map(|t| spans_plain_text(&extract_mc_styled_text(t)))
                .filter(|s| !s.trim().is_empty());
            if named_only && custom_name.is_none() {
                continue;
            }
            total_found += 1;
            if entities.len() < limit {
                entities.push(FoundEntity {
                    id,
                    pos,
                    custom_name,
                });
            } else {
                truncated = true;
            }
        }
    }

    FindEntitiesReport {
        dimension: dim_slug(dim),
        chunks_scanned: chunks.len(),
        total_found,
        truncated,
        entities,
    }
}

pub fn run_find_cli(args: &[String]) -> Result<(), String> {
    let mut cur = ArgCursor::new(args);
    let mut world_path: Option<String> = None;
    let mut kind: Option<String> = None;
    let mut dim = DimensionId::Overworld;
    let mut pattern: Option<String> = None;
    let mut contains: Option<String> = None;
    let mut commands_only = false;
    let mut named_only = false;
    let mut box_filter: Option<BoundingBox> = None;
    let mut center_xz: Option<(i32, i32)> = None;
    let mut radius_chunks: Option<i32> = None;
    let mut limit = 200usize;
    let mut json = false;

    while let Some(a) = cur.next() {
        match a {
            "-h" | "--help" => {
                println!(
                    "Usage:\n  \
                     mcedit-cli find <world> blocks --match <glob> [--box ...] [--center X,Z --radius N] [--limit N] [--dim ...] [--json]\n  \
                     mcedit-cli find <world> signs [--contains TEXT] [--commands-only] [--box ...] [--radius N] [--limit N] [--dim ...] [--json]\n  \
                     mcedit-cli find <world> entities [--match <glob>] [--named-only] [--box ...] [--radius N] [--limit N] [--dim ...] [--json]"
                );
                return Ok(());
            }
            "--dim" => dim = parse_dim(cur.next_value("--dim")?)?,
            "--match" | "-m" => pattern = Some(cur.next_value("--match")?.to_string()),
            "--contains" => contains = Some(cur.next_value("--contains")?.to_string()),
            "--commands-only" => commands_only = true,
            "--named-only" => named_only = true,
            "--box" => box_filter = Some(parse_box(cur.next_value("--box")?)?),
            "--center" => center_xz = Some(parse_xz(cur.next_value("--center")?)?),
            "--radius" => radius_chunks = Some(cur.parse_next("--radius")?),
            "--limit" => limit = cur.parse_next("--limit")?,
            "--json" => json = true,
            other if other.starts_with('-') => return Err(format!("unknown flag '{other}'")),
            other => {
                if world_path.is_none() {
                    world_path = Some(other.to_string());
                } else if kind.is_none() {
                    kind = Some(other.to_string());
                } else {
                    return Err(format!("unexpected argument '{other}'"));
                }
            }
        }
    }

    let path = world_path.ok_or("missing <world> path (see `mcedit-cli find --help`)")?;
    let kind = kind.ok_or("missing target kind: expected 'blocks', 'signs', or 'entities'")?;
    let mut ctx = WorldContext::open(std::path::Path::new(&path))?;

    let scope = SearchScope {
        dim,
        box_filter,
        center_xz,
        radius_chunks,
        limit,
    };

    match kind.to_ascii_lowercase().as_str() {
        "blocks" | "block" => {
            let pat = pattern.ok_or("`find blocks` requires --match <pattern>")?;
            let rep = find_blocks(&mut ctx, scope, &pat);
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&rep).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "Found {} matching blocks across {} chunks (showing {}):",
                    rep.total_found,
                    rep.chunks_scanned,
                    rep.matches.len()
                );
                for m in &rep.matches {
                    if m.properties.is_empty() {
                        println!("  ({}, {}, {})  {}", m.pos[0], m.pos[1], m.pos[2], m.block);
                    } else {
                        let props = m
                            .properties
                            .iter()
                            .map(|(k, v)| format!("{k}={v}"))
                            .collect::<Vec<_>>()
                            .join(",");
                        println!(
                            "  ({}, {}, {})  {}[{}]",
                            m.pos[0], m.pos[1], m.pos[2], m.block, props
                        );
                    }
                }
            }
        }
        "signs" | "sign" => {
            let rep = find_signs(&mut ctx, scope, contains.as_deref(), commands_only);
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&rep).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "Found {} signs across {} chunks (showing {}):",
                    rep.total_found,
                    rep.chunks_scanned,
                    rep.signs.len()
                );
                for s in &rep.signs {
                    let front = s.front_lines.join(" / ");
                    print!("  ({}, {}, {})  \"{}\"", s.pos[0], s.pos[1], s.pos[2], front);
                    if !s.back_lines.is_empty() {
                        print!("  [back: \"{}\"]", s.back_lines.join(" / "));
                    }
                    if !s.click_commands.is_empty() {
                        let cmds = s
                            .click_commands
                            .iter()
                            .map(SignClickCommand::formatted_value)
                            .collect::<Vec<_>>()
                            .join(" | ");
                        print!("  cmd: {cmds}");
                    }
                    println!();
                }
            }
        }
        "entities" | "entity" => {
            let rep = find_entities(&mut ctx, scope, pattern.as_deref(), named_only);
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&rep).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "Found {} entities across {} chunks (showing {}):",
                    rep.total_found,
                    rep.chunks_scanned,
                    rep.entities.len()
                );
                for e in &rep.entities {
                    if let Some(name) = &e.custom_name {
                        println!(
                            "  ({:.1}, {:.1}, {:.1})  {}  \"{}\"",
                            e.pos[0], e.pos[1], e.pos[2], e.id, name
                        );
                    } else {
                        println!(
                            "  ({:.1}, {:.1}, {:.1})  {}",
                            e.pos[0], e.pos[1], e.pos[2], e.id
                        );
                    }
                }
            }
        }
        other => return Err(format!("unknown find target '{other}' (expected blocks, signs, or entities)")),
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// `inspect` — Exact block(s), region analysis, 2D Y-slice, and NBT dump
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct BlockInspection {
    pub pos: [i32; 3],
    pub chunk_loaded: bool,
    pub block: String,
    pub display_name: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub properties: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub legacy_id: Option<(u16, u8)>,
    pub sky_light: u8,
    pub block_light: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub block_entity: Option<serde_json::Value>,
}

#[derive(Debug, Serialize)]
pub struct RegionAnalysisReport {
    pub dimension: String,
    pub min: [i32; 3],
    pub max: [i32; 3],
    pub size: [i32; 3],
    pub total_blocks: u64,
    pub blocks: Vec<BlockCountEntry>,
    pub entities: Vec<(String, u64)>,
    pub block_entities: Vec<(String, u64)>,
}

#[derive(Debug, Serialize)]
pub struct BlockCountEntry {
    pub block: String,
    pub display_name: String,
    pub count: u64,
}

#[derive(Debug, Serialize)]
pub struct LayerSliceReport {
    pub dimension: String,
    pub y: i32,
    pub min_xz: [i32; 2],
    pub max_xz: [i32; 2],
    pub legend: BTreeMap<String, String>,
    pub rows: Vec<String>,
}

pub fn inspect_block(ctx: &mut WorldContext, dim: DimensionId, pos: IVec3) -> BlockInspection {
    let cp = ChunkPos::new(pos.x.div_euclid(16), pos.z.div_euclid(16));
    let Some(chunk) = ctx.get_chunk(dim, cp) else {
        return BlockInspection {
            pos: pos.to_array(),
            chunk_loaded: false,
            block: "minecraft:air".to_string(),
            display_name: "Unloaded".to_string(),
            properties: BTreeMap::new(),
            legacy_id: None,
            sky_light: 0,
            block_light: 0,
            block_entity: None,
        };
    };
    let lx = pos.x.rem_euclid(16) as usize;
    let lz = pos.z.rem_euclid(16) as usize;
    let bid = chunk.get_block(lx, pos.y, lz);
    let sy = pos.y.div_euclid(16);
    let ly = pos.y.rem_euclid(16) as usize;
    let (sky_light, block_light) = chunk
        .sections
        .get(&sy)
        .map(|s| (s.get_sky_light(lx, ly, lz), s.get_block_light(lx, ly, lz)))
        .unwrap_or((0, 0));

    let reg = ctx.registry.read();
    let st = reg.get_state(bid);
    let meta = reg.get_meta(bid);
    let be = chunk
        .block_entities
        .iter()
        .find(|b| {
            b.get_int("x") == Some(pos.x)
                && b.get_int("y") == Some(pos.y)
                && b.get_int("z") == Some(pos.z)
        })
        .map(nbt_compound_to_json);

    BlockInspection {
        pos: pos.to_array(),
        chunk_loaded: true,
        block: st.name.clone(),
        display_name: meta.display_name.clone(),
        properties: st.properties.clone(),
        legacy_id: meta.legacy_id,
        sky_light,
        block_light,
        block_entity: be,
    }
}

pub fn inspect_region(
    ctx: &mut WorldContext,
    dim: DimensionId,
    box_: BoundingBox,
    top_n: usize,
) -> RegionAnalysisReport {
    let chunks = ctx.chunks_in_box(dim, box_);
    ctx.ensure_chunks_in_world_cache(dim, &chunks);
    let analysis = analyze_box(&mut ctx.world, dim, box_);
    let reg = ctx.registry.read();
    let blocks = analysis
        .block_counts
        .into_iter()
        .take(top_n)
        .map(|(id, count)| BlockCountEntry {
            block: reg.get_state(id).to_string(),
            display_name: reg.get_meta(id).display_name.clone(),
            count,
        })
        .collect();
    RegionAnalysisReport {
        dimension: dim_slug(dim),
        min: box_.min.to_array(),
        max: (box_.max - IVec3::ONE).to_array(),
        size: box_.size().to_array(),
        total_blocks: analysis.total_blocks,
        blocks,
        entities: analysis.entity_counts,
        block_entities: analysis.block_entity_counts,
    }
}

pub fn inspect_slice(
    ctx: &mut WorldContext,
    dim: DimensionId,
    y: i32,
    box_: BoundingBox,
) -> LayerSliceReport {
    const SYMBOLS: &[u8] = b"#@%&*+=-:oOxX0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    let chunks = ctx.chunks_in_box(dim, box_);
    ctx.ensure_chunks_loaded(dim, &chunks);
    let reg = ctx.registry.read();

    let mut id_to_char: AHashMap<String, char> = AHashMap::new();
    let mut legend: BTreeMap<String, String> = BTreeMap::new();
    let mut next_sym = 0usize;
    let mut rows = Vec::with_capacity((box_.max.z - box_.min.z).max(0) as usize);

    for wz in box_.min.z..box_.max.z {
        let mut row = String::with_capacity((box_.max.x - box_.min.x).max(0) as usize);
        for wx in box_.min.x..box_.max.x {
            let cp = ChunkPos::new(wx.div_euclid(16), wz.div_euclid(16));
            let bid = ctx
                .chunks
                .get(&(dim, cp))
                .map(|c| c.get_block(wx.rem_euclid(16) as usize, y, wz.rem_euclid(16) as usize))
                .unwrap_or(BlockStateId::AIR);
            if bid == BlockStateId::AIR {
                row.push('.');
            } else {
                let name = &reg.get_state(bid).name;
                let ch = *id_to_char.entry(name.clone()).or_insert_with(|| {
                    let sym = SYMBOLS.get(next_sym).copied().unwrap_or(b'?') as char;
                    next_sym += 1;
                    legend.insert(sym.to_string(), name.clone());
                    sym
                });
                row.push(ch);
            }
        }
        rows.push(row);
    }
    legend.insert(".".to_string(), "minecraft:air".to_string());

    LayerSliceReport {
        dimension: dim_slug(dim),
        y,
        min_xz: [box_.min.x, box_.min.z],
        max_xz: [box_.max.x - 1, box_.max.z - 1],
        legend,
        rows,
    }
}

pub fn inspect_nbt(ctx: &mut WorldContext, dim: DimensionId, spec: &str) -> Result<serde_json::Value, String> {
    if spec.eq_ignore_ascii_case("level") || spec.eq_ignore_ascii_case("level.dat") {
        return Ok(nbt_compound_to_json(&ctx.world.metadata.raw_nbt));
    }
    if let Some(pname) = spec.strip_prefix("player:") {
        let p = ctx
            .world
            .players
            .iter()
            .find(|p| {
                p.display_name.eq_ignore_ascii_case(pname) || p.id.eq_ignore_ascii_case(pname)
            })
            .ok_or_else(|| format!("player '{pname}' not found"))?;
        return Ok(nbt_compound_to_json(&p.raw_nbt));
    }
    if let Some(coords) = spec.strip_prefix("block:") {
        let pos = parse_ivec3(coords)?;
        let be = ctx
            .block_entity_at(dim, pos)
            .ok_or_else(|| format!("no block entity at ({}, {}, {})", pos.x, pos.y, pos.z))?;
        return Ok(nbt_compound_to_json(&be));
    }
    Err(format!(
        "invalid --nbt target '{spec}' (use 'level', 'player:<name>', or 'block:X,Y,Z')"
    ))
}

pub fn run_inspect_cli(args: &[String]) -> Result<(), String> {
    let mut cur = ArgCursor::new(args);
    let mut world_path: Option<String> = None;
    let mut dim = DimensionId::Overworld;
    let mut at_coords: Vec<IVec3> = Vec::new();
    let mut box_val: Option<BoundingBox> = None;
    let mut slice_y: Option<i32> = None;
    let mut nbt_target: Option<String> = None;
    let mut top_n = 50usize;
    let mut json = false;

    while let Some(a) = cur.next() {
        match a {
            "-h" | "--help" => {
                println!(
                    "Usage:\n  \
                     mcedit-cli inspect <world> --at X,Y,Z [--at X2,Y2,Z2 ...] [--dim ...] [--json]\n  \
                     mcedit-cli inspect <world> --box x1,y1,z1..x2,y2,z2 [--top N] [--dim ...] [--json]\n  \
                     mcedit-cli inspect <world> --slice-y Y --box x1,y1,z1..x2,y2,z2 [--dim ...] [--json]\n  \
                     mcedit-cli inspect <world> --nbt level|player:<name>|block:X,Y,Z [--dim ...]"
                );
                return Ok(());
            }
            "--dim" => dim = parse_dim(cur.next_value("--dim")?)?,
            "--at" => at_coords.push(parse_ivec3(cur.next_value("--at")?)?),
            "--box" => box_val = Some(parse_box(cur.next_value("--box")?)?),
            "--slice-y" => slice_y = Some(cur.parse_next("--slice-y")?),
            "--nbt" => nbt_target = Some(cur.next_value("--nbt")?.to_string()),
            "--top" => top_n = cur.parse_next("--top")?,
            "--json" => json = true,
            other if other.starts_with('-') => return Err(format!("unknown flag '{other}'")),
            other => {
                if world_path.is_some() {
                    return Err(format!("unexpected extra argument '{other}'"));
                }
                world_path = Some(other.to_string());
            }
        }
    }

    let path = world_path.ok_or("missing <world> path (see `mcedit-cli inspect --help`)")?;
    let mut ctx = WorldContext::open(std::path::Path::new(&path))?;

    if let Some(target) = nbt_target {
        let val = inspect_nbt(&mut ctx, dim, &target)?;
        println!(
            "{}",
            serde_json::to_string_pretty(&val).map_err(|e| e.to_string())?
        );
        return Ok(());
    }

    if let Some(y) = slice_y {
        let b = box_val.ok_or("--slice-y requires --box x1,y1,z1..x2,y2,z2")?;
        let rep = inspect_slice(&mut ctx, dim, y, b);
        if json {
            println!(
                "{}",
                serde_json::to_string_pretty(&rep).map_err(|e| e.to_string())?
            );
        } else {
            println!(
                "Y={} slice ({},{})..({},{}):",
                rep.y, rep.min_xz[0], rep.min_xz[1], rep.max_xz[0], rep.max_xz[1]
            );
            for (i, row) in rep.rows.iter().enumerate() {
                println!("{:>6} | {row}", rep.min_xz[1] + i as i32);
            }
            println!("Legend:");
            for (sym, name) in &rep.legend {
                println!("  {sym} = {name}");
            }
        }
        return Ok(());
    }

    if !at_coords.is_empty() {
        let results: Vec<BlockInspection> = at_coords
            .into_iter()
            .map(|p| inspect_block(&mut ctx, dim, p))
            .collect();
        if json {
            println!(
                "{}",
                serde_json::to_string_pretty(&results).map_err(|e| e.to_string())?
            );
        } else {
            for r in &results {
                println!(
                    "({}, {}, {})  {} ({})  light=sky:{}/blk:{}",
                    r.pos[0], r.pos[1], r.pos[2], r.block, r.display_name, r.sky_light, r.block_light
                );
                if !r.properties.is_empty() {
                    println!("  props: {:?}", r.properties);
                }
                if let Some(be) = &r.block_entity {
                    println!("  block_entity: {be}");
                }
            }
        }
        return Ok(());
    }

    if let Some(b) = box_val {
        let rep = inspect_region(&mut ctx, dim, b, top_n);
        if json {
            println!(
                "{}",
                serde_json::to_string_pretty(&rep).map_err(|e| e.to_string())?
            );
        } else {
            println!(
                "Box ({:?}..{:?}, {}x{}x{}, {} blocks):",
                rep.min, rep.max, rep.size[0], rep.size[1], rep.size[2], rep.total_blocks
            );
            for b in &rep.blocks {
                println!("  {:>10}  {} ({})", b.count, b.block, b.display_name);
            }
            if !rep.entities.is_empty() {
                println!("Entities: {:?}", rep.entities);
            }
            if !rep.block_entities.is_empty() {
                println!("BlockEntities: {:?}", rep.block_entities);
            }
        }
        return Ok(());
    }

    Err("specify one of --at, --box, --slice-y, or --nbt (see `mcedit-cli inspect --help`)".into())
}

// ---------------------------------------------------------------------------
// `raycast` — Pick world block from camera pose (+ optional pixel UV)
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct RaycastReport {
    pub dimension: String,
    pub origin: [f32; 3],
    pub dir: [f32; 3],
    pub hit: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub block_pos: Option<[i32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adjacent_pos: Option<[i32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub face: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub block: Option<BlockInspection>,
}

#[allow(clippy::too_many_arguments)]
pub fn run_raycast_query(
    ctx: &mut WorldContext,
    dim: DimensionId,
    pos: Vec3,
    look_at: Option<Vec3>,
    yaw_deg: f32,
    pitch_deg: f32,
    fov_deg: f32,
    width: u32,
    height: u32,
    pixel_uv: Option<(f32, f32)>,
    max_distance: f32,
) -> RaycastReport {
    let mut cam = CameraController {
        mode: ViewMode::Perspective3D,
        pos,
        yaw_deg,
        pitch_deg,
        fov_deg,
        ..Default::default()
    };
    if let Some(target) = look_at {
        cam.look_at(target);
    }
    let (origin, dir) = if let Some((u, v)) = pixel_uv {
        let px = if u <= 1.0 && v <= 1.0 {
            Vec2::new(u * width as f32, v * height as f32)
        } else {
            Vec2::new(u, v)
        };
        cam.screen_ray(px, Vec2::new(width as f32, height as f32))
    } else {
        (cam.pos, cam.forward_vec())
    };

    // Preload chunks intersected by the ray up to max_distance
    let steps = (max_distance / 8.0).ceil().max(1.0) as i32;
    let mut ray_chunks = Vec::new();
    let mut seen = AHashSet::new();
    for s in 0..=steps {
        let p = origin + dir * (s as f32 * 8.0).min(max_distance);
        let cp = ChunkPos::new((p.x / 16.0).floor() as i32, (p.z / 16.0).floor() as i32);
        if seen.insert(cp) {
            ray_chunks.push(cp);
        }
    }
    ctx.ensure_chunks_in_world_cache(dim, &ray_chunks);

    let hit = raycast_world(&ctx.world, dim, origin, dir, max_distance, ViewMode::Perspective3D);
    if let Some(h) = hit {
        let block = inspect_block(ctx, dim, h.block_pos);
        RaycastReport {
            dimension: dim_slug(dim),
            origin: origin.to_array(),
            dir: dir.to_array(),
            hit: true,
            block_pos: Some(h.block_pos.to_array()),
            adjacent_pos: Some(h.adjacent_pos.to_array()),
            face: Some(format!("{:?}", h.face)),
            distance: Some(h.distance),
            block: Some(block),
        }
    } else {
        RaycastReport {
            dimension: dim_slug(dim),
            origin: origin.to_array(),
            dir: dir.to_array(),
            hit: false,
            block_pos: None,
            adjacent_pos: None,
            face: None,
            distance: None,
            block: None,
        }
    }
}

pub fn run_raycast_cli(args: &[String]) -> Result<(), String> {
    let mut cur = ArgCursor::new(args);
    let mut world_path: Option<String> = None;
    let mut dim = DimensionId::Overworld;
    let mut pos: Option<Vec3> = None;
    let mut look_at: Option<Vec3> = None;
    let mut yaw = 0.0f32;
    let mut pitch = 0.0f32;
    let mut fov = 70.0f32;
    let mut width = 1280u32;
    let mut height = 720u32;
    let mut pixel: Option<(f32, f32)> = None;
    let mut max_dist = 256.0f32;
    let mut json = false;

    while let Some(a) = cur.next() {
        match a {
            "-h" | "--help" => {
                println!(
                    "Usage: mcedit-cli raycast <world> --pos X,Y,Z (--look-at X,Y,Z | --yaw Y --pitch P) \
                     [--pixel U,V] [--width W] [--height H] [--fov F] [--max-dist D] [--dim ...] [--json]"
                );
                return Ok(());
            }
            "--dim" => dim = parse_dim(cur.next_value("--dim")?)?,
            "--pos" => pos = Some(parse_vec3(cur.next_value("--pos")?)?),
            "--look-at" => look_at = Some(parse_vec3(cur.next_value("--look-at")?)?),
            "--yaw" => yaw = cur.parse_next("--yaw")?,
            "--pitch" => pitch = cur.parse_next("--pitch")?,
            "--fov" => fov = cur.parse_next("--fov")?,
            "--width" => width = cur.parse_next("--width")?,
            "--height" => height = cur.parse_next("--height")?,
            "--pixel" => pixel = Some(parse_f32_pair(cur.next_value("--pixel")?)?),
            "--max-dist" => max_dist = cur.parse_next("--max-dist")?,
            "--json" => json = true,
            other if other.starts_with('-') => return Err(format!("unknown flag '{other}'")),
            other => {
                if world_path.is_some() {
                    return Err(format!("unexpected extra argument '{other}'"));
                }
                world_path = Some(other.to_string());
            }
        }
    }

    let path = world_path.ok_or("missing <world> path")?;
    let pos = pos.ok_or("`raycast` requires --pos X,Y,Z")?;
    let mut ctx = WorldContext::open(std::path::Path::new(&path))?;
    let rep = run_raycast_query(
        &mut ctx, dim, pos, look_at, yaw, pitch, fov, width, height, pixel, max_dist,
    );

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&rep).map_err(|e| e.to_string())?
        );
    } else if let (Some(bp), Some(face), Some(dist), Some(blk)) =
        (rep.block_pos, &rep.face, rep.distance, &rep.block)
    {
        println!(
            "Hit ({}, {}, {}) face={} dist={:.2} block={} ({})",
            bp[0], bp[1], bp[2], face, dist, blk.block, blk.display_name
        );
    } else {
        println!("No block hit within {max_dist:.1} blocks.");
    }
    Ok(())
}
