use crate::anvil::region::RegionFile;
use ahash::AHashMap;
use glam::DVec3;
use mcedit_core::{
    ChunkPos, DimensionId, FormatError, FormatResult, PlayerData, RepairReport, WorldMetadata,
};
use mcedit_nbt::{Compression, Endianness, NbtCompound, NbtList, NbtTag};
use parking_lot::{Mutex, RwLock};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) const VERSION_ANVIL: i32 = 19133;

pub(crate) type RegionCacheMap = AHashMap<(DimensionId, i32, i32), Arc<RwLock<RegionFile>>>;

/// Safe nibble extraction from a signed-byte NBT array (`Data` / `Add`), avoiding `unsafe` casts.
#[inline]
pub(crate) fn get_nibble_i8(buf: &[i8], idx: usize) -> u8 {
    let b = buf[idx >> 1] as u8;
    if (idx & 1) == 0 { b & 0x0F } else { b >> 4 }
}

/// Moves `NbtCompound` elements out of an owned `NbtList` without cloning.
pub(crate) fn extract_compounds(list: NbtList) -> Vec<NbtCompound> {
    list.into_items()
        .into_iter()
        .filter_map(|t| match t {
            NbtTag::Compound(c) => Some(c),
            _ => None,
        })
        .collect()
}

/// Wraps a slice of `NbtCompound`s into an `NbtList`.
pub(crate) fn compounds_to_nbt_list(items: &[NbtCompound]) -> FormatResult<NbtList> {
    Ok(NbtList::from_items(
        items.iter().cloned().map(NbtTag::Compound).collect(),
    )?)
}

pub(crate) fn resolve_world_dir(path: &Path) -> FormatResult<PathBuf> {
    if path.is_file()
        && path.file_name().and_then(|s| s.to_str()) == Some("level.dat")
        && let Some(parent) = path.parent()
    {
        return Ok(parent.to_path_buf());
    }
    if path.is_dir() {
        return Ok(path.to_path_buf());
    }
    Err(FormatError::UnsupportedFormat(path.display().to_string()))
}

pub(crate) fn parse_region_filename(fname: &str) -> Option<(i32, i32)> {
    let stem = fname.strip_prefix("r.")?.strip_suffix(".mca")?;
    let (rx_s, rz_s) = stem.split_once('.')?;
    Some((rx_s.parse().ok()?, rz_s.parse().ok()?))
}

pub(crate) fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub(crate) fn get_cached_region(
    cache: &RwLock<RegionCacheMap>,
    dim: DimensionId,
    rx: i32,
    rz: i32,
    rpath: PathBuf,
    create_if_missing: bool,
) -> FormatResult<Option<Arc<RwLock<RegionFile>>>> {
    let key = (dim, rx, rz);
    if let Some(rf) = cache.read().get(&key) {
        return Ok(Some(rf.clone()));
    }
    if !create_if_missing && !rpath.exists() {
        return Ok(None);
    }
    if create_if_missing && let Some(parent) = rpath.parent() {
        fs::create_dir_all(parent)?;
    }
    let rf = Arc::new(RwLock::new(RegionFile::open_or_create(&rpath)?));
    let mut cache_w = cache.write();
    Ok(Some(cache_w.entry(key).or_insert(rf).clone()))
}

pub(crate) fn read_cached_chunk_nbt(
    cache: &RwLock<RegionCacheMap>,
    dim: DimensionId,
    pos: ChunkPos,
    rpath: PathBuf,
) -> FormatResult<Option<Vec<u8>>> {
    let (rx, rz) = pos.region_pos();
    let Some(rf_arc) = get_cached_region(cache, dim, rx, rz, rpath, false)? else {
        return Ok(None);
    };
    let (lx, lz) = pos.region_local();
    rf_arc.read().read_chunk_nbt(lx, lz)
}

pub(crate) fn save_level_metadata(root: &Path, meta: &WorldMetadata) -> FormatResult<()> {
    let mut m = meta.clone();
    m.sync_to_nbt();
    mcedit_nbt::write_nbt_file(
        root.join("level.dat"),
        "",
        &m.raw_nbt,
        Endianness::Big,
        Compression::Gzip,
    )?;
    Ok(())
}

