//! 键盘 → PTY 字节序列编码（xterm / xterm-256color 语义）。
//!
//! 纯逻辑模块，无 GPUI 依赖，按键矩阵可直接单测。

use gpui_kit::Keystroke;
#[cfg(test)]
use gpui_kit::Modifiers;

/// 终端模式中与按键编码相关的两项。
#[derive(Clone, Copy, Debug, Default)]
pub struct KeyMode {
    /// DECCKM：方向键发送 `\x1bOA` 而不是 `\x1b[A`（vim/tmux 等使用）。
    pub application_cursor: bool,
    /// DECKPAM：小键盘应用模式。
    pub application_keypad: bool,
    /// DECSET 2004：bracketed paste。
    pub bracketed_paste: bool,
}

fn ctrl_byte(key: &str) -> Option<u8> {
    let lower = key.to_ascii_lowercase();
    if lower.len() == 1 {
        let b = lower.as_bytes()[0];
        if (b'a'..=b'z').contains(&b) {
            return Some(b - b'a' + 1);
        }
    }
    match key {
        "@" | " " => Some(0),
        "[" => Some(0x1b),
        "\\" => Some(0x1c),
        "]" => Some(0x1d),
        "^" => Some(0x1e),
        "_" => Some(0x1f),
        _ => None,
    }
}

/// 将一次按键编码为应写入 PTY 的字节串；修饰键本身返回 `None`。
pub fn encode_keystroke(k: &Keystroke, mode: KeyMode) -> Option<String> {
    let ctrl = k.modifiers.control;
    let alt = k.modifiers.alt;
    // 系统修饰键（macOS cmd / Windows / Linux super）与 fn 不送入 PTY
    if k.modifiers.platform || k.modifiers.function {
        return None;
    }

    let key = k.key.as_str();
    // 纯修饰键不发送
    if matches!(key, "shift" | "control" | "alt" | "cmd" | "super" | "fn" | "capslock") {
        return None;
    }

    if ctrl {
        if let Some(c) = ctrl_byte(key) {
            return Some(if alt {
                format!("\x1b{}", c as char)
            } else {
                (c as char).to_string()
            });
        }
        // Ctrl 与其他特殊键组合，尽力映射为控制字符 + ESC
        return encode_special(k, mode).map(|s| if alt { format!("\x1b{}", s) } else { s });
    }

    let mut seq = encode_special(k, mode).unwrap_or_else(|| {
        if let Some(ch) = k.key_char.as_deref().and_then(|s| s.chars().next()) {
            if ch.is_control() {
                String::new()
            } else {
                ch.to_string()
            }
        } else {
            String::new()
        }
    });
    if seq.is_empty() {
        return None;
    }
    if alt {
        seq.insert(0, '\x1b');
    }
    Some(seq)
}

fn encode_special(k: &Keystroke, mode: KeyMode) -> Option<String> {
    let shift = k.modifiers.shift;
    let key = k.key.as_str();
    match key {
        "enter" | "return" => Some("\r".into()),
        "tab" => Some(if shift { "\x1b[Z".into() } else { "\t".into() }),
        "backspace" => Some("\x7f".into()),
        "escape" | "esc" => Some("\x1b".into()),
        "delete" => Some("\x1b[3~".into()),
        "up" => Some(arrow('A', mode.application_cursor, shift)),
        "down" => Some(arrow('B', mode.application_cursor, shift)),
        "right" => Some(arrow('C', mode.application_cursor, shift)),
        "left" => Some(arrow('D', mode.application_cursor, shift)),
        "home" => Some("\x1b[H".into()),
        "end" => Some("\x1b[F".into()),
        "pageup" => Some("\x1b[5~".into()),
        "pagedown" => Some("\x1b[6~".into()),
        "insert" => Some("\x1b[2~".into()),
        "f1" => Some("\x1bOP".into()),
        "f2" => Some("\x1bOQ".into()),
        "f3" => Some("\x1bOR".into()),
        "f4" => Some("\x1bOS".into()),
        "f5" => Some("\x1b[15~".into()),
        "f6" => Some("\x1b[17~".into()),
        "f7" => Some("\x1b[18~".into()),
        "f8" => Some("\x1b[19~".into()),
        "f9" => Some("\x1b[20~".into()),
        "f10" => Some("\x1b[21~".into()),
        "f11" => Some("\x1b[23~".into()),
        "f12" => Some("\x1b[24~".into()),
        "keypad-enter" => Some("\r".into()),
        "keypad-plus" => Some(if mode.application_keypad { "\x1bOk".into() } else { "+".into() }),
        "keypad-minus" => Some(if mode.application_keypad { "\x1bOm".into() } else { "-".into() }),
        _ => None,
    }
}

