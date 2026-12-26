use ahash::AHashMap;
use directories::ProjectDirs;
use image::{RgbaImage, imageops::FilterType};
use mcedit_core::DynamicBlockVisual;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

pub const MOJANG_MANIFEST_URL: &str =
    "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
pub const OLD_TEXTURES_VERSION: &str = "1.12.2";

/// Returns the shared local cache directory for downloaded Mojang assets
/// (shared automatically between `mcedit-rs` GUI and `mcedit-cli`).
pub fn default_mc_assets_dir() -> PathBuf {
    ProjectDirs::from("net", "mcedit-unified", "mcedit-rs")
        .map(|p| p.data_local_dir().join("mc_assets"))
        .unwrap_or_else(|| std::env::temp_dir().join("mcedit-mc-assets"))
}

/// Persisted metadata describing which official Minecraft asset archives are installed locally.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InstalledMcAssets {
    pub modern_version: Option<String>,
    pub modern_archive: Option<String>,
    pub has_old_1122: bool,
    pub old_archive: Option<String>,
}

impl InstalledMcAssets {
    pub fn manifest_path(dir: &Path) -> PathBuf {
        dir.join("manifest.json")
    }

    pub fn load(dir: &Path) -> Self {
        let p = Self::manifest_path(dir);
        fs::read_to_string(&p)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> Result<(), String> {
        fs::create_dir_all(dir)
            .map_err(|e| format!("failed to create assets cache dir {}: {e}", dir.display()))?;
        let text = serde_json::to_string_pretty(self)
            .map_err(|e| format!("failed to serialize assets manifest: {e}"))?;
        fs::write(Self::manifest_path(dir), text)
            .map_err(|e| format!("failed to write assets manifest: {e}"))
    }

    pub fn modern_archive_path(&self, dir: &Path) -> Option<PathBuf> {
        let name = self.modern_archive.as_deref()?;
        let p = dir.join(name);
        p.is_file().then_some(p)
    }

    pub fn old_archive_path(&self, dir: &Path) -> Option<PathBuf> {
        if !self.has_old_1122 {
            return None;
        }
        let name = self.old_archive.as_deref()?;
        let p = dir.join(name);
        p.is_file().then_some(p)
    }

    pub fn has_modern(&self, dir: &Path) -> bool {
        self.modern_archive_path(dir).is_some()
    }

    pub fn has_old(&self, dir: &Path) -> bool {
        self.old_archive_path(dir).is_some()
    }
}

/// Removes all cached Mojang asset archives and manifest from `dir`.
pub fn clear_mc_assets_cache(dir: &Path) -> Result<(), String> {
    if dir.exists() {
        fs::remove_dir_all(dir)
            .map_err(|e| format!("failed to clear assets cache {}: {e}", dir.display()))?;
    }
    Ok(())
}

/// Summary of the latest release version & download metadata from Mojang's manifest.
#[derive(Debug, Clone)]
pub struct RemoteVersionInfo {
    pub latest_release: String,
    pub modern_meta_url: String,
    pub old_1122_meta_url: Option<String>,
}

/// Live progress update reported during Mojang asset downloads & extraction.
#[derive(Debug, Clone)]
pub struct DownloadProgress {
    pub stage: String,
    pub bytes_done: u64,
    pub bytes_total: u64,
}

impl DownloadProgress {
    pub fn fraction(&self) -> f32 {
        if self.bytes_total == 0 {
            0.0
        } else {
            (self.bytes_done as f32 / self.bytes_total as f32).clamp(0.0, 1.0)
        }
    }
}

#[derive(Deserialize)]
struct MojangManifest {
    latest: MojangLatest,
    versions: Vec<MojangVersionEntry>,
}

#[derive(Deserialize)]
struct MojangLatest {
    release: String,
}

#[derive(Deserialize)]
struct MojangVersionEntry {
    id: String,
    url: String,
}

#[derive(Deserialize)]
struct VersionMetaJson {
    downloads: VersionDownloads,
}

#[derive(Deserialize)]
struct VersionDownloads {
    client: ClientDownloadInfo,
}

#[derive(Deserialize)]
struct ClientDownloadInfo {
    url: String,
    #[serde(default)]
    size: u64,
}

/// Fetches Mojang's official `version_manifest_v2.json` to discover the latest release & 1.12.2 metadata URLs.
pub fn fetch_manifest_info() -> Result<RemoteVersionInfo, String> {
    let mut resp = ureq::get(MOJANG_MANIFEST_URL)
        .call()
        .map_err(|e| format!("failed to fetch Mojang version manifest: {e}"))?;
    let body = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("failed to read Mojang version manifest: {e}"))?;
    let manifest: MojangManifest = serde_json::from_str(&body)
        .map_err(|e| format!("failed to parse Mojang version manifest: {e}"))?;

    let latest = manifest.latest.release;
    let modern_meta_url = manifest
        .versions
        .iter()
        .find(|v| v.id == latest)
        .map(|v| v.url.clone())
        .ok_or_else(|| format!("latest release '{latest}' missing from Mojang manifest"))?;
    let old_1122_meta_url = manifest
        .versions
        .iter()
        .find(|v| v.id == OLD_TEXTURES_VERSION)
        .map(|v| v.url.clone());

    Ok(RemoteVersionInfo {
        latest_release: latest,
        modern_meta_url,
        old_1122_meta_url,
    })
}

fn fetch_client_download_info(meta_url: &str) -> Result<ClientDownloadInfo, String> {
    let mut resp = ureq::get(meta_url)
        .call()
        .map_err(|e| format!("failed to fetch version metadata: {e}"))?;
    let body = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("failed to read version metadata: {e}"))?;
    let meta: VersionMetaJson = serde_json::from_str(&body)
        .map_err(|e| format!("failed to parse version metadata: {e}"))?;
    Ok(meta.downloads.client)
}

fn stream_download_to_file(
    url: &str,
    expected_size: u64,
    dest: &Path,
    stage: &str,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(DownloadProgress),
) -> Result<(), String> {
    let mut resp = ureq::get(url)
        .call()
        .map_err(|e| format!("failed to start download ({stage}): {e}"))?;
    let total = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(expected_size);

    let mut file = File::create(dest)
        .map_err(|e| format!("failed to create temp file {}: {e}", dest.display()))?;
    let mut reader = resp.body_mut().as_reader();
    let mut buf = [0u8; 64 * 1024];
    let mut done = 0u64;
    on_progress(DownloadProgress {
        stage: stage.to_string(),
        bytes_done: 0,
        bytes_total: total,
    });

    loop {
        if cancel.load(Ordering::Relaxed) {
            drop(file);
            let _ = fs::remove_file(dest);
            return Err("Download cancelled".to_string());
        }
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("download read error ({stage}): {e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| format!("failed to write temp download: {e}"))?;
        done += n as u64;
        on_progress(DownloadProgress {
            stage: stage.to_string(),
            bytes_done: done,
            bytes_total: total.max(done),
        });
    }
    file.flush()
        .map_err(|e| format!("failed to flush downloaded jar: {e}"))?;
    Ok(())
}

/// Extracts ONLY the needed Minecraft block/model/texture/lang/entity assets from a downloaded
/// Mojang `client.jar` into a compact cached `.zip` (~3–5 MB instead of ~43 MB).
pub fn repack_client_jar_to_asset_zip(
    jar_path: &Path,
    out_zip_path: &Path,
    is_old_1122: bool,
) -> Result<usize, String> {
    let src_file = File::open(jar_path)
        .map_err(|e| format!("failed to open jar {}: {e}", jar_path.display()))?;
    let mut src = ZipArchive::new(src_file)
        .map_err(|e| format!("failed to open jar archive {}: {e}", jar_path.display()))?;

    if let Some(parent) = out_zip_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create cache dir {}: {e}", parent.display()))?;
    }
    let tmp_out = out_zip_path.with_extension("zip.tmp");
    let dst_file = File::create(&tmp_out)
        .map_err(|e| format!("failed to create output zip {}: {e}", tmp_out.display()))?;
    let mut dst = ZipWriter::new(dst_file);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    let mut copied = 0usize;
    let mut buf = Vec::new();
    for i in 0..src.len() {
        let mut entry = src
            .by_index(i)
            .map_err(|e| format!("zip read error at index {i}: {e}"))?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        let keep = if is_old_1122 {
            (name.starts_with("assets/minecraft/textures/blocks/") && name.ends_with(".png"))
                || (name.starts_with("assets/minecraft/textures/entity/") && name.ends_with(".png"))
        } else {
            (name.starts_with("assets/minecraft/blockstates/") && name.ends_with(".json"))
                || (name.starts_with("assets/minecraft/models/block/") && name.ends_with(".json"))
                || (name.starts_with("assets/minecraft/textures/block/") && name.ends_with(".png"))
                || (name.starts_with("assets/minecraft/textures/entity/") && name.ends_with(".png"))
                || name == "assets/minecraft/lang/en_us.json"
                || name == "assets/minecraft/textures/item/barrier.png"
                || name == "assets/minecraft/textures/item/structure_void.png"
                || name == "assets/minecraft/textures/item/light.png"
        };
        if !keep {
            continue;
        }
        buf.clear();
        entry
            .read_to_end(&mut buf)
            .map_err(|e| format!("failed to read jar entry {name}: {e}"))?;
        dst.start_file(&name, opts)
            .map_err(|e| format!("failed to write zip entry {name}: {e}"))?;
        dst.write_all(&buf)
            .map_err(|e| format!("failed to write zip payload {name}: {e}"))?;
        copied += 1;
    }

    dst.finish()
        .map_err(|e| format!("failed to finalize asset zip: {e}"))?;
    fs::rename(&tmp_out, out_zip_path).map_err(|e| {
        format!(
            "failed to move asset zip into place {}: {e}",
            out_zip_path.display()
        )
    })?;
    Ok(copied)
}

