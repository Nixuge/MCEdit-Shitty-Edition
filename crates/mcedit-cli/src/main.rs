mod args;
mod compare;
mod queries;
mod render_ctx;
mod session;
mod shot;
mod world_ctx;

fn print_help() {
    println!(
        "mcedit-cli {} — Headless Minecraft world inspector & renderer (for humans & AI agents)\n\n\
         USAGE:\n  \
           mcedit-cli <command> [args...]\n\n\
         COMMANDS:\n  \
           info <world>                   World metadata, players, dimensions, chunk bounds & clusters\n  \
           shot <world> -o <out.png>      Headless 3D/2D GPU screenshot (look-at, auto-frame, contact sheets, cutaways)\n  \
           map  <world> -o <map.png>      Top-down 2D overhead map with X/Z coordinate ruler\n  \
           compare <world_a> <world_b>    Visual diff screenshot and/or exact block diff statistics\n  \
           find <world> blocks|signs|entities  Discover blocks, sign text/commands, or entities\n  \
           inspect <world>                Inspect exact blocks, region palettes, 2D Y-slices, or raw NBT\n  \
           raycast <world>                Pick exact world block from camera pose + optional pixel UV\n  \
           session <world>                Persistent JSONL stdin/stdout session (warm GPU & chunk cache)\n\n\
         Run `mcedit-cli <command> --help` for full flags. Most commands accept `--json` for structured output.",
        env!("CARGO_PKG_VERSION")
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        print_help();
        std::process::exit(2);
    }

    let cmd = args[0].as_str();
    let rest = &args[1..];
    let res = match cmd {
        "-h" | "--help" | "help" => {
            print_help();
            Ok(())
        }
        "-V" | "--version" => {
            println!("mcedit-cli {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "info" => queries::run_info_cli(rest),
        "shot" => shot::run_shot_cli(rest, false),
        "map" => shot::run_shot_cli(rest, true),
        "compare" => compare::run_compare_cli(rest),
        "find" => queries::run_find_cli(rest),
        "inspect" => queries::run_inspect_cli(rest),
        "raycast" => queries::run_raycast_cli(rest),
        "session" => session::run_session_cli(rest),
        other => Err(format!(
            "unknown command '{other}' (run `mcedit-cli --help` for usage)"
        )),
    };

    if let Err(err) = res {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use crate::args::{ViewPreset, glob_match, parse_box};
    use crate::compare::{CompareRequest, execute_compare};
    use crate::queries::{
        SearchScope, build_world_info, find_blocks, find_entities, find_signs, inspect_block,
        inspect_nbt, inspect_region, inspect_slice, run_raycast_query,
    };
    use crate::render_ctx::HeadlessRenderer;
    use crate::session::handle_session_line;
    use crate::shot::{ShotRequest, execute_shot};
    use crate::world_ctx::WorldContext;
    use glam::{IVec3, Vec3};
    use mcedit_core::{BlockRegistry, BlockState, Chunk, ChunkPos, DimensionId, World};
    use mcedit_formats::{AnvilPost113Format, DEFAULT_MODERN_DATA_VERSION};
    use mcedit_nbt::{NbtCompound, NbtList, NbtTag};
    use mcedit_render::CameraController;
    use parking_lot::RwLock;
    use std::path::Path;
    use std::sync::Arc;

    fn build_fixture_world(dir: &Path, extra_diamond_at: Option<IVec3>) {
        let reg = Arc::new(RwLock::new(BlockRegistry::with_pre113_defaults()));
        let fmt = {
            let r = reg.read();
            AnvilPost113Format::create_new(
                dir,
                "CliTestWorld",
                42,
                1,
                IVec3::new(8, 65, 8),
                DEFAULT_MODERN_DATA_VERSION,
                &r,
            )
            .unwrap()
        };
        let mut world = World::open(Box::new(fmt), reg.clone(), 4).unwrap();
        let (stone, grass, diamond, sign_id) = {
            let mut w = reg.write();
            (
                w.intern(BlockState::new("minecraft:stone")),
                w.intern(BlockState::new("minecraft:grass_block")),
                w.intern(BlockState::new("minecraft:diamond_block")),
                w.intern(
                    BlockState::new("minecraft:oak_sign").with_prop("rotation", "0"),
                ),
            )
        };

        let mut chunk = Chunk::new(ChunkPos::new(0, 0), -4, 19);
        for z in 0..16 {
            for x in 0..16 {
                for y in 60..64 {
                    chunk.set_block(x, y, z, stone);
                }
                chunk.set_block(x, 64, z, grass);
            }
        }
        // Place a diamond pillar at (4, 65..67, 4) and a sign at (6, 65, 6)
        chunk.set_block(4, 65, 4, diamond);
        chunk.set_block(4, 66, 4, diamond);
        chunk.set_block(6, 65, 6, sign_id);
        if let Some(p) = extra_diamond_at {
            chunk.set_block(
                p.x.rem_euclid(16) as usize,
                p.y,
                p.z.rem_euclid(16) as usize,
                diamond,
            );
        }

        let mut sign_be = NbtCompound::new();
        sign_be.insert("id", "minecraft:sign");
        sign_be.insert("x", 6i32);
        sign_be.insert("y", 65i32);
        sign_be.insert("z", 6i32);
        sign_be.insert(
            "Text1",
            r#"{"text":"Hello Agent","clickEvent":{"action":"run_command","value":"/tp @p 0 70 0"}}"#,
        );
        chunk.block_entities.push(sign_be);

        let mut zombie = NbtCompound::new();
        zombie.insert("id", "minecraft:zombie");
        zombie.insert(
            "Pos",
            NbtList::from_items(vec![
                NbtTag::Double(8.5),
                NbtTag::Double(65.0),
                NbtTag::Double(8.5),
            ])
            .unwrap(),
        );
        zombie.insert("CustomName", r#"{"text":"§aGuard"}"#);
        chunk.entities.push(zombie);

        world.insert_chunk(DimensionId::Overworld, chunk);
        world.save_all().unwrap();
    }

    #[test]
    fn glob_box_and_camera_look_at_helpers() {
        assert!(glob_match("*command_block", "minecraft:repeating_command_block"));
        assert!(glob_match("diamond_*", "diamond_block"));
        assert!(!glob_match("gold_*", "diamond_block"));

        let b = parse_box("0,60,0..15,65,15").unwrap();
        assert_eq!(b.min, IVec3::new(0, 60, 0));
        assert_eq!(b.max, IVec3::new(16, 66, 16));
        assert_eq!(b.size(), IVec3::new(16, 6, 16));

        let mut cam = CameraController::default();
        cam.set_look_at(Vec3::new(10.0, 80.0, 10.0), Vec3::new(0.0, 64.0, 0.0));
        let expected = (Vec3::new(0.0, 64.0, 0.0) - Vec3::new(10.0, 80.0, 10.0)).normalize();
        assert!((cam.forward_vec() - expected).length() < 1e-4);

        assert_eq!(ViewPreset::parse("iso-nw").unwrap(), ViewPreset::IsoNw);
    }

    #[test]
    fn end_to_end_queries_compare_and_session() {
        let tmp = tempfile::tempdir().unwrap();
        let dir_a = tmp.path().join("world_a");
        let dir_b = tmp.path().join("world_b");
        build_fixture_world(&dir_a, None);
        // World B adds one diamond block at (10, 65, 10)
        build_fixture_world(&dir_b, Some(IVec3::new(10, 65, 10)));

        let mut ctx = WorldContext::open(&dir_a).unwrap();
        let dim = DimensionId::Overworld;

        // 1. info + cluster detection
        let info = build_world_info(&ctx, dim, 5);
        assert_eq!(info.level_name, "CliTestWorld");
        assert_eq!(info.chunk_count, 1);
        assert_eq!(info.clusters.len(), 1);
        assert_eq!(info.clusters[0].chunk_count, 1);

        // 2. find blocks / signs / entities
        let scope = SearchScope {
            dim,
            box_filter: None,
            center_xz: None,
            radius_chunks: None,
            limit: 100,
        };
        let found_blocks = find_blocks(&mut ctx, scope, "*diamond*");
        assert_eq!(found_blocks.total_found, 2);

        let found_signs = find_signs(&mut ctx, scope, Some("agent"), true);
        assert_eq!(found_signs.total_found, 1);
        assert_eq!(found_signs.signs[0].front_lines, vec!["Hello Agent"]);
        assert_eq!(found_signs.signs[0].click_commands[0].value, "/tp @p 0 70 0");

        let found_ents = find_entities(&mut ctx, scope, Some("*zombie"), true);
        assert_eq!(found_ents.total_found, 1);
        assert_eq!(found_ents.entities[0].custom_name.as_deref(), Some("Guard"));

        // 3. inspect block, region, slice, and NBT
        let blk = inspect_block(&mut ctx, dim, IVec3::new(4, 65, 4));
        assert_eq!(blk.block, "minecraft:diamond_block");

        let region = inspect_region(&mut ctx, dim, parse_box("0,64,0..15,66,15").unwrap(), 10);
        assert_eq!(region.total_blocks, 16 * 3 * 16);

        let slice = inspect_slice(&mut ctx, dim, 65, parse_box("3,65,3..7,65,7").unwrap());
        assert_eq!(slice.rows.len(), 5);
        assert_eq!(slice.rows[0].len(), 5);

        let sign_nbt = inspect_nbt(&mut ctx, dim, "block:6,65,6").unwrap();
        assert_eq!(sign_nbt.get("id").and_then(|v| v.as_str()), Some("minecraft:sign"));

        // 4. raycast straight at the diamond pillar at (4, 65, 4)
        let rc = run_raycast_query(
            &mut ctx,
            dim,
            Vec3::new(4.5, 72.0, 4.5),
            Some(Vec3::new(4.5, 65.5, 4.5)),
            0.0,
            0.0,
            70.0,
            640,
            480,
            Some((0.5, 0.5)),
            64.0,
        );
        assert!(rc.hit);
        assert_eq!(rc.block_pos, Some([4, 66, 4]));

        // 5. compare stats (no GPU needed)
        let cmp_req = CompareRequest {
            world_b: dir_b,
            stats_box: Some("0,64,0..15,66,15".to_string()),
            ..Default::default()
        };
        let cmp_rep = execute_compare(&mut ctx, None, &cmp_req).unwrap();
        let st = cmp_rep.stats.unwrap();
        assert_eq!(st.only_in_b, 1);
        assert_eq!(st.mismatched, 0);
        assert_eq!(st.only_in_a, 0);

        // 6. JSONL session roundtrip
        let mut gpu = None;
        let mut pack = None;
        let (resp, quit) =
            handle_session_line(r#"{"op":"info"}"#, &mut ctx, &mut gpu, &mut pack, None);
        assert!(!quit);
        assert_eq!(resp["ok"], true);
        assert_eq!(resp["data"]["level_name"], "CliTestWorld");

        let (resp_q, quit) =
            handle_session_line(r#"{"op":"quit"}"#, &mut ctx, &mut gpu, &mut pack, None);
        assert!(quit);
        assert_eq!(resp_q["ok"], true);
    }

    #[test]
    fn headless_gpu_renders_shot_contact_sheet_map_cutaway_and_compare() {
        let tmp = tempfile::tempdir().unwrap();
        let dir_a = tmp.path().join("world_a");
        let dir_b = tmp.path().join("world_b");
        build_fixture_world(&dir_a, None);
        build_fixture_world(&dir_b, Some(IVec3::new(10, 65, 10)));

        let mut ctx = WorldContext::open(&dir_a).unwrap();
        let Ok(mut gpu) = HeadlessRenderer::new(320, 240, None, &ctx.registry.read()) else {
            // Bare headless environment without any GPU or software rasterizer
            return;
        };

        // 1. Auto-framed 3D shot with highlight box & 3D sign text
        let shot_path = tmp.path().join("shot.png");
        let req = ShotRequest {
            output: Some(shot_path.clone()),
            width: 320,
            height: 240,
            frame_box: Some("0,60,0..15,67,15".to_string()),
            highlight_box: Some("4,65,4..4,66,4".to_string()),
            sign_text: true,
            ..Default::default()
        };
        let rep = execute_shot(&mut ctx, &mut gpu, &req).unwrap();
        assert_eq!(rep.chunks_lod0, 1);
        let img = image::open(&shot_path).unwrap().to_rgba8();
        assert_eq!(img.dimensions(), (320, 240));
        // Must contain more than a single flat sky color (terrain actually rendered!)
        let first = *img.get_pixel(0, 0);
        assert!(
            img.pixels().any(|p| *p != first),
            "rendered 3D screenshot should contain visible terrain pixels"
        );

        // 2. Multi-angle 2x2 contact sheet + cutaway clip_y_max
        let sheet_path = tmp.path().join("sheet.png");
        let sheet_req = ShotRequest {
            output: Some(sheet_path.clone()),
            width: 160,
            height: 120,
            frame_box: Some("0,60,0..15,67,15".to_string()),
            views: vec![
                "iso-nw".to_string(),
                "iso-se".to_string(),
                "top".to_string(),
                "front".to_string(),
            ],
            clip_y_max: Some(65),
            ..Default::default()
        };
        let sheet_rep = execute_shot(&mut ctx, &mut gpu, &sheet_req).unwrap();
        assert_eq!(sheet_rep.views.len(), 4);
        let sheet_img = image::open(&sheet_path).unwrap().to_rgba8();
        assert_eq!(sheet_img.dimensions(), (160 * 2 + 12, 120 * 2 + 12));

        // 3. 2D overhead map with coordinate ruler
        let map_path = tmp.path().join("map.png");
        let map_req = ShotRequest {
            output: Some(map_path.clone()),
            mode: "2d".to_string(),
            width: 256,
            height: 256,
            ruler: true,
            ..Default::default()
        };
        execute_shot(&mut ctx, &mut gpu, &map_req).unwrap();
        let map_img = image::open(&map_path).unwrap().to_rgba8();
        assert_eq!(map_img.dimensions(), (256, 256));

        // 4. Compare diff screenshot
        let diff_path = tmp.path().join("diff.png");
        let cmp_req = CompareRequest {
            world_b: dir_b,
            hide_matching: false,
            shot: ShotRequest {
                output: Some(diff_path.clone()),
                width: 240,
                height: 180,
                frame_box: Some("0,60,0..15,67,15".to_string()),
                ..Default::default()
            },
            ..Default::default()
        };
        let cmp_rep = execute_compare(&mut ctx, Some(&mut gpu), &cmp_req).unwrap();
        assert_eq!(cmp_rep.outputs.len(), 1);
        assert!(diff_path.is_file());
    }
}
