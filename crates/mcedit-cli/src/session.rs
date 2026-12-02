use crate::args::{ArgCursor, parse_box, parse_dim};
use crate::compare::{CompareRequest, execute_compare};
use crate::queries::{
    SearchScope, build_world_info, find_blocks, find_entities, find_signs, inspect_block,
    inspect_nbt, inspect_region, inspect_slice, run_raycast_query,
};
use crate::render_ctx::HeadlessRenderer;
use crate::shot::{ShotRequest, execute_shot};
use crate::world_ctx::WorldContext;
use glam::{IVec3, Vec3};
use serde::Deserialize;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum SessionOp {
    Info {
        #[serde(default = "default_dim")]
        dim: String,
        #[serde(default = "default_clusters")]
        clusters: usize,
    },
    Find {
        kind: String,
        #[serde(default = "default_dim")]
        dim: String,
        #[serde(rename = "match")]
        pattern: Option<String>,
        contains: Option<String>,
        #[serde(default)]
        commands_only: bool,
        #[serde(default)]
        named_only: bool,
        #[serde(rename = "box")]
        box_str: Option<String>,
        center: Option<[i32; 2]>,
        radius: Option<i32>,
        #[serde(default = "default_limit")]
        limit: usize,
    },
    Inspect {
        #[serde(default = "default_dim")]
        dim: String,
        at: Option<[i32; 3]>,
        #[serde(default)]
        at_many: Vec<[i32; 3]>,
        #[serde(rename = "box")]
        box_str: Option<String>,
        slice_y: Option<i32>,
        nbt: Option<String>,
        #[serde(default = "default_top")]
        top: usize,
    },
    Raycast {
        #[serde(default = "default_dim")]
        dim: String,
        pos: [f32; 3],
        look_at: Option<[f32; 3]>,
        #[serde(default)]
        yaw: f32,
        #[serde(default)]
        pitch: f32,
        #[serde(default = "default_fov")]
        fov: f32,
        #[serde(default = "default_width")]
        width: u32,
        #[serde(default = "default_height")]
        height: u32,
        pixel: Option<[f32; 2]>,
        #[serde(default = "default_max_dist")]
        max_dist: f32,
    },
    Shot(Box<ShotRequest>),
    Map(Box<ShotRequest>),
    Compare(Box<CompareRequest>),
    Quit,
}

fn default_dim() -> String {
    "overworld".to_string()
}
fn default_clusters() -> usize {
    10
}
fn default_limit() -> usize {
    200
}
fn default_top() -> usize {
    50
}
fn default_fov() -> f32 {
    70.0
}
fn default_width() -> u32 {
    1280
}
fn default_height() -> u32 {
    720
}
fn default_max_dist() -> f32 {
    256.0
}

fn ensure_gpu<'a>(
    gpu: &'a mut Option<HeadlessRenderer>,
    loaded_pack: &mut Option<PathBuf>,
    width: u32,
    height: u32,
    req_pack: Option<&Path>,
    default_pack: Option<&Path>,
    ctx: &WorldContext,
) -> Result<&'a mut HeadlessRenderer, String> {
    let want_pack = req_pack.or(default_pack);
    if gpu.is_none() {
        let reg = ctx.registry.read();
        *gpu = Some(HeadlessRenderer::new(width, height, want_pack, &reg)?);
        *loaded_pack = want_pack.map(Path::to_path_buf);
    } else if loaded_pack.as_deref() != want_pack {
        let reg = ctx.registry.read();
        gpu.as_mut().unwrap().reload_resource_pack(want_pack, &reg);
        *loaded_pack = want_pack.map(Path::to_path_buf);
    }
    Ok(gpu.as_mut().unwrap())
}