/// Downloads the latest official Minecraft release `client.jar`, extracts its block/entity assets
/// into `cache_dir`, and updates `manifest.json`.
pub fn download_and_install_modern_assets(
    cache_dir: &Path,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(DownloadProgress),
) -> Result<InstalledMcAssets, String> {
    fs::create_dir_all(cache_dir)
        .map_err(|e| format!("failed to create cache dir {}: {e}", cache_dir.display()))?;

    on_progress(DownloadProgress {
        stage: "Checking latest Minecraft version...".to_string(),
        bytes_done: 0,
        bytes_total: 0,
    });
    let info = fetch_manifest_info()?;
    if cancel.load(Ordering::Relaxed) {
        return Err("Download cancelled".to_string());
    }

    let ver = &info.latest_release;
    on_progress(DownloadProgress {
        stage: format!("Fetching Minecraft {ver} metadata..."),
        bytes_done: 0,
        bytes_total: 0,
    });
    let client_dl = fetch_client_download_info(&info.modern_meta_url)?;
    if cancel.load(Ordering::Relaxed) {
        return Err("Download cancelled".to_string());
    }

    let tmp_jar = cache_dir.join(format!(".tmp-modern-{ver}.jar"));
    let stage = format!("Downloading Minecraft {ver} assets...");
    stream_download_to_file(
        &client_dl.url,
        client_dl.size,
        &tmp_jar,
        &stage,
        cancel,
        on_progress,
    )?;

    on_progress(DownloadProgress {
        stage: format!("Extracting Minecraft {ver} textures & models..."),
        bytes_done: 1,
        bytes_total: 1,
    });
    let archive_name = format!("modern-{ver}.zip");
    let out_zip = cache_dir.join(&archive_name);
    let repack_res = repack_client_jar_to_asset_zip(&tmp_jar, &out_zip, false);
    let _ = fs::remove_file(&tmp_jar);
    repack_res?;

    // Clean up any older `modern-*.zip` archives
    if let Ok(entries) = fs::read_dir(cache_dir) {
        for entry in entries.flatten() {
            let fname = entry.file_name();
            let s = fname.to_string_lossy();
            if s.starts_with("modern-") && s.ends_with(".zip") && s != archive_name {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    let mut installed = InstalledMcAssets::load(cache_dir);
    installed.modern_version = Some(ver.clone());
    installed.modern_archive = Some(archive_name);
    installed.save(cache_dir)?;
    Ok(installed)
}

/// Downloads the official Minecraft `1.12.2` `client.jar`, extracts its classic textures into
/// `cache_dir/old-1.12.2.zip`, and updates `manifest.json`.
pub fn download_and_install_old_1122_assets(
    cache_dir: &Path,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(DownloadProgress),
) -> Result<InstalledMcAssets, String> {
    fs::create_dir_all(cache_dir)
        .map_err(|e| format!("failed to create cache dir {}: {e}", cache_dir.display()))?;

    on_progress(DownloadProgress {
        stage: "Fetching Minecraft 1.12.2 metadata...".to_string(),
        bytes_done: 0,
        bytes_total: 0,
    });
    let info = fetch_manifest_info()?;
    let old_url = info
        .old_1122_meta_url
        .ok_or_else(|| "Minecraft 1.12.2 entry missing from Mojang manifest".to_string())?;
    let client_dl = fetch_client_download_info(&old_url)?;
    if cancel.load(Ordering::Relaxed) {
        return Err("Download cancelled".to_string());
    }

    let tmp_jar = cache_dir.join(".tmp-old-1.12.2.jar");
    stream_download_to_file(
        &client_dl.url,
        client_dl.size,
        &tmp_jar,
        "Downloading Old Textures (1.12.2)...",
        cancel,
        on_progress,
    )?;

    on_progress(DownloadProgress {
        stage: "Extracting 1.12.2 textures...".to_string(),
        bytes_done: 1,
        bytes_total: 1,
    });
    let archive_name = "old-1.12.2.zip".to_string();
    let out_zip = cache_dir.join(&archive_name);
    let repack_res = repack_client_jar_to_asset_zip(&tmp_jar, &out_zip, true);
    let _ = fs::remove_file(&tmp_jar);
    repack_res?;

    let mut installed = InstalledMcAssets::load(cache_dir);
    installed.has_old_1122 = true;
    installed.old_archive = Some(archive_name);
    installed.save(cache_dir)?;
    Ok(installed)
}

// ---------------------------------------------------------------------------
// Dynamic JAR / Asset-Archive Parser & 64x64 Atlas Builder
// ---------------------------------------------------------------------------

/// Result of building a dynamic 64x64 atlas from a Mojang asset archive (or raw `client.jar`).
pub struct DynamicJarAtlas {
    pub rgba: RgbaImage,
    pub visuals: AHashMap<String, DynamicBlockVisual>,
}

/// Builds a complete `1024x1024` (64x64 tile) atlas and per-block `DynamicBlockVisual` table
/// from a modern Mojang asset archive (or raw `client.jar`), with optional 1.12.2 Old Textures
/// overlay and optional user custom Resource Pack overlay.
pub fn build_dynamic_atlas_from_archive(
    modern_archive: &Path,
    old_1122_archive: Option<&Path>,
    custom_pack: Option<&Path>,
    atlas_size: u32,
    tile_size: u32,
    grid_dim: u32,
    clear_glass_border_tile: [u8; 2],
) -> Result<DynamicJarAtlas, String> {
    let file = File::open(modern_archive)
        .map_err(|e| format!("failed to open modern archive {}: {e}", modern_archive.display()))?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| format!("failed to parse modern archive {}: {e}", modern_archive.display()))?;

    // 1. Read textures, models, blockstates, and en_us lang from modern archive
    let mut textures: BTreeMap<String, RgbaImage> = BTreeMap::new();
    let mut models: HashMap<String, Value> = HashMap::new();
    let mut blockstates: BTreeMap<String, Value> = BTreeMap::new();
    let mut lang_names: HashMap<String, String> = HashMap::new();
    let mut chest_entities: HashMap<String, RgbaImage> = HashMap::new();
    let mut head_entities: HashMap<String, RgbaImage> = HashMap::new();

    let mut buf = Vec::new();
    for i in 0..archive.len() {
        let Ok(mut entry) = archive.by_index(i) else {
            continue;
        };
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();

        if let Some(stem) = name
            .strip_prefix("assets/minecraft/textures/block/")
            .and_then(|s| s.strip_suffix(".png"))
        {
            if !stem.contains('/') {
                buf.clear();
                if entry.read_to_end(&mut buf).is_ok()
                    && let Ok(img) = image::load_from_memory(&buf)
                {
                    textures.insert(format!("block/{stem}"), normalize_tile(img.to_rgba8(), tile_size));
                }
            }
        } else if matches!(
            name.as_str(),
            "assets/minecraft/textures/item/barrier.png"
                | "assets/minecraft/textures/item/structure_void.png"
                | "assets/minecraft/textures/item/light.png"
        ) {
            if let Some(stem) = name
                .strip_prefix("assets/minecraft/textures/item/")
                .and_then(|s| s.strip_suffix(".png"))
            {
                buf.clear();
                if entry.read_to_end(&mut buf).is_ok()
                    && let Ok(img) = image::load_from_memory(&buf)
                {
                    textures.insert(format!("item/{stem}"), normalize_tile(img.to_rgba8(), tile_size));
                }
            }
        } else if let Some(stem) = name
            .strip_prefix("assets/minecraft/textures/entity/chest/")
            .and_then(|s| s.strip_suffix(".png"))
            && !stem.contains('/')
        {
            buf.clear();
            if entry.read_to_end(&mut buf).is_ok()
                && let Ok(img) = image::load_from_memory(&buf)
            {
                chest_entities.insert(stem.to_string(), img.to_rgba8());
            }
        } else if let Some(head_kind) = match_head_entity_path(&name) {
            buf.clear();
            if entry.read_to_end(&mut buf).is_ok()
                && let Ok(img) = image::load_from_memory(&buf)
            {
                head_entities.insert(head_kind.to_string(), img.to_rgba8());
            }
        } else if let Some(mname) = name
            .strip_prefix("assets/minecraft/models/block/")
            .and_then(|s| s.strip_suffix(".json"))
        {
            buf.clear();
            if entry.read_to_end(&mut buf).is_ok()
                && let Ok(val) = serde_json::from_slice::<Value>(&buf)
            {
                models.insert(mname.to_string(), val);
            }
        } else if let Some(bname) = name
            .strip_prefix("assets/minecraft/blockstates/")
            .and_then(|s| s.strip_suffix(".json"))
        {
            buf.clear();
            if entry.read_to_end(&mut buf).is_ok()
                && let Ok(val) = serde_json::from_slice::<Value>(&buf)
            {
                blockstates.insert(bname.to_string(), val);
            }
        } else if name == "assets/minecraft/lang/en_us.json" {
            buf.clear();
            if entry.read_to_end(&mut buf).is_ok()
                && let Ok(map) = serde_json::from_slice::<HashMap<String, String>>(&buf)
            {
                for (k, v) in map {
                    if let Some(slug) = k.strip_prefix("block.minecraft.") {
                        lang_names.insert(slug.to_string(), v);
                    }
                }
            }
        }
    }

    if textures.is_empty() {
        return Err("modern asset archive contained no block textures".to_string());
    }

    // 2. Overlay 1.12.2 Old Textures (classic Programmer Art look for <=1.12.2 blocks)
    if let Some(old_path) = old_1122_archive {
        overlay_old_1122_textures(
            old_path,
            tile_size,
            &mut textures,
            &mut chest_entities,
            &mut head_entities,
        );
    }

    // 3. Overlay user custom resource pack if configured (supports both modern `block/` and legacy `blocks/`)
    if let Some(pack_path) = custom_pack {
        overlay_custom_resource_pack(pack_path, tile_size, &mut textures, &mut head_entities);
    }

    // 4. Composite authentic grass_block_side_overlay onto grass_block_side & tint grayscale water
    composite_grass_side_overlay(&mut textures);
    tint_grayscale_water(&mut textures);
    synthesize_chest_tiles(&chest_entities, tile_size, &mut textures);
    synthesize_head_tiles(&head_entities, tile_size, &mut textures);

    // 5. Pack every texture into the 64x64 (4096-slot) RGBA atlas image
    let mut rgba = RgbaImage::new(atlas_size, atlas_size);
    paint_missing_checkerboard(&mut rgba, 0, 21, tile_size);
    paint_special_block_tile(&mut rgba, 1, 21, tile_size);
    fill_tile(
        &mut rgba,
        clear_glass_border_tile[0] as u32,
        clear_glass_border_tile[1] as u32,
        tile_size,
        [255, 255, 255, 255],
    );

    let mut key_to_slot: HashMap<String, [u8; 2]> = HashMap::with_capacity(textures.len());
    let mut key_stats: HashMap<String, ([u8; 3], bool, bool)> = HashMap::with_capacity(textures.len());
    let mut next_slot = 0u32;
    let total_slots = grid_dim * grid_dim;

    for (key, tile_img) in &textures {
        let slot = loop {
            if next_slot >= total_slots {
                break None;
            }
            let tx = (next_slot % grid_dim) as u8;
            let ty = (next_slot / grid_dim) as u8;
            next_slot += 1;
            if [tx, ty] == [0, 21] || [tx, ty] == [1, 21] || [tx, ty] == clear_glass_border_tile {
                continue;
            }
            break Some([tx, ty]);
        };
        let Some(slot) = slot else {
            break;
        };
        let px = (slot[0] as u32) * tile_size;
        let py = (slot[1] as u32) * tile_size;
        image::imageops::replace(&mut rgba, tile_img, px as i64, py as i64);
        key_stats.insert(key.clone(), analyze_tile_pixels(tile_img));
        key_to_slot.insert(key.clone(), slot);
    }

    // 6. Resolve every blockstate's 6 faces from its model + parent chain
    let mut visuals: AHashMap<String, DynamicBlockVisual> =
        AHashMap::with_capacity(blockstates.len() + 8);
    let mut model_cache: HashMap<String, HashMap<String, String>> = HashMap::new();

    for (bname, bs) in &blockstates {
        if matches!(bname.as_str(), "air" | "cave_air" | "void_air") {
            continue;
        }
        // Skulls & mob/player heads: map to their actual 6-face entity skin textures extracted
        // from `textures/entity/` (never soul_sand, and never unknown `?`). If an entity skin
        // is missing, fall back to the distinct MCEdit Special Block tile `[1, 21]`.
        if let Some(kind) = skull_or_head_kind(bname) {
            let face_tiles = head_face_tiles(kind, &key_to_slot).unwrap_or([[1, 21]; 6]);
            let front_key = format!("entity_head/{kind}_front");
            let map_color = key_stats
                .get(&front_key)
                .map(|s| s.0)
                .unwrap_or([180, 150, 130]);
            visuals.insert(
                bname.clone(),
                DynamicBlockVisual {
                    name: bname.clone(),
                    display_name: lang_names.get(bname).cloned(),
                    face_tiles,
                    map_color,
                    is_translucent: false,
                    is_alpha_cutout: false,
                },
            );
            continue;
        }
        // Banners only specify `particle: oak_planks` in Mojang's model JSON; give them their actual
        // colored wool cloth texture on side faces + oak planks on top/bottom for the wooden pole/crossbar!
        if let Some(color_prefix) = bname
            .strip_suffix("_wall_banner")
            .or_else(|| bname.strip_suffix("_banner"))
        {
            let wool_key = format!("block/{color_prefix}_wool");
            let wood_key = "block/oak_planks";
            if let Some(&wool_slot) = key_to_slot.get(&wool_key) {
                let wood_slot = key_to_slot.get(wood_key).copied().unwrap_or(wool_slot);
                let (map_color, _, _) = key_stats
                    .get(&wool_key)
                    .copied()
                    .unwrap_or(([230, 230, 230], false, false));
                visuals.insert(
                    bname.clone(),
                    DynamicBlockVisual {
                        name: bname.clone(),
                        display_name: lang_names.get(bname).cloned(),
                        face_tiles: [wool_slot, wool_slot, wood_slot, wood_slot, wool_slot, wool_slot],
                        map_color,
                        is_translucent: false,
                        is_alpha_cutout: true,
                    },
                );
                continue;
            }
        }
        // Special chest overrides using extracted entity chest textures
        if let Some((front_k, side_k, top_k)) = chest_texture_keys(bname, &key_to_slot) {
            let f_slot = key_to_slot[front_k];
            let s_slot = key_to_slot[side_k];
            let t_slot = key_to_slot[top_k];
            let (map_color, is_tr, is_cut) = key_stats[front_k];
            visuals.insert(
                bname.clone(),
                DynamicBlockVisual {
                    name: bname.clone(),
                    display_name: lang_names.get(bname).cloned(),
                    // [East, West, Up, Down, South, North]
                    face_tiles: [s_slot, s_slot, t_slot, t_slot, s_slot, f_slot],
                    map_color,
                    is_translucent: is_tr,
                    is_alpha_cutout: is_cut,
                },
            );
            continue;
        }

        let Some(model_ref) = pick_representative_model(bs) else {
            continue;
        };
        let mname = strip_mc_prefix(&model_ref)
            .strip_prefix("block/")
            .unwrap_or(strip_mc_prefix(&model_ref));
        let resolved = resolve_model_textures(mname, &models, &mut model_cache, 0);

        let Some((face_keys, force_translucent)) =
            resolve_six_face_keys(&resolved, &key_to_slot, mname, &models)
        else {
            continue;
        };

        let face_tiles = [
            key_to_slot[&face_keys[0]],
            key_to_slot[&face_keys[1]],
            key_to_slot[&face_keys[2]],
            key_to_slot[&face_keys[3]],
            key_to_slot[&face_keys[4]],
            key_to_slot[&face_keys[5]],
        ];
        // Pick primary color stats from Up face (or North if different)
        let (map_color, stats_tr, stats_cut) = key_stats
            .get(&face_keys[2])
            .copied()
            .unwrap_or(([128, 128, 128], false, false));

        visuals.insert(
            bname.clone(),
            DynamicBlockVisual {
                name: bname.clone(),
                display_name: lang_names.get(bname).cloned(),
                face_tiles,
                map_color,
                is_translucent: force_translucent || stats_tr,
                is_alpha_cutout: stats_cut,
            },
        );
    }

    Ok(DynamicJarAtlas { rgba, visuals })
}

fn normalize_tile(img: RgbaImage, tile_size: u32) -> RgbaImage {
    let cropped = if img.height() > img.width() && img.width() > 0 {
        image::imageops::crop_imm(&img, 0, 0, img.width(), img.width()).to_image()
    } else {
        img
    };
    if cropped.width() == tile_size && cropped.height() == tile_size {
        cropped
    } else {
        image::imageops::resize(&cropped, tile_size, tile_size, FilterType::Nearest)
    }
}

fn overlay_old_1122_textures(
    old_path: &Path,
    tile_size: u32,
    textures: &mut BTreeMap<String, RgbaImage>,
    chest_entities: &mut HashMap<String, RgbaImage>,
    head_entities: &mut HashMap<String, RgbaImage>,
) {
    let Ok(file) = File::open(old_path) else {
        return;
    };
    let Ok(mut archive) = ZipArchive::new(file) else {
        return;
    };
    let mut buf = Vec::new();
    for i in 0..archive.len() {
        let Ok(mut entry) = archive.by_index(i) else {
            continue;
        };
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        if let Some(old_stem) = name
            .strip_prefix("assets/minecraft/textures/blocks/")
            .and_then(|s| s.strip_suffix(".png"))
        {
            if old_stem.contains('/') {
                continue;
            }
            buf.clear();
            if entry.read_to_end(&mut buf).is_ok()
                && let Ok(img) = image::load_from_memory(&buf)
            {
                let norm = normalize_tile(img.to_rgba8(), tile_size);
                for modern_stem in map_1122_stem_to_modern(old_stem) {
                    textures.insert(format!("block/{modern_stem}"), norm.clone());
                }
            }
        } else if let Some(stem) = name
            .strip_prefix("assets/minecraft/textures/entity/chest/")
            .and_then(|s| s.strip_suffix(".png"))
            && !stem.contains('/')
        {
            buf.clear();
            if entry.read_to_end(&mut buf).is_ok()
                && let Ok(img) = image::load_from_memory(&buf)
            {
                chest_entities.insert(stem.to_string(), img.to_rgba8());
            }
        } else if let Some(head_kind) = match_head_entity_path(&name) {
            buf.clear();
            if entry.read_to_end(&mut buf).is_ok()
                && let Ok(img) = image::load_from_memory(&buf)
            {
                head_entities.insert(head_kind.to_string(), img.to_rgba8());
            }
        }
    }
}

fn overlay_custom_resource_pack(
    pack_path: &Path,
    tile_size: u32,
    textures: &mut BTreeMap<String, RgbaImage>,
    head_entities: &mut HashMap<String, RgbaImage>,
) {
    let mut insert_stem = |stem: &str, is_legacy_dir: bool, img: RgbaImage| {
        let norm = normalize_tile(img, tile_size);
        if is_legacy_dir {
            for modern_stem in map_1122_stem_to_modern(stem) {
                textures.insert(format!("block/{modern_stem}"), norm.clone());
            }
        } else {
            textures.insert(format!("block/{stem}"), norm);
        }
    };

    if pack_path.is_dir() {
        let root = find_pack_assets_root(pack_path);
        for (sub, is_legacy) in [
            ("assets/minecraft/textures/blocks", true),
            ("assets/minecraft/textures/block", false),
        ] {
            let dir = root.join(sub);
            if let Ok(entries) = fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.extension().and_then(|e| e.to_str()) == Some("png")
                        && let Some(stem) = p.file_stem().and_then(|s| s.to_str())
                        && let Ok(img) = image::open(&p)
                    {
                        insert_stem(stem, is_legacy, img.to_rgba8());
                    }
                }
            }
        }
        for (rel, kind) in HEAD_ENTITY_PATHS {
            let p = root.join(rel);
            if p.is_file()
                && let Ok(img) = image::open(&p)
            {
                head_entities.insert((*kind).to_string(), img.to_rgba8());
            }
        }
    } else if pack_path.is_file()
        && let Ok(file) = File::open(pack_path)
        && let Ok(mut archive) = ZipArchive::new(file)
    {
        let mut buf = Vec::new();
        // Apply legacy `blocks/` first, then modern `block/` so modern wins if a pack has both.
        // Also supports packs wrapped in a single top-level directory inside the zip.
        for pass_legacy in [true, false] {
            let marker = if pass_legacy {
                "assets/minecraft/textures/blocks/"
            } else {
                "assets/minecraft/textures/block/"
            };
            for i in 0..archive.len() {
                let Ok(mut entry) = archive.by_index(i) else {
                    continue;
                };
                if entry.is_dir() {
                    continue;
                }
                let name = entry.name().to_string();
                if !pass_legacy
                    && let Some(idx) = name.find("assets/minecraft/textures/entity/")
                    && let Some(head_kind) = match_head_entity_path(&name[idx..])
                {
                    buf.clear();
                    if entry.read_to_end(&mut buf).is_ok()
                        && let Ok(img) = image::load_from_memory(&buf)
                    {
                        head_entities.insert(head_kind.to_string(), img.to_rgba8());
                    }
                    continue;
                }
                let Some(pos) = name.find(marker) else {
                    continue;
                };
                let rest = &name[pos + marker.len()..];
                let Some(stem) = rest.strip_suffix(".png") else {
                    continue;
                };
                if stem.contains('/') {
                    continue;
                }
                buf.clear();
                if entry.read_to_end(&mut buf).is_ok()
                    && let Ok(img) = image::load_from_memory(&buf)
                {
                    insert_stem(stem, pass_legacy, img.to_rgba8());
                }
            }
        }
    }
}

