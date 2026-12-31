//! 键盘 → PTY 字节序列编码（xterm / xterm-256color 语义）。
//!
//! 纯逻辑模块，无 GPUI 依赖，按键矩阵可直接单测。
//! 编码规则对照 MyXterm `crates/terminal/src/keys.rs`：
//! - 控制/导航/功能键带 xterm 修饰参数（`1;shift+2*alt+4*ctrl`）；
//! - 可打印文本交给平台 InputHandler（IME/布局/死键），这里只处理物理序列；
//! - 应用光标模式（DECCKM）下方向键 / Home / End 发送 SS3。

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
        if b.is_ascii_lowercase() {
            return Some(b - b'a' + 1);
        }
    }
    match key {
        "@" | "2" | " " | "space" => Some(0x00),
        "[" | "3" => Some(0x1b),
        "\\" | "4" => Some(0x1c),
        "]" | "5" => Some(0x1d),
        "^" | "6" => Some(0x1e),
        "_" | "-" | "7" => Some(0x1f),
        "?" | "8" => Some(0x7f),
        _ => None,
    }
}

/// xterm 修饰参数：1 + shift + 2·alt + 4·ctrl。
fn modifier_param(k: &Keystroke) -> u8 {
    1 + u8::from(k.modifiers.shift)
        + 2 * u8::from(k.modifiers.alt)
        + 4 * u8::from(k.modifiers.control)
}

fn csi(final_: &str, k: &Keystroke) -> String {
    let p = modifier_param(k);
    if p > 1 {
        format!("\x1b[1;{}{}", p, final_)
    } else {
        format!("\x1b[{}", final_)
    }
}

fn ss3_or_csi(final_: &str, k: &Keystroke, app_cursor: bool) -> String {
    if modifier_param(k) == 1 && app_cursor {
        format!("\x1bO{}", final_)
    } else {
        csi(final_, k)
    }
}

fn tilde(n: &str, k: &Keystroke) -> String {
    let p = modifier_param(k);
    if p > 1 {
        format!("\x1b[{};{}~", n, p)
    } else {
        format!("\x1b[{}~", n)
    }
}

