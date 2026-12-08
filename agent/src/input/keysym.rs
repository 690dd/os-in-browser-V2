use enigo::Key;

use crate::input::Modifiers;

/// Keysyms that represent a modifier key rather than a character or action.
///
/// Modifier keys are never injected by themselves. Instead, every key event
/// carries the modifier state the browser reported, and the backend applies
/// that state around the key. This keeps the host keyboard consistent even
/// when a key-up is lost on a high-latency path and avoids depending on the
/// platform chord bookkeeping of individual backends.
pub fn is_modifier(name: &str) -> bool {
    matches!(
        name,
        "Shift_L"
            | "Shift_R"
            | "Control_L"
            | "Control_R"
            | "Alt_L"
            | "Alt_R"
            | "ISO_Level3_Shift"
            | "Meta_L"
            | "Meta_R"
            | "Super_L"
            | "Super_R"
            | "Hyper_L"
            | "Hyper_R"
            | "Caps_Lock"
            | "Num_Lock"
            | "Scroll_Lock"
    )
}

/// The platform's modifier keys for the state reported by the browser.
///
/// Order matters only cosmetically; `enigo` applies each named modifier to its
/// internal chord state, so `Ctrl+Shift+A` is ordered the way the user would
/// normally press it.
pub fn modifier_keys(modifiers: Modifiers) -> Vec<Key> {
    let mut keys = Vec::with_capacity(4);

    if modifiers.control {
        keys.push(Key::Control);
    }
    if modifiers.alt {
        keys.push(Key::Alt);
    }
    if modifiers.shift {
        keys.push(Key::Shift);
    }
    if modifiers.meta {
        keys.push(Key::Meta);
    }

    keys
}

/// Convert an X11 keysym name (as sent by `gstwebrtc-api`) to an `enigo` key.
///
/// `gstwebrtc-api` already normalises browser `KeyboardEvent`s to X11 keysym
/// names, so this is the only keyboard format the agent needs to understand.
/// Modifier keys are handled separately through [`modifier_keys`].
#[cfg(target_os = "linux")]
pub fn to_enigo_key(name: &str) -> Option<Key> {
    let keysym = xkbcommon::xkb::keysym_from_name(name, xkbcommon::xkb::KEYSYM_NO_FLAGS);
    let raw = keysym.raw();

    if raw == 0 {
        None
    } else {
        // On the X11 backend `enigo` interprets `Key::Other` as a keysym.
        Some(Key::Other(raw))
    }
}

/// Convert an X11 keysym name to an `enigo` key on Windows and macOS.
///
/// Those backends do not consume X11 keysyms, so names are mapped to the
/// physical key that produces the character on a US layout. Modifier state is
/// injected separately from `modifier_state`, so shifted characters resolve
/// through the same named keys.
#[cfg(not(target_os = "linux"))]
pub fn to_enigo_key(name: &str) -> Option<Key> {
    match canonical(name)? {
        Canonical::Char(character) => char_key(character),
        Canonical::Special(special) => special_key(special),
    }
}

#[cfg(not(target_os = "linux"))]
enum Canonical {
    /// The physical key that produces this character when unshifted.
    Char(char),
    Special(Special),
}

#[cfg(not(target_os = "linux"))]
#[derive(Clone, Copy)]
enum Special {
    Backspace,
    Tab,
    Return,
    Escape,
    Delete,
    Insert,
    Home,
    End,
    PageUp,
    PageDown,
    Left,
    Right,
    Up,
    Down,
    ShiftLeft,
    ShiftRight,
    ControlLeft,
    ControlRight,
    AltLeft,
    AltRight,
    MetaLeft,
    MetaRight,
    CapsLock,
    ScrollLock,
    NumLock,
    F(u8),
}