fn find_pack_assets_root(dir: &Path) -> PathBuf {
    if dir.join("assets").is_dir() {
        return dir.to_path_buf();
    }
    if let Ok(entries) = fs::read_dir(dir) {
        let subdirs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        if subdirs.len() == 1 && subdirs[0].join("assets").is_dir() {
            return subdirs[0].clone();
        }
    }
    dir.to_path_buf()
}

fn composite_grass_side_overlay(textures: &mut BTreeMap<String, RgbaImage>) {
    let Some(overlay) = textures.get("block/grass_block_side_overlay").cloned() else {
        return;
    };
    let Some(side) = textures.get_mut("block/grass_block_side") else {
        return;
    };
    let tint = [0.47f32, 0.75, 0.35];
    let w = side.width().min(overlay.width());
    let h = side.height().min(overlay.height());
    for y in 0..h {
        for x in 0..w {
            let ov = overlay.get_pixel(x, y).0;
            if ov[3] >= 128 {
                let dst = side.get_pixel_mut(x, y);
                dst.0 = [
                    (ov[0] as f32 * tint[0]).clamp(0.0, 255.0) as u8,
                    (ov[1] as f32 * tint[1]).clamp(0.0, 255.0) as u8,
                    (ov[2] as f32 * tint[2]).clamp(0.0, 255.0) as u8,
                    255,
                ];
            }
        }
    }
}