/// Processes a single JSONL request line and returns `(response_json, should_quit)`.
pub fn handle_session_line(
    line: &str,
    ctx: &mut WorldContext,
    gpu: &mut Option<HeadlessRenderer>,
    loaded_pack: &mut Option<PathBuf>,
    default_pack: Option<&Path>,
) -> (serde_json::Value, bool) {
    let op: SessionOp = match serde_json::from_str(line) {
        Ok(op) => op,
        Err(e) => {
            return (
                serde_json::json!({ "ok": false, "error": format!("invalid request JSON: {e}") }),
                false,
            );
        }
    };

    let res: Result<(serde_json::Value, bool), String> = (|| match op {
        SessionOp::Quit => Ok((serde_json::json!({ "bye": true }), true)),
        SessionOp::Info { dim, clusters } => {
            let d = parse_dim(&dim)?;
            let rep = build_world_info(ctx, d, clusters);
            Ok((serde_json::to_value(rep).map_err(|e| e.to_string())?, false))
        }
        SessionOp::Find {
            kind,
            dim,
            pattern,
            contains,
            commands_only,
            named_only,
            box_str,
            center,
            radius,
            limit,
        } => {
            let scope = SearchScope {
                dim: parse_dim(&dim)?,
                box_filter: box_str.as_deref().map(parse_box).transpose()?,
                center_xz: center.map(|[x, z]| (x, z)),
                radius_chunks: radius,
                limit,
            };
            let val = match kind.to_ascii_lowercase().as_str() {
                "blocks" | "block" => {
                    let pat = pattern.ok_or("find blocks requires 'match'")?;
                    serde_json::to_value(find_blocks(ctx, scope, &pat))
                        .map_err(|e| e.to_string())?
                }
                "signs" | "sign" => serde_json::to_value(find_signs(
                    ctx,
                    scope,
                    contains.as_deref(),
                    commands_only,
                ))
                .map_err(|e| e.to_string())?,
                "entities" | "entity" => serde_json::to_value(find_entities(
                    ctx,
                    scope,
                    pattern.as_deref(),
                    named_only,
                ))
                .map_err(|e| e.to_string())?,
                other => return Err(format!("unknown find kind '{other}'")),
            };
            Ok((val, false))
        }
        SessionOp::Inspect {
            dim,
            at,
            at_many,
            box_str,
            slice_y,
            nbt,
            top,
        } => {
            let d = parse_dim(&dim)?;
            if let Some(spec) = nbt {
                return Ok((inspect_nbt(ctx, d, &spec)?, false));
            }
            if let Some(y) = slice_y {
                let b = parse_box(box_str.as_deref().ok_or("slice_y requires 'box'")?)?;
                return Ok((
                    serde_json::to_value(inspect_slice(ctx, d, y, b))
                        .map_err(|e| e.to_string())?,
                    false,
                ));
            }
            if !at_many.is_empty() {
                let res: Vec<_> = at_many
                    .into_iter()
                    .map(|p| inspect_block(ctx, d, IVec3::from_array(p)))
                    .collect();
                return Ok((serde_json::to_value(res).map_err(|e| e.to_string())?, false));
            }
            if let Some(p) = at {
                let res = inspect_block(ctx, d, IVec3::from_array(p));
                return Ok((serde_json::to_value(res).map_err(|e| e.to_string())?, false));
            }
            if let Some(bs) = box_str {
                let b = parse_box(&bs)?;
                let res = inspect_region(ctx, d, b, top);
                return Ok((serde_json::to_value(res).map_err(|e| e.to_string())?, false));
            }
            Err("inspect requires one of 'at', 'at_many', 'box', 'slice_y', or 'nbt'".into())
        }
        SessionOp::Raycast {
            dim,
            pos,
            look_at,
            yaw,
            pitch,
            fov,
            width,
            height,
            pixel,
            max_dist,
        } => {
            let d = parse_dim(&dim)?;
            let rep = run_raycast_query(
                ctx,
                d,
                Vec3::from_array(pos),
                look_at.map(Vec3::from_array),
                yaw,
                pitch,
                fov,
                width,
                height,
                pixel.map(|[u, v]| (u, v)),
                max_dist,
            );
            Ok((serde_json::to_value(rep).map_err(|e| e.to_string())?, false))
        }
        SessionOp::Shot(req) => {
            let g = ensure_gpu(
                gpu,
                loaded_pack,
                req.width,
                req.height,
                req.resource_pack.as_deref(),
                default_pack,
                ctx,
            )?;
            let rep = execute_shot(ctx, g, &req)?;
            Ok((serde_json::to_value(rep).map_err(|e| e.to_string())?, false))
        }
        SessionOp::Map(mut req) => {
            req.mode = "2d".to_string();
            let g = ensure_gpu(
                gpu,
                loaded_pack,
                req.width,
                req.height,
                req.resource_pack.as_deref(),
                default_pack,
                ctx,
            )?;
            let rep = execute_shot(ctx, g, &req)?;
            Ok((serde_json::to_value(rep).map_err(|e| e.to_string())?, false))
        }
        SessionOp::Compare(req) => {
            let g = if req.shot.output.is_some() {
                Some(ensure_gpu(
                    gpu,
                    loaded_pack,
                    req.shot.width,
                    req.shot.height,
                    req.shot.resource_pack.as_deref(),
                    default_pack,
                    ctx,
                )?)
            } else {
                None
            };
            let rep = execute_compare(ctx, g, &req)?;
            Ok((serde_json::to_value(rep).map_err(|e| e.to_string())?, false))
        }
    })();

    match res {
        Ok((data, quit)) => (serde_json::json!({ "ok": true, "data": data }), quit),
        Err(err) => (serde_json::json!({ "ok": false, "error": err }), false),
    }
}

