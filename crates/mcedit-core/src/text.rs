use glam::IVec3;
use mcedit_nbt::{NbtCompound, NbtTag};
use serde::Serialize;

/// Minecraft Java Edition per-span text formatting state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TextStyle {
    /// Explicit RGB override (from `§0`–`§f`, named JSON color, or `#RRGGBB`).
    /// When `None`, the sign dye color or label default color is used.
    pub color: Option<[u8; 3]>,
    pub bold: bool,
    pub italic: bool,
    pub underlined: bool,
    pub strikethrough: bool,
    pub obfuscated: bool,
}

impl TextStyle {
    #[inline]
    pub fn clear_formatting(&mut self) {
        self.bold = false;
        self.italic = false;
        self.underlined = false;
        self.strikethrough = false;
        self.obfuscated = false;
    }
}

/// A contiguous run of text sharing one `TextStyle`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyledSpan {
    pub text: String,
    pub style: TextStyle,
}

impl StyledSpan {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            style: TextStyle::default(),
        }
    }
}

/// Minecraft Java Edition 16-color palette (`§0`–`§f`) shared by both legacy codes and JSON names.
const JAVA_PALETTE: [(&str, [u8; 3]); 16] = [
    ("black", [0x00, 0x00, 0x00]),
    ("dark_blue", [0x00, 0x00, 0xAA]),
    ("dark_green", [0x00, 0xAA, 0x00]),
    ("dark_aqua", [0x00, 0xAA, 0xAA]),
    ("dark_red", [0xAA, 0x00, 0x00]),
    ("dark_purple", [0xAA, 0x00, 0xAA]),
    ("gold", [0xFF, 0xAA, 0x00]),
    ("gray", [0xAA, 0xAA, 0xAA]),
    ("dark_gray", [0x55, 0x55, 0x55]),
    ("blue", [0x55, 0x55, 0xFF]),
    ("green", [0x55, 0xFF, 0x55]),
    ("aqua", [0x55, 0xFF, 0xFF]),
    ("red", [0xFF, 0x55, 0x55]),
    ("light_purple", [0xFF, 0x55, 0xFF]),
    ("yellow", [0xFF, 0xFF, 0x55]),
    ("white", [0xFF, 0xFF, 0xFF]),
];

/// Maps Minecraft **Java Edition** `§0`–`§f` color codes (case-insensitive) to exact sRGB.
/// Bedrock-only codes (`§g`–`§v`) intentionally return `None`.
pub fn java_color_code(code: char) -> Option<[u8; 3]> {
    let idx = match code {
        '0'..='9' => (code as u8 - b'0') as usize,
        'a'..='f' => (code as u8 - b'a' + 10) as usize,
        'A'..='F' => (code as u8 - b'A' + 10) as usize,
        _ => return None,
    };
    Some(JAVA_PALETTE[idx].1)
}

/// Parses a Minecraft Java Edition JSON/NBT `"color"` field (one of the 16 named Java colors
/// or a `#RRGGBB` hex color added in 1.16) without heap allocation.
pub fn java_named_or_hex_color(name: &str) -> Option<[u8; 3]> {
    let trimmed = name.trim();
    if let Some(hex) = trimmed.strip_prefix('#')
        && hex.len() == 6
        && let Ok(v) = u32::from_str_radix(hex, 16)
    {
        return Some([
            ((v >> 16) & 0xFF) as u8,
            ((v >> 8) & 0xFF) as u8,
            (v & 0xFF) as u8,
        ]);
    }
    JAVA_PALETTE
        .iter()
        .find(|&&(k, _)| trimmed.eq_ignore_ascii_case(k))
        .map(|&(_, rgb)| rgb)
}

/// Parses Minecraft **Java Edition** `§` formatting codes inside `raw`, starting from `base_style`
/// and pushing styled spans into `out`.
pub fn parse_section_codes(raw: &str, base_style: TextStyle, out: &mut Vec<StyledSpan>) {
    let mut style = base_style;
    let mut buf = String::new();
    let mut chars = raw.chars();

    let flush = |buf: &mut String, style: TextStyle, out: &mut Vec<StyledSpan>| {
        if buf.is_empty() {
            return;
        }
        if let Some(last) = out.last_mut()
            && last.style == style
        {
            last.text.push_str(buf);
            buf.clear();
            return;
        }
        out.push(StyledSpan {
            text: std::mem::take(buf),
            style,
        });
    };

    while let Some(c) = chars.next() {
        if c == '§' {
            let Some(code) = chars.next() else {
                break;
            };
            if let Some(rgb) = java_color_code(code) {
                flush(&mut buf, style, out);
                style.color = Some(rgb);
                style.clear_formatting();
            } else {
                match code.to_ascii_lowercase() {
                    'k' => {
                        flush(&mut buf, style, out);
                        style.obfuscated = true;
                    }
                    'l' => {
                        flush(&mut buf, style, out);
                        style.bold = true;
                    }
                    'm' => {
                        flush(&mut buf, style, out);
                        style.strikethrough = true;
                    }
                    'n' => {
                        flush(&mut buf, style, out);
                        style.underlined = true;
                    }
                    'o' => {
                        flush(&mut buf, style, out);
                        style.italic = true;
                    }
                    'r' => {
                        flush(&mut buf, style, out);
                        style = TextStyle::default();
                    }
                    _ => {} // Unknown / non-Java code: strip pair, leave style unchanged
                }
            }
        } else {
            buf.push(c);
        }
    }
    flush(&mut buf, style, out);
}

