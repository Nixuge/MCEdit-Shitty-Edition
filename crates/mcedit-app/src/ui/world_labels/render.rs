use super::entities::EntityDisplay;
use super::mc_text::SignClickCommand;
use crate::ui::truncate_chars;
use egui::{Color32, FontId, Pos2, Rect, Stroke, TextFormat, TextureId, Vec2 as EguiVec2, text::LayoutJob};
use glam::{Mat4, Vec3};
use mcedit_render::{
    StyledSpan, TextureAtlas, obfuscated_ascii_for, pos_obfuscate_salt, resolve_font_ascii,
    sign_font_glyph_uv_exact, sign_font_solid_uv,
};
use std::borrow::Cow;

pub(super) enum BadgeIcon {
    AtlasTile([u8; 2]),
    Texture(TextureId),
}

pub(super) fn project_world_to_screen(vp: Mat4, world_pos: Vec3, screen_rect: Rect) -> Option<Pos2> {
    let clip = vp * world_pos.extend(1.0);
    if clip.w <= 0.05 {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    if ndc.x < -1.15
        || ndc.x > 1.15
        || ndc.y < -1.15
        || ndc.y > 1.15
        || ndc.z < 0.0
        || ndc.z > 1.0
    {
        return None;
    }
    let sx = screen_rect.min.x + (ndc.x * 0.5 + 0.5) * screen_rect.width();
    let sy = screen_rect.min.y + (0.5 - ndc.y * 0.5) * screen_rect.height();
    Some(egui::pos2(sx, sy))
}

#[inline]
fn apply_alpha(c: Color32, factor: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (c.a() as f32 * factor) as u8)
}

pub(super) fn draw_sign_command_badge(
    painter: &egui::Painter,
    anchor: Pos2,
    cmds: &[SignClickCommand],
    is_hovered: bool,
    fade: f32,
) {
    if cmds.is_empty() {
        return;
    }
    let show_line_prefix = cmds.len() > 1 || cmds.iter().any(|c| c.is_back);
    let max_chars = if is_hovered { 160 } else { 48 };
    let font = FontId::monospace(if is_hovered { 11.0 } else { 10.0 });
    let prefix_col = apply_alpha(Color32::from_rgb(255, 195, 85), fade);
    let cmd_col = apply_alpha(Color32::from_rgb(175, 242, 215), fade);

    let mut galleys = Vec::with_capacity(cmds.len());
    let mut max_w = 0.0_f32;
    let mut total_h = 0.0_f32;
    for (idx, c) in cmds.iter().enumerate() {
        let mut job = LayoutJob::default();
        let prefix: Cow<'static, str> = if show_line_prefix {
            if c.is_back {
                Cow::Owned(format!("B{} > ", c.line))
            } else {
                Cow::Owned(format!("L{} > ", c.line))
            }
        } else {
            Cow::Borrowed("> ")
        };
        job.append(
            &prefix,
            0.0,
            TextFormat {
                font_id: font.clone(),
                color: prefix_col,
                ..Default::default()
            },
        );
        let raw_val = c.formatted_value();
        let text = truncate_chars(&raw_val, max_chars);
        job.append(
            &text,
            0.0,
            TextFormat {
                font_id: font.clone(),
                color: cmd_col,
                ..Default::default()
            },
        );
        let g = painter.layout_job(job);
        max_w = max_w.max(g.size().x);
        total_h += g.size().y + if idx > 0 { 2.0 } else { 0.0 };
        galleys.push(g);
    }

    let pad_x = 6.0_f32;
    let pad_y = 3.5_f32;
    let box_size = EguiVec2::new(max_w + pad_x * 2.0, total_h + pad_y * 2.0);
    let rect = Rect::from_center_size(
        egui::pos2(anchor.x, anchor.y - box_size.y * 0.5 - 3.0),
        box_size,
    );

    let bg = apply_alpha(
        Color32::from_rgba_unmultiplied(18, 20, 30, if is_hovered { 235 } else { 200 }),
        fade,
    );
    let border = apply_alpha(
        if is_hovered {
            Color32::from_rgba_unmultiplied(255, 195, 85, 235)
        } else {
            Color32::from_rgba_unmultiplied(210, 155, 70, 175)
        },
        fade,
    );
    painter.rect_filled(rect, 3.0, bg);
    painter.rect_stroke(
        rect,
        3.0,
        Stroke::new(if is_hovered { 1.3 } else { 1.0 }, border),
        egui::StrokeKind::Inside,
    );

    let mut y = rect.min.y + pad_y;
    let x = rect.min.x + pad_x;
    for g in galleys {
        let h = g.size().y;
        painter.galley(egui::pos2(x, y), g, cmd_col);
        y += h + 2.0;
    }
}