#[cfg(not(target_os = "linux"))]
fn canonical(name: &str) -> Option<Canonical> {
    let special = match name {
        "BackSpace" => Some(Special::Backspace),
        "Tab" | "ISO_Left_Tab" => Some(Special::Tab),
        "Return" | "KP_Enter" => Some(Special::Return),
        "Escape" => Some(Special::Escape),
        "Delete" | "KP_Delete" => Some(Special::Delete),
        "Insert" | "KP_Insert" => Some(Special::Insert),
        "Home" | "KP_Home" => Some(Special::Home),
        "End" | "KP_End" => Some(Special::End),
        "Page_Up" | "Prior" | "KP_Page_Up" => Some(Special::PageUp),
        "Page_Down" | "Next" | "KP_Page_Down" => Some(Special::PageDown),
        "Left" | "KP_Left" => Some(Special::Left),
        "Right" | "KP_Right" => Some(Special::Right),
        "Up" | "KP_Up" => Some(Special::Up),
        "Down" | "KP_Down" => Some(Special::Down),
        "Shift_L" => Some(Special::ShiftLeft),
        "Shift_R" => Some(Special::ShiftRight),
        "Control_L" => Some(Special::ControlLeft),
        "Control_R" => Some(Special::ControlRight),
        "Alt_L" => Some(Special::AltLeft),
        "Alt_R" | "ISO_Level3_Shift" => Some(Special::AltRight),
        "Meta_L" | "Super_L" => Some(Special::MetaLeft),
        "Meta_R" | "Super_R" => Some(Special::MetaRight),
        "Caps_Lock" => Some(Special::CapsLock),
        "Scroll_Lock" => Some(Special::ScrollLock),
        "Num_Lock" => Some(Special::NumLock),
        _ => None,
    };

    if let Some(special) = special {
        return Some(Canonical::Special(special));
    }

    if let Some(character) = function_key(name) {
        return Some(Canonical::Special(Special::F(character)));
    }

    let character = base_character(name)?;
    Some(Canonical::Char(character))
}

/// Map shifted keysym names to the unshifted key that produces them.
#[cfg(not(target_os = "linux"))]
fn base_character(name: &str) -> Option<char> {
    let character = match name {
        "space" => ' ',
        "exclam" => '1',
        "quotedbl" => '\'',
        "numbersign" => '3',
        "dollar" => '4',
        "percent" => '5',
        "ampersand" => '7',
        "apostrophe" => '\'',
        "parenleft" => '9',
        "parenright" => '0',
        "asterisk" => '8',
        "plus" => '=',
        "comma" => ',',
        "minus" => '-',
        "period" => '.',
        "slash" => '/',
        "colon" => ';',
        "semicolon" => ';',
        "less" => ',',
        "equal" => '=',
        "greater" => '.',
        "question" => '/',
        "at" => '2',
        "bracketleft" => '[',
        "backslash" => '\\',
        "bracketright" => ']',
        "asciicircum" => '6',
        "underscore" => '-',
        "grave" => '`',
        "braceleft" => '[',
        "bar" => '\\',
        "braceright" => ']',
        "asciitilde" => '`',
        _ => {
            let mut characters = name.chars();
            match (characters.next(), characters.next()) {
                (Some(character), None) => character,
                _ => return None,
            }
        }
    };

    Some(character.to_ascii_lowercase())
}

#[cfg(not(target_os = "linux"))]
fn function_key(name: &str) -> Option<u8> {
    let digits = name.strip_prefix('F')?;
    if digits.is_empty() || digits.len() > 2 {
        return None;
    }

    let index: u8 = digits.parse().ok()?;
    (1..=24).contains(&index).then_some(index)
}

#[cfg(target_os = "windows")]
fn char_key(character: char) -> Option<Key> {
    let virtual_key = match character {
        'a'..='z' => 0x41 + (character as u32 - 'a' as u32),
        '0'..='9' => 0x30 + (character as u32 - '0' as u32),
        ' ' => 0x20,
        '-' => 0xBD,
        '=' => 0xBB,
        '[' => 0xDB,
        ']' => 0xDD,
        '\\' => 0xDC,
        ';' => 0xBA,
        '\'' => 0xDE,
        '`' => 0xC0,
        ',' => 0xBC,
        '.' => 0xBE,
        '/' => 0xBF,
        _ => return Some(Key::Unicode(character)),
    };

    Some(Key::Other(virtual_key))
}

#[cfg(target_os = "windows")]
fn special_key(special: Special) -> Option<Key> {
    let virtual_key = match special {
        Special::Backspace => 0x08,
        Special::Tab => 0x09,
        Special::Return => 0x0D,
        Special::Escape => 0x1B,
        Special::Delete => 0x2E,
        Special::Insert => 0x2D,
        Special::Home => 0x24,
        Special::End => 0x23,
        Special::PageUp => 0x21,
        Special::PageDown => 0x22,
        Special::Left => 0x25,
        Special::Right => 0x27,
        Special::Up => 0x26,
        Special::Down => 0x28,
        Special::ShiftLeft => 0xA0,
        Special::ShiftRight => 0xA1,
        Special::ControlLeft => 0xA2,
        Special::ControlRight => 0xA3,
        Special::AltLeft => 0xA4,
        Special::AltRight => 0xA5,
        Special::MetaLeft => 0x5B,
        Special::MetaRight => 0x5C,
        Special::CapsLock => 0x14,
        Special::ScrollLock => 0x91,
        Special::NumLock => 0x90,
        Special::F(index) => 0x6F + u32::from(index),
    };

    Some(Key::Other(virtual_key))
}