/// Concatenates the visible plain text of a slice of styled spans.
pub fn spans_plain_text(spans: &[StyledSpan]) -> String {
    let total: usize = spans.iter().map(|s| s.text.len()).sum();
    let mut out = String::with_capacity(total);
    for s in spans {
        out.push_str(&s.text);
    }
    out
}

/// Returns `true` if any span contains non-whitespace obfuscated (`§k`) text.
pub fn spans_has_obfuscated(spans: &[StyledSpan]) -> bool {
    spans
        .iter()
        .any(|s| s.style.obfuscated && s.text.chars().any(|c| !c.is_whitespace()))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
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
    pub front_color: [u8; 3],
    pub back_color: [u8; 3],
    pub front_glowing: bool,
    pub back_glowing: bool,
    pub is_hanging: bool,
    pub has_obfuscated: bool,
    pub click_commands: Vec<SignClickCommand>,
}

#[inline]
pub fn is_sign_block_entity_id(id: &str) -> bool {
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
    let front_color = mc_dye_rgb(front_color_name.unwrap_or("black"));
    let back_color = mc_dye_rgb(back_color_name.unwrap_or("black"));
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
            if let Some(ctx) = click_ctx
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

pub fn mc_dye_rgb(name: &str) -> [u8; 3] {
    const DEFAULT_INK: [u8; 3] = [24, 18, 12]; // dark ink on oak sign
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
        "white" => [250, 250, 250],
        "orange" => [245, 130, 35],
        "magenta" => [205, 85, 200],
        "light_blue" | "aqua" => [80, 190, 240],
        "yellow" => [250, 225, 60],
        "lime" => [120, 215, 45],
        "pink" => [245, 145, 175],
        "gray" | "dark_gray" => [75, 80, 88],
        "light_gray" | "silver" => [165, 165, 165],
        "cyan" | "dark_aqua" => [25, 145, 155],
        "purple" | "dark_purple" => [140, 55, 185],
        "blue" | "dark_blue" => [48, 80, 195],
        "brown" => [115, 70, 40],
        "green" | "dark_green" => [65, 125, 35],
        "red" | "dark_red" => [195, 40, 40],
        "gold" => [235, 175, 35],
        _ => DEFAULT_INK,
    }
}

/// Converts an `NbtCompound` into a clean JSON object for CLI/agent inspection.
pub fn nbt_compound_to_json(c: &NbtCompound) -> serde_json::Value {
    let mut map = serde_json::Map::with_capacity(c.len());
    for (k, v) in c.iter() {
        map.insert(k.clone(), nbt_tag_to_json(v));
    }
    serde_json::Value::Object(map)
}

/// Converts an `NbtTag` into a JSON value for CLI/agent inspection.
pub fn nbt_tag_to_json(tag: &NbtTag) -> serde_json::Value {
    match tag {
        NbtTag::Byte(v) => serde_json::Value::from(*v),
        NbtTag::Short(v) => serde_json::Value::from(*v),
        NbtTag::Int(v) => serde_json::Value::from(*v),
        NbtTag::Long(v) => serde_json::Value::from(*v),
        NbtTag::Float(v) => serde_json::Value::from(*v),
        NbtTag::Double(v) => serde_json::Value::from(*v),
        NbtTag::String(s) => serde_json::Value::String(s.clone()),
        NbtTag::ByteArray(arr) => {
            serde_json::Value::Array(arr.iter().map(|&v| serde_json::Value::from(v)).collect())
        }
        NbtTag::IntArray(arr) => {
            serde_json::Value::Array(arr.iter().map(|&v| serde_json::Value::from(v)).collect())
        }
        NbtTag::LongArray(arr) => {
            serde_json::Value::Array(arr.iter().map(|&v| serde_json::Value::from(v)).collect())
        }
        NbtTag::List(list) => {
            serde_json::Value::Array(list.items().iter().map(nbt_tag_to_json).collect())
        }
        NbtTag::Compound(c) => nbt_compound_to_json(c),
    }
}
