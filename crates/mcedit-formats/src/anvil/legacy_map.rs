use mcedit_core::BlockState;

/// Normalizes any pre-1.13 `BlockState` (e.g. from the Block Picker or a 1.12 schematic)
/// into its valid post-1.13 / 26.3+ flattened block name and properties, while leaving
/// already-flattened 1.13–26.3+ block states intact.
pub fn normalize_post113_block_state(state: &BlockState) -> BlockState {
    let mut name = state.name.clone();
    let mut props = state.properties.clone();
    props.remove("data");
    props.remove("legacy_data");

    match name.as_str() {
        "minecraft:stone" => {
            if let Some(v) = props.remove("variant") {
                name = match v.as_str() {
                    "granite" => "minecraft:granite",
                    "smooth_granite" => "minecraft:polished_granite",
                    "diorite" => "minecraft:diorite",
                    "smooth_diorite" => "minecraft:polished_diorite",
                    "andesite" => "minecraft:andesite",
                    "smooth_andesite" => "minecraft:polished_andesite",
                    _ => "minecraft:stone",
                }
                .to_string();
            }
        }
        "minecraft:grass" => {
            name = "minecraft:grass_block".to_string();
        }
        "minecraft:grass_path" => {
            name = "minecraft:dirt_path".to_string();
        }
        "minecraft:dirt" => match props.remove("variant").as_deref() {
            Some("coarse_dirt") => {
                name = "minecraft:coarse_dirt".to_string();
                props.remove("snowy");
            }
            Some("podzol") => {
                name = "minecraft:podzol".to_string();
            }
            _ => {
                props.remove("snowy");
            }
        },
        "minecraft:planks" => {
            let v = props.remove("variant").unwrap_or_else(|| "oak".to_string());
            name = format!("minecraft:{v}_planks");
        }
        "minecraft:sapling" => {
            let v = props.remove("type").unwrap_or_else(|| "oak".to_string());
            name = format!("minecraft:{v}_sapling");
        }
        "minecraft:sand" => {
            let v = props.remove("variant");
            if v.as_deref() == Some("red_sand") {
                name = "minecraft:red_sand".to_string();
            }
        }
        "minecraft:log" | "minecraft:log2" => {
            let default_v = if name == "minecraft:log2" { "acacia" } else { "oak" };
            let v = props
                .remove("variant")
                .unwrap_or_else(|| default_v.to_string());
            if props.get("axis").map(|s| s.as_str()) == Some("none") {
                props.insert("axis".to_string(), "y".to_string());
                name = format!("minecraft:{v}_wood");
            } else {
                name = format!("minecraft:{v}_log");
            }
        }
        "minecraft:leaves" | "minecraft:leaves2" => {
            let default_v = if name == "minecraft:leaves2" { "acacia" } else { "oak" };
            let v = props
                .remove("variant")
                .unwrap_or_else(|| default_v.to_string());
            props.remove("check_decay");
            props.remove("decayable");
            name = format!("minecraft:{v}_leaves");
        }
        "minecraft:sponge" => {
            let w = props.remove("wet");
            if w.as_deref() == Some("true") {
                name = "minecraft:wet_sponge".to_string();
            }
        }
        "minecraft:sandstone" => {
            if let Some(t) = props.remove("type") {
                name = match t.as_str() {
                    "chiseled_sandstone" => "minecraft:chiseled_sandstone",
                    "smooth_sandstone" => "minecraft:cut_sandstone",
                    _ => "minecraft:sandstone",
                }
                .to_string();
            }
        }
        "minecraft:red_sandstone" => {
            if let Some(t) = props.remove("type") {
                name = match t.as_str() {
                    "chiseled_red_sandstone" => "minecraft:chiseled_red_sandstone",
                    "smooth_red_sandstone" => "minecraft:cut_red_sandstone",
                    _ => "minecraft:red_sandstone",
                }
                .to_string();
            }
        }
        "minecraft:tallgrass" => {
            name = match props.remove("type").as_deref() {
                Some("dead_bush") => "minecraft:dead_bush",
                Some("fern") => "minecraft:fern",
                _ => "minecraft:short_grass",
            }
            .to_string();
        }
        "minecraft:deadbush" => {
            name = "minecraft:dead_bush".to_string();
        }
        "minecraft:yellow_flower" => {
            props.remove("type");
            name = "minecraft:dandelion".to_string();
        }
        "minecraft:red_flower" => {
            name = match props.remove("type").as_deref() {
                Some("blue_orchid") => "minecraft:blue_orchid",
                Some("allium") => "minecraft:allium",
                Some("houstonia") => "minecraft:azure_bluet",
                Some("red_tulip") => "minecraft:red_tulip",
                Some("orange_tulip") => "minecraft:orange_tulip",
                Some("white_tulip") => "minecraft:white_tulip",
                Some("pink_tulip") => "minecraft:pink_tulip",
                Some("oxeye_daisy") => "minecraft:oxeye_daisy",
                _ => "minecraft:poppy",
            }
            .to_string();
        }
        "minecraft:wool"
        | "minecraft:carpet"
        | "minecraft:stained_glass"
        | "minecraft:stained_glass_pane"
        | "minecraft:concrete"
        | "minecraft:concrete_powder" => {
            let col = props.remove("color").unwrap_or_else(|| "white".to_string());
            let col = if col == "silver" { "light_gray" } else { col.as_str() };
            let suffix = name.strip_prefix("minecraft:").unwrap_or(&name);
            name = format!("minecraft:{col}_{suffix}");
        }
        "minecraft:stained_hardened_clay" => {
            let col = props.remove("color").unwrap_or_else(|| "white".to_string());
            let col = if col == "silver" { "light_gray" } else { col.as_str() };
            name = format!("minecraft:{col}_terracotta");
        }
        "minecraft:hardened_clay" => {
            name = "minecraft:terracotta".to_string();
        }
        "minecraft:stonebrick" => {
            name = match props.remove("variant").as_deref() {
                Some("mossy_stonebrick") => "minecraft:mossy_stone_bricks",
                Some("cracked_stonebrick") => "minecraft:cracked_stone_bricks",
                Some("chiseled_stonebrick") => "minecraft:chiseled_stone_bricks",
                _ => "minecraft:stone_bricks",
            }
            .to_string();
        }
        "minecraft:monster_egg" => {
            name = match props.remove("variant").as_deref() {
                Some("cobblestone") => "minecraft:infested_cobblestone",
                Some("stone_brick") => "minecraft:infested_stone_bricks",
                Some("mossy_brick") => "minecraft:infested_mossy_stone_bricks",
                Some("cracked_brick") => "minecraft:infested_cracked_stone_bricks",
                Some("chiseled_brick") => "minecraft:infested_chiseled_stone_bricks",
                _ => "minecraft:infested_stone",
            }
            .to_string();
        }
        "minecraft:quartz_block" => {
            if let Some(v) = props.remove("variant") {
                match v.as_str() {
                    "chiseled" => name = "minecraft:chiseled_quartz_block".to_string(),
                    "lines_y" => {
                        name = "minecraft:quartz_pillar".to_string();
                        props.insert("axis".to_string(), "y".to_string());
                    }
                    "lines_x" => {
                        name = "minecraft:quartz_pillar".to_string();
                        props.insert("axis".to_string(), "x".to_string());
                    }
                    "lines_z" => {
                        name = "minecraft:quartz_pillar".to_string();
                        props.insert("axis".to_string(), "z".to_string());
                    }
                    _ => {}
                }
            }
        }
        "minecraft:prismarine" => {
            if let Some(v) = props.remove("variant") {
                name = match v.as_str() {
                    "prismarine_bricks" => "minecraft:prismarine_bricks",
                    "dark_prismarine" => "minecraft:dark_prismarine",
                    _ => "minecraft:prismarine",
                }
                .to_string();
            }
        }
        "minecraft:cobblestone_wall" => {
            if props.remove("variant").as_deref() == Some("mossy_cobblestone") {
                name = "minecraft:mossy_cobblestone_wall".to_string();
            }
            props.clear();
        }
        "minecraft:wooden_slab" | "minecraft:double_wooden_slab" => {
            let is_double = name == "minecraft:double_wooden_slab";
            let v = props.remove("variant").unwrap_or_else(|| "oak".to_string());
            if let Some(h) = props.remove("half") {
                props.insert("type".to_string(), h);
            } else if is_double {
                props.insert("type".to_string(), "double".to_string());
            }
            name = format!("minecraft:{v}_slab");
        }
        "minecraft:stone_slab"
        | "minecraft:double_stone_slab"
        | "minecraft:stone_slab2"
        | "minecraft:double_stone_slab2"
        | "minecraft:purpur_slab"
        | "minecraft:purpur_double_slab" => {
            let is_double = name.contains("double");
            props.remove("seamless");
            let v = props.remove("variant").unwrap_or_else(|| {
                if name.contains("purpur") {
                    "purpur".to_string()
                } else if name.contains("slab2") {
                    "red_sandstone".to_string()
                } else {
                    "stone".to_string()
                }
            });
            if let Some(h) = props.remove("half") {
                props.insert("type".to_string(), h);
            } else if is_double {
                props.insert("type".to_string(), "double".to_string());
            }
            name = match v.as_str() {
                "stone" => "minecraft:smooth_stone_slab",
                "sandstone" => "minecraft:sandstone_slab",
                "wood_old" => "minecraft:petrified_oak_slab",
                "cobblestone" => "minecraft:cobblestone_slab",
                "brick" => "minecraft:brick_slab",
                "stone_brick" => "minecraft:stone_brick_slab",
                "nether_brick" => "minecraft:nether_brick_slab",
                "quartz" => "minecraft:quartz_slab",
                "red_sandstone" => "minecraft:red_sandstone_slab",
                "purpur" | "default" => "minecraft:purpur_slab",
                _ => "minecraft:stone_slab",
            }
            .to_string();
        }
        "minecraft:brick_block" => name = "minecraft:bricks".to_string(),
        "minecraft:nether_brick" => name = "minecraft:nether_bricks".to_string(),
        "minecraft:red_nether_brick" => name = "minecraft:red_nether_bricks".to_string(),
        "minecraft:end_bricks" => name = "minecraft:end_stone_bricks".to_string(),
        "minecraft:magma" => name = "minecraft:magma_block".to_string(),
        "minecraft:web" => name = "minecraft:cobweb".to_string(),
        "minecraft:waterlily" => name = "minecraft:lily_pad".to_string(),
        "minecraft:reeds" => name = "minecraft:sugar_cane".to_string(),
        "minecraft:snow_layer" => name = "minecraft:snow".to_string(),
        "minecraft:noteblock" => name = "minecraft:note_block".to_string(),
        "minecraft:golden_rail" => name = "minecraft:powered_rail".to_string(),
        "minecraft:mob_spawner" => name = "minecraft:spawner".to_string(),
        "minecraft:wooden_door" => name = "minecraft:oak_door".to_string(),
        "minecraft:trapdoor" => name = "minecraft:oak_trapdoor".to_string(),
        "minecraft:fence" => name = "minecraft:oak_fence".to_string(),
        "minecraft:fence_gate" => name = "minecraft:oak_fence_gate".to_string(),
        "minecraft:wooden_pressure_plate" => name = "minecraft:oak_pressure_plate".to_string(),
        "minecraft:wooden_button" => name = "minecraft:oak_button".to_string(),
        "minecraft:stone_stairs" => name = "minecraft:cobblestone_stairs".to_string(),
        "minecraft:quartz_ore" => name = "minecraft:nether_quartz_ore".to_string(),
        "minecraft:slime" => name = "minecraft:slime_block".to_string(),
        "minecraft:melon_block" => name = "minecraft:melon".to_string(),
        "minecraft:lit_pumpkin" => name = "minecraft:jack_o_lantern".to_string(),
        "minecraft:lit_furnace" => {
            name = "minecraft:furnace".to_string();
            props.insert("lit".to_string(), "true".to_string());
        }
        "minecraft:lit_redstone_ore" => {
            name = "minecraft:redstone_ore".to_string();
            props.insert("lit".to_string(), "true".to_string());
        }
        "minecraft:lit_redstone_lamp" => {
            name = "minecraft:redstone_lamp".to_string();
            props.insert("lit".to_string(), "true".to_string());
        }
        "minecraft:sign" | "minecraft:standing_sign" => name = "minecraft:oak_sign".to_string(),
        "minecraft:wall_sign" => name = "minecraft:oak_wall_sign".to_string(),
        "minecraft:tnt" => {
            props.remove("explode");
        }
        "minecraft:pumpkin" => {
            props.remove("facing");
        }
        "minecraft:cauldron" => {
            props.remove("level");
        }
        "minecraft:flower_pot" => {
            props.remove("contents");
        }
        "minecraft:anvil" => {
            props.remove("damage");
        }
        "minecraft:skull" => {
            name = "minecraft:skeleton_skull".to_string();
            props.remove("nodrop");
            props.remove("facing");
        }
        _ => {}
    }

    // "variant" was removed from all vanilla blocks in 1.13 The Flattening
    props.remove("variant");

    BlockState {
        name,
        properties: props,
    }
}
