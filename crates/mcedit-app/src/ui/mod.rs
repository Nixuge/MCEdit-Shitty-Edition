pub mod block_picker;
pub mod clipboard_panel;
pub mod create_world;
pub mod left_panel;
pub mod modals;
pub mod native_menu;
pub mod param_ui;
pub mod player_properties;
pub mod profiler_overlay;
pub mod settings_dialog;
pub mod setup_screen;
pub mod status_bar;
pub mod toolbar;
pub mod top_bar;
pub mod waila_hud;
pub mod welcome;
pub mod world_info;
pub mod world_labels;

use std::borrow::Cow;

/// Converts a snake_case identifier slug (e.g. `"cherry_log"`) into Title Case (`"Cherry Log"`).
pub fn prettify_identifier(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for word in s.split('_').filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            for ch in first.to_uppercase() {
                out.push(ch);
            }
            out.push_str(chars.as_str());
        }
    }
    out
}

/// Truncates `s` to at most `max_chars` Unicode scalar values, appending `'…'` when truncated.
/// Borrows `s` with zero allocations when no truncation is needed.
pub fn truncate_chars(s: &str, max_chars: usize) -> Cow<'_, str> {
    if max_chars == 0 {
        return if s.is_empty() {
            Cow::Borrowed("")
        } else {
            Cow::Borrowed("…")
        };
    }
    if s.len() <= max_chars {
        return Cow::Borrowed(s);
    }
    let mut chars = s.char_indices();
    let Some((cut_byte, _)) = chars.nth(max_chars - 1) else {
        return Cow::Borrowed(s);
    };
    if chars.next().is_none() {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(cut_byte + '…'.len_utf8());
    out.push_str(&s[..cut_byte]);
    out.push('…');
    Cow::Owned(out)
}