pub(crate) fn list_chunks_in_dir(rdir: &Path) -> FormatResult<Vec<ChunkPos>> {
    if !rdir.is_dir() {
        return Ok(Vec::new());
    }
    let mut chunks = Vec::new();
    for entry in fs::read_dir(rdir)?.flatten() {
        let path = entry.path();
        if let Some(fname) = path.file_name().and_then(|n| n.to_str())
            && let Some((rx, rz)) = parse_region_filename(fname)
        {
            match RegionFile::open_or_create(&path) {
                Ok(rf) => {
                    for (lx, lz) in rf.list_present() {
                        chunks.push(ChunkPos::new(rx * 32 + lx as i32, rz * 32 + lz as i32));
                    }
                }
                Err(e) => {
                    tracing::warn!("Skipping unreadable region {}: {e}", path.display());
                }
            }
        }
    }
    Ok(chunks)
}

pub(crate) fn list_regions_in_dir(rdir: &Path) -> FormatResult<Vec<(i32, i32)>> {
    if !rdir.is_dir() {
        return Ok(Vec::new());
    }
    let mut regs = Vec::new();
    for entry in fs::read_dir(rdir)?.flatten() {
        let path = entry.path();
        if let Some(fname) = path.file_name().and_then(|n| n.to_str())
            && let Some((rx, rz)) = parse_region_filename(fname)
        {
            regs.push((rx, rz));
        }
    }
    Ok(regs)
}

/// Reads optional `usercache.json` (vanilla/Spigot/Paper server) or `usernamecache.json` (Forge)
/// from the world directory or its parent server directory to map UUIDs to known player names.
fn load_save_username_map(root: &Path) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    let dirs: Vec<&Path> = std::iter::once(root).chain(root.parent()).collect();
    for dir in dirs {
        // Vanilla / Spigot / Paper `usercache.json`: [{"name":"Foo","uuid":"..."}]
        if let Ok(text) = fs::read_to_string(dir.join("usercache.json"))
            && let Ok(serde_json::Value::Array(arr)) = serde_json::from_str::<serde_json::Value>(&text)
        {
            for item in arr {
                if let (Some(uuid), Some(name)) = (
                    item.get("uuid").and_then(|v| v.as_str()),
                    item.get("name").and_then(|v| v.as_str()),
                ) && !name.trim().is_empty()
                {
                    map.entry(uuid.to_ascii_lowercase())
                        .or_insert_with(|| name.trim().to_string());
                }
            }
        }
        // Forge `usernamecache.json`: {"uuid":"Foo"}
        if let Ok(text) = fs::read_to_string(dir.join("usernamecache.json"))
            && let Ok(serde_json::Value::Object(obj)) = serde_json::from_str::<serde_json::Value>(&text)
        {
            for (uuid, val) in obj {
                if let Some(name) = val.as_str()
                    && !name.trim().is_empty()
                {
                    map.entry(uuid.to_ascii_lowercase())
                        .or_insert_with(|| name.trim().to_string());
                }
            }
        }
    }
    map
}