fn build_styled_layout_jobs(
    spans: &[StyledSpan],
    font_id: &FontId,
    default_color: Color32,
    fade: f32,
    obfuscate_tick: u64,
    salt: u64,
) -> (LayoutJob, Option<LayoutJob>) {
    let mut main_job = LayoutJob::default();
    let has_bold = spans.iter().any(|s| s.style.bold && !s.text.is_empty());
    let mut bold_job = has_bold.then(LayoutJob::default);
    let mut char_idx = 0u64;

    for span in spans {
        if span.text.is_empty() {
            continue;
        }
        let base_col = span
            .style
            .color
            .map(|[r, g, b]| Color32::from_rgb(r, g, b))
            .unwrap_or(default_color);
        let col = apply_alpha(base_col, fade);
        let text: Cow<'_, str> = if span.style.obfuscated {
            let obf: String = span
                .text
                .chars()
                .map(|c| {
                    char_idx += 1;
                    if c.is_whitespace() {
                        c
                    } else {
                        let seed = salt
                            ^ char_idx.wrapping_mul(9173)
                            ^ obfuscate_tick.wrapping_mul(0x517C_C1B7_2722_0A95);
                        obfuscated_ascii_for(seed) as char
                    }
                })
                .collect();
            Cow::Owned(obf)
        } else {
            char_idx += span.text.chars().count() as u64;
            Cow::Borrowed(span.text.as_str())
        };

        let fmt = TextFormat {
            font_id: font_id.clone(),
            color: col,
            italics: span.style.italic,
            underline: if span.style.underlined {
                Stroke::new(1.0, col)
            } else {
                Stroke::NONE
            },
            strikethrough: if span.style.strikethrough {
                Stroke::new(1.0, col)
            } else {
                Stroke::NONE
            },
            ..Default::default()
        };
        main_job.append(&text, 0.0, fmt);

        if let Some(bj) = bold_job.as_mut() {
            let b_col = if span.style.bold {
                col
            } else {
                Color32::TRANSPARENT
            };
            bj.append(
                &text,
                0.0,
                TextFormat {
                    font_id: font_id.clone(),
                    color: b_col,
                    italics: span.style.italic,
                    ..Default::default()
                },
            );
        }
    }

    (main_job, bold_job)
}

