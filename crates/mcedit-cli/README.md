# `mcedit-cli` — Headless Minecraft World Inspector & Renderer

`mcedit-cli` is a **read-only**, windowless CLI for inspecting, querying, comparing, and rendering Minecraft worlds (Java Anvil pre-1.13 and post-1.13 through 1.21+, including negative Y, modded blocks, separate 1.17+ `entities/` files, and custom resource packs). It is specifically designed for **automated AI agents** and scripts that need both structured spatial data (`--json` / JSONL) and visual screenshots (3D renders, 2D overhead maps, cutaways, contact sheets, and world diff renders).

---

## Quick Start

### Build
```bash
cd rewrite
cargo build --release --bin mcedit-cli
# Binary: ./target/release/mcedit-cli
```
Add `--offline` if building without network access. `mcedit-cli` has **no GUI/windowing dependencies** (`winit`/`egui` are not linked) and renders via headless `wgpu` offscreen buffers (hardware GPU with automatic software fallback).

### Safety Guarantee
Every command in `mcedit-cli` opens worlds strictly **read-only**. It never modifies `level.dat`, region `.mca` files, or player data.

---

## Recommended Workflow for AI Agents

Do **not** guess coordinates blindly. Follow this loop:

1. **Orient first (`info`)**: Run `mcedit-cli info <world> --json` to get world metadata, spawn point, players, available dimensions, chunk bounds, and **chunk clusters** (built areas grouped automatically so you immediately know where structures live even if they are far from `0,0`).
2. **Get a bird's-eye view (`map`)**: Render a top-down 2D map with `--ruler` (`mcedit-cli map <world> -o map.png --ruler`) so you can read exact `X`/`Z` coordinates directly off the image margins.
3. **Locate points of interest (`find`)**: Search for signs (especially with `--commands-only`), command blocks, chests, beacons, or named entities to pinpoint coordinates without scanning visually.
4. **Capture multi-angle views (`shot`)**: Use `--frame-box` with `--views iso-nw,iso-se,top,front` to produce a single labeled 2×2 contact sheet in one render call. For interiors or underground structures, add `--clip-y-max <Y>` (slice the roof off) or `--clip-box ...`.
5. **Connect pixels back to exact blocks (`raycast` & `inspect`)**: Every `shot --json` returns the exact `pos`, `yaw_deg`, `pitch_deg`, `fov_deg`, `width`, and `height` of every rendered view. If you spot something interesting at normalized image position `(u, v)` in a screenshot, pass that camera pose + `--pixel u,v` to `raycast` to get the exact block coordinates, block state, and block-entity NBT (sign text, chest inventory, command block command, etc.).
6. **Use `session` for multi-step investigations**: If you will run more than 2–3 queries or renders on the same world, spawn `mcedit-cli session <world>` and talk over JSONL stdin/stdout. It keeps the world, decoded chunks, and uploaded GPU meshes warm across commands.

---

## Global Conventions & Gotchas

- **Coordinates**: Standard Minecraft world coordinates `(X, Y, Z)`.
- **Bounding boxes (`--box`, `--frame-box`, `--clip-box`, `--highlight-box`, `--stats-box`)**:
  - Format: `x1,y1,z1..x2,y2,z2` (a `:` separator is also accepted: `x1,y1,z1:x2,y2,z2`).
  - **Both corners are inclusive**, and corner order does not matter (min/max are normalized automatically).
- **Dimensions (`--dim`)**:
  - `overworld` | `ow` | `0` (default)
  - `nether` | `the_nether` | `-1`
  - `end` | `the_end` | `1`
  - Any integer dimension ID (e.g., `7` for modded dimensions)
- **Glob patterns (`--match` / `-m`)**: Case-insensitive ASCII globs supporting `*` and `?` (e.g. `*command_block*`, `minecraft:*_sign`, `minecraft:zombie`).
- **View presets (`--angle`, `--views`)**:
  - Isometric: `iso-nw` (alias `nw`), `iso-ne` (`ne`), `iso-sw` (`sw`), `iso-se` (`se`)
  - Cardinal: `north` (`n`), `south` (`s`), `east` (`e`), `west` (`w`), `top` (`overhead`, `up`)
  - Relative aliases: `front` (= `south`), `back` (= `north`), `left` (= `west`), `right` (= `east`)