pub fn run_session_cli(args: &[String]) -> Result<(), String> {
    let mut cur = ArgCursor::new(args);
    let mut world_path: Option<String> = None;
    let mut default_pack: Option<PathBuf> = None;

    while let Some(a) = cur.next() {
        match a {
            "-h" | "--help" => {
                println!(
                    "Usage: mcedit-cli session <world> [--resource-pack <pack.zip>]\n\n\
                     Persistent JSONL stdin/stdout session keeping the world, chunk cache, and headless GPU warm.\n\
                     Send one JSON request per line, e.g.:\n  \
                       {{\"op\":\"info\"}}\n  \
                       {{\"op\":\"find\",\"kind\":\"signs\"}}\n  \
                       {{\"op\":\"shot\",\"output\":\"out.png\",\"frame_box\":\"-16,60,-16..16,90,16\",\"views\":[\"iso-nw\",\"iso-se\",\"top\",\"front\"]}}\n  \
                       {{\"op\":\"map\",\"output\":\"map.png\",\"ruler\":true}}\n  \
                       {{\"op\":\"raycast\",\"pos\":[10,70,10],\"look_at\":[0,64,0],\"pixel\":[0.5,0.5]}}\n  \
                       {{\"op\":\"quit\"}}"
                );
                return Ok(());
            }
            "--resource-pack" => {
                default_pack = Some(PathBuf::from(cur.next_value("--resource-pack")?));
            }
            other if other.starts_with('-') => return Err(format!("unknown flag '{other}'")),
            other => {
                if world_path.is_some() {
                    return Err(format!("unexpected extra argument '{other}'"));
                }
                world_path = Some(other.to_string());
            }
        }
    }

    let path = world_path.ok_or("missing <world> path (see `mcedit-cli session --help`)")?;
    let mut ctx = WorldContext::open(Path::new(&path))?;
    let mut gpu: Option<HeadlessRenderer> = None;
    let mut loaded_pack: Option<PathBuf> = None;

    let mut stdout = std::io::stdout().lock();
    let ready = serde_json::json!({
        "ok": true,
        "event": "ready",
        "world": ctx.path.display().to_string(),
        "level_name": ctx.world.metadata.level_name,
    });
    writeln!(stdout, "{ready}").map_err(|e| e.to_string())?;
    stdout.flush().map_err(|e| e.to_string())?;

    let stdin = std::io::stdin();
    for line_res in stdin.lock().lines() {
        let line = line_res.map_err(|e| format!("stdin read error: {e}"))?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (resp, quit) = handle_session_line(
            trimmed,
            &mut ctx,
            &mut gpu,
            &mut loaded_pack,
            default_pack.as_deref(),
        );
        writeln!(stdout, "{resp}").map_err(|e| e.to_string())?;
        stdout.flush().map_err(|e| e.to_string())?;
        if quit {
            break;
        }
    }

    Ok(())
}