fn arrow(code: char, application_cursor: bool, shift: bool) -> String {
    if application_cursor {
        format!("\x1bO{}", code)
    } else if shift {
        format!("\x1b[1;2{}", code)
    } else {
        format!("\x1b[{}", code)
    }
}

/// 粘贴文本编码：换行需转换为 CR；启用 bracketed paste 时包裹 DECSET 2004 标记。
pub fn encode_paste(text: &str, bracketed: bool) -> String {
    let normalized = text.replace("\r\n", "\n").replace('\n', "\r");
    if bracketed {
        format!("\x1b[200~{}\x1b[201~", normalized)
    } else {
        normalized
    }
}

#[cfg(test)]
pub fn keystroke(key: &str, modifiers: Modifiers, key_char: Option<&str>) -> Keystroke {
    Keystroke {
        modifiers,
        key: key.to_string(),
        key_char: key_char.map(str::to_string),
    }
}

#[cfg(test)]
fn mods(control: bool, alt: bool, shift: bool) -> Modifiers {
    Modifiers {
        control,
        alt,
        shift,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn printable_and_control_keys() {
        let none = mods(false, false, false);
        let ctrl = mods(true, false, false);
        let alt = mods(false, true, false);
        assert_eq!(encode_keystroke(&keystroke("a", none, Some("a")), KeyMode::default()), Some("a".into()));
        assert_eq!(encode_keystroke(&keystroke("中", none, Some("中")), KeyMode::default()), Some("中".into()));
        assert_eq!(encode_keystroke(&keystroke("a", ctrl, Some("a")), KeyMode::default()), Some("\x01".into()));
        assert_eq!(encode_keystroke(&keystroke("[", ctrl, Some("[")), KeyMode::default()), Some("\x1b".into()));
        assert_eq!(encode_keystroke(&keystroke("a", alt, Some("a")), KeyMode::default()), Some("\x1ba".into()));
        assert_eq!(encode_keystroke(&keystroke("a", mods(true, true, false), Some("a")), KeyMode::default()), Some("\x1b\x01".into()));
        assert_eq!(encode_keystroke(&keystroke("enter", none, None), KeyMode::default()), Some("\r".into()));
        assert_eq!(encode_keystroke(&keystroke("tab", none, None), KeyMode::default()), Some("\t".into()));
        assert_eq!(encode_keystroke(&keystroke("tab", mods(false, false, true), None), KeyMode::default()), Some("\x1b[Z".into()));
        assert_eq!(encode_keystroke(&keystroke("backspace", none, None), KeyMode::default()), Some("\x7f".into()));
        assert_eq!(encode_keystroke(&keystroke("escape", none, None), KeyMode::default()), Some("\x1b".into()));
        assert_eq!(encode_keystroke(&keystroke("shift", mods(false, false, true), None), KeyMode::default()), None);
    }

    #[test]
    fn arrows_and_function_keys_respect_application_cursor() {
        let none = mods(false, false, false);
        let normal = KeyMode::default();
        let app = KeyMode { application_cursor: true, ..Default::default() };
        assert_eq!(encode_keystroke(&keystroke("up", none, None), normal), Some("\x1b[A".into()));
        assert_eq!(encode_keystroke(&keystroke("up", none, None), app), Some("\x1bOA".into()));
        assert_eq!(encode_keystroke(&keystroke("down", none, None), app), Some("\x1bOB".into()));
        assert_eq!(encode_keystroke(&keystroke("right", none, None), app), Some("\x1bOC".into()));
        assert_eq!(encode_keystroke(&keystroke("left", none, None), app), Some("\x1bOD".into()));
        assert_eq!(encode_keystroke(&keystroke("home", none, None), normal), Some("\x1b[H".into()));
        assert_eq!(encode_keystroke(&keystroke("end", none, None), normal), Some("\x1b[F".into()));
        assert_eq!(encode_keystroke(&keystroke("pageup", none, None), normal), Some("\x1b[5~".into()));
        assert_eq!(encode_keystroke(&keystroke("pagedown", none, None), normal), Some("\x1b[6~".into()));
        assert_eq!(encode_keystroke(&keystroke("delete", none, None), normal), Some("\x1b[3~".into()));
        assert_eq!(encode_keystroke(&keystroke("f1", none, None), normal), Some("\x1bOP".into()));
        assert_eq!(encode_keystroke(&keystroke("f5", none, None), normal), Some("\x1b[15~".into()));
        assert_eq!(encode_keystroke(&keystroke("f12", none, None), normal), Some("\x1b[24~".into()));
    }

    #[test]
    fn bracketed_paste_normalizes_newlines() {
        assert_eq!(encode_paste("a\nb\r\nc", false), "a\rb\rc");
        assert_eq!(encode_paste("a\nb", true), "\x1b[200~a\rb\x1b[201~");
    }
}