#[cfg(target_os = "macos")]
fn char_key(character: char) -> Option<Key> {
    let keycode = match character {
        'a' => 0x00,
        's' => 0x01,
        'd' => 0x02,
        'f' => 0x03,
        'h' => 0x04,
        'g' => 0x05,
        'z' => 0x06,
        'x' => 0x07,
        'c' => 0x08,
        'v' => 0x09,
        'b' => 0x0B,
        'q' => 0x0C,
        'w' => 0x0D,
        'e' => 0x0E,
        'r' => 0x0F,
        'y' => 0x10,
        't' => 0x11,
        '1' => 0x12,
        '2' => 0x13,
        '3' => 0x14,
        '4' => 0x15,
        '6' => 0x16,
        '5' => 0x17,
        '=' => 0x18,
        '9' => 0x19,
        '7' => 0x1A,
        '-' => 0x1B,
        '8' => 0x1C,
        '0' => 0x1D,
        ']' => 0x1E,
        'o' => 0x1F,
        'u' => 0x20,
        '[' => 0x21,
        'i' => 0x22,
        'p' => 0x23,
        'l' => 0x25,
        'j' => 0x26,
        '\'' => 0x27,
        'k' => 0x28,
        ';' => 0x29,
        '\\' => 0x2A,
        ',' => 0x2B,
        '/' => 0x2C,
        'n' => 0x2D,
        'm' => 0x2E,
        '.' => 0x2F,
        ' ' => 0x31,
        '`' => 0x32,
        _ => return Some(Key::Unicode(character)),
    };

    Some(Key::Other(keycode))
}

#[cfg(target_os = "macos")]
fn special_key(special: Special) -> Option<Key> {
    let keycode = match special {
        Special::Backspace => 0x33,
        Special::Tab => 0x30,
        Special::Return => 0x24,
        Special::Escape => 0x35,
        Special::Delete => 0x75,
        Special::Insert => 0x72,
        Special::Home => 0x73,
        Special::End => 0x77,
        Special::PageUp => 0x74,
        Special::PageDown => 0x79,
        Special::Left => 0x7B,
        Special::Right => 0x7C,
        Special::Down => 0x7D,
        Special::Up => 0x7E,
        Special::ShiftLeft => 0x38,
        Special::ShiftRight => 0x3C,
        Special::ControlLeft => 0x3B,
        Special::ControlRight => 0x3E,
        Special::AltLeft => 0x3A,
        Special::AltRight => 0x3D,
        Special::MetaLeft => 0x37,
        Special::MetaRight => 0x36,
        Special::CapsLock => 0x39,
        Special::ScrollLock | Special::NumLock => return None,
        Special::F(1) => 0x7A,
        Special::F(2) => 0x78,
        Special::F(3) => 0x63,
        Special::F(4) => 0x76,
        Special::F(5) => 0x60,
        Special::F(6) => 0x61,
        Special::F(7) => 0x62,
        Special::F(8) => 0x64,
        Special::F(9) => 0x65,
        Special::F(10) => 0x6D,
        Special::F(11) => 0x67,
        Special::F(12) => 0x6F,
        Special::F(_) => return None,
    };

    Some(Key::Other(keycode))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifier_keysyms_are_recognised() {
        for name in [
            "Shift_L",
            "Shift_R",
            "Control_L",
            "Control_R",
            "Alt_L",
            "Alt_R",
            "Meta_L",
            "Super_L",
            "Caps_Lock",
        ] {
            assert!(is_modifier(name), "{name} should be a modifier");
        }

        for name in ["a", "A", "Return", "F5", "Tab"] {
            assert!(!is_modifier(name), "{name} should not be a modifier");
        }
    }

    #[test]
    fn browser_modifier_state_maps_to_named_keys() {
        assert!(modifier_keys(Modifiers::default()).is_empty());

        assert_eq!(
            modifier_keys(Modifiers { control: true, ..Modifiers::default() }),
            vec![Key::Control]
        );
        assert_eq!(
            modifier_keys(Modifiers { shift: true, control: true, alt: true, meta: true }),
            vec![Key::Control, Key::Alt, Key::Shift, Key::Meta]
        );
    }

    #[test]
    fn printable_keys_have_a_mapping() {
        assert!(to_enigo_key("a").is_some());
        assert!(to_enigo_key("A").is_some());
        assert!(to_enigo_key("Return").is_some());
        assert!(to_enigo_key("F12").is_some());
    }
}
