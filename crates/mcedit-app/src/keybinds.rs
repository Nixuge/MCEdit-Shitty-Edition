use crate::config::{AppConfig, KeyAction};
use std::collections::HashSet;
use winit::keyboard::{KeyCode, ModifiersState};

pub fn matches_keybind(binding: &str, code: KeyCode, mods: ModifiersState) -> bool {
    let mut want_ctrl = false;
    let mut want_shift = false;
    let mut want_alt = false;
    let mut key_part = "";
    for token in binding.split('+') {
        let t = token.trim();
        if t.eq_ignore_ascii_case("ctrl")
            || t.eq_ignore_ascii_case("control")
            || t.eq_ignore_ascii_case("cmd")
            || t.eq_ignore_ascii_case("super")
        {
            want_ctrl = true;
        } else if t.eq_ignore_ascii_case("shift") {
            want_shift = true;
        } else if t.eq_ignore_ascii_case("alt") || t.eq_ignore_ascii_case("option") {
            want_alt = true;
        } else {
            key_part = t;
        }
    }
    let has_ctrl = mods.control_key() || mods.super_key();
    if has_ctrl != want_ctrl || mods.shift_key() != want_shift || mods.alt_key() != want_alt {
        return false;
    }
    let Some(expected) = parse_keycode(key_part) else {
        return false;
    };
    code == expected
}

pub fn action_matches(
    config: &AppConfig,
    action: KeyAction,
    code: KeyCode,
    mods: ModifiersState,
) -> bool {
    let bind = config.binding_for(action);
    !bind.trim().is_empty() && matches_keybind(bind, code, mods)
}

pub fn is_action_held(config: &AppConfig, held: &HashSet<KeyCode>, action: KeyAction) -> bool {
    let bind = config.binding_for(action);
    let Some(code) = parse_keycode(bind.trim()) else {
        return false;
    };
    held.contains(&code)
}

pub fn is_modifier_key(code: KeyCode) -> bool {
    matches!(
        code,
        KeyCode::ShiftLeft
            | KeyCode::ShiftRight
            | KeyCode::ControlLeft
            | KeyCode::ControlRight
            | KeyCode::AltLeft
            | KeyCode::AltRight
            | KeyCode::SuperLeft
            | KeyCode::SuperRight
    )
}

pub fn format_captured_keybind(
    action: KeyAction,
    code: KeyCode,
    mods: ModifiersState,
) -> Option<String> {
    let key_name = keycode_to_name(code)?;
    if action.is_single_key() {
        return Some(key_name.to_string());
    }
    let mut parts: Vec<&str> = Vec::with_capacity(4);
    if mods.control_key() || mods.super_key() {
        parts.push("Ctrl");
    }
    if mods.shift_key() {
        parts.push("Shift");
    }
    if mods.alt_key() {
        parts.push("Alt");
    }
    parts.push(key_name);
    Some(parts.join("+"))
}