/// Renders an authentic Minecraft-style floating nametag (sharp flat gray rectangle, no icon,
/// no subtitle, crisp NEAREST 5x7 Minecraft pixel font with 1px drop shadow and full Java `§` formatting).
pub(super) fn draw_mc_nametag(
    painter: &egui::Painter,
    center: Pos2,
    ent: &EntityDisplay,
    font_tex_id: TextureId,
    fade: f32,
    obfuscate_tick: u64,
) {
    let px = 2.0_f32; // crisp 2 logical px per bitmap pixel -> 10x14 glyph
    let gw = 5.0 * px;
    let gh = 7.0 * px;
    let base_adv = 6.0 * px;
    let bold_extra = px;

    let mut total_chars = 0usize;
    let mut total_w = 0.0_f32;
    for span in &ent.primary_name {
        let count = span.text.chars().count();
        if count > 0 {
            total_chars += count;
            let adv = base_adv + if span.style.bold { bold_extra } else { 0.0 };
            total_w += adv * count as f32;
        }
    }
    if total_chars == 0 {
        return;
    }
    // Remove trailing 1-pixel inter-character gap so padding is symmetric
    total_w = (total_w - px).max(gw);

    let pad_x = 4.0_f32;
    let pad_y = 2.5_f32;
    let box_size = EguiVec2::new(total_w + pad_x * 2.0, gh + pad_y * 2.0);
    let rect = Rect::from_center_size(
        egui::pos2(center.x.round(), (center.y - box_size.y * 0.5).round()),
        box_size,
    );

    // Classic Minecraft nametag background: sharp corners (0.0), translucent gray, no border
    let bg = apply_alpha(Color32::from_rgba_unmultiplied(32, 32, 32, 130), fade);
    painter.rect_filled(rect, 0.0, bg);

    let salt = pos_obfuscate_salt(ent.pos);
    let solid_uv = sign_font_solid_uv();

    let mut mesh = egui::Mesh::with_texture(font_tex_id);
    let push_quad = |mesh: &mut egui::Mesh,
                     x0: f32,
                     x1: f32,
                     y0: f32,
                     y1: f32,
                     top_slant: f32,
                     uv: [f32; 4],
                     color: Color32| {
        let base = mesh.vertices.len() as u32;
        let [u0, v0, u1, v1] = uv;
        mesh.vertices.push(egui::epaint::Vertex {
            pos: egui::pos2(x0 + top_slant, y0),
            uv: egui::pos2(u0, v0),
            color,
        });
        mesh.vertices.push(egui::epaint::Vertex {
            pos: egui::pos2(x1 + top_slant, y0),
            uv: egui::pos2(u1, v0),
            color,
        });
        mesh.vertices.push(egui::epaint::Vertex {
            pos: egui::pos2(x1, y1),
            uv: egui::pos2(u1, v1),
            color,
        });
        mesh.vertices.push(egui::epaint::Vertex {
            pos: egui::pos2(x0, y1),
            uv: egui::pos2(u0, v1),
            color,
        });
        mesh.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    };

    let mut gx = rect.min.x + pad_x;
    let gy = rect.min.y + pad_y;
    let mut ci = 0usize;

    for span in &ent.primary_name {
        let style = span.style;
        let adv = base_adv + if style.bold { bold_extra } else { 0.0 };
        let base_rgb = style.color.unwrap_or([255, 255, 255]);
        let col = apply_alpha(Color32::from_rgb(base_rgb[0], base_rgb[1], base_rgb[2]), fade);
        let shadow_col = apply_alpha(
            Color32::from_rgb(base_rgb[0] / 4, base_rgb[1] / 4, base_rgb[2] / 4),
            fade,
        );
        let slant = if style.italic { px * 1.5 } else { 0.0 };

        for ch in span.text.chars() {
            if style.underlined {
                let uy0 = gy + gh;
                let uy1 = uy0 + px;
                push_quad(
                    &mut mesh,
                    gx + px,
                    gx + adv + px,
                    uy0 + px,
                    uy1 + px,
                    0.0,
                    solid_uv,
                    shadow_col,
                );
                push_quad(&mut mesh, gx, gx + adv, uy0, uy1, 0.0, solid_uv, col);
            }

            if ch != ' ' {
                let code = resolve_font_ascii(ch, style.obfuscated, salt, 0, ci, obfuscate_tick);
                let uv = sign_font_glyph_uv_exact(code);

                // Drop shadow (+px, +px)
                push_quad(
                    &mut mesh,
                    gx + px,
                    gx + gw + px,
                    gy + px,
                    gy + gh + px,
                    slant,
                    uv,
                    shadow_col,
                );
                if style.bold {
                    push_quad(
                        &mut mesh,
                        gx + px * 2.0,
                        gx + gw + px * 2.0,
                        gy + px,
                        gy + gh + px,
                        slant,
                        uv,
                        shadow_col,
                    );
                }
                // Main glyph
                push_quad(&mut mesh, gx, gx + gw, gy, gy + gh, slant, uv, col);
                if style.bold {
                    push_quad(
                        &mut mesh,
                        gx + px,
                        gx + gw + px,
                        gy,
                        gy + gh,
                        slant,
                        uv,
                        col,
                    );
                }
            }

            if style.strikethrough {
                let sy0 = gy + (gh * 0.5 - px * 0.5).round();
                let sy1 = sy0 + px;
                push_quad(
                    &mut mesh,
                    gx + px,
                    gx + adv + px,
                    sy0 + px,
                    sy1 + px,
                    0.0,
                    solid_uv,
                    shadow_col,
                );
                push_quad(&mut mesh, gx, gx + adv, sy0, sy1, 0.0, solid_uv, col);
            }

            gx += adv;
            ci += 1;
        }
    }

    if !mesh.is_empty() {
        painter.add(egui::Shape::mesh(mesh));
    }
}