- **Multi-view output (`--views` / `--orbit`)**:
  - If `-o` is a normal path (e.g. `-o sheet.png`), all views are tiled into a single **labeled contact sheet PNG**.
  - If `-o` contains `{view}` (e.g. `-o shots/view_{view}.png`), each view is saved as a separate PNG.
- **Output format & exit codes**:
  - Pass `--json` for machine-readable JSON on `stdout`.
  - On error, prints `error: <message>` to `stderr` and exits with code `1`. (In `session` mode, errors return `{"ok":false,"error":"..."}` on `stdout` without killing the process.)

---

## Command Reference

### 1. `info` — World Summary & Cluster Discovery
```bash
mcedit-cli info <world> [--dim overworld|nether|end|ID] [--clusters N] [--json]
```
Returns level metadata (`level_name`, `format`, `data_version`, `seed`, `game_type`, `time`, `day_time`, `spawn_pos`, `y_bounds`), all dimensions and chunk counts, all players (name, UUID/ID, dimension, position, rotation), overall `block_bounds_xz` (`[min_x, min_z, max_x, max_z]`), and the top `N` (default `10`) 8-connected **chunk clusters** sorted by chunk count, each with `min_chunk`, `max_chunk`, `block_min`, `block_max`, and `center_block`.

```bash
mcedit-cli info ./saves/MyWorld --json
```

---

### 2. `find` — Locate Blocks, Signs, and Entities
```bash
mcedit-cli find <world> blocks --match <glob> [--box x1,y1,z1..x2,y2,z2] [--center X,Z --radius N] [--limit N] [--dim ...] [--json]
mcedit-cli find <world> signs [--contains TEXT] [--commands-only] [--box ...] [--center X,Z --radius N] [--limit N] [--dim ...] [--json]
mcedit-cli find <world> entities [--match <glob>] [--named-only] [--box ...] [--center X,Z --radius N] [--limit N] [--dim ...] [--json]
```
- **Important**: `find blocks` requires `--match <glob>` (or `-m <glob>`), not a positional argument.
- `--radius N` is in **chunks** around `--center X,Z` (defaults to world focus/spawn if `--center` is omitted).
- `--limit N` defaults to `200`. Response includes `total_found` and `truncated` so you know if more matches exist.
- `find blocks` uses palette-skipping per chunk section, so scanning large worlds for rare blocks is fast.
- `find signs` parses both pre-1.20 (`Text1`–`Text4`) and 1.20+ (`front_text` / `back_text`) signs, stripping Minecraft formatting codes and extracting `clickEvent` commands (`run_command`, `suggest_command`, `open_url`, etc., including 1.21.5+ SNBT click events).
- `find entities` scans both legacy chunk entities and 1.17+ separate `entities/` region files, returning position, entity ID, custom name, and item stack info (for dropped items / item frames).

Examples:
```bash
mcedit-cli find ./saves/MyWorld signs --commands-only --json
mcedit-cli find ./saves/MyWorld blocks --match "*command_block*" --box -64,0,-64..64,128,64 --json
mcedit-cli find ./saves/MyWorld entities --named-only --json
```

---