pub fn keycode_to_name(code: KeyCode) -> Option<&'static str> {
    match code {
        KeyCode::KeyA => Some("A"),
        KeyCode::KeyB => Some("B"),
        KeyCode::KeyC => Some("C"),
        KeyCode::KeyD => Some("D"),
        KeyCode::KeyE => Some("E"),
        KeyCode::KeyF => Some("F"),
        KeyCode::KeyG => Some("G"),
        KeyCode::KeyH => Some("H"),
        KeyCode::KeyI => Some("I"),
        KeyCode::KeyJ => Some("J"),
        KeyCode::KeyK => Some("K"),
        KeyCode::KeyL => Some("L"),
        KeyCode::KeyM => Some("M"),
        KeyCode::KeyN => Some("N"),
        KeyCode::KeyO => Some("O"),
        KeyCode::KeyP => Some("P"),
        KeyCode::KeyQ => Some("Q"),
        KeyCode::KeyR => Some("R"),
        KeyCode::KeyS => Some("S"),
        KeyCode::KeyT => Some("T"),
        KeyCode::KeyU => Some("U"),
        KeyCode::KeyV => Some("V"),
        KeyCode::KeyW => Some("W"),
        KeyCode::KeyX => Some("X"),
        KeyCode::KeyY => Some("Y"),
        KeyCode::KeyZ => Some("Z"),
        KeyCode::Digit0 => Some("0"),
        KeyCode::Digit1 => Some("1"),
        KeyCode::Digit2 => Some("2"),
        KeyCode::Digit3 => Some("3"),
        KeyCode::Digit4 => Some("4"),
        KeyCode::Digit5 => Some("5"),
        KeyCode::Digit6 => Some("6"),
        KeyCode::Digit7 => Some("7"),
        KeyCode::Digit8 => Some("8"),
        KeyCode::Digit9 => Some("9"),
        KeyCode::F1 => Some("F1"),
        KeyCode::F2 => Some("F2"),
        KeyCode::F3 => Some("F3"),
        KeyCode::F4 => Some("F4"),
        KeyCode::F5 => Some("F5"),
        KeyCode::F6 => Some("F6"),
        KeyCode::F7 => Some("F7"),
        KeyCode::F8 => Some("F8"),
        KeyCode::F9 => Some("F9"),
        KeyCode::F10 => Some("F10"),
        KeyCode::F11 => Some("F11"),
        KeyCode::F12 => Some("F12"),
        KeyCode::Space => Some("Space"),
        KeyCode::Tab => Some("Tab"),
        KeyCode::Enter => Some("Enter"),
        KeyCode::Delete => Some("Delete"),
        KeyCode::Backspace => Some("Backspace"),
        KeyCode::Insert => Some("Insert"),
        KeyCode::Home => Some("Home"),
        KeyCode::End => Some("End"),
        KeyCode::PageUp => Some("PageUp"),
        KeyCode::PageDown => Some("PageDown"),
        KeyCode::ArrowLeft => Some("Left"),
        KeyCode::ArrowRight => Some("Right"),
        KeyCode::ArrowUp => Some("Up"),
        KeyCode::ArrowDown => Some("Down"),
        KeyCode::Comma => Some(","),
        KeyCode::Period => Some("."),
        KeyCode::Slash => Some("/"),
        KeyCode::Backslash => Some("\\"),
        KeyCode::Semicolon => Some(";"),
        KeyCode::Quote => Some("'"),
        KeyCode::Backquote => Some("`"),
        KeyCode::BracketLeft => Some("["),
        KeyCode::BracketRight => Some("]"),
        KeyCode::Minus => Some("-"),
        KeyCode::Equal => Some("="),
        KeyCode::ShiftLeft => Some("LShift"),
        KeyCode::ShiftRight => Some("RShift"),
        KeyCode::ControlLeft => Some("LControl"),
        KeyCode::ControlRight => Some("RControl"),
        KeyCode::AltLeft => Some("LAlt"),
        KeyCode::AltRight => Some("RAlt"),
        _ => None,
    }
}