pub(crate) fn load_players_from_root(
    root: &Path,
    player_dirs: &[&str],
) -> FormatResult<Vec<PlayerData>> {
    let mut out = Vec::new();
    let known_names = load_save_username_map(root);
    let (_, level_nbt) = mcedit_nbt::read_nbt_file(root.join("level.dat"), Endianness::Big)?;

    // Minecraft 26.x stores `Data.singleplayer_uuid` (IntArray[4]) instead of embedding `Data.Player`
    let sp_uuid_26x: Option<String> = level_nbt
        .get_compound("Data")
        .and_then(|d| d.get_int_array("singleplayer_uuid"))
        .filter(|a| a.len() == 4)
        .map(|a| PlayerData::format_uuid_ints([a[0], a[1], a[2], a[3]]));

    if let Some(data) = level_nbt.get_compound("Data")
        && let Some(player_nbt) = data.get_compound("Player")
    {
        let mut p = PlayerData {
            id: "Player".to_string(),
            display_name: "Player (Singleplayer)".to_string(),
            is_singleplayer: true,
            dimension: DimensionId::Overworld,
            pos: DVec3::ZERO,
            rotation: [0.0, 0.0],
            raw_nbt: player_nbt.clone(),
            dirty: false,
        };
        p.sync_from_nbt();
        let resolved_name = p
            .embedded_name()
            .or_else(|| p.uuid_string().and_then(|u| known_names.get(&u).cloned()));
        if let Some(name) = resolved_name {
            p.display_name = format!("{name} (Singleplayer)");
        }
        out.push(p);
    }

    let mut seen_ids = std::collections::HashSet::new();
    for &dir_name in player_dirs {
        let pdir = root.join(dir_name);
        if !pdir.is_dir() {
            continue;
        }
        for entry in fs::read_dir(&pdir)?.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("dat") {
                match mcedit_nbt::read_nbt_file(&path, Endianness::Big) {
                    Ok((_, pnbt)) => {
                        let stem = path
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("unknown")
                            .to_string();
                        if !seen_ids.insert(stem.clone()) {
                            continue;
                        }
                        let mut p = PlayerData {
                            id: stem.clone(),
                            display_name: stem.clone(),
                            is_singleplayer: false,
                            dimension: DimensionId::Overworld,
                            pos: DVec3::ZERO,
                            rotation: [0.0, 0.0],
                            raw_nbt: pnbt,
                            dirty: false,
                        };
                        p.sync_from_nbt();
                        let uuid_opt = p.uuid_string();
                        let is_26x_sp = sp_uuid_26x.is_some()
                            && uuid_opt
                                .as_deref()
                                .is_some_and(|u| sp_uuid_26x.as_deref() == Some(u));
                        let found_name = p
                            .embedded_name()
                            .or_else(|| uuid_opt.as_ref().and_then(|u| known_names.get(u).cloned()));
                        p.display_name = match (found_name, is_26x_sp) {
                            (Some(name), true) => format!("{name} (Singleplayer)"),
                            (Some(name), false) => name,
                            (None, true) => format!("{stem} (Singleplayer)"),
                            (None, false) => stem,
                        };
                        out.push(p);
                    }
                    Err(e) => {
                        tracing::warn!("Skipping unreadable player file {}: {e}", path.display());
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| {
        b.is_singleplayer
            .cmp(&a.is_singleplayer)
            .then_with(|| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()))
    });
    Ok(out)
}

pub(crate) fn save_player_to_dir(pdir: &Path, player: &PlayerData) -> FormatResult<()> {
    if player.is_singleplayer {
        return Ok(());
    }
    fs::create_dir_all(pdir)?;
    let mut p = player.clone();
    p.sync_to_nbt();
    mcedit_nbt::write_nbt_file(
        pdir.join(format!("{}.dat", p.id)),
        "",
        &p.raw_nbt,
        Endianness::Big,
        Compression::Gzip,
    )?;
    Ok(())
}

pub(crate) fn delete_player_from_root(
    root: &Path,
    player_dirs: &[&str],
    id: &str,
) -> FormatResult<()> {
    for &dir_name in player_dirs {
        let path = root.join(dir_name).join(format!("{id}.dat"));
        if path.exists() {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

pub(crate) fn acquire_session_lock(
    root: &Path,
    session_timestamp: &Mutex<i64>,
) -> FormatResult<()> {
    let ts = now_millis();
    *session_timestamp.lock() = ts;
    fs::write(root.join("session.lock"), ts.to_be_bytes())?;
    Ok(())
}

pub(crate) fn check_session_lock(
    root: &Path,
    session_timestamp: &Mutex<i64>,
) -> FormatResult<bool> {
    let lock_path = root.join("session.lock");
    if !lock_path.exists() {
        return Ok(true);
    }
    let bytes = fs::read(&lock_path)?;
    if bytes.len() != 8 {
        return Ok(false);
    }
    let disk_ts = i64::from_be_bytes(bytes.try_into().unwrap());
    let expected = *session_timestamp.lock();
    Ok(expected == 0 || disk_ts == expected)
}

pub(crate) fn repair_region_dirs(dirs: &[PathBuf]) -> FormatResult<RepairReport> {
    let mut total = RepairReport::default();
    for dir in dirs {
        if !dir.is_dir() {
            continue;
        }
        for entry in fs::read_dir(dir)?.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("mca") {
                let rep = RegionFile::repair(&path)?;
                total.files_scanned += rep.files_scanned;
                total.files_repaired += rep.files_repaired;
                total.chunks_recovered += rep.chunks_recovered;
                total.chunks_lost += rep.chunks_lost;
            }
        }
    }
    Ok(total)
}