### 3. `inspect` — Exact Block, Region Palette, Floorplan Slice, or Raw NBT
```bash
mcedit-cli inspect <world> --at X,Y,Z [--at X2,Y2,Z2 ...] [--dim ...] [--json]
mcedit-cli inspect <world> --box x1,y1,z1..x2,y2,z2 [--top N] [--dim ...] [--json]
mcedit-cli inspect <world> --slice-y Y --box x1,y1,z1..x2,y2,z2 [--dim ...] [--json]
mcedit-cli inspect <world> --nbt level|player:<name>|block:X,Y,Z [--dim ...]
```
- `--at X,Y,Z` (repeatable): exact block ID, display name, blockstate properties, legacy `(id, data)` if pre-1.13, `sky_light`, `block_light`, and full block-entity NBT (plus parsed `sign` text/commands if it's a sign).
- `--box ... [--top N]`: block counts and volume stats for a bounding box (`--top` defaults to `50`).
- `--slice-y Y --box ...`: renders an ASCII 2D floorplan at elevation `Y` with a symbol legend (very useful for reading maze layouts, redstone circuits, or room walls without even loading a GPU).
- `--nbt <target>`: dumps full NBT as pretty JSON for `level` (`level.dat`), `player:<name-or-uuid>`, or `block:X,Y,Z` (block entity at that coordinate).

Examples:
```bash
mcedit-cli inspect ./saves/MyWorld --at 4,66,4 --at 4,65,4 --json
mcedit-cli inspect ./saves/MyWorld --slice-y 65 --box 0,65,0..15,65,15
mcedit-cli inspect ./saves/MyWorld --nbt block:4,66,4
```

---

### 4. `raycast` — Pixel-to-World Coordinate Picking
```bash
mcedit-cli raycast <world> --pos X,Y,Z (--look-at X,Y,Z | --yaw DEG --pitch DEG) \
  [--pixel U,V] [--width W] [--height H] [--fov F] [--max-dist D] [--dim ...] [--json]
```
Casts a ray from the exact same camera projection used by `shot` and returns `hit`, `block_pos`, `adjacent_pos`, `face`, `distance`, and full `BlockInspection` (including sign text / block-entity NBT).

- `--pixel U,V`:
  - If **both `U <= 1.0` and `V <= 1.0`**, treated as **normalized image coordinates** (`0,0` = top-left, `0.5,0.5` = center, `1,1` = bottom-right).
  - Otherwise treated as **absolute pixel coordinates** within `--width × --height`.
  - If omitted, casts straight along the camera center ray.
- Defaults: `--width 1280`, `--height 720`, `--fov 70`, `--max-dist 256`.

Example (picking a pixel at 62% width, 45% height from a previous `shot --json` pose):
```bash
mcedit-cli raycast ./saves/MyWorld --pos 24.5,78.0,24.5 --yaw -135 --pitch -30 \
  --width 1280 --height 720 --fov 70 --pixel 0.62,0.45 --json
```

---

### 5. `shot` & `map` — Headless GPU Screenshots & 2D Overhead Maps
```bash
mcedit-cli shot <world> -o <out.png> [options]
mcedit-cli map  <world> -o <out.png> [options]
```
`map` is identical to `shot --mode 2d` with `--ruler` enabled by default.

#### Camera Flags
| Flag | Default | Description |
| --- | --- | --- |
| `-o`, `--out`, `--output <path>` | *(required)* | Output PNG path. Include `{view}` when using `--views`/`--orbit` to save separate files instead of a contact sheet. |
| `--mode 3d\|2d` | `3d` (`2d` for `map`) | Perspective 3D or orthographic top-down 2D map. |
| `--pos X,Y,Z` | auto | Explicit camera world coordinates. |
| `--look-at X,Y,Z` | — | Point camera directly at target world coordinates. |
| `--yaw DEG` / `--pitch DEG` | auto | Explicit Euler angles (degrees). |
| `--at-spawn` | `false` | Auto-frame around world spawn. |
| `--at-player <name\|"">` | — | Place camera at player's eye position & rotation (pass `""` for first player). |
| `--frame-box x1,y1,z1..x2,y2,z2` | — | Automatically position camera to cleanly frame the entire box. |
| `--angle <preset>` | `iso-nw` | Camera direction for auto-framing (`iso-nw`, `iso-ne`, `iso-sw`, `iso-se`, `north`, `south`, `east`, `west`, `top`, `front`, `back`, `left`, `right`). |
| `--views v1,v2,...` | — | Render multiple presets into a labeled contact sheet (or separate `{view}` PNGs). |
| `--orbit N` | — | Render an `N`-angle 360° turntable contact sheet around the target. |
| `--scale PX` | auto | Pixels per block in 2D mode (overrides auto-fit zoom). |
| `--ruler` / `--no-ruler` | `false` (`true` for `map`) | Draw crisp X/Z world-coordinate axis ticks along top & left margins in 2D mode. |

#### Rendering, Cutaway & Overlay Flags
| Flag | Default | Description |
| --- | --- | --- |
| `--width W` / `--height H` | `1280` / `720` | Resolution per view (for contact sheets, each tile is `W × H`). |
| `--fov F` | `70.0` | Vertical field of view in degrees (3D mode). |
| `--dim <dim>` | `overworld` | Dimension to render. |
| `--view-distance N` | `32` | Total chunk radius rendered (uses 3D/2D LODs beyond `--detail-distance`). |
| `--detail-distance N` | `12` | Full-detail LOD0 chunk radius around camera/target. |
| `--resource-pack <pack.zip>` | embedded | Optional Minecraft resource pack `.zip` or folder for custom textures. |
| `--clip-box x1,y1,z1..x2,y2,z2` | — | Cutaway: only mesh blocks inside this inclusive box (great for isolating a single building). |
| `--clip-y-min Y` / `--clip-y-max Y` | — | Horizontal cutaway slice (e.g. `--clip-y-max 72` removes roofs to expose interiors). |
| `--highlight-box x1,y1,z1..x2,y2,z2` | — | Draw a bright selection wireframe around a region of interest. |
| `--sign-text` / `--no-sign-text` | `true` | Render actual 3D sign text onto signs in the scene. |
| `--chunk-borders` | `false` | Draw 16×16 chunk grid borders. |
| `--floor-grid` | `false` | Draw horizontal reference floor grid. |
| `--entities` | `false` | Draw entity bounding boxes. |
| `--show-barriers` | `false` | Render invisible barrier blocks visibly. |
| `--show-hidden-ores` | `false` | Highlight buried ores (culls stone/underground cover). |
| `--fast-leaves` | `false` | Opaque leaves (faster, higher contrast). |
| `--clear-glass` | `false` | Borderless, streak-free smooth tinted glass & stained glass. |
| `--rough-graphics` | `false` | Disable smooth shading/details for simplified look. |
| `--black-skybox` | `false` | Solid black background instead of sky gradient (good for high-contrast cutouts). |
| `--json` | `false` | Print structured `ShotReport` JSON (paths, chunk counts, timing, and exact `CameraPoseJson` for every view). |

Examples:
```bash
# Auto-framed 2x2 cutaway contact sheet with sign text & region highlight
mcedit-cli shot ./saves/MyWorld -o sheet.png \
  --frame-box -20,60,-20..20,85,20 \
  --views iso-nw,iso-se,top,front \
  --clip-y-max 74 \
  --highlight-box 0,64,0..8,70,8 \
  --width 640 --height 480 --json

# Top-down 2D map centered on a specific region with X/Z coordinate ruler
mcedit-cli map ./saves/MyWorld -o map.png \
  --frame-box -128,0,-128..128,255,128 --width 1024 --height 1024 --ruler --json
```

---

### 6. `compare` — Visual & Exact Block Diff Between Two Worlds
```bash
mcedit-cli compare <world_a> <world_b> [-o <diff.png>] [compare options] [shot options...]
```
Compares **World A** and **World B** visually and/or statistically. You can request **only stats** (no `-o`, zero GPU needed), **only a visual diff PNG** (`-o diff.png`), or **both**.

#### Compare-Specific Flags
| Flag | Default | Description |
| --- | --- | --- |
| `--offset X,Y,Z` | `0,0,0` | Sub-chunk block alignment offset `[dx, dy, dz]`: World A `(x, y, z)` is compared against World B `(x + dx, y + dy, z + dz)`. |
| `--hide-matching` | `false` | Hide matching blocks completely (X-ray diffs-only mode — reveals buried differences). |
| `--ignore-properties` | `false` | Compare base block IDs only (ignores rotation, slab half, waterlogged, etc.). |
| `--view-mode <mode>` | `both` | `both` (alias `diff`/`all`), `only-a`, `only-b`, or `diffs-only` (sets `hide_matching`). |
| `--stats-box x1,y1,z1..x2,y2,z2` | — | Compute exact block counts (`matched`, `mismatched`, `only_in_a`, `only_in_b`) plus sample differing coordinates. |
| `--sample-limit N` | `50` | Maximum number of sample differing block coordinates returned in `stats.samples`. |

Also accepts all `shot` flags (`-o`, `--mode 2d`, `--frame-box`, `--views`, `--orbit`, `--clip-box`, `--clip-y-max`, `--dim`, `--json`, etc.).

#### Visual Diff Color Legend (for Vision Agents)
- **Normal texture** (or hidden with `--hide-matching`): blocks match in both worlds.
- **Vivid crimson red**: **Mismatch** — both worlds have a non-air block here, but they differ.
- **Bright sky blue**: **Only in World A** — solid in World A, air/missing in World B.
- **Deeper royal/cobalt blue**: **Only in World B** — air/missing in World A, solid in World B.

Example:
```bash
mcedit-cli compare ./saves/WorldA ./saves/WorldB \
  -o diff.png --offset 2,0,-1 --hide-matching \
  --frame-box 0,60,0..32,80,32 --stats-box 0,60,0..32,80,32 --json
```

---

### 7. `session` — Persistent JSONL Daemon Mode (Recommended for Agents)
```bash
mcedit-cli session <world> [--resource-pack <pack.zip>]
```
Keeps the opened world, decoded chunk cache, and headless GPU renderer (with uploaded chunk/LOD meshes) alive across requests. GPU initialization is **lazy** — pure query sessions (`info`, `find`, `inspect`, `raycast`, stats-only `compare`) never even touch the GPU.

#### Protocol
1. On startup, `session` prints a single ready line to `stdout` and flushes:
   ```json
   {"event":"ready","level_name":"MyWorld","ok":true,"world":"/path/to/world"}
   ```
2. Send **one JSON object per line** on `stdin` (blank lines are ignored).
3. Each line produces **one JSON object on `stdout`** (flushed immediately):
   - Success: `{"ok":true,"data":<result>}`
   - Error: `{"ok":false,"error":"<message>"}`
4. Send `{"op":"quit"}` (or close `stdin` EOF) to exit cleanly.

#### Supported `op` Requests

| `op` | Required Fields | Optional Fields (with defaults) |
| --- | --- | --- |
| `"info"` | — | `dim` (`"overworld"`), `clusters` (`10`) |
| `"find"` | `kind`: `"blocks"` \| `"signs"` \| `"entities"` (`match` required when `kind=="blocks"`) | `dim` (`"overworld"`), `match`, `contains`, `commands_only` (`false`), `named_only` (`false`), `box` (`"x1,y1,z1..x2,y2,z2"`), `center` (`[x, z]`), `radius` (chunks), `limit` (`200`) |
| `"inspect"` | one of `at` (`[x,y,z]`), `at_many` (`[[x,y,z],...]`), `box`, `slice_y` (+ `box`), or `nbt` (`"level"` \| `"player:<name>"` \| `"block:X,Y,Z"`) | `dim` (`"overworld"`), `top` (`50`) |
| `"raycast"` | `pos` (`[x,y,z]`) | `dim` (`"overworld"`), `look_at` (`[x,y,z]`), `yaw` (`0.0`), `pitch` (`0.0`), `fov` (`70.0`), `width` (`1280`), `height` (`720`), `pixel` (`[u,v]`), `max_dist` (`256.0`) |
| `"shot"` | `output` (path string) | All `ShotRequest` fields below |
| `"map"` | `output` (path string) | Same as `shot` (`mode` is forced to `"2d"`; set `"ruler": true` if you want the X/Z ruler!) |
| `"compare"` | `world_b` (path string) | `offset` (`[0,0,0]`), `hide_matching` (`false`), `ignore_properties` (`false`), `view_mode` (`"both"`), `stats_box`, `sample_limit` (`50`), plus all `ShotRequest` fields flattened at the top level (`output`, `frame_box`, `views`, etc.) |
| `"quit"` | — | Exits cleanly with `{"ok":true,"data":{"bye":true}}` |

#### `ShotRequest` JSON Fields (used by `"shot"`, `"map"`, and flattened in `"compare"`)
```json
{
  "output": "out.png",
  "dim": "overworld",
  "mode": "3d",
  "width": 1280,
  "height": 720,
  "fov": 70.0,
  "pos": [20.0, 80.0, 20.0],
  "look_at": [0.0, 64.0, 0.0],
  "yaw": null,
  "pitch": null,
  "at_spawn": false,
  "at_player": null,
  "frame_box": "-16,60,-16..16,90,16",
  "angle": "iso-nw",
  "views": ["iso-nw", "iso-se", "top", "front"],
  "orbit": null,
  "scale": null,
  "ruler": false,
  "view_distance": 32,
  "detail_distance": 12,
  "resource_pack": null,
  "clip_box": null,
  "clip_y_min": null,
  "clip_y_max": 72,
  "highlight_box": null,
  "sign_text": true,
  "chunk_borders": false,
  "floor_grid": false,
  "entities": false,
  "show_barriers": false,
  "show_hidden_ores": false,
  "fast_leaves": false,
  "clear_glass": true,
  "old_textures": false,
  "rough_graphics": false,
  "black_skybox": false
}
```
All fields except `output` are optional and default to the values shown above (note: in JSON `"map"` ops, pass `"ruler": true` explicitly if you want the 2D coordinate ruler drawn).

#### Example JSONL Session
```bash
./target/release/mcedit-cli session ./saves/MyWorld <<'EOF'
{"op":"info"}
{"op":"find","kind":"signs","commands_only":true}
{"op":"map","output":"/tmp/map.png","width":1024,"height":1024,"ruler":true}
{"op":"shot","output":"/tmp/sheet.png","width":640,"height":480,"frame_box":"0,60,0..32,85,32","views":["iso-nw","iso-se","top","front"],"clip_y_max":75}
{"op":"raycast","pos":[30.0,82.0,30.0],"look_at":[16.0,68.0,16.0],"pixel":[0.5,0.5]}
{"op":"inspect","at":[16,68,16]}
{"op":"compare","world_b":"./saves/MyWorldBackup","output":"/tmp/diff.png","offset":[0,0,0],"hide_matching":true,"frame_box":"0,60,0..32,85,32","stats_box":"0,60,0..32,85,32"}
{"op":"quit"}
EOF
```

---

### 8. `assets` — Official Mojang Textures Cache
```bash
mcedit-cli assets status [--json]
mcedit-cli assets update [--old-textures] [--json]
mcedit-cli assets clear [--json]
```
MCEdit does not bundle copyrighted Mojang textures. Both `mcedit-rs` and `mcedit-cli` automatically share the same local Mojang asset cache:
- If assets have been downloaded (either via the `mcedit-rs` setup screen/settings or `mcedit-cli assets update`), renders automatically use official Mojang textures for all blocks up to the latest Minecraft release.
- Pass `--old-textures` to `assets update` to also download the official 1.12.2 classic texture overlay, and pass `--old-textures` to `shot` / `map` / `compare` (or `"old_textures": true` in `session`) to render with classic 1.12.2 textures.
- If no Mojang assets have been downloaded yet, `mcedit-cli` cleanly falls back to procedural offline colors.

---

## Performance & Quality Tips for Agents

- **Contact sheets save turns & tokens**: One `--views iso-nw,iso-se,top,front --width 640 --height 480` image gives four labeled angles in a single image read, instead of four separate renders.
- **Narrow `--view-distance` and `--detail-distance` for close-ups**: When framing a small structure (`--frame-box`), passing `--detail-distance 6 --view-distance 12` dramatically speeds up chunk loading and meshing.
- **Avoid GPU entirely when you only need exact facts**: `info`, `find`, `inspect` (including `--slice-y` ASCII floorplans and `--nbt`), `raycast`, and `compare --stats-box` (without `-o`) all run purely on CPU in milliseconds.
- **Switching resource packs in `session`**: Pass `--resource-pack <pack.zip>` at session startup, or override `resource_pack` per `shot`/`map`/`compare` request (the renderer hot-reloads the atlas only when the pack path changes).