fn ss3_or_fkey(final_: &str, k: &Keystroke) -> String {
    let p = modifier_param(k);
    if p > 1 {
        format!("\x1b[1;{}{}", p, final_)
    } else {
        format!("\x1bO{}", final_)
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

    let seq: String = match key {
        "enter" | "return" => {
            if alt { "\x1b\r".into() } else { "\r".into() }
        }
        "tab" => {
            if k.modifiers.shift { "\x1b[Z".into() } else { "\t".into() }
        }
        "backspace" => {
            if ctrl {
                "\x08".into()
            } else if alt {
                "\x1b\x7f".into()
            } else {
                "\x7f".into()
            }
        }
        "escape" | "esc" => "\x1b".into(),
        "space" if ctrl => "\x00".into(),
        "space" if alt => "\x1b ".into(),
        "up" | "down" | "right" | "left" => {
            let final_ = match key {
                "up" => "A",
                "down" => "B",
                "right" => "C",
                _ => "D",
            };
            ss3_or_csi(final_, k, mode.application_cursor)
        }
        "home" => ss3_or_csi("H", k, mode.application_cursor),
        "end" => ss3_or_csi("F", k, mode.application_cursor),
        "pageup" => tilde("5", k),
        "pagedown" => tilde("6", k),
        "insert" => tilde("2", k),
        "delete" => tilde("3", k),
        "f1" => ss3_or_fkey("P", k),
        "f2" => ss3_or_fkey("Q", k),
        "f3" => ss3_or_fkey("R", k),
        "f4" => ss3_or_fkey("S", k),
        "f5" => tilde("15", k),
        "f6" => tilde("17", k),
        "f7" => tilde("18", k),
        "f8" => tilde("19", k),
        "f9" => tilde("20", k),
        "f10" => tilde("21", k),
        "f11" => tilde("23", k),
        "f12" => tilde("24", k),
        "keypad-enter" => "\r".into(),
        "keypad-plus" => {
            if mode.application_keypad { "\x1bOk".into() } else { "+".into() }
        }
        "keypad-minus" => {
            if mode.application_keypad { "\x1bOm".into() } else { "-".into() }
        }
        _ => {
            if ctrl {
                if let Some(c) = ctrl_byte(key) {
                    return Some(if alt {
                        format!("\x1b{}", c as char)
                    } else {
                        (c as char).to_string()
                    });
                }
            }
            if alt {
                let text = k
                    .key_char
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| {
                        if k.modifiers.shift {
                            key.to_uppercase()
                        } else {
                            key.to_lowercase()
                        }
                    });
                if text.is_empty() {
                    return None;
                }
                return Some(format!("\x1b{}", text));
            }
            let text = k.key_char.clone().unwrap_or_default();
            if text.is_empty() || text.chars().next().is_some_and(|c| c.is_control()) {
                return None;
            }
            return Some(text);
        }
    };
    Some(seq)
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

/// 提交文本编码（IME/剪贴板/普通输入统一）：LF 归一为 CR。
pub fn normalize_input_text(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\n', "\r")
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
    fn control_aliases_and_space() {
        let ctrl = mods(true, false, false);
        assert_eq!(encode_keystroke(&keystroke("c", ctrl, None), KeyMode::default()), Some("\x03".into()));
        assert_eq!(encode_keystroke(&keystroke("space", ctrl, Some(" ")), KeyMode::default()), Some("\x00".into()));
        assert_eq!(encode_keystroke(&keystroke("2", ctrl, None), KeyMode::default()), Some("\x00".into()));
        assert_eq!(encode_keystroke(&keystroke("3", ctrl, None), KeyMode::default()), Some("\x1b".into()));
        assert_eq!(encode_keystroke(&keystroke("4", ctrl, None), KeyMode::default()), Some("\x1c".into()));
        assert_eq!(encode_keystroke(&keystroke("8", ctrl, None), KeyMode::default()), Some("\x7f".into()));
        assert_eq!(encode_keystroke(&keystroke("space", mods(false, true, false), Some(" ")), KeyMode::default()), Some("\x1b ".into()));
        assert_eq!(encode_keystroke(&keystroke("backspace", ctrl, None), KeyMode::default()), Some("\x08".into()));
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
        assert_eq!(encode_keystroke(&keystroke("home", none, None), app), Some("\x1bOH".into()));
        assert_eq!(encode_keystroke(&keystroke("end", none, None), app), Some("\x1bOF".into()));
        assert_eq!(encode_keystroke(&keystroke("pageup", none, None), normal), Some("\x1b[5~".into()));
        assert_eq!(encode_keystroke(&keystroke("pagedown", none, None), normal), Some("\x1b[6~".into()));
        assert_eq!(encode_keystroke(&keystroke("delete", none, None), normal), Some("\x1b[3~".into()));
        assert_eq!(encode_keystroke(&keystroke("f1", none, None), normal), Some("\x1bOP".into()));
        assert_eq!(encode_keystroke(&keystroke("f5", none, None), normal), Some("\x1b[15~".into()));
        assert_eq!(encode_keystroke(&keystroke("f12", none, None), normal), Some("\x1b[24~".into()));
        // 修饰键参数（Ctrl+Right = 1;5C，Shift+Up = 1;2A）
        assert_eq!(
            encode_keystroke(&keystroke("right", mods(true, false, false), None), normal),
            Some("\x1b[1;5C".into())
        );
        assert_eq!(
            encode_keystroke(&keystroke("up", mods(false, false, true), None), normal),
            Some("\x1b[1;2A".into())
        );
        assert_eq!(
            encode_keystroke(&keystroke("f1", mods(false, false, true), None), normal),
            Some("\x1b[1;2P".into())
        );
        assert_eq!(
            encode_keystroke(&keystroke("delete", mods(true, false, false), None), normal),
            Some("\x1b[3;5~".into())
        );
    }

    #[test]
    fn bracketed_paste_normalizes_newlines() {
        assert_eq!(encode_paste("a\nb\r\nc", false), "a\rb\rc");
        assert_eq!(encode_paste("a\nb", true), "\x1b[200~a\rb\x1b[201~");
        assert_eq!(normalize_input_text("a\nb\r\nc"), "a\rb\rc");
    }
}