/// Zero-allocation ASCII case-insensitive keycode parser.
pub fn parse_keycode(s: &str) -> Option<KeyCode> {
    let bytes = s.as_bytes();
    if bytes.is_empty() || bytes.len() > 16 {
        return None;
    }
    let mut upper = [0u8; 16];
    for (dst, &src) in upper.iter_mut().zip(bytes) {
        *dst = src.to_ascii_uppercase();
    }
    let key = std::str::from_utf8(&upper[..bytes.len()]).ok()?;
    match key {
        "A" => Some(KeyCode::KeyA),
        "B" => Some(KeyCode::KeyB),
        "C" => Some(KeyCode::KeyC),
        "D" => Some(KeyCode::KeyD),
        "E" => Some(KeyCode::KeyE),
        "F" => Some(KeyCode::KeyF),
        "G" => Some(KeyCode::KeyG),
        "H" => Some(KeyCode::KeyH),
        "I" => Some(KeyCode::KeyI),
        "J" => Some(KeyCode::KeyJ),
        "K" => Some(KeyCode::KeyK),
        "L" => Some(KeyCode::KeyL),
        "M" => Some(KeyCode::KeyM),
        "N" => Some(KeyCode::KeyN),
        "O" => Some(KeyCode::KeyO),
        "P" => Some(KeyCode::KeyP),
        "Q" => Some(KeyCode::KeyQ),
        "R" => Some(KeyCode::KeyR),
        "S" => Some(KeyCode::KeyS),
        "T" => Some(KeyCode::KeyT),
        "U" => Some(KeyCode::KeyU),
        "V" => Some(KeyCode::KeyV),
        "W" => Some(KeyCode::KeyW),
        "X" => Some(KeyCode::KeyX),
        "Y" => Some(KeyCode::KeyY),
        "Z" => Some(KeyCode::KeyZ),
        "F1" => Some(KeyCode::F1),
        "F2" => Some(KeyCode::F2),
        "F3" => Some(KeyCode::F3),
        "F4" => Some(KeyCode::F4),
        "F5" => Some(KeyCode::F5),
        "F6" => Some(KeyCode::F6),
        "F7" => Some(KeyCode::F7),
        "F8" => Some(KeyCode::F8),
        "F9" => Some(KeyCode::F9),
        "F10" => Some(KeyCode::F10),
        "F11" => Some(KeyCode::F11),
        "F12" => Some(KeyCode::F12),
        "SPACE" => Some(KeyCode::Space),
        "TAB" => Some(KeyCode::Tab),
        "ENTER" | "RETURN" => Some(KeyCode::Enter),
        "DELETE" | "DEL" => Some(KeyCode::Delete),
        "BACKSPACE" => Some(KeyCode::Backspace),
        "INSERT" => Some(KeyCode::Insert),
        "HOME" => Some(KeyCode::Home),
        "END" => Some(KeyCode::End),
        "," | "COMMA" => Some(KeyCode::Comma),
        "." | "PERIOD" => Some(KeyCode::Period),
        "/" | "SLASH" => Some(KeyCode::Slash),
        "\\" | "BACKSLASH" => Some(KeyCode::Backslash),
        ";" | "SEMICOLON" => Some(KeyCode::Semicolon),
        "'" | "QUOTE" => Some(KeyCode::Quote),
        "`" | "BACKQUOTE" => Some(KeyCode::Backquote),
        "[" | "BRACKETLEFT" => Some(KeyCode::BracketLeft),
        "]" | "BRACKETRIGHT" => Some(KeyCode::BracketRight),
        "-" | "MINUS" => Some(KeyCode::Minus),
        "=" | "EQUAL" => Some(KeyCode::Equal),
        "PAGEUP" | "PGUP" => Some(KeyCode::PageUp),
        "PAGEDOWN" | "PGDN" => Some(KeyCode::PageDown),
        "LEFT" | "ARROWLEFT" => Some(KeyCode::ArrowLeft),
        "RIGHT" | "ARROWRIGHT" => Some(KeyCode::ArrowRight),
        "UP" | "ARROWUP" => Some(KeyCode::ArrowUp),
        "DOWN" | "ARROWDOWN" => Some(KeyCode::ArrowDown),
        "LSHIFT" | "SHIFTLEFT" => Some(KeyCode::ShiftLeft),
        "RSHIFT" | "SHIFTRIGHT" => Some(KeyCode::ShiftRight),
        "LCONTROL" | "LCTRL" | "CONTROLLEFT" => Some(KeyCode::ControlLeft),
        "RCONTROL" | "RCTRL" | "CONTROLRIGHT" => Some(KeyCode::ControlRight),
        "LALT" | "ALTLEFT" => Some(KeyCode::AltLeft),
        "RALT" | "ALTRIGHT" => Some(KeyCode::AltRight),
        "0" => Some(KeyCode::Digit0),
        "1" => Some(KeyCode::Digit1),
        "2" => Some(KeyCode::Digit2),
        "3" => Some(KeyCode::Digit3),
        "4" => Some(KeyCode::Digit4),
        "5" => Some(KeyCode::Digit5),
        "6" => Some(KeyCode::Digit6),
        "7" => Some(KeyCode::Digit7),
        "8" => Some(KeyCode::Digit8),
        "9" => Some(KeyCode::Digit9),
        _ => None,
    }
}