pub(super) fn draw_entity_badge(
    painter: &egui::Painter,
    center: Pos2,
    ent: &EntityDisplay,
    icon: BadgeIcon,
    atlas_tex_id: TextureId,
    fade: f32,
    obfuscate_tick: u64,
) {
    let name_col = apply_alpha(Color32::from_rgb(245, 248, 255), fade);
    let sub_col = apply_alpha(Color32::from_rgb(175, 198, 225), fade);
    let salt = pos_obfuscate_salt(ent.pos);

    let (name_job, bold_job) = build_styled_layout_jobs(
        &ent.primary_name,
        &FontId::proportional(11.5),
        Color32::from_rgb(245, 248, 255),
        fade,
        obfuscate_tick,
        salt,
    );
    let name_galley = painter.layout_job(name_job);
    let bold_galley = bold_job.map(|j| painter.layout_job(j));
    let sub_galley = ent
        .subtitle
        .as_ref()
        .map(|s| painter.layout_no_wrap(s.clone(), FontId::proportional(9.5), sub_col));

    let icon_sz = 18.0_f32;
    let gap = 5.0_f32;
    let pad_x = 5.0_f32;
    let pad_y = 3.0_f32;
    let text_w = name_galley
        .size()
        .x
        .max(sub_galley.as_ref().map_or(0.0, |g| g.size().x));
    let text_h =
        name_galley.size().y + sub_galley.as_ref().map_or(0.0, |g| g.size().y + 1.0);
    let content_h = icon_sz.max(text_h);
    let box_size = EguiVec2::new(pad_x * 2.0 + icon_sz + gap + text_w, pad_y * 2.0 + content_h);
    let rect = Rect::from_center_size(
        egui::pos2(center.x, center.y - box_size.y * 0.5 - 2.0),
        box_size,
    );

    let bg = apply_alpha(Color32::from_rgba_unmultiplied(18, 22, 30, 205), fade);
    let border = apply_alpha(Color32::from_rgba_unmultiplied(90, 125, 175, 170), fade);
    painter.rect_filled(rect, 4.0, bg);
    painter.rect_stroke(
        rect,
        4.0,
        Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );

    let icon_rect = Rect::from_min_size(
        egui::pos2(rect.min.x + pad_x, rect.center().y - icon_sz * 0.5),
        EguiVec2::splat(icon_sz),
    );
    let tint = apply_alpha(Color32::WHITE, fade);
    match icon {
        BadgeIcon::AtlasTile(tile) => {
            let [u0, v0, u1, v1] = TextureAtlas::tile_uv(tile);
            painter.image(
                atlas_tex_id,
                icon_rect,
                Rect::from_min_max(egui::pos2(u0, v0), egui::pos2(u1, v1)),
                tint,
            );
        }
        BadgeIcon::Texture(tex_id) => {
            painter.image(
                tex_id,
                icon_rect,
                Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                tint,
            );
        }
    }

    let text_x = icon_rect.max.x + gap;
    let text_y = rect.center().y - text_h * 0.5;
    let name_h = name_galley.size().y;
    painter.galley(egui::pos2(text_x, text_y), name_galley, name_col);
    if let Some(bg) = bold_galley {
        painter.galley(egui::pos2(text_x + 0.8, text_y), bg, name_col);
    }
    if let Some(sg) = sub_galley {
        painter.galley(egui::pos2(text_x, text_y + name_h + 1.0), sg, sub_col);
    }
}
