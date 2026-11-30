use egui::Color32;
use glam::IVec3;
use mcedit_nbt::{NbtCompound, NbtTag};
use mcedit_render::{
    StyledSpan, TextStyle, java_named_or_hex_color, parse_section_codes, spans_has_obfuscated,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignClickCommand {
    /// 1-based sign line index (`1..=4`).
    pub line: u8,
    /// `true` if from 1.20+ `back_text`, `false` if front (`Text1..4` or `front_text`).
    pub is_back: bool,
    /// Minecraft click event action (`run_command`, `suggest_command`, `open_url`, `copy_to_clipboard`, `change_page`, etc.).
    pub action: String,
    /// Command string, URL, or payload value.
    pub value: String,
}

impl SignClickCommand {
    /// Formats the action + value in a concise Minecraft-friendly display form.
    pub fn formatted_value(&self) -> String {
        match self.action.as_str() {
            "run_command" => {
                if self.value.starts_with('/') {
                    self.value.clone()
                } else {
                    format!("/{}", self.value)
                }
            }
            "suggest_command" => {
                if self.value.starts_with('/') {
                    format!("[suggest] {}", self.value)
                } else {
                    format!("[suggest] /{}", self.value)
                }
            }
            "open_url" => format!("[url] {}", self.value),
            "copy_to_clipboard" => format!("[copy] {}", self.value),
            "change_page" => format!("[page] {}", self.value),
            other => format!("[{other}] {}", self.value),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SignDisplay {
    pub block_pos: IVec3,
    pub front_lines: Vec<Vec<StyledSpan>>,
    pub back_lines: Vec<Vec<StyledSpan>>,
    pub front_color: Color32,
    pub back_color: Color32,
    pub front_glowing: bool,
    pub back_glowing: bool,
    pub is_hanging: bool,
    pub has_obfuscated: bool,
    pub click_commands: Vec<SignClickCommand>,
}

#[inline]
pub(super) fn is_sign_block_entity_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    bytes.len() >= 4 && bytes[bytes.len() - 4..].eq_ignore_ascii_case(b"sign")
}

#[inline]
fn is_hanging_sign_id(id: &str) -> bool {
    const NEEDLE: &[u8] = b"hanging_sign";
    id.as_bytes()
        .windows(NEEDLE.len())
        .any(|w| w.eq_ignore_ascii_case(NEEDLE))
}

struct ClickCollectCtx<'a> {
    line: u8,
    is_back: bool,
    out: &'a mut Vec<SignClickCommand>,
}

/// Extracts visible sign lines across pre-1.20 (`Text1..Text4`), 1.20+ (`front_text`/`back_text`),
/// and 1.21.5+ NBT compound text components in a single pass per line.
pub fn extract_sign_display(be: &NbtCompound) -> Option<SignDisplay> {
    let id = be.get_string("id")?;
    if !is_sign_block_entity_id(id) {
        return None;
    }
    let x = be.get_int("x")?;
    let y = be.get_int("y")?;
    let z = be.get_int("z")?;
    let is_hanging = is_hanging_sign_id(id);

    let mut front_lines: Vec<Vec<StyledSpan>> = Vec::new();
    let mut back_lines: Vec<Vec<StyledSpan>> = Vec::new();
    let mut click_commands: Vec<SignClickCommand> = Vec::new();
    let front_color_name: Option<&str>;
    let mut back_color_name: Option<&str> = None;
    let front_glowing;
    let mut back_glowing = false;

    if let Some(front) = be.get_compound("front_text") {
        if let Some(msgs) = front.get_list("messages") {
            for (idx, item) in msgs.items().iter().enumerate() {
                let mut spans = Vec::new();
                let mut ctx = ClickCollectCtx {
                    line: (idx + 1) as u8,
                    is_back: false,
                    out: &mut click_commands,
                };
                collect_nbt_component(item, TextStyle::default(), &mut spans, Some(&mut ctx));
                front_lines.push(spans);
            }
        }
        front_color_name = front.get_string("color");
        front_glowing = front.get_bool("has_glowing_text").unwrap_or(false);

        if let Some(back) = be.get_compound("back_text") {
            if let Some(msgs) = back.get_list("messages") {
                for (idx, item) in msgs.items().iter().enumerate() {
                    let mut spans = Vec::new();
                    let mut ctx = ClickCollectCtx {
                        line: (idx + 1) as u8,
                        is_back: true,
                        out: &mut click_commands,
                    };
                    collect_nbt_component(item, TextStyle::default(), &mut spans, Some(&mut ctx));
                    back_lines.push(spans);
                }
            }
            back_color_name = back.get_string("color");
            back_glowing = back.get_bool("has_glowing_text").unwrap_or(false);
        }
    } else {
        for (idx, key) in ["Text1", "Text2", "Text3", "Text4"].iter().enumerate() {
            if let Some(tag) = be.get(key) {
                let mut spans = Vec::new();
                let mut ctx = ClickCollectCtx {
                    line: (idx + 1) as u8,
                    is_back: false,
                    out: &mut click_commands,
                };
                collect_nbt_component(tag, TextStyle::default(), &mut spans, Some(&mut ctx));
                front_lines.push(spans);
            }
        }
        front_color_name = be.get_string("Color");
        front_glowing = be.get_bool("GlowingText").unwrap_or(false);
    }

    // Trim trailing/leading empty lines; skip completely blank signs with no commands
    let line_is_blank = |spans: &[StyledSpan]| spans.iter().all(|s| s.text.trim().is_empty());
    let trim_lines = |lines: Vec<Vec<StyledSpan>>| -> Vec<Vec<StyledSpan>> {
        let mut out: Vec<Vec<StyledSpan>> = lines
            .into_iter()
            .map(|mut spans| {
                while let Some(last) = spans.last_mut() {
                    let trimmed_len = last.text.trim_end().len();
                    last.text.truncate(trimmed_len);
                    if last.text.is_empty() {
                        spans.pop();
                    } else {
                        break;
                    }
                }
                spans
            })
            .collect();
        while out.last().is_some_and(|l| line_is_blank(l)) {
            out.pop();
        }
        while out.first().is_some_and(|l| line_is_blank(l)) {
            out.remove(0);
        }
        out
    };
    let front_lines = trim_lines(front_lines);
    let back_lines = trim_lines(back_lines);
    if front_lines.is_empty() && back_lines.is_empty() && click_commands.is_empty() {
        return None;
    }

    let has_obfuscated = front_lines.iter().any(|l| spans_has_obfuscated(l))
        || back_lines.iter().any(|l| spans_has_obfuscated(l));
    let front_color = mc_dye_color(front_color_name.unwrap_or("black"));
    let back_color = mc_dye_color(back_color_name.unwrap_or("black"));
    Some(SignDisplay {
        block_pos: IVec3::new(x, y, z),
        front_lines,
        back_lines,
        front_color,
        back_color,
        front_glowing,
        back_glowing,
        is_hanging,
        has_obfuscated,
        click_commands,
    })
}

/// Recursively extracts Minecraft Java Edition styled spans from text components across:
/// - Plain strings with `§` Java formatting codes (pre-1.8 and modern embedded codes)
/// - JSON text components (`{"text": "...", "color": "...", "bold": true, "extra": [...]}`) (1.8–1.21.4)
/// - Native NBT compound text components (`{text: "...", color: "...", extra: [...]}`) (1.21.5+)
pub fn extract_mc_styled_text(tag: &NbtTag) -> Vec<StyledSpan> {
    let mut out = Vec::new();
    collect_nbt_component(tag, TextStyle::default(), &mut out, None);
    out
}

fn push_unique_click_cmd(ctx: &mut ClickCollectCtx<'_>, action: &str, value: String) {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return;
    }
    let cmd = SignClickCommand {
        line: ctx.line,
        is_back: ctx.is_back,
        action: action.to_ascii_lowercase(),
        value: trimmed.to_string(),
    };
    if !ctx.out.contains(&cmd) {
        ctx.out.push(cmd);
    }
}

fn extract_nbt_click_event_from_compound(c: &NbtCompound, ctx: &mut ClickCollectCtx<'_>) {
    for key in ["click_event", "clickEvent"] {
        if let Some(ev) = c.get_compound(key)
            && let Some(action) = ev.get_string("action")
        {
            let val = ev
                .get_string("command")
                .or_else(|| ev.get_string("value"))
                .or_else(|| ev.get_string("url"))
                .or_else(|| ev.get_string("path"))
                .map(|s| s.to_string())
                .or_else(|| ev.get_int("page").map(|p| p.to_string()));
            if let Some(v) = val {
                push_unique_click_cmd(ctx, action, v);
            }
        }
    }
}

fn extract_json_click_event_from_map(
    map: &serde_json::Map<String, serde_json::Value>,
    ctx: &mut ClickCollectCtx<'_>,
) {
    for key in ["clickEvent", "click_event"] {
        if let Some(serde_json::Value::Object(ev)) = map.get(key)
            && let Some(action) = ev.get("action").and_then(|v| v.as_str())
        {
            let val_str = ev
                .get("command")
                .or_else(|| ev.get("value"))
                .or_else(|| ev.get("url"))
                .or_else(|| ev.get("path"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .or_else(|| {
                    ev.get("page")
                        .and_then(|v| v.as_i64())
                        .map(|p| p.to_string())
                });
            if let Some(v) = val_str {
                push_unique_click_cmd(ctx, action, v);
            }
        }
    }
}

fn collect_nbt_click_events_only(tag: &NbtTag, ctx: &mut ClickCollectCtx<'_>) {
    match tag {
        NbtTag::String(s) => {
            let trimmed = s.trim();
            if (trimmed.starts_with('{') || trimmed.starts_with('['))
                && let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed)
            {
                collect_json_click_events_only(&val, ctx);
            }
        }
        NbtTag::Compound(c) => {
            extract_nbt_click_event_from_compound(c, ctx);
            for list_key in ["extra", "with"] {
                if let Some(list) = c.get_list(list_key) {
                    for item in list.items() {
                        collect_nbt_click_events_only(item, ctx);
                    }
                }
            }
        }
        NbtTag::List(list) => {
            for item in list.items() {
                collect_nbt_click_events_only(item, ctx);
            }
        }
        _ => {}
    }
}

fn collect_json_click_events_only(val: &serde_json::Value, ctx: &mut ClickCollectCtx<'_>) {
    match val {
        serde_json::Value::Array(arr) => {
            for v in arr {
                collect_json_click_events_only(v, ctx);
            }
        }
        serde_json::Value::Object(map) => {
            extract_json_click_event_from_map(map, ctx);
            for key in ["extra", "with"] {
                if let Some(child) = map.get(key) {
                    collect_json_click_events_only(child, ctx);
                }
            }
        }
        _ => {}
    }
}

fn collect_nbt_component(
    tag: &NbtTag,
    inherited: TextStyle,
    out: &mut Vec<StyledSpan>,
    mut click_ctx: Option<&mut ClickCollectCtx<'_>>,
) {
    match tag {
        NbtTag::String(s) => collect_json_or_plain_component(s, inherited, out, click_ctx),
        NbtTag::Compound(c) => {
            if let Some(ctx) = click_ctx.as_deref_mut() {
                extract_nbt_click_event_from_compound(c, ctx);
            }
            let style = merge_nbt_style(c, inherited);
            if let Some(t) = c.get_string("text") {
                parse_section_codes(t, style, out);
            } else if let Some(t) = c.get_string("") {
                parse_section_codes(t, style, out);
            } else if let Some(tr) = c.get_string("translate") {
                parse_section_codes(tr, style, out);
            }
            if let Some(extra) = c.get_list("extra") {
                for item in extra.items() {
                    collect_nbt_component(item, style, out, click_ctx.as_deref_mut());
                }
            }
            if let Some(ctx) = click_ctx.as_deref_mut()
                && let Some(with_list) = c.get_list("with")
            {
                for item in with_list.items() {
                    collect_nbt_click_events_only(item, ctx);
                }
            }
        }
        NbtTag::List(list) => {
            let mut elem_base = inherited;
            for (i, item) in list.items().iter().enumerate() {
                if i == 0
                    && let NbtTag::Compound(c) = item
                {
                    elem_base = merge_nbt_style(c, inherited);
                }
                collect_nbt_component(item, elem_base, out, click_ctx.as_deref_mut());
            }
        }
        _ => {}
    }
}

fn merge_nbt_style(c: &NbtCompound, mut style: TextStyle) -> TextStyle {
    if let Some(col_name) = c.get_string("color")
        && let Some(rgb) = java_named_or_hex_color(col_name)
    {
        style.color = Some(rgb);
    }
    if let Some(b) = c.get_bool("bold") {
        style.bold = b;
    }
    if let Some(b) = c.get_bool("italic") {
        style.italic = b;
    }
    if let Some(b) = c.get_bool("underlined") {
        style.underlined = b;
    }
    if let Some(b) = c.get_bool("strikethrough") {
        style.strikethrough = b;
    }
    if let Some(b) = c.get_bool("obfuscated") {
        style.obfuscated = b;
    }
    style
}

fn collect_json_or_plain_component(
    raw: &str,
    inherited: TextStyle,
    out: &mut Vec<StyledSpan>,
    click_ctx: Option<&mut ClickCollectCtx<'_>>,
) {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "null" || trimmed == "\"\"" {
        return;
    }
    if (trimmed.starts_with('{') || trimmed.starts_with('[') || trimmed.starts_with('"'))
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed)
    {
        collect_json_component(&val, inherited, out, click_ctx);
        return;
    }
    parse_section_codes(trimmed, inherited, out);
}

fn merge_json_style(
    map: &serde_json::Map<String, serde_json::Value>,
    mut style: TextStyle,
) -> TextStyle {
    if let Some(col_name) = map.get("color").and_then(|v| v.as_str())
        && let Some(rgb) = java_named_or_hex_color(col_name)
    {
        style.color = Some(rgb);
    }
    if let Some(b) = map.get("bold").and_then(|v| v.as_bool()) {
        style.bold = b;
    }
    if let Some(b) = map.get("italic").and_then(|v| v.as_bool()) {
        style.italic = b;
    }
    if let Some(b) = map.get("underlined").and_then(|v| v.as_bool()) {
        style.underlined = b;
    }
    if let Some(b) = map.get("strikethrough").and_then(|v| v.as_bool()) {
        style.strikethrough = b;
    }
    if let Some(b) = map.get("obfuscated").and_then(|v| v.as_bool()) {
        style.obfuscated = b;
    }
    style
}

fn collect_json_component(
    val: &serde_json::Value,
    inherited: TextStyle,
    out: &mut Vec<StyledSpan>,
    mut click_ctx: Option<&mut ClickCollectCtx<'_>>,
) {
    match val {
        serde_json::Value::String(s) => parse_section_codes(s, inherited, out),
        serde_json::Value::Array(arr) => {
            let mut elem_base = inherited;
            for (i, v) in arr.iter().enumerate() {
                if i == 0
                    && let serde_json::Value::Object(map) = v
                {
                    elem_base = merge_json_style(map, inherited);
                }
                collect_json_component(v, elem_base, out, click_ctx.as_deref_mut());
            }
        }
        serde_json::Value::Object(map) => {
            if let Some(ctx) = click_ctx.as_deref_mut() {
                extract_json_click_event_from_map(map, ctx);
            }
            let style = merge_json_style(map, inherited);
            if let Some(t) = map.get("text").and_then(|v| v.as_str()) {
                parse_section_codes(t, style, out);
            } else if let Some(tr) = map.get("translate").and_then(|v| v.as_str()) {
                parse_section_codes(tr, style, out);
            }
            if let Some(extra) = map.get("extra") {
                collect_json_component(extra, style, out, click_ctx.as_deref_mut());
            }
            if let Some(ctx) = click_ctx
                && let Some(with_val) = map.get("with")
            {
                collect_json_click_events_only(with_val, ctx);
            }
        }
        serde_json::Value::Number(n) => parse_section_codes(&n.to_string(), inherited, out),
        serde_json::Value::Bool(b) => {
            parse_section_codes(if *b { "true" } else { "false" }, inherited, out);
        }
        serde_json::Value::Null => {}
    }
}

fn mc_dye_color(name: &str) -> Color32 {
    const DEFAULT_INK: Color32 = Color32::from_rgb(24, 18, 12); // dark ink on oak sign
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > 16 {
        return DEFAULT_INK;
    }
    let mut lower = [0u8; 16];
    for (dst, &src) in lower.iter_mut().zip(bytes) {
        *dst = src.to_ascii_lowercase();
    }
    let Ok(s) = std::str::from_utf8(&lower[..bytes.len()]) else {
        return DEFAULT_INK;
    };
    match s {
        "white" => Color32::from_rgb(250, 250, 250),
        "orange" => Color32::from_rgb(245, 130, 35),
        "magenta" => Color32::from_rgb(205, 85, 200),
        "light_blue" | "aqua" => Color32::from_rgb(80, 190, 240),
        "yellow" => Color32::from_rgb(250, 225, 60),
        "lime" => Color32::from_rgb(120, 215, 45),
        "pink" => Color32::from_rgb(245, 145, 175),
        "gray" | "dark_gray" => Color32::from_rgb(75, 80, 88),
        "light_gray" | "silver" => Color32::from_rgb(165, 165, 165),
        "cyan" | "dark_aqua" => Color32::from_rgb(25, 145, 155),
        "purple" | "dark_purple" => Color32::from_rgb(140, 55, 185),
        "blue" | "dark_blue" => Color32::from_rgb(48, 80, 195),
        "brown" => Color32::from_rgb(115, 70, 40),
        "green" | "dark_green" => Color32::from_rgb(65, 125, 35),
        "red" | "dark_red" => Color32::from_rgb(195, 40, 40),
        "gold" => Color32::from_rgb(235, 175, 35),
        _ => DEFAULT_INK,
    }
}