fn tint_grayscale_water(textures: &mut BTreeMap<String, RgbaImage>) {
    for key in ["block/water_still", "block/water_flow"] {
        let Some(img) = textures.get_mut(key) else {
            continue;
        };
        // Check if texture is grayscale (modern MC water_still is neutral gray, tinted per biome)
        let mut r_sum = 0u64;
        let mut b_sum = 0u64;
        let mut cnt = 0u64;
        for p in img.pixels() {
            if p.0[3] > 16 {
                r_sum += p.0[0] as u64;
                b_sum += p.0[2] as u64;
                cnt += 1;
            }
        }
        if cnt == 0 {
            continue;
        }
        let r_avg = r_sum / cnt;
        let b_avg = b_sum / cnt;
        if b_avg <= r_avg + 24 {
            // Apply classic Plains water tint (#3F76E4)
            for p in img.pixels_mut() {
                p.0[0] = ((p.0[0] as f32) * 0.25).clamp(0.0, 255.0) as u8;
                p.0[1] = ((p.0[1] as f32) * 0.48).clamp(0.0, 255.0) as u8;
                p.0[2] = ((p.0[2] as f32) * 0.92).clamp(0.0, 255.0) as u8;
            }
        }
    }
}

fn synthesize_chest_tiles(
    chest_entities: &HashMap<String, RgbaImage>,
    tile_size: u32,
    textures: &mut BTreeMap<String, RgbaImage>,
) {
    // Standard 64x64 Minecraft single-chest entity UV layout:
    // Top lid: (14, 0, 14x14), Front: lid(14, 14, 14x5) + body(14, 33, 14x10), Side: (0, 14, 14x5) + (0, 33, 14x10)
    for (name, img) in chest_entities {
        if img.width() < 64 || img.height() < 64 {
            continue;
        }
        let sx = img.width() / 64;
        let sy = img.height() / 64;
        let top = image::imageops::crop_imm(img, 14 * sx, 0, 14 * sx, 14 * sy).to_image();

        let mut front = RgbaImage::new(14 * sx, 14 * sy);
        let f_lid = image::imageops::crop_imm(img, 14 * sx, 14 * sy, 14 * sx, 5 * sy).to_image();
        let f_body = image::imageops::crop_imm(img, 14 * sx, 33 * sy, 14 * sx, 9 * sy).to_image();
        image::imageops::replace(&mut front, &f_lid, 0, 0);
        image::imageops::replace(&mut front, &f_body, 0, (5 * sy) as i64);
        // Subtle clasp in the upper middle of the chest front
        let cx = 6 * sx;
        let cy = 3 * sy;
        let latch = image::imageops::crop_imm(img, sx, sy, 2 * sx, 4 * sy).to_image();
        image::imageops::overlay(&mut front, &latch, cx as i64, cy as i64);

        let mut side = RgbaImage::new(14 * sx, 14 * sy);
        let s_lid = image::imageops::crop_imm(img, 0, 14 * sy, 14 * sx, 5 * sy).to_image();
        let s_body = image::imageops::crop_imm(img, 0, 33 * sy, 14 * sx, 9 * sy).to_image();
        image::imageops::replace(&mut side, &s_lid, 0, 0);
        image::imageops::replace(&mut side, &s_body, 0, (5 * sy) as i64);

        textures.insert(
            format!("entity_chest/{name}_top"),
            image::imageops::resize(&top, tile_size, tile_size, FilterType::Nearest),
        );
        textures.insert(
            format!("entity_chest/{name}_front"),
            image::imageops::resize(&front, tile_size, tile_size, FilterType::Nearest),
        );
        textures.insert(
            format!("entity_chest/{name}_side"),
            image::imageops::resize(&side, tile_size, tile_size, FilterType::Nearest),
        );
    }
}