/// Formats stored keybind tokens nicely for keycap buttons (e.g. `"Ctrl+Z"` -> `"Ctrl + Z"` or `"Cmd/Ctrl + Z"` on macOS).
pub fn pretty_keybind(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "Unbound".to_string();
    }
    let mut out = String::with_capacity(trimmed.len() + 8);
    let mut upper = [0u8; 16];
    for (i, tok) in trimmed.split('+').enumerate() {
        if i > 0 {
            out.push_str(" + ");
        }
        let t = tok.trim();
        let bytes = t.as_bytes();
        let label = if bytes.len() <= 16 {
            for (dst, &src) in upper.iter_mut().zip(bytes) {
                *dst = src.to_ascii_uppercase();
            }
            match std::str::from_utf8(&upper[..bytes.len()]).ok() {
                Some("CTRL" | "CONTROL") => {
                    if cfg!(target_os = "macos") {
                        "Cmd/Ctrl"
                    } else {
                        "Ctrl"
                    }
                }
                Some("CMD" | "SUPER") => "Cmd",
                Some("ALT" | "OPTION") => {
                    if cfg!(target_os = "macos") {
                        "Opt"
                    } else {
                        "Alt"
                    }
                }
                Some("SHIFT") => "Shift",
                Some("LSHIFT") => "L-Shift",
                Some("RSHIFT") => "R-Shift",
                Some("LCONTROL" | "LCTRL") => "L-Ctrl",
                Some("RCONTROL" | "RCTRL") => "R-Ctrl",
                Some("LALT") => "L-Alt",
                Some("RALT") => "R-Alt",
                Some("SPACE") => "Space",
                Some("TAB") => "Tab",
                Some("ENTER" | "RETURN") => "Enter",
                Some("DELETE" | "DEL") => "Delete",
                Some("BACKSPACE") => "Backspace",
                Some("PAGEUP" | "PGUP") => "PageUp",
                Some("PAGEDOWN" | "PGDN") => "PageDown",
                Some("LEFT" | "ARROWLEFT") => "Left",
                Some("RIGHT" | "ARROWRIGHT") => "Right",
                Some("UP" | "ARROWUP") => "Up",
                Some("DOWN" | "ARROWDOWN") => "Down",
                Some("COMMA" | ",") => ",",
                Some("PERIOD" | ".") => ".",
                Some("BRACKETLEFT" | "[") => "[",
                Some("BRACKETRIGHT" | "]") => "]",
                _ => t,
            }
        } else {
            t
        };
        out.push_str(label);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keybind_capture_and_matching_roundtrip() {
        // Movement single key ignores modifiers
        let mv = format_captured_keybind(
            KeyAction::MoveForward,
            KeyCode::KeyI,
            ModifiersState::SHIFT,
        )
        .unwrap();
        assert_eq!(mv, "I");
        assert_eq!(parse_keycode(&mv), Some(KeyCode::KeyI));

        // Shortcut combo preserves Ctrl + Shift + key and matches back cleanly
        let combo = format_captured_keybind(
            KeyAction::Save,
            KeyCode::KeyS,
            ModifiersState::CONTROL | ModifiersState::SHIFT,
        )
        .unwrap();
        assert_eq!(combo, "Ctrl+Shift+S");
        assert!(matches_keybind(
            &combo,
            KeyCode::KeyS,
            ModifiersState::CONTROL | ModifiersState::SHIFT
        ));
        assert!(!matches_keybind(
            &combo,
            KeyCode::KeyS,
            ModifiersState::CONTROL
        ));

        // Every default KeyAction binding parses cleanly
        for act in KeyAction::ALL {
            let b = act.default_binding();
            if act.is_single_key() {
                assert!(
                    parse_keycode(b).is_some(),
                    "default {b} for {act:?} must parse"
                );
            } else {
                let last = b.split('+').next_back().unwrap();
                assert!(
                    parse_keycode(last).is_some(),
                    "default {b} for {act:?} must parse"
                );
            }
        }
    }
}
