pub mod atlas;
mod backdrop_blur;
pub mod camera;
pub mod compare_mesher;
pub mod frustum;
mod gpu_mesh;
pub mod mc_assets;
pub mod mesher;
pub mod overlay;
pub mod pipeline;
pub mod raycaster;
pub mod sign_text;

pub use atlas::{
    ATLAS_SIZE, CLEAR_GLASS_BORDER_TILE, GRID_DIM, LodBlockVisual, LodColorTable,
    SPECIAL_BLOCK_TILE, TILE_SIZE, TextureAtlas, UNKNOWN_BLOCK_TILE, should_tint_face,
};
pub use mc_assets::{
    DownloadProgress, DynamicJarAtlas, InstalledMcAssets, MOJANG_MANIFEST_URL,
    OLD_TEXTURES_VERSION, RemoteVersionInfo, build_dynamic_atlas_from_archive,
    clear_mc_assets_cache, default_mc_assets_dir, download_and_install_modern_assets,
    download_and_install_old_1122_assets, fetch_manifest_info, map_1122_stem_to_modern,
    repack_client_jar_to_asset_zip, resolve_uuid_username,
};
pub use camera::{CameraController, CameraInputs, ViewMode};
pub use compare_mesher::{
    CompareWorldBSnapshot, mesh_chunk_compare, mesh_lod_overhead_tile_compare,
    mesh_lod_voxel_tile_compare,
};
pub use frustum::Frustum;
pub use mesher::{
    ChunkNeighborSnapshot, LodTileOccupancy, MeshBucket, MeshOptions, PackedCubeQuad,
    SectionMeshData, TerrainVertex, mesh_chunk_full, mesh_lod_overhead_tile, mesh_lod_voxel_tile,
    mesh_section, mesh_volume_preview,
};
pub use overlay::{OverlayMeshBuilder, OverlayVertex};
pub use pipeline::{LodRegionKey, WorldRenderer};
pub use raycaster::{
    LodRaycastIndex, RaycastHit, raycast_or_air, raycast_world, raycast_world_with_lod,
};
pub use sign_text::{
    SIGN_FONT_ATLAS_H, SIGN_FONT_ATLAS_W, SignPlacement, StyledSpan, TextStyle,
    build_sign_font_atlas_rgba, java_color_code, java_named_or_hex_color, obfuscated_ascii_for,
    parse_section_codes, pos_obfuscate_salt, push_sign_text_quads, resolve_font_ascii,
    sign_font_glyph_uv_exact, sign_font_solid_uv, spans_has_obfuscated, spans_plain_text,
};

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;
    use mcedit_core::{BlockRegistry, Chunk, ChunkPos, Face, LodChunkVoxels};

    #[test]
    fn frustum_culls_behind_camera() {
        let cam = CameraController::default();
        let vp = cam.view_proj(1280.0, 720.0);
        let f = Frustum::from_view_proj(vp);

        let in_front_min = Vec3::new(0.0, 50.0, -32.0);
        let in_front_max = Vec3::new(16.0, 66.0, -16.0);
        assert!(f.intersects_aabb(in_front_min, in_front_max));

        let behind_min = Vec3::new(0.0, 50.0, 100.0);
        let behind_max = Vec3::new(16.0, 66.0, 116.0);
        assert!(!f.intersects_aabb(behind_min, behind_max));
    }

    #[test]
    fn mesher_culls_adjacent_opaque_faces() {
        let reg = BlockRegistry::with_pre113_defaults();
        let stone = reg.find_by_legacy(1, 0).unwrap();

        let mut chunk = Chunk::new(ChunkPos::new(0, 0), 0, 15);
        chunk.set_block(4, 10, 4, stone);
        chunk.set_block(5, 10, 4, stone);

        let snap = ChunkNeighborSnapshot {
            center: std::sync::Arc::new(chunk),
            east: None,
            west: None,
            south: None,
            north: None,
        };
        let mesh = mesh_section(&snap, 0, &reg, MeshOptions::default());
        // 2 adjacent stone cubes: internal East/West faces are culled, and the 4 coplanar
        // side pairs (Up, Down, South, North) are greedy-merged into 2x1 quads -> 6 packed quads!
        assert_eq!(mesh.packed_opaque.len(), 6);
    }

    #[test]
    fn mesher_emits_outward_ccw_winding_for_all_6_faces() {
        let reg = BlockRegistry::with_pre113_defaults();
        let stone = reg.find_by_legacy(1, 0).unwrap();

        let mut chunk = Chunk::new(ChunkPos::new(0, 0), 0, 15);
        chunk.set_block(4, 10, 4, stone);
        let snap = ChunkNeighborSnapshot {
            center: std::sync::Arc::new(chunk),
            east: None,
            west: None,
            south: None,
            north: None,
        };
        let mesh = mesh_chunk_full(&snap, &reg, MeshOptions::default());
        assert_eq!(mesh.packed_opaque.len(), 6);

        let center = Vec3::new(4.5, 10.5, 4.5);
        let tri_idx = [[0usize, 2, 1], [0, 3, 2]];
        for (face_i, face) in Face::ALL.iter().enumerate() {
            let expected_n = face.normal().as_vec3();
            let corners = mesh.packed_opaque[face_i].unpack_corners(0.0, 0.0);
            for (tri, idx) in tri_idx.iter().enumerate() {
                let v0 = Vec3::from_array(corners[idx[0]]);
                let v1 = Vec3::from_array(corners[idx[1]]);
                let v2 = Vec3::from_array(corners[idx[2]]);
                let tri_n = (v1 - v0).cross(v2 - v0);
                assert!(
                    tri_n.dot(expected_n) > 0.0,
                    "Face {:?} tri {} had inverted winding! tri_n={:?} expected={:?}",
                    face,
                    tri,
                    tri_n,
                    expected_n
                );
                let tri_center = (v0 + v1 + v2) / 3.0;
                assert!((tri_center - center).dot(expected_n) > 0.0);
            }
        }
    }

    #[test]
    fn lod_color_table_matches_atlas_grass_and_leaves() {
        let reg = BlockRegistry::with_pre113_defaults();
        let atlas = TextureAtlas::fallback_atlas(&reg);
        let palette = atlas.build_lod_colors(&reg);

        let grass = reg.find_by_legacy(2, 0).unwrap();
        let g_top = palette.get(grass).face_colors[Face::Up.index()];
        // Grass top grayscale (~152) * Grass tint (0.47, 0.75, 0.35) ~= (71, 114, 53)
        assert!(g_top[0] >= 55 && g_top[0] <= 85, "g_top={g_top:?}");
        assert!(g_top[1] >= 95 && g_top[1] <= 125, "g_top={g_top:?}");
        assert!(g_top[2] >= 40 && g_top[2] <= 65, "g_top={g_top:?}");

        // Grass side must NOT be green-tinted on top of its brown dirt texture
        let g_side = palette.get(grass).face_colors[Face::North.index()];
        assert!(g_side[0] > g_side[1], "grass side should keep earthy brown/dirt tone: {g_side:?}");
    }

    #[test]
    fn lod_3d_voxel_preserves_floating_glass_and_bottom_stone() {
        let reg = BlockRegistry::with_pre113_defaults();
        let atlas = TextureAtlas::fallback_atlas(&reg);
        let palette = atlas.build_lod_colors(&reg);

        let stone = reg.find_by_legacy(1, 0).unwrap();
        let grass = reg.find_by_legacy(2, 0).unwrap();
        let red_glass = reg.find_by_legacy(95, 14).unwrap(); // Red Stained Glass

        let mut chunk = Chunk::new(ChunkPos::new(0, 0), 0, 15);
        for z in 0..16 {
            for x in 0..16 {
                for y in 0..64 {
                    chunk.set_block(x, y, z, stone);
                }
                chunk.set_block(x, 64, z, grass);
            }
        }
        // Single floating red glass block high in the sky at Y=120
        chunk.set_block(8, 120, 8, red_glass);

        let vox = LodChunkVoxels::from_chunk(&chunk, 2, &reg);
        let (mesh, occ) = mesh_lod_voxel_tile(0, 0, &[vox], 2, &palette, 0, &reg);

        // 1. Bottom stone at Y=0 must have exposed Face::Down vertices at y == 0.0
        assert!(
            mesh.opaque.vertices.iter().any(|v| v.pos[1] == 0.0),
            "Bottom stone/bedrock at Y=0 must not disappear in LOD!"
        );

        // 2. Floating red glass must emit into translucent bucket at Y=120..122, NOT a pillar from Y=66..118!
        assert!(!mesh.translucent.is_empty());
        for y in (66..118).step_by(2) {
            assert!(
                !occ.is_world_occupied(8, y, 8),
                "Air gap below floating glass at y={y} must stay empty!"
            );
        }
        assert!(occ.is_world_occupied(8, 120, 8));
        assert!(occ.is_world_occupied(8, 64, 8));
        assert!(occ.is_world_occupied(8, 0, 8));

        // 3. No opaque vertex should stretch up to Y=120 above the terrain
        let max_opaque_y = mesh
            .opaque
            .vertices
            .iter()
            .map(|v| v.pos[1])
            .fold(0.0f32, f32::max);
        assert!(max_opaque_y <= 66.0, "max_opaque_y={max_opaque_y}");
    }

    #[test]
    fn lod2_preserves_shallow_water_over_seabed() {
        let reg = BlockRegistry::with_pre113_defaults();
        let atlas = TextureAtlas::fallback_atlas(&reg);
        let palette = atlas.build_lod_colors(&reg);

        let sand = reg.find_by_legacy(12, 0).unwrap();
        let water = reg.find_by_legacy(9, 0).unwrap();

        let mut chunk = Chunk::new(ChunkPos::new(0, 0), 0, 15);
        for z in 0..16 {
            for x in 0..16 {
                // Seabed up to Y=61, 1-block-deep water at Y=62 (inside the Y=60..63 LOD 2 cell!)
                for y in 0..=61 {
                    chunk.set_block(x, y, z, sand);
                }
                chunk.set_block(x, 62, z, water);
            }
        }

        let vox = LodChunkVoxels::from_chunk(&chunk, 4, &reg);
        let (mesh, _) = mesh_lod_voxel_tile(0, 0, &[vox], 4, &palette, 0, &reg);

        assert!(
            !mesh.translucent.is_empty(),
            "LOD 2 (step=4) must emit translucent water quads when water sits above seabed in the same Y=60..63 cell"
        );
        assert!(
            mesh.translucent.vertices.iter().any(|v| v.pos[1] == 64.0),
            "LOD 2 water top face should sit at y=64.0"
        );
    }

    #[test]
    fn lod0_ocean_water_greedy_merges_into_single_packed_quad() {
        let reg = BlockRegistry::with_pre113_defaults();
        let sand = reg.find_by_legacy(12, 0).unwrap();
        let water = reg.find_by_legacy(9, 0).unwrap();

        let mut chunk = Chunk::new(ChunkPos::new(0, 0), 0, 15);
        for z in 0..16 {
            for x in 0..16 {
                chunk.set_block(x, 61, z, sand);
                chunk.set_block(x, 62, z, water);
            }
        }
        let snap = ChunkNeighborSnapshot {
            center: std::sync::Arc::new(chunk),
            east: None,
            west: None,
            south: None,
            north: None,
        };
        let mesh = mesh_section(&snap, 3, &reg, MeshOptions::default());
        // Entire 16x16 water top surface must greedy-merge into 1 single 8-byte PackedCubeQuad!
        let up_water_quads = mesh
            .packed_translucent
            .iter()
            .filter(|q| q.face() == Face::Up.index() as u32 && (q.w1 & 0x8000_0000) != 0)
            .count();
        assert_eq!(
            up_water_quads, 1,
            "16x16 water surface should merge into 1 packed quad, got {up_water_quads}"
        );
    }

    #[test]
    fn static_chunk_grid_four_states() {
        // 4 chunks in a row across region boundary (-1,0) -> (0,0):
        // (-1, 0): no region              -> Empty square (no tri fill, no cross)
        // ( 0, 0): region (0,0), no chunk -> X cross (4 line verts, no tri fill)
        // ( 1, 0): chunk exists & loaded  -> Gray fill (6 tri verts, no red border)
        // ( 2, 0): chunk exists unloaded  -> Red fill (6 tri verts) + red border (8 line verts)
        let grid = OverlayMeshBuilder::build_universal_chunk_grid(
            -1,
            2,
            0,
            0,
            -0.05,
            &[(0, 0)],
            |cp| cp.cx() >= 1,
            |cp| cp.cx() == 1,
        );
        // Gray quad (6 verts) + Red quad (6 verts) = 12 triangle verts
        assert_eq!(grid.tri_verts.len(), 12);
        // Shared grid lines: 5 vertical + 2 horizontal = 7 lines = 14 verts
        // + 1 cross at (0,0) (4 verts) + 1 red border at (2,0) (8 verts) = 26 line verts
        assert_eq!(grid.line_verts.len(), 26);

        // Universal grid spanning -2048..=2048 chunks with 1 region (0, 0)
        let univ = OverlayMeshBuilder::build_universal_chunk_grid(
            -2048,
            2048,
            -2048,
            2048,
            -4.0,
            &[(0, 0)],
            |cp| cp.cx() == 0 && cp.cz() == 0,
            |_| true,
        );
        // 1 loaded chunk -> 1 gray quad (6 tri verts)
        assert_eq!(univ.tri_verts.len(), 6);
        assert!((univ.tri_verts[0].pos[1] - (-4.0)).abs() < 1e-5);
        // Universal lines cover (-2048..=2049) * 2 axes = 4098 * 2 * 2 = 16392 verts
        // + 1023 missing chunk crosses in region (0,0) * 4 verts = 4092 verts
        assert_eq!(univ.line_verts.len(), 16392 + 4092);
    }

    #[test]
    fn lod_present_mask_handles_single_and_multi_chunk_quads() {
        let key = LodRegionKey { rx8: 0, rz8: 0, lod: 1 };

        // 1. Single-chunk quad [0..16, 0..16] must ONLY mark chunk (0,0), not neighbor (1,0)/(0,1)!
        let mut single = SectionMeshData::default();
        single.opaque.push_quad(
            crate::mesher::unit_face_corners(Face::Up, [0.0, 63.0, 0.0], [16.0, 64.0, 16.0]),
            [0.0; 4],
            [255; 4],
        );
        assert_eq!(
            crate::gpu_mesh::compute_lod_present_mask(key, &single),
            1u64 << 0,
            "single-chunk boundary quad must not leak into adjacent chunk bits"
        );

        // 2. Greedy ocean quad spanning 4 chunks [0..64, 0..16] must mark ALL 4 chunks (0..=3, 0)!
        let mut wide = SectionMeshData::default();
        wide.translucent.push_quad(
            crate::mesher::unit_face_corners(Face::Up, [0.0, 62.0, 0.0], [64.0, 64.0, 16.0]),
            [0.0; 4],
            [255; 4],
        );
        assert_eq!(
            crate::gpu_mesh::compute_lod_present_mask(key, &wide),
            0b1111u64,
            "multi-chunk greedy quad must mark middle chunks as well as corners"
        );
    }

    #[test]
    fn atlas_builds_offline_fallback_and_64x64_packed_quads() {
        let reg = BlockRegistry::with_pre113_defaults();
        let atlas = TextureAtlas::fallback_atlas(&reg);
        assert_eq!(atlas.rgba.width(), ATLAS_SIZE);
        assert_eq!(atlas.rgba.height(), ATLAS_SIZE);
        assert_eq!(GRID_DIM, 64);
        let uv = TextureAtlas::tile_uv([0, 0]);
        assert!(uv[0] < uv[2] && uv[1] < uv[3]);

        // Verify 64x64 tile coords >= 32 pack cleanly into 8-byte PackedCubeQuad
        let q = PackedCubeQuad::pack(5, 7, 64, 2, 3, Face::Up, [45, 58], [200, 180, 160, 255], true);
        assert_eq!(std::mem::size_of::<PackedCubeQuad>(), 8);
        assert_eq!((q.w1 >> 3) & 0x3F, 45);
        assert_eq!((q.w1 >> 9) & 0x3F, 58);
        assert_ne!(q.w1 & 0x8000_0000, 0);
    }

    #[test]
    fn compare_mesher_classifies_match_mismatch_and_one_sided() {
        let reg = BlockRegistry::with_pre113_defaults();
        let stone = reg.find_by_legacy(1, 0).unwrap();
        let dirt = reg.find_by_legacy(3, 0).unwrap();
        let cobble = reg.find_by_legacy(4, 0).unwrap();

        let cp = ChunkPos::new(0, 0);
        let mut chunk_a = Chunk::new(cp, 0, 15);
        let mut chunk_b = Chunk::new(cp, 0, 15);

        // (2, 10, 2): Match (stone == stone)
        chunk_a.set_block(2, 10, 2, stone);
        chunk_b.set_block(2, 10, 2, stone);
        // (5, 10, 2): Mismatch (stone != dirt) -> Red
        chunk_a.set_block(5, 10, 2, stone);
        chunk_b.set_block(5, 10, 2, dirt);
        // (8, 10, 2): Only in A (cobble vs air) -> Light Gray A
        chunk_a.set_block(8, 10, 2, cobble);
        // (11, 10, 2): Only in B (air vs dirt) -> Slate Gray B
        chunk_b.set_block(11, 10, 2, dirt);

        let snap_a = ChunkNeighborSnapshot {
            center: std::sync::Arc::new(chunk_a),
            east: None,
            west: None,
            south: None,
            north: None,
        };
        let snap_b = CompareWorldBSnapshot::from_aligned(ChunkNeighborSnapshot {
            center: std::sync::Arc::new(chunk_b),
            east: None,
            west: None,
            south: None,
            north: None,
        });

        let mesh = mesh_chunk_compare(
            cp,
            Some(&snap_a),
            Some(&snap_b),
            &reg,
            MeshOptions::default(),
            mcedit_core::CompareConfig::default(),
        );
        assert_eq!(mesh.packed_opaque.len(), 6, "matching cube -> 6 packed_opaque faces");
        assert_eq!(mesh.packed_diff_red.len(), 6, "mismatched cube -> 6 packed_diff_red faces");
        assert_eq!(mesh.packed_diff_gray_a.len(), 6, "only-in-A cube -> 6 packed_diff_gray_a faces");
        assert_eq!(mesh.packed_diff_gray_b.len(), 6, "only-in-B cube -> 6 packed_diff_gray_b faces");
    }

    #[test]
    fn compare_mesher_subchunk_block_offset_aligns_across_chunk_boundaries() {
        let reg = BlockRegistry::with_pre113_defaults();
        let atlas = TextureAtlas::fallback_atlas(&reg);
        let palette = atlas.build_lod_colors(&reg);
        let stone = reg.find_by_legacy(1, 0).unwrap();
        let dirt = reg.find_by_legacy(3, 0).unwrap();

        let cp_a = ChunkPos::new(0, 0);
        let mut chunk_a = Chunk::new(cp_a, 0, 15);
        // Place stone at (15, 10, 15) in World A chunk (0, 0)
        // and dirt at (14, 10, 15) in World A chunk (0, 0)
        chunk_a.set_block(15, 10, 15, stone);
        chunk_a.set_block(14, 10, 15, dirt);

        // Shift World B by block_offset = [2, 1, 3]:
        // A(15, 10, 15) -> B(17, 11, 18) => chunk (1, 1), local (1, 11, 2) -> stone (Match!)
        // A(14, 10, 15) -> B(16, 11, 18) => chunk (1, 1), local (0, 11, 2) -> stone (Mismatch vs dirt!)
        // Also place an extra B-only block at B(2, 17, 3) -> A(0, 16, 0) (different section Y=1!)
        let mut chunk_b00 = Chunk::new(ChunkPos::new(0, 0), 0, 15);
        chunk_b00.set_block(2, 17, 3, stone);
        let mut chunk_b11 = Chunk::new(ChunkPos::new(1, 1), 0, 15);
        chunk_b11.set_block(1, 11, 2, stone);
        chunk_b11.set_block(0, 11, 2, stone);

        let arc_b00 = std::sync::Arc::new(chunk_b00);
        let arc_b11 = std::sync::Arc::new(chunk_b11);
        let cmp = mcedit_core::CompareConfig {
            block_offset: [2, 1, 3],
            ..Default::default()
        };

        let snap_a = ChunkNeighborSnapshot {
            center: std::sync::Arc::new(chunk_a),
            east: None,
            west: None,
            south: None,
            north: None,
        };
        let snap_b = CompareWorldBSnapshot::from_fetcher(cp_a, cmp.block_offset, |p| {
            if p == ChunkPos::new(0, 0) {
                Some(arc_b00.clone())
            } else if p == ChunkPos::new(1, 1) {
                Some(arc_b11.clone())
            } else {
                None
            }
        })
        .expect("shifted snapshot must find overlapping chunks");

        let mesh = mesh_chunk_compare(
            cp_a,
            Some(&snap_a),
            Some(&snap_b),
            &reg,
            MeshOptions::default(),
            cmp,
        );
        // (15,10,15) matches B(17,11,18) -> opaque (5 exposed faces since (14,10,15) is adjacent opaque mismatch)
        // (14,10,15) mismatches B(16,11,18) -> red (5 exposed faces)
        // B(2,17,3) -> A(0,16,0) is OnlyInB across vertical section boundary -> 6 gray_b faces
        assert_eq!(mesh.packed_opaque.len(), 5, "aligned cross-chunk match should emit 5 opaque faces");
        assert_eq!(mesh.packed_diff_red.len(), 5, "aligned cross-chunk mismatch should emit 5 red faces");
        assert!(mesh.packed_diff_gray_a.is_empty(), "no A-only blocks should remain");
        assert_eq!(
            mesh.packed_diff_gray_b.len(),
            6,
            "vertically shifted B-only block in upper section must emit 6 gray_b faces"
        );

        // Verify 2D overhead compare also aligns sub-chunk X/Y/Z offsets cleanly
        let surf_a = mcedit_core::LodChunkSurface::from_chunk(&snap_a.center, &reg);
        let surf_b00 = mcedit_core::LodChunkSurface::from_chunk(&arc_b00, &reg);
        let surf_b11 = mcedit_core::LodChunkSurface::from_chunk(&arc_b11, &reg);
        let ov = mesh_lod_overhead_tile_compare(
            0,
            0,
            &[surf_a],
            &[surf_b00, surf_b11],
            1,
            &palette,
            0,
            256,
            &reg,
            cmp,
        );
        // Only (14,10,15) is mismatched -> must produce red vertex, while (15,10,15) matches normally
        assert!(
            ov.opaque
                .vertices
                .iter()
                .any(|v| v.color[0] > v.color[1].saturating_add(40)),
            "2D overhead diff with sub-chunk offset should highlight mismatched column"
        );
    }

    #[test]
    fn compare_mesher_ignore_properties_treats_rotated_stairs_as_match() {
        let mut reg = BlockRegistry::with_pre113_defaults();
        let stair_n = reg.intern(
            mcedit_core::BlockState::new("minecraft:oak_stairs")
                .with_prop("facing", "north")
                .with_prop("half", "bottom"),
        );
        let stair_s = reg.intern(
            mcedit_core::BlockState::new("minecraft:oak_stairs")
                .with_prop("facing", "south")
                .with_prop("half", "bottom"),
        );

        let cp = ChunkPos::new(0, 0);
        let mut chunk_a = Chunk::new(cp, 0, 15);
        let mut chunk_b = Chunk::new(cp, 0, 15);
        chunk_a.set_block(4, 10, 4, stair_n);
        chunk_b.set_block(4, 10, 4, stair_s);

        let snap_a = ChunkNeighborSnapshot {
            center: std::sync::Arc::new(chunk_a),
            east: None,
            west: None,
            south: None,
            north: None,
        };
        let snap_b = CompareWorldBSnapshot::from_aligned(ChunkNeighborSnapshot {
            center: std::sync::Arc::new(chunk_b),
            east: None,
            west: None,
            south: None,
            north: None,
        });

        // Strict mode: rotated stairs are flagged as Mismatch (diff_red)
        let strict_cfg = mcedit_core::CompareConfig {
            ignore_properties: false,
            ..Default::default()
        };
        let strict_mesh = mesh_chunk_compare(
            cp,
            Some(&snap_a),
            Some(&snap_b),
            &reg,
            MeshOptions::default(),
            strict_cfg,
        );
        assert!(!strict_mesh.diff_red.is_empty(), "strict mode should flag rotated stairs red");
        assert!(strict_mesh.opaque.is_empty() && strict_mesh.alpha_cutout.is_empty());

        // Type-only mode: same base name -> Match (normal opaque/cutout)
        let type_cfg = mcedit_core::CompareConfig {
            ignore_properties: true,
            ..Default::default()
        };
        let type_mesh = mesh_chunk_compare(
            cp,
            Some(&snap_a),
            Some(&snap_b),
            &reg,
            MeshOptions::default(),
            type_cfg,
        );
        assert!(type_mesh.diff_red.is_empty(), "ignore_properties should not flag rotated stairs");
        assert!(
            !type_mesh.opaque.is_empty() || !type_mesh.alpha_cutout.is_empty(),
            "matching stairs must emit into normal geometry bucket"
        );
    }

    #[test]
    fn compare_mesher_hide_matching_exposes_buried_diff_faces() {
        let reg = BlockRegistry::with_pre113_defaults();
        let stone = reg.find_by_legacy(1, 0).unwrap();
        let diamond_ore = reg.find_by_legacy(56, 0).unwrap();

        let cp = ChunkPos::new(0, 0);
        let mut chunk_a = Chunk::new(cp, 0, 15);
        let mut chunk_b = Chunk::new(cp, 0, 15);
        // 3x3x3 solid stone cube in both, with only the center buried block differing
        for y in 9..=11 {
            for z in 3..=5 {
                for x in 3..=5 {
                    chunk_a.set_block(x, y, z, stone);
                    chunk_b.set_block(x, y, z, stone);
                }
            }
        }
        chunk_a.set_block(4, 10, 4, diamond_ore);

        let snap_a = ChunkNeighborSnapshot {
            center: std::sync::Arc::new(chunk_a),
            east: None,
            west: None,
            south: None,
            north: None,
        };
        let snap_b = CompareWorldBSnapshot::from_aligned(ChunkNeighborSnapshot {
            center: std::sync::Arc::new(chunk_b),
            east: None,
            west: None,
            south: None,
            north: None,
        });

        let cmp = mcedit_core::CompareConfig {
            hide_matching: true,
            ..Default::default()
        };
        let mesh = mesh_chunk_compare(
            cp,
            Some(&snap_a),
            Some(&snap_b),
            &reg,
            MeshOptions::default(),
            cmp,
        );
        assert!(mesh.packed_opaque.is_empty(), "matching blocks must be hidden");
        assert_eq!(
            mesh.packed_diff_red.len(),
            6,
            "buried mismatched block must expose all 6 faces when hide_matching is enabled"
        );
    }

    #[test]
    fn compare_lod_voxel_and_overhead_highlight_differences() {
        let reg = BlockRegistry::with_pre113_defaults();
        let atlas = TextureAtlas::fallback_atlas(&reg);
        let palette = atlas.build_lod_colors(&reg);
        let stone = reg.find_by_legacy(1, 0).unwrap();
        let dirt = reg.find_by_legacy(3, 0).unwrap();

        let cp = ChunkPos::new(0, 0);
        let mut chunk_a = Chunk::new(cp, 0, 15);
        let mut chunk_b = Chunk::new(cp, 0, 15);
        // Mismatch column at (0..2, 60..62, 0..2), Only-A at (4..6), Only-B at (8..10)
        for y in 60..62 {
            for z in 0..2 {
                for x in 0..2 {
                    chunk_a.set_block(x, y, z, stone);
                    chunk_b.set_block(x, y, z, dirt);
                    chunk_a.set_block(x + 4, y, z, stone);
                    chunk_b.set_block(x + 8, y, z, stone);
                }
            }
        }

        let vox_a = LodChunkVoxels::from_chunk_exact(&chunk_a, 2, &reg);
        let vox_b = LodChunkVoxels::from_chunk_exact(&chunk_b, 2, &reg);
        let cmp = mcedit_core::CompareConfig::default();

        let (lod_mesh, occ) =
            mesh_lod_voxel_tile_compare(0, 0, &[vox_a], &[vox_b], 2, &palette, 0, &reg, cmp);
        // Mismatch goes to opaque with strong red tint (R > G + 40)
        assert!(
            lod_mesh
                .opaque
                .vertices
                .iter()
                .any(|v| v.color[0] > v.color[1].saturating_add(40)),
            "LOD mismatch must emit red-tinted vertices"
        );
        // Both Only-A and Only-B (semi-transparent by default) go to translucent with distinct grays
        assert!(
            !lod_mesh.translucent.is_empty(),
            "LOD one-sided blocks should emit translucent gray vertices"
        );
        assert!(occ.is_world_occupied(8, 60, 0), "LOD occupancy must include B-only voxels");

        // 2D overhead diff map
        let surf_a = mcedit_core::LodChunkSurface::from_chunk(&chunk_a, &reg);
        let surf_b = mcedit_core::LodChunkSurface::from_chunk(&chunk_b, &reg);
        let ov = mesh_lod_overhead_tile_compare(
            0,
            0,
            &[surf_a],
            &[surf_b],
            1,
            &palette,
            0,
            256,
            &reg,
            cmp,
        );
        assert!(
            ov.opaque
                .vertices
                .iter()
                .any(|v| v.color[0] > v.color[1].saturating_add(40)),
            "2D overhead diff must highlight mismatched columns in red"
        );
    }

    #[test]
    fn wgsl_shaders_validate_with_wgpu_naga() {
        for (name, src) in [
            ("terrain.wgsl", include_str!("shaders/terrain.wgsl")),
            ("overlay.wgsl", include_str!("shaders/overlay.wgsl")),
            ("blur.wgsl", include_str!("shaders/blur.wgsl")),
        ] {
            let module = wgpu::naga::front::wgsl::parse_str(src)
                .unwrap_or_else(|e| panic!("WGSL parse failed for {name}:\n{}", e.emit_to_string(src)));
            let mut validator = wgpu::naga::valid::Validator::new(
                wgpu::naga::valid::ValidationFlags::all(),
                wgpu::naga::valid::Capabilities::all(),
            );
            validator
                .validate(&module)
                .unwrap_or_else(|e| panic!("WGSL validation failed for {name}:\n{}", e.emit_to_string(src)));
        }
    }

    #[test]
    fn sign_placement_and_3d_text_quads_face_outward() {
        let mut reg = BlockRegistry::with_pre113_defaults();
        let wall_sign = reg.intern(
            mcedit_core::BlockState::new("minecraft:oak_wall_sign").with_prop("facing", "south"),
        );
        let state = reg.get_state(wall_sign);
        let meta = reg.get_meta(wall_sign);
        assert_eq!(meta.shape, mcedit_core::BlockShape::WallSign);

        let placement = SignPlacement::from_block(glam::IVec3::new(5, 64, 10), state, meta);
        assert!((placement.normal - Vec3::Z).length() < 1e-4);
        assert!((placement.right - Vec3::X).length() < 1e-4);

        let mut bucket = MeshBucket::default();
        push_sign_text_quads(
            &mut bucket,
            &placement,
            &[vec![StyledSpan::plain("Hello")], vec![StyledSpan::plain("World")]],
            &[],
            [20, 16, 12, 255],
            false,
            [20, 16, 12, 255],
            false,
            0,
        );
        assert_eq!(bucket.quad_count(), 10, "10 non-space letters -> 10 glyph quads");

        // Verify first glyph quad has outward CCW winding matching +Z normal
        let v0 = Vec3::from_array(bucket.vertices[0].pos);
        let v1 = Vec3::from_array(bucket.vertices[1].pos);
        let v2 = Vec3::from_array(bucket.vertices[2].pos);
        let tri_n = (v2 - v0).cross(v1 - v0);
        assert!(tri_n.dot(placement.normal) > 0.0, "sign text quad winding must face outward");
        assert!(v0.z > placement.center.z + placement.thickness * 0.5);
    }

    #[test]
    fn java_formatting_codes_and_3d_styles() {
        // Java rule: color resets formatting; formatting after color stacks; §r resets all;
        // Bedrock §g is ignored without changing color.
        let mut spans = Vec::new();
        parse_section_codes("§l§cRed§l§oBI§m§nUS§gStill§rPlain", TextStyle::default(), &mut spans);
        assert_eq!(spans_plain_text(&spans), "RedBIUSStillPlain");
        assert_eq!(spans[0].text, "Red");
        assert_eq!(spans[0].style.color, Some([0xFF, 0x55, 0x55]));
        assert!(!spans[0].style.bold, "Java color code §c must reset prior §l bold");

        assert_eq!(spans[1].text, "BI");
        assert_eq!(spans[1].style.color, Some([0xFF, 0x55, 0x55]));
        assert!(spans[1].style.bold && spans[1].style.italic);

        assert_eq!(spans[2].text, "USStill");
        assert!(spans[2].style.strikethrough && spans[2].style.underlined);
        assert_eq!(spans[2].style.color, Some([0xFF, 0x55, 0x55]));

        assert_eq!(spans[3].text, "Plain");
        assert_eq!(spans[3].style, TextStyle::default());

        // Verify 3D bold + underline + strikethrough + italic emit expected quads & shear
        let mut reg = BlockRegistry::with_pre113_defaults();
        let sign = reg.intern(
            mcedit_core::BlockState::new("minecraft:oak_wall_sign").with_prop("facing", "south"),
        );
        let placement = SignPlacement::from_block(
            glam::IVec3::ZERO,
            reg.get_state(sign),
            reg.get_meta(sign),
        );
        let mut styled_line = Vec::new();
        parse_section_codes("§6§l§o§m§nA", TextStyle::default(), &mut styled_line);
        let mut bucket = MeshBucket::default();
        push_sign_text_quads(
            &mut bucket,
            &placement,
            &[styled_line],
            &[],
            [20, 16, 12, 255],
            false,
            [20, 16, 12, 255],
            false,
            0,
        );
        // 1 underline + 1 strikethrough + 2 bold glyph strikes = 4 quads, all Gold (#FFAA00)
        assert_eq!(bucket.quad_count(), 4);
        assert!(bucket.vertices.iter().all(|v| v.color == [0xFF, 0xAA, 0x00, 255]));
        // Third quad (index 8..12) is the italic glyph: TL.x > BL.x along +X
        assert!(bucket.vertices[8].pos[0] > bucket.vertices[11].pos[0]);
    }

    #[test]
    fn clear_glass_atlas_and_mesher_emit_translucent_and_cull_shared_faces() {
        let reg = BlockRegistry::with_pre113_defaults();
        let atlas = TextureAtlas::load_offline_fallback(&reg, None, true);

        // Regular glass tile [1, 3]: translucent body + subtle corner ticks, NO baked-in tile border
        let center_glass = *atlas.rgba.get_pixel(16 + 8, 48 + 8);
        let edge_glass = *atlas.rgba.get_pixel(16 + 4, 48);
        let tick_glass = *atlas.rgba.get_pixel(16 + 2, 48 + 3);
        assert!(center_glass[3] > 0 && center_glass[3] < 96);
        assert_eq!(edge_glass, center_glass);
        assert!(tick_glass[3] > center_glass[3]);
        // Border tile [63, 63] is pure white for connected outer border strips
        let [bx, by] = CLEAR_GLASS_BORDER_TILE;
        assert_eq!(
            *atlas.rgba.get_pixel(bx as u32 * 16, by as u32 * 16),
            image::Rgba([255, 255, 255, 255])
        );
        // All 16 stained glass tiles [0..16, 19] have clean translucent bodies without baked borders
        for col in 0..16u32 {
            let center = *atlas.rgba.get_pixel(col * 16 + 8, 19 * 16 + 8);
            let edge = *atlas.rgba.get_pixel(col * 16 + 4, 19 * 16);
            assert!(center[3] >= 32 && center[3] <= 140);
            assert_eq!(edge, center);
        }

        // 2x2x1 glass wall: culls internal faces, greedy-merges body to 6 exterior quads,
        // and emits connected outer borders ONLY along outer edges (none in the middle!)
        let glass = reg.find_by_legacy(20, 0).unwrap();
        assert!(reg.get_meta(glass).is_glass);
        let mut chunk = Chunk::new(ChunkPos::new(0, 0), 0, 15);
        for dy in 0..2 {
            for dx in 0..2 {
                chunk.set_block(4 + dx, 64 + dy, 4, glass);
            }
        }
        let snap = ChunkNeighborSnapshot {
            center: std::sync::Arc::new(chunk),
            east: None,
            west: None,
            south: None,
            north: None,
        };
        let mesh = mesh_chunk_full(
            &snap,
            &reg,
            MeshOptions {
                clear_glass: true,
                ..Default::default()
            },
        );
        assert!(mesh.packed_cutout.is_empty());
        // 2x2x1 prism body greedy-merges into 6 exterior faces
        assert_eq!(mesh.packed_translucent.len(), 6);
        // Connected border strips:
        //   South (2x2): 4 corner blocks x 2 outer edges = 8
        //   North (2x2): 8
        //   East (1x2): 2 blocks x 3 outer edges = 6
        //   West (1x2): 6
        //   Up (2x1):   6
        //   Down (2x1): 6
        // Total = 40 outer border quads (vs 16*4=64 if internal seams had borders!)
        assert_eq!(mesh.translucent.quad_count(), 40);
    }

    #[test]
    fn non_cube_blocks_crop_sub_block_uvs_without_stretching() {
        let mut reg = BlockRegistry::with_pre113_defaults();
        let step = 1.0 / (GRID_DIM as f32);

        // 1. Bottom stone slab: side faces sample ONLY the bottom half of the tile (dv ~= 0.5 * step)
        let slab = reg.find_by_legacy(44, 0).unwrap();
        assert_eq!(reg.get_meta(slab).shape, mcedit_core::BlockShape::Slab);
        let mut chunk = Chunk::new(ChunkPos::new(0, 0), 0, 15);
        chunk.set_block(2, 64, 2, slab);
        let snap = ChunkNeighborSnapshot {
            center: std::sync::Arc::new(chunk),
            east: None,
            west: None,
            south: None,
            north: None,
        };
        let mesh = mesh_chunk_full(&snap, &reg, MeshOptions::default());
        // Side quad (e.g. Face::East = quad index 0) should have half-tile V span, full-tile U span
        let east_verts = &mesh.alpha_cutout.vertices[0..4];
        let du = (east_verts[1].uv[0] - east_verts[0].uv[0]).abs();
        let dv = (east_verts[2].uv[1] - east_verts[0].uv[1]).abs();
        assert!((du - step).abs() < 0.001, "expected full-width U span, got {du}");
        assert!((dv - step * 0.5).abs() < 0.001, "expected half-height V span, got {dv}");

        // 2. Closed bottom trapdoor: Up face is full 1x1 tile, East 3px side edge is 3/16 tile tall
        let trapdoor = reg.intern(
            mcedit_core::BlockState::new("minecraft:oak_trapdoor")
                .with_prop("half", "bottom")
                .with_prop("open", "false"),
        );
        let mut td_chunk = Chunk::new(ChunkPos::new(0, 0), 0, 15);
        td_chunk.set_block(2, 64, 2, trapdoor);
        let td_snap = ChunkNeighborSnapshot {
            center: std::sync::Arc::new(td_chunk),
            east: None,
            west: None,
            south: None,
            north: None,
        };
        let td_mesh = mesh_chunk_full(&td_snap, &reg, MeshOptions::default());
        // Quad 0 = Face::East (3/16 tall), Quad 2 = Face::Up (full 1x1)
        let td_east = &td_mesh.alpha_cutout.vertices[0..4];
        let td_up = &td_mesh.alpha_cutout.vertices[8..12];
        let td_east_dv = (td_east[2].uv[1] - td_east[0].uv[1]).abs();
        let td_up_dv = (td_up[2].uv[1] - td_up[0].uv[1]).abs();
        assert!(
            (td_east_dv - step * 0.1875).abs() < 0.001,
            "trapdoor side should sample 3/16 V span, got {td_east_dv}"
        );
        assert!(
            (td_up_dv - step).abs() < 0.001,
            "trapdoor top should sample full V span, got {td_up_dv}"
        );

        // 3. Straight oak stairs: 6 base faces + 5 step faces (hidden Face::Down skipped) = 11 quads,
        // and step side face (quad 6 = Face::East of step) samples half-width & half-height UV
        let stairs = reg.intern(
            mcedit_core::BlockState::new("minecraft:oak_stairs")
                .with_prop("facing", "north")
                .with_prop("half", "bottom")
                .with_prop("shape", "straight"),
        );
        let mut st_chunk = Chunk::new(ChunkPos::new(0, 0), 0, 15);
        st_chunk.set_block(2, 64, 2, stairs);
        let st_snap = ChunkNeighborSnapshot {
            center: std::sync::Arc::new(st_chunk),
            east: None,
            west: None,
            south: None,
            north: None,
        };
        let st_mesh = mesh_chunk_full(&st_snap, &reg, MeshOptions::default());
        assert_eq!(st_mesh.alpha_cutout.quad_count(), 11);
        let step_east = &st_mesh.alpha_cutout.vertices[6 * 4..6 * 4 + 4];
        let step_du = (step_east[1].uv[0] - step_east[0].uv[0]).abs();
        let step_dv = (step_east[2].uv[1] - step_east[0].uv[1]).abs();
        assert!(
            (step_du - step * 0.5).abs() < 0.001 && (step_dv - step * 0.5).abs() < 0.001,
            "stair step side should sample 0.5x0.5 sub-tile UV, got ({step_du}, {step_dv})"
        );
    }

    #[test]
    fn modern_blocks_atlas_has_zero_slot_collisions_and_meshes_all_eras() {
        let reg = BlockRegistry::with_pre113_defaults();
        let atlas = TextureAtlas::fallback_atlas(&reg);

        // 1. Every MODERN_TILE_SPECS slot must be unique, in-bounds, not colliding with CLEAR_GLASS_BORDER_TILE
        let mut seen = ahash::AHashSet::new();
        for spec in mcedit_core::MODERN_TILE_SPECS {
            assert!(
                (spec.slot[0] as u32) < GRID_DIM && (spec.slot[1] as u32) < GRID_DIM,
                "modern slot {:?} out of 64x64 bounds",
                spec.slot
            );
            assert_ne!(spec.slot, crate::atlas::CLEAR_GLASS_BORDER_TILE);
            assert!(
                seen.insert(spec.slot),
                "duplicate modern atlas slot {:?} for '{}'",
                spec.slot,
                spec.pack_stem
            );
            // Synthesized tile must have at least one non-zero-alpha pixel
            let x0 = (spec.slot[0] as u32) * 16;
            let y0 = (spec.slot[1] as u32) * 16;
            let mut any_opaque = false;
            for dy in 0..16 {
                for dx in 0..16 {
                    if atlas.rgba.get_pixel(x0 + dx, y0 + dy).0[3] > 0 {
                        any_opaque = true;
                        break;
                    }
                }
            }
            assert!(any_opaque, "modern tile '{}' synthesized all-transparent", spec.pack_stem);
        }

        // 2. Spot-check iconic blocks across every Minecraft era (1.9 through 26.4.1)
        let checks = [
            ("minecraft:end_rod", mcedit_core::BlockShape::Rod),
            ("minecraft:shulker_box", mcedit_core::BlockShape::Cube),
            ("minecraft:blue_ice", mcedit_core::BlockShape::Cube),
            ("minecraft:tube_coral_block", mcedit_core::BlockShape::Cube),
            ("minecraft:barrel", mcedit_core::BlockShape::Cube),
            ("minecraft:lantern", mcedit_core::BlockShape::Lantern),
            ("minecraft:campfire", mcedit_core::BlockShape::Campfire),
            ("minecraft:honey_block", mcedit_core::BlockShape::Cube),
            ("minecraft:crimson_planks", mcedit_core::BlockShape::Cube),
            ("minecraft:warped_stairs", mcedit_core::BlockShape::Stairs),
            ("minecraft:blackstone_wall", mcedit_core::BlockShape::Wall),
            ("minecraft:netherite_block", mcedit_core::BlockShape::Cube),
            ("minecraft:chain", mcedit_core::BlockShape::Chain),
            ("minecraft:iron_chain", mcedit_core::BlockShape::Chain),
            ("minecraft:copper_chain", mcedit_core::BlockShape::Chain),
            ("minecraft:oxidized_copper_lantern", mcedit_core::BlockShape::Lantern),
            ("minecraft:oak_shelf", mcedit_core::BlockShape::Cube),
            ("minecraft:poplar_planks", mcedit_core::BlockShape::Cube),
            ("minecraft:red_poplar_leaves", mcedit_core::BlockShape::Leaves),
            ("minecraft:cinnabar_brick_stairs", mcedit_core::BlockShape::Stairs),
            ("minecraft:sulfur_wall", mcedit_core::BlockShape::Wall),
            ("minecraft:snow_brick_slab", mcedit_core::BlockShape::Slab),
            ("minecraft:red_wool_stairs", mcedit_core::BlockShape::Stairs),
            ("minecraft:cyan_concrete_slab", mcedit_core::BlockShape::Slab),
            ("minecraft:deepslate_diamond_ore", mcedit_core::BlockShape::Cube),
            ("minecraft:oxidized_cut_copper_slab", mcedit_core::BlockShape::Slab),
            ("minecraft:amethyst_block", mcedit_core::BlockShape::Cube),
            ("minecraft:white_candle", mcedit_core::BlockShape::Candle),
            ("minecraft:sculk_catalyst", mcedit_core::BlockShape::Cube),
            ("minecraft:mud_brick_wall", mcedit_core::BlockShape::Wall),
            ("minecraft:cherry_leaves", mcedit_core::BlockShape::Leaves),
            ("minecraft:bamboo_mosaic_stairs", mcedit_core::BlockShape::Stairs),
            ("minecraft:waxed_weathered_copper_grate", mcedit_core::BlockShape::Cube),
            ("minecraft:trial_spawner", mcedit_core::BlockShape::Cube),
            ("minecraft:pale_oak_planks", mcedit_core::BlockShape::Cube),
            ("minecraft:creaking_heart", mcedit_core::BlockShape::Cube),
            ("minecraft:resin_brick_stairs", mcedit_core::BlockShape::Stairs),
            ("minecraft:dried_ghast", mcedit_core::BlockShape::Cake),
        ];
        let mut chunk = Chunk::new(ChunkPos::new(0, 0), 0, 15);
        for (i, &(name, expected_shape)) in checks.iter().enumerate() {
            let id = reg
                .find_by_name(name)
                .unwrap_or_else(|| panic!("modern block '{name}' not registered"));
            let meta = reg.get_meta(id);
            assert_eq!(meta.shape, expected_shape, "wrong shape for '{name}'");
            assert_ne!(meta.face_tiles[0], [0, 21], "'{name}' fell back to missing tile");
            chunk.set_block(i % 16, 64 + (i / 16) as i32 * 2, 4, id);
        }
        let snap = ChunkNeighborSnapshot {
            center: std::sync::Arc::new(chunk),
            east: None,
            west: None,
            south: None,
            north: None,
        };
        let mesh = mesh_chunk_full(&snap, &reg, MeshOptions::default());
        assert!(!mesh.is_empty());
    }

    #[test]
    fn legacy_1122_stem_and_block_name_mappings() {
        assert_eq!(map_1122_stem_to_modern("planks_oak"), vec!["oak_planks"]);
        assert_eq!(map_1122_stem_to_modern("log_big_oak_top"), vec!["dark_oak_log_top"]);
        assert_eq!(map_1122_stem_to_modern("wool_colored_silver"), vec!["light_gray_wool"]);
        assert_eq!(map_1122_stem_to_modern("grass_top"), vec!["grass_block_top"]);
        assert_eq!(map_1122_stem_to_modern("door_wood_upper"), vec!["oak_door_top"]);

        let red_wool = mcedit_core::BlockState::new("minecraft:wool").with_prop("color", "red");
        assert_eq!(mcedit_core::canonical_modern_block_name(&red_wool, Some(14)), "red_wool");
        let granite = mcedit_core::BlockState::new("minecraft:stone").with_prop("variant", "smooth_granite");
        assert_eq!(mcedit_core::canonical_modern_block_name(&granite, Some(2)), "polished_granite");
    }

    #[test]
    fn dynamic_jar_atlas_resolves_all_26_4_1_blocks_when_jar_present() {
        let jar_path = std::path::Path::new(
            "/Users/nixuge/.gemini/antigravity-cli/brain/c7f4d7c8-9c5b-4ac6-9d2f-2d2af4613ecc/scratch/client.jar",
        );
        if !jar_path.is_file() {
            return;
        }
        let tmp = std::env::temp_dir().join(format!("mcedit_jar_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let repacked = tmp.join("modern-26.4.1.zip");
        let copied = repack_client_jar_to_asset_zip(jar_path, &repacked, false).unwrap();
        assert!(copied > 4000, "expected >4000 asset files, got {copied}");

        let manifest = InstalledMcAssets {
            modern_version: Some("26.4.1".into()),
            modern_archive: Some("modern-26.4.1.zip".into()),
            has_old_1122: false,
            old_archive: None,
        };
        manifest.save(&tmp).unwrap();

        let mut reg = BlockRegistry::with_pre113_defaults();
        let atlas = TextureAtlas::load_with_mc_assets(&mut reg, &tmp, false, None, true, false);
        assert_eq!(atlas.source_version.as_deref(), Some("26.4.1"));
        assert!(!atlas.using_old_textures);

        // Verify ALL 1,310 non-air blocks from 26.4.1 (INCLUDING all 14 heads/skulls!)
        // resolve cleanly to real non-missing Mojang textures (neither Unknown `[0,21]` nor Special `[1,21]`).
        let jar_file = std::fs::File::open(jar_path).unwrap();
        let mut zf = zip::ZipArchive::new(jar_file).unwrap();
        let mut checked = 0usize;
        for i in 0..zf.len() {
            let entry = zf.by_index(i).unwrap();
            if let Some(slug) = entry
                .name()
                .strip_prefix("assets/minecraft/blockstates/")
                .and_then(|s| s.strip_suffix(".json"))
            {
                if matches!(slug, "air" | "cave_air" | "void_air" | "light") {
                    continue;
                }
                let full = format!("minecraft:{slug}");
                let id = reg
                    .find_by_name(&full)
                    .unwrap_or_else(|| panic!("26.4.1 block '{full}' missing from registry"));
                let meta = reg.get_meta(id);
                assert_ne!(
                    meta.face_tiles[0],
                    UNKNOWN_BLOCK_TILE,
                    "26.4.1 block '{full}' resolved to unknown '?' tile!"
                );
                assert_ne!(
                    meta.face_tiles[0],
                    SPECIAL_BLOCK_TILE,
                    "26.4.1 block '{full}' resolved to fallback special tile!"
                );
                checked += 1;
            }
        }
        assert!(checked >= 1309, "expected >= 1309 non-air 26.4.1 blocks, checked {checked}");

        // Verify Unknown [0,21] and Special [1,21] tiles are visibly distinct
        assert_ne!(
            *atlas.rgba.get_pixel(8, 21 * 16 + 8),
            *atlas.rgba.get_pixel(16 + 8, 21 * 16 + 8)
        );
        // Verify player_head uses real Steve entity texture (NOT soul_sand!) and BlockShape::Head
        let phead = reg.find_by_name("minecraft:player_head").unwrap();
        let soul = reg.find_by_name("minecraft:soul_sand").unwrap();
        assert_eq!(reg.get_meta(phead).shape, mcedit_core::BlockShape::Head);
        assert_ne!(reg.get_meta(phead).face_tiles[Face::North.index()], reg.get_meta(soul).face_tiles[0]);

        // Verify legacy pre-1.13 red wool & grass also received dynamic Mojang tiles
        let legacy_red_wool = reg.find_by_legacy(35, 14).unwrap();
        let modern_red_wool = reg.find_by_name("minecraft:red_wool").unwrap();
        assert_eq!(
            reg.get_meta(legacy_red_wool).face_tiles,
            reg.get_meta(modern_red_wool).face_tiles
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn barrier_style_toggle_and_custom_models_mesh_cleanly() {
        let mut reg = BlockRegistry::with_pre113_defaults();
        let barrier = reg.find_by_name("minecraft:barrier").unwrap();
        let bmeta = reg.get_meta(barrier);
        assert!(bmeta.is_barrier);
        assert!(!bmeta.is_glass, "barrier must not be treated as clear glass");

        // 1. Original barrier style (even with clear_glass=true): renders in alpha_cutout, NOT translucent
        let mut b_chunk = Chunk::new(ChunkPos::new(0, 0), 0, 15);
        b_chunk.set_block(4, 64, 4, barrier);
        b_chunk.set_block(5, 64, 4, barrier);
        let b_snap = ChunkNeighborSnapshot {
            center: std::sync::Arc::new(b_chunk),
            east: None,
            west: None,
            south: None,
            north: None,
        };
        let orig_mesh = mesh_chunk_full(
            &b_snap,
            &reg,
            MeshOptions {
                clear_glass: true,
                barrier_glass_style: false,
                ..Default::default()
            },
        );
        assert!(!orig_mesh.packed_cutout.is_empty());
        assert!(orig_mesh.packed_translucent.is_empty());

        // 2. Glass-like barrier style: translucent body + connected red outer borders
        let glass_mesh = mesh_chunk_full(
            &b_snap,
            &reg,
            MeshOptions {
                clear_glass: false,
                barrier_glass_style: true,
                ..Default::default()
            },
        );
        assert!(glass_mesh.packed_cutout.is_empty());
        assert_eq!(glass_mesh.packed_translucent.len(), 6);
        assert!(!glass_mesh.translucent.is_empty());

        // 3. Custom pixel-UV models: lantern, iron_chain, standing/wall banner, standing/wall head
        let lantern = reg.intern(
            mcedit_core::BlockState::new("minecraft:lantern").with_prop("hanging", "true"),
        );
        let chain = reg.intern(
            mcedit_core::BlockState::new("minecraft:iron_chain").with_prop("axis", "x"),
        );
        let s_banner = reg.intern(
            mcedit_core::BlockState::new("minecraft:red_banner").with_prop("rotation", "4"),
        );
        let w_banner = reg.intern(
            mcedit_core::BlockState::new("minecraft:blue_wall_banner").with_prop("facing", "east"),
        );
        let p_head = reg.intern(
            mcedit_core::BlockState::new("minecraft:player_head").with_prop("rotation", "2"),
        );
        let pw_head = reg.intern(
            mcedit_core::BlockState::new("minecraft:player_wall_head").with_prop("facing", "north"),
        );
        assert_eq!(reg.get_meta(s_banner).shape, mcedit_core::BlockShape::StandingBanner);
        assert_eq!(reg.get_meta(w_banner).shape, mcedit_core::BlockShape::WallBanner);
        assert_eq!(reg.get_meta(p_head).shape, mcedit_core::BlockShape::Head);
        assert_eq!(reg.get_meta(pw_head).shape, mcedit_core::BlockShape::WallHead);

        // Verify lantern body+cap emit into `opaque` (never alpha-discarded on mip edges!)
        // while its crossed chain loop emits into `alpha_cutout`.
        {
            let mut ch = Chunk::new(ChunkPos::new(0, 0), 0, 15);
            ch.set_block(4, 64, 4, lantern);
            let snap = ChunkNeighborSnapshot {
                center: std::sync::Arc::new(ch),
                east: None,
                west: None,
                south: None,
                north: None,
            };
            let m = mesh_chunk_full(&snap, &reg, MeshOptions::default());
            assert_eq!(m.opaque.quad_count(), 12, "lantern body(6) + cap(6) must be opaque");
            assert_eq!(m.alpha_cutout.quad_count(), 2, "lantern chain loop(2) must be alpha_cutout");
        }

        for (name, id) in [
            ("lantern", lantern),
            ("iron_chain", chain),
            ("red_banner", s_banner),
            ("blue_wall_banner", w_banner),
            ("player_head", p_head),
            ("player_wall_head", pw_head),
        ] {
            let mut ch = Chunk::new(ChunkPos::new(0, 0), 0, 15);
            ch.set_block(4, 64, 4, id);
            let snap = ChunkNeighborSnapshot {
                center: std::sync::Arc::new(ch),
                east: None,
                west: None,
                south: None,
                north: None,
            };
            let m = mesh_chunk_full(&snap, &reg, MeshOptions::default());
            let verts = if !m.alpha_cutout.is_empty() {
                &m.alpha_cutout.vertices
            } else {
                &m.opaque.vertices
            };
            assert!(
                !verts.is_empty(),
                "custom model '{name}' must emit non-empty geometry"
            );
            for v in verts {
                assert!(
                    v.uv[0] >= 0.0 && v.uv[0] <= 1.0 && v.uv[1] >= 0.0 && v.uv[1] <= 1.0,
                    "custom model '{name}' emitted out-of-range UV {:?}",
                    v.uv
                );
            }
        }
    }
}