const HEAD_ENTITY_PATHS: &[(&str, &str)] = &[
    ("assets/minecraft/textures/entity/player/wide/steve.png", "player"),
    ("assets/minecraft/textures/entity/steve.png", "player"),
    ("assets/minecraft/textures/entity/skeleton/skeleton.png", "skeleton"),
    ("assets/minecraft/textures/entity/skeleton/wither_skeleton.png", "wither_skeleton"),
    ("assets/minecraft/textures/entity/zombie/zombie.png", "zombie"),
    ("assets/minecraft/textures/entity/creeper/creeper.png", "creeper"),
    ("assets/minecraft/textures/entity/piglin/piglin.png", "piglin"),
    ("assets/minecraft/textures/entity/enderdragon/dragon.png", "dragon"),
];

fn match_head_entity_path(path: &str) -> Option<&'static str> {
    HEAD_ENTITY_PATHS
        .iter()
        .find(|&&(p, _)| p == path)
        .map(|&(_, kind)| kind)
}

fn skull_or_head_kind(bname: &str) -> Option<&'static str> {
    match bname {
        "player_head" | "player_wall_head" | "skull" => Some("player"),
        "skeleton_skull" | "skeleton_wall_skull" => Some("skeleton"),
        "wither_skeleton_skull" | "wither_skeleton_wall_skull" => Some("wither_skeleton"),
        "zombie_head" | "zombie_wall_head" => Some("zombie"),
        "creeper_head" | "creeper_wall_head" => Some("creeper"),
        "piglin_head" | "piglin_wall_head" => Some("piglin"),
        "dragon_head" | "dragon_wall_head" => Some("dragon"),
        _ => None,
    }
}

/// Extracts all 6 head/skull cube faces from Mojang entity skin PNGs (`steve.png`, `skeleton.png`,
/// `zombie.png`, `creeper.png`, `wither_skeleton.png`, `piglin.png`, `dragon.png`).
fn synthesize_head_tiles(
    head_entities: &HashMap<String, RgbaImage>,
    tile_size: u32,
    textures: &mut BTreeMap<String, RgbaImage>,
) {
    let crop_tile = |img: &RgbaImage, x: u32, y: u32, w: u32, h: u32| -> Option<RgbaImage> {
        if w == 0 || h == 0 || x + w > img.width() || y + h > img.height() {
            return None;
        }
        let sub = image::imageops::crop_imm(img, x, y, w, h).to_image();
        let mut resized = image::imageops::resize(&sub, tile_size, tile_size, FilterType::Nearest);
        for p in resized.pixels_mut() {
            p.0[3] = 255;
        }
        Some(resized)
    };

    for (kind, img) in head_entities {
        let faces: Option<[(&str, RgbaImage); 6]> = if kind == "dragon" {
            let s = (img.width() / 256).max(1);
            if img.width() >= 256 && img.height() >= 256 {
                let front = crop_tile(img, 128 * s, 46 * s, 16 * s, 16 * s);
                let side = crop_tile(img, 112 * s, 46 * s, 16 * s, 16 * s);
                let top = crop_tile(img, 128 * s, 30 * s, 16 * s, 16 * s);
                let bottom = crop_tile(img, 144 * s, 30 * s, 16 * s, 16 * s);
                let back = crop_tile(img, 160 * s, 46 * s, 16 * s, 16 * s);
                if let (Some(f), Some(si), Some(t), Some(bo), Some(ba)) =
                    (front, side, top, bottom, back)
                {
                    Some([
                        ("right", si.clone()),
                        ("left", si),
                        ("top", t),
                        ("bottom", bo),
                        ("back", ba),
                        ("front", f),
                    ])
                } else {
                    None
                }
            } else {
                None
            }
        } else if kind == "piglin" {
            let s = (img.width() / 64).max(1);
            if img.width() >= 64 && img.height() >= 32 {
                let front = crop_tile(img, 8 * s, 8 * s, 10 * s, 8 * s);
                let right = crop_tile(img, 0, 8 * s, 8 * s, 8 * s);
                let left = crop_tile(img, 18 * s, 8 * s, 8 * s, 8 * s);
                let back = crop_tile(img, 26 * s, 8 * s, 10 * s, 8 * s);
                let top = crop_tile(img, 8 * s, 0, 10 * s, 8 * s);
                let bottom = crop_tile(img, 18 * s, 0, 10 * s, 8 * s);
                if let (Some(r), Some(l), Some(t), Some(bo), Some(ba), Some(f)) =
                    (right, left, top, bottom, back, front)
                {
                    Some([
                        ("right", r),
                        ("left", l),
                        ("top", t),
                        ("bottom", bo),
                        ("back", ba),
                        ("front", f),
                    ])
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            // Standard 64x64 or 64x32 Minecraft humanoid/mob 8x8x8 head layout
            let s = (img.width() / 64).max(1);
            if img.width() >= 64 && img.height() >= 32 {
                let front = crop_tile(img, 8 * s, 8 * s, 8 * s, 8 * s);
                let right = crop_tile(img, 0, 8 * s, 8 * s, 8 * s);
                let left = crop_tile(img, 16 * s, 8 * s, 8 * s, 8 * s);
                let back = crop_tile(img, 24 * s, 8 * s, 8 * s, 8 * s);
                let top = crop_tile(img, 8 * s, 0, 8 * s, 8 * s);
                let bottom = crop_tile(img, 16 * s, 0, 8 * s, 8 * s);
                if let (Some(r), Some(l), Some(t), Some(bo), Some(ba), Some(f)) =
                    (right, left, top, bottom, back, front)
                {
                    Some([
                        ("right", r),
                        ("left", l),
                        ("top", t),
                        ("bottom", bo),
                        ("back", ba),
                        ("front", f),
                    ])
                } else {
                    None
                }
            } else {
                None
            }
        };

        if let Some(arr) = faces {
            for (suffix, tile_img) in arr {
                textures.insert(format!("entity_head/{kind}_{suffix}"), tile_img);
            }
        }
    }
}

fn head_face_tiles(kind: &str, key_to_slot: &HashMap<String, [u8; 2]>) -> Option<[[u8; 2]; 6]> {
    let f = *key_to_slot.get(&format!("entity_head/{kind}_front"))?;
    let r = key_to_slot
        .get(&format!("entity_head/{kind}_right"))
        .copied()
        .unwrap_or(f);
    let l = key_to_slot
        .get(&format!("entity_head/{kind}_left"))
        .copied()
        .unwrap_or(f);
    let t = key_to_slot
        .get(&format!("entity_head/{kind}_top"))
        .copied()
        .unwrap_or(f);
    let bo = key_to_slot
        .get(&format!("entity_head/{kind}_bottom"))
        .copied()
        .unwrap_or(t);
    let ba = key_to_slot
        .get(&format!("entity_head/{kind}_back"))
        .copied()
        .unwrap_or(f);
    // [East, West, Up, Down, South, North] = [right, left, top, bottom, back, front]
    Some([r, l, t, bo, ba, f])
}

fn chest_texture_keys(
    bname: &str,
    key_to_slot: &HashMap<String, [u8; 2]>,
) -> Option<(&'static str, &'static str, &'static str)> {
    let triple = match bname {
        "chest" => ("entity_chest/normal_front", "entity_chest/normal_side", "entity_chest/normal_top"),
        "trapped_chest" => ("entity_chest/trapped_front", "entity_chest/trapped_side", "entity_chest/trapped_top"),
        "ender_chest" => ("entity_chest/ender_front", "entity_chest/ender_side", "entity_chest/ender_top"),
        "copper_chest" | "waxed_copper_chest" => ("entity_chest/copper_front", "entity_chest/copper_side", "entity_chest/copper_top"),
        "exposed_copper_chest" | "waxed_exposed_copper_chest" => ("entity_chest/copper_exposed_front", "entity_chest/copper_exposed_side", "entity_chest/copper_exposed_top"),
        "weathered_copper_chest" | "waxed_weathered_copper_chest" => ("entity_chest/copper_weathered_front", "entity_chest/copper_weathered_side", "entity_chest/copper_weathered_top"),
        "oxidized_copper_chest" | "waxed_oxidized_copper_chest" => ("entity_chest/copper_oxidized_front", "entity_chest/copper_oxidized_side", "entity_chest/copper_oxidized_top"),
        _ => return None,
    };
    if key_to_slot.contains_key(triple.0)
        && key_to_slot.contains_key(triple.1)
        && key_to_slot.contains_key(triple.2)
    {
        Some(triple)
    } else {
        None
    }
}

fn strip_mc_prefix(s: &str) -> &str {
    s.strip_prefix("minecraft:").unwrap_or(s)
}

fn pick_representative_model(bs: &Value) -> Option<String> {
    if let Some(variants) = bs.get("variants").and_then(Value::as_object) {
        // Prefer clean default states when multiple variants exist
        let preferred_score = |k: &str| -> i32 {
            let mut s = 0;
            if k.is_empty() {
                s += 100;
            }
            if k.contains("facing=north") {
                s += 20;
            }
            if k.contains("axis=y") {
                s += 20;
            }
            if k.contains("half=bottom") || k.contains("half=lower") || k.contains("type=bottom") {
                s += 15;
            }
            if k.contains("open=false") || k.contains("lit=false") || k.contains("powered=false") {
                s += 10;
            }
            if k.contains("age=0") || k.contains("stage=0") {
                s += 5;
            }
            s
        };
        let mut best: Option<(i32, String)> = None;
        for (k, v) in variants {
            let m = match v {
                Value::Object(obj) => obj.get("model").and_then(Value::as_str),
                Value::Array(arr) => arr
                    .first()
                    .and_then(Value::as_object)
                    .and_then(|o| o.get("model"))
                    .and_then(Value::as_str),
                _ => None,
            };
            if let Some(m) = m {
                let sc = preferred_score(k);
                if best.as_ref().is_none_or(|(b, _)| sc > *b) {
                    best = Some((sc, m.to_string()));
                }
            }
        }
        if let Some((_, m)) = best {
            return Some(m);
        }
    }
    if let Some(parts) = bs.get("multipart").and_then(Value::as_array) {
        for part in parts {
            let ap = part.get("apply")?;
            let m = match ap {
                Value::Object(obj) => obj.get("model").and_then(Value::as_str),
                Value::Array(arr) => arr
                    .first()
                    .and_then(Value::as_object)
                    .and_then(|o| o.get("model"))
                    .and_then(Value::as_str),
                _ => None,
            };
            if let Some(m) = m {
                return Some(m.to_string());
            }
        }
    }
    None
}

fn extract_tex_value(v: &Value) -> Option<(String, bool)> {
    match v {
        Value::String(s) => Some((s.clone(), false)),
        Value::Object(obj) => {
            let sprite = obj.get("sprite")?.as_str()?.to_string();
            let ft = obj
                .get("force_translucent")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            Some((sprite, ft))
        }
        _ => None,
    }
}

fn resolve_model_textures(
    mname: &str,
    models: &HashMap<String, Value>,
    cache: &mut HashMap<String, HashMap<String, String>>,
    depth: u8,
) -> HashMap<String, String> {
    if depth > 12 {
        return HashMap::new();
    }
    if let Some(hit) = cache.get(mname) {
        return hit.clone();
    }
    let Some(model) = models.get(mname) else {
        return HashMap::new();
    };
    let mut map = if let Some(parent) = model.get("parent").and_then(Value::as_str) {
        let p = strip_mc_prefix(parent);
        let p = p.strip_prefix("block/").unwrap_or(p);
        resolve_model_textures(p, models, cache, depth + 1)
    } else {
        HashMap::new()
    };

    if let Some(tex_obj) = model.get("textures").and_then(Value::as_object) {
        for (k, v) in tex_obj {
            if let Some((s, _)) = extract_tex_value(v) {
                map.insert(k.clone(), s);
            }
        }
    }
    // Resolve `#var` references iteratively
    for _ in 0..8 {
        let mut changed = false;
        let snapshot = map.clone();
        for v in map.values_mut() {
            if let Some(ref_key) = v.strip_prefix('#')
                && let Some(target) = snapshot.get(ref_key)
                && target != v
            {
                *v = target.clone();
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    cache.insert(mname.to_string(), map.clone());
    map
}

fn model_has_force_translucent(mname: &str, models: &HashMap<String, Value>, depth: u8) -> bool {
    if depth > 12 {
        return false;
    }
    let Some(model) = models.get(mname) else {
        return false;
    };
    if let Some(tex_obj) = model.get("textures").and_then(Value::as_object) {
        for v in tex_obj.values() {
            if let Some((_, true)) = extract_tex_value(v) {
                return true;
            }
        }
    }
    if let Some(parent) = model.get("parent").and_then(Value::as_str) {
        let p = strip_mc_prefix(parent);
        let p = p.strip_prefix("block/").unwrap_or(p);
        return model_has_force_translucent(p, models, depth + 1);
    }
    false
}

/// Resolves 6 texture keys `[East, West, Up, Down, South, North]` from a model's resolved textures map.
fn resolve_six_face_keys(
    resolved: &HashMap<String, String>,
    key_to_slot: &HashMap<String, [u8; 2]>,
    mname: &str,
    models: &HashMap<String, Value>,
) -> Option<([String; 6], bool)> {
    let lookup = |keys: &[&str]| -> Option<String> {
        for &k in keys {
            if let Some(raw) = resolved.get(k) {
                let norm = strip_mc_prefix(raw);
                if key_to_slot.contains_key(norm) {
                    return Some(norm.to_string());
                }
            }
        }
        None
    };

    // Fallback: any valid texture in `resolved` (deterministic order, skipping `particle` if another exists)
    let mut non_particle: Vec<String> = resolved
        .iter()
        .filter(|(k, _)| k.as_str() != "particle")
        .map(|(_, v)| strip_mc_prefix(v).to_string())
        .filter(|k| key_to_slot.contains_key(k))
        .collect();
    non_particle.sort();
    let any_fallback = non_particle.into_iter().next().or_else(|| {
        resolved
            .get("particle")
            .map(|v| strip_mc_prefix(v).to_string())
            .filter(|k| key_to_slot.contains_key(k))
    })?;

    let pick = |prefs: &[&str]| lookup(prefs).unwrap_or_else(|| any_fallback.clone());

    let east = pick(&["east", "side", "wall", "all", "texture", "pane", "planks", "wool", "log"]);
    let west = pick(&["west", "side", "wall", "all", "texture", "pane", "planks", "wool", "log"]);
    let up = pick(&["up", "top", "end", "edge", "all", "texture", "planks", "wool", "log", "side"]);
    let down = pick(&["down", "bottom", "end", "edge", "top", "all", "texture", "planks", "wool", "log", "side"]);
    let south = pick(&["south", "back", "side", "wall", "all", "texture", "pane", "planks", "wool", "log"]);
    let north = pick(&["north", "front", "side", "wall", "all", "texture", "pane", "planks", "wool", "log"]);

    let ft = model_has_force_translucent(mname, models, 0);
    Some(([east, west, up, down, south, north], ft))
}

fn analyze_tile_pixels(img: &RgbaImage) -> ([u8; 3], bool, bool) {
    let mut r_sum = 0u64;
    let mut g_sum = 0u64;
    let mut b_sum = 0u64;
    let mut cnt = 0u64;
    let mut transparent_px = 0u32;
    let mut semi_px = 0u32;

    for p in img.pixels() {
        let a = p.0[3];
        if a < 16 {
            transparent_px += 1;
        } else if a < 240 {
            semi_px += 1;
            r_sum += p.0[0] as u64;
            g_sum += p.0[1] as u64;
            b_sum += p.0[2] as u64;
            cnt += 1;
        } else {
            r_sum += p.0[0] as u64;
            g_sum += p.0[1] as u64;
            b_sum += p.0[2] as u64;
            cnt += 1;
        }
    }
    let avg = if let Some(r) = r_sum.checked_div(cnt) {
        let denom = cnt.max(1);
        [r as u8, (g_sum / denom) as u8, (b_sum / denom) as u8]
    } else {
        [128, 128, 128]
    };
    let total = img.width() * img.height();
    let is_translucent = semi_px > total / 16;
    let is_alpha_cutout = !is_translucent && transparent_px > 0;
    (avg, is_translucent, is_alpha_cutout)
}

/// Paints MCEdit's classic Unknown Block tile (`[0, 21]`): purple/magenta frame + `?` center mark.
/// Reserved strictly for genuinely unknown/unregistered blocks.
pub(crate) fn paint_missing_checkerboard(rgba: &mut RgbaImage, tx: u32, ty: u32, tile_size: u32) {
    let x0 = tx * tile_size;
    let y0 = ty * tile_size;
    const Q_GLYPH: &[(u32, u32)] = &[
        (6, 4), (7, 4), (8, 4), (9, 4),
        (5, 5), (10, 5),
        (10, 6), (9, 7), (8, 8), (7, 9),
        (7, 11), (7, 12),
    ];
    for dy in 0..tile_size {
        for dx in 0..tile_size {
            let on_outer = dx == 0 || dx + 1 == tile_size || dy == 0 || dy + 1 == tile_size;
            let on_inner = dx == 1 || dx + 2 == tile_size || dy == 1 || dy + 2 == tile_size;
            let px = if on_outer {
                [235, 80, 215, 255]
            } else if on_inner {
                [150, 42, 142, 255]
            } else if Q_GLYPH.contains(&(dx, dy)) {
                [255, 210, 250, 255]
            } else {
                let checker = ((dx / 2 + dy / 2) & 1) == 0;
                if checker { [66, 26, 72, 255] } else { [50, 18, 56, 255] }
            };
            rgba.put_pixel(x0 + dx, y0 + dy, image::Rgba(px));
        }
    }
}

/// Paints a distinct MCEdit Special Block tile (`[1, 21]`): cyan-teal frame + diamond/spark emblem
/// (no `?`), used for known special/block-entity blocks that lack a dedicated texture.
pub(crate) fn paint_special_block_tile(rgba: &mut RgbaImage, tx: u32, ty: u32, tile_size: u32) {
    let x0 = tx * tile_size;
    let y0 = ty * tile_size;
    for dy in 0..tile_size {
        for dx in 0..tile_size {
            let on_outer = dx == 0 || dx + 1 == tile_size || dy == 0 || dy + 1 == tile_size;
            let on_inner = dx == 1 || dx + 2 == tile_size || dy == 1 || dy + 2 == tile_size;
            let md = (dx as i32 * 2 - (tile_size as i32 - 1)).abs()
                + (dy as i32 * 2 - (tile_size as i32 - 1)).abs();
            let px = if on_outer {
                [56, 212, 232, 255]
            } else if on_inner {
                [28, 122, 148, 255]
            } else if md <= 2 {
                [255, 214, 92, 255]
            } else if md <= 6 {
                [214, 246, 255, 255]
            } else if md <= 8 {
                [76, 178, 206, 255]
            } else {
                let diag = ((dx + dy) & 3) == 0;
                if diag { [28, 48, 66, 255] } else { [20, 34, 48, 255] }
            };
            rgba.put_pixel(x0 + dx, y0 + dy, image::Rgba(px));
        }
    }
}

fn fill_tile(rgba: &mut RgbaImage, tx: u32, ty: u32, tile_size: u32, color: [u8; 4]) {
    let x0 = tx * tile_size;
    let y0 = ty * tile_size;
    if x0 + tile_size > rgba.width() || y0 + tile_size > rgba.height() {
        return;
    }
    let px = image::Rgba(color);
    for dy in 0..tile_size {
        for dx in 0..tile_size {
            rgba.put_pixel(x0 + dx, y0 + dy, px);
        }
    }
}

fn normalize_1122_color(c: &str) -> &str {
    if c == "silver" { "light_gray" } else { c }
}

fn normalize_1122_wood(w: &str) -> &str {
    match w {
        "big_oak" | "roofed_oak" => "dark_oak",
        other => other,
    }
}

/// Maps a 1.12.2 `textures/blocks/<stem>.png` filename to modern `textures/block/<stem>.png` name(s)
/// so enabling "Old Textures (1.12.2)" gives classic Programmer Art visuals to all `<=1.12.2` blocks
/// while leaving `>1.12.2` blocks untouched with their modern textures.
pub fn map_1122_stem_to_modern(old: &str) -> Vec<String> {
    if let Some(w) = old.strip_prefix("planks_") {
        return vec![format!("{}_planks", normalize_1122_wood(w))];
    }
    if let Some(rest) = old.strip_prefix("log_") {
        if let Some(w) = rest.strip_suffix("_top") {
            return vec![format!("{}_log_top", normalize_1122_wood(w))];
        }
        return vec![format!("{}_log", normalize_1122_wood(rest))];
    }
    if let Some(w) = old.strip_prefix("leaves_") {
        return vec![format!("{}_leaves", normalize_1122_wood(w))];
    }
    if let Some(w) = old.strip_prefix("sapling_") {
        return vec![format!("{}_sapling", normalize_1122_wood(w))];
    }
    if let Some(c) = old.strip_prefix("wool_colored_") {
        return vec![format!("{}_wool", normalize_1122_color(c))];
    }
    if let Some(c) = old.strip_prefix("glass_pane_top_") {
        return vec![format!("{}_stained_glass_pane_top", normalize_1122_color(c))];
    }
    if let Some(c) = old.strip_prefix("glass_")
        && c != "pane_top"
    {
        return vec![format!("{}_stained_glass", normalize_1122_color(c))];
    }
    if let Some(c) = old.strip_prefix("hardened_clay_stained_") {
        return vec![format!("{}_terracotta", normalize_1122_color(c))];
    }
    if let Some(c) = old.strip_prefix("concrete_powder_") {
        return vec![format!("{}_concrete_powder", normalize_1122_color(c))];
    }
    if let Some(c) = old.strip_prefix("concrete_") {
        return vec![format!("{}_concrete", normalize_1122_color(c))];
    }
    if let Some(c) = old.strip_prefix("glazed_terracotta_") {
        return vec![format!("{}_glazed_terracotta", normalize_1122_color(c))];
    }
    if let Some(c) = old.strip_prefix("shulker_top_") {
        return vec![format!("{}_shulker_box", normalize_1122_color(c))];
    }
    if let Some(rest) = old.strip_prefix("door_") {
        let (kind, part) = if let Some(k) = rest.strip_suffix("_upper") {
            (k, "top")
        } else if let Some(k) = rest.strip_suffix("_lower") {
            (k, "bottom")
        } else {
            return vec![old.to_string()];
        };
        let k = if kind == "wood" { "oak" } else { normalize_1122_wood(kind) };
        return vec![format!("{k}_door_{part}")];
    }
    if let Some(c) = old.strip_prefix("flower_tulip_") {
        return vec![format!("{c}_tulip")];
    }

    let mapped: &[&str] = match old {
        "hardened_clay" => &["terracotta"],
        "grass_top" => &["grass_block_top"],
        "grass_side" => &["grass_block_side"],
        "grass_side_overlay" => &["grass_block_side_overlay"],
        "grass_side_snowed" => &["grass_block_snow"],
        "grass_path_top" => &["dirt_path_top"],
        "grass_path_side" => &["dirt_path_side"],
        "dirt_podzol_top" => &["podzol_top"],
        "dirt_podzol_side" => &["podzol_side"],
        "stone_granite" => &["granite"],
        "stone_granite_smooth" => &["polished_granite"],
        "stone_diorite" => &["diorite"],
        "stone_diorite_smooth" => &["polished_diorite"],
        "stone_andesite" => &["andesite"],
        "stone_andesite_smooth" => &["polished_andesite"],
        "cobblestone_mossy" => &["mossy_cobblestone"],
        "stonebrick" => &["stone_bricks"],
        "stonebrick_mossy" => &["mossy_stone_bricks"],
        "stonebrick_cracked" => &["cracked_stone_bricks"],
        "stonebrick_carved" => &["chiseled_stone_bricks"],
        "brick" => &["bricks"],
        "nether_brick" => &["nether_bricks"],
        "red_nether_brick" => &["red_nether_bricks"],
        "end_bricks" => &["end_stone_bricks"],
        "quartz_ore" => &["nether_quartz_ore"],
        "quartz_block_chiseled" => &["chiseled_quartz_block"],
        "quartz_block_chiseled_top" => &["chiseled_quartz_block_top"],
        "quartz_block_lines" => &["quartz_pillar"],
        "quartz_block_lines_top" => &["quartz_pillar_top"],
        "prismarine_rough" => &["prismarine"],
        "prismarine_dark" => &["dark_prismarine"],
        "sandstone_normal" => &["sandstone"],
        "sandstone_carved" => &["chiseled_sandstone"],
        "sandstone_smooth" => &["cut_sandstone"],
        "red_sandstone_normal" => &["red_sandstone"],
        "red_sandstone_carved" => &["chiseled_red_sandstone"],
        "red_sandstone_smooth" => &["cut_red_sandstone"],
        "stone_slab_top" => &["smooth_stone"],
        "stone_slab_side" => &["smooth_stone_slab_side"],
        "trapdoor" => &["oak_trapdoor"],
        "mob_spawner" => &["spawner"],
        "noteblock" => &["note_block"],
        "reeds" => &["sugar_cane"],
        "waterlily" => &["lily_pad"],
        "web" => &["cobweb"],
        "tallgrass" => &["short_grass"],
        "deadbush" => &["dead_bush"],
        "flower_dandelion" => &["dandelion"],
        "flower_rose" => &["poppy"],
        "flower_blue_orchid" => &["blue_orchid"],
        "flower_allium" => &["allium"],
        "flower_houstonia" => &["azure_bluet"],
        "flower_oxeye_daisy" => &["oxeye_daisy"],
        "double_plant_sunflower_front" => &["sunflower_front"],
        "double_plant_sunflower_back" => &["sunflower_back"],
        "double_plant_sunflower_top" => &["sunflower_top"],
        "double_plant_sunflower_bottom" => &["sunflower_bottom"],
        "double_plant_syringa_top" => &["lilac_top"],
        "double_plant_syringa_bottom" => &["lilac_bottom"],
        "double_plant_grass_top" => &["tall_grass_top"],
        "double_plant_grass_bottom" => &["tall_grass_bottom"],
        "double_plant_fern_top" => &["large_fern_top"],
        "double_plant_fern_bottom" => &["large_fern_bottom"],
        "double_plant_rose_top" => &["rose_bush_top"],
        "double_plant_rose_bottom" => &["rose_bush_bottom"],
        "double_plant_paeonia_top" => &["peony_top"],
        "double_plant_paeonia_bottom" => &["peony_bottom"],
        "slime" => &["slime_block"],
        "magma" => &["magma_block"],
        "torch_on" => &["torch"],
        "redstone_torch_on" => &["redstone_torch"],
        "redstone_torch_off" => &["redstone_torch_off"],
        "redstone_lamp_off" => &["redstone_lamp"],
        "piston_top_normal" => &["piston_top"],
        "rail_normal" => &["rail"],
        "rail_normal_turned" => &["rail_corner"],
        "rail_golden" => &["powered_rail"],
        "rail_golden_powered" => &["powered_rail_on"],
        "rail_detector" => &["detector_rail"],
        "rail_detector_powered" => &["detector_rail_on"],
        "rail_activator" => &["activator_rail"],
        "rail_activator_powered" => &["activator_rail_on"],
        "furnace_front_off" => &["furnace_front"],
        "furnace_front_on" => &["furnace_front_on"],
        "repeater_off" => &["repeater"],
        "comparator_off" => &["comparator"],
        "ice_packed" => &["packed_ice"],
        "sponge_wet" => &["wet_sponge"],
        "pumpkin_face_off" => &["carved_pumpkin"],
        "pumpkin_face_on" => &["jack_o_lantern"],
        "mushroom_block_skin_red" => &["red_mushroom_block"],
        "mushroom_block_skin_brown" => &["brown_mushroom_block"],
        "mushroom_block_skin_stem" => &["mushroom_stem"],
        "farmland_dry" => &["farmland"],
        "farmland_wet" => &["farmland_moist"],
        "anvil_base" => &["anvil"],
        "anvil_top_damaged_0" => &["anvil_top"],
        "anvil_top_damaged_1" => &["chipped_anvil_top"],
        "anvil_top_damaged_2" => &["damaged_anvil_top"],
        "nether_wart_stage_0" => &["nether_wart_stage0"],
        "nether_wart_stage_1" => &["nether_wart_stage1"],
        "nether_wart_stage_2" => &["nether_wart_stage2"],
        "carrots_stage_0" => &["carrots_stage0"],
        "carrots_stage_1" => &["carrots_stage1"],
        "carrots_stage_2" => &["carrots_stage2"],
        "carrots_stage_3" => &["carrots_stage3"],
        "potatoes_stage_0" => &["potatoes_stage0"],
        "potatoes_stage_1" => &["potatoes_stage1"],
        "potatoes_stage_2" => &["potatoes_stage2"],
        "potatoes_stage_3" => &["potatoes_stage3"],
        "wheat_stage_0" => &["wheat_stage0"],
        "wheat_stage_1" => &["wheat_stage1"],
        "wheat_stage_2" => &["wheat_stage2"],
        "wheat_stage_3" => &["wheat_stage3"],
        "wheat_stage_4" => &["wheat_stage4"],
        "wheat_stage_5" => &["wheat_stage5"],
        "wheat_stage_6" => &["wheat_stage6"],
        "wheat_stage_7" => &["wheat_stage7"],
        "beetroots_stage_0" => &["beetroots_stage0"],
        "beetroots_stage_1" => &["beetroots_stage1"],
        "beetroots_stage_2" => &["beetroots_stage2"],
        "beetroots_stage_3" => &["beetroots_stage3"],
        "cocoa_stage_0" => &["cocoa_stage0"],
        "cocoa_stage_1" => &["cocoa_stage1"],
        "cocoa_stage_2" => &["cocoa_stage2"],
        "fire_layer_0" => &["fire_0"],
        "fire_layer_1" => &["fire_1"],
        "portal" => &["nether_portal"],
        _ => return vec![old.to_string()],
    };
    mapped.iter().map(|s| (*s).to_string()).collect()
}

/// Resolves a Minecraft player's current username from their UUID via Mojang's official
/// sessionserver API (`https://sessionserver.mojang.com/session/minecraft/profile/<uuid>`).
/// Returns `Ok(None)` if the UUID is not a registered Mojang/MSA account (e.g. offline/cracked UUID).
pub fn resolve_uuid_username(uuid: &str) -> Result<Option<String>, String> {
    let clean: String = uuid
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if clean.len() != 32 {
        return Err(format!("invalid UUID '{uuid}'"));
    }
    let url = format!("https://sessionserver.mojang.com/session/minecraft/profile/{clean}");
    let resp = match ureq::get(&url).call() {
        Ok(r) => r,
        Err(ureq::Error::StatusCode(204 | 404)) => return Ok(None),
        Err(e) => return Err(format!("Mojang profile lookup failed: {e}")),
    };
    if resp.status() == 204 {
        return Ok(None);
    }
    let body = resp
        .into_body()
        .read_to_string()
        .map_err(|e| format!("failed to read Mojang profile response: {e}"))?;
    if body.trim().is_empty() {
        return Ok(None);
    }
    let val: Value = serde_json::from_str(&body)
        .map_err(|e| format!("failed to parse Mojang profile JSON: {e}"))?;
    Ok(val
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string))
}
