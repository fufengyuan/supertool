//! 终端 IME 状态机与按键路由（纯逻辑，无 GPUI 依赖，可单测）。
//!
//! 与 gpui-kit `Input` 组件的职责划分对齐：
//! - `KeyDownEvent` 只处理**物理按键/组合键**（Enter、Tab、Backspace、方向键、
//!   F 键、Ctrl/Alt 组合）；可打印字符 stop_propagation=false，交给平台输入事件。
//! - `InputHandler::replace_text_in_range` 是唯一的**文本插入入口**：无论是普通
//!   可打印 ASCII、IME 最终上屏（含单字符 ASCII/标点/连续中文），都在这里写入 PTY。
//! - `replace_and_mark_text_in_range` / `unmark_text` 只维护本地 preedit 状态，
//!   供 `marked_text_range()` 和 `bounds_for_range()` 定位候选框，**绝不写入 PTY**。

use gpui_kit::Keystroke;
#[cfg(test)]
use gpui_kit::Modifiers;

/// 一次按键该走哪条路径。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyRoute {
    /// 物理按键编码为 xterm 序列，写入 PTY 并阻止平台重复投递字符。
    PtySequence,
    /// 可打印字符：不拦截，交给平台 `InputHandler::replace_text_in_range` 统一插入。
    TextInput,
    /// 系统快捷键/纯修饰键：不处理。
    Ignore,
}

pub fn classify_key(k: &Keystroke) -> KeyRoute {
    if k.modifiers.platform
        || k.modifiers.function
        || matches!(
            k.key.as_str(),
            "shift" | "control" | "alt" | "cmd" | "super" | "fn" | "capslock"
        )
    {
        return KeyRoute::Ignore;
    }
    // Ctrl/Alt 组合按物理键编码（Alt+字符在 xterm 里是 ESC + 序列）
    if k.modifiers.control || k.modifiers.alt {
        return KeyRoute::PtySequence;
    }
    // 有 key_char 的可打印字符（含 Shift+字母、中文 IME 候选未激活时的 ASCII）
    if k.key_char.is_some() {
        return KeyRoute::TextInput;
    }
    // 无 key_char 的特殊键（Enter/Backspace/方向键/F 键等）走物理编码
    KeyRoute::PtySequence
}

/// IME composition 状态：仅用于本地锚点与配对，不表示 PTY 内容。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImeState {
    /// 当前 preedit 文本（UTF-8；UTF-16 长度用于 `marked_text_range`）。
    pub preedit: String,
    /// 以 UTF-16 code unit 计的 marked 区间（对应光标前的虚拟文档）。
    pub marked_utf16: Option<std::ops::Range<usize>>,
}

impl ImeState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn marked_text_range(&self) -> Option<std::ops::Range<usize>> {
        self.marked_utf16.clone()
    }

    #[allow(dead_code)]
    pub fn is_composing(&self) -> bool {
        self.marked_utf16.is_some()
    }

    /// 更新 preedit 状态（IBus/fcitx5 composition 协议）。
    /// 返回 true 表示状态发生变化，需要 `cx.notify()`。
    pub fn set_preedit(&mut self, text: &str, range_utf16: Option<std::ops::Range<usize>>) -> bool {
        let changed = self.preedit != text || self.marked_utf16 != range_utf16;
        self.preedit = text.to_string();
        self.marked_utf16 = range_utf16;
        changed
    }

    /// `unmark_text`：结束 composition 标记，preedit 不上屏时直接丢弃。
    pub fn unmark(&mut self) -> bool {
        let changed = self.marked_utf16.is_some() || !self.preedit.is_empty();
        self.marked_utf16 = None;
        self.preedit.clear();
        changed
    }

    /// 最终上屏：清掉 marked 状态，返回应写入 PTY 的最终文本（空串表示无提交）。
    pub fn commit(&mut self, text: &str) -> String {
        self.marked_utf16 = None;
        self.preedit.clear();
        text.to_string()
    }

    /// 候选框锚点列偏移：preedit 的 UTF-16 长度（近似按列数）。
    pub fn candidate_column_offset(&self) -> usize {
        self.marked_utf16
            .as_ref()
            .map(|r| r.end)
            .unwrap_or(0)
            .max(self.preedit.encode_utf16().count())
    }
}

/// 构造测试用 Keystroke（仅 cfg(test) 使用）。
#[cfg(test)]
pub fn test_keystroke(key: &str, modifiers: Modifiers, key_char: Option<&str>) -> Keystroke {
    Keystroke {
        modifiers,
        key: key.to_string(),
        key_char: key_char.map(str::to_string),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mods(control: bool, alt: bool, shift: bool) -> Modifiers {
        Modifiers {
            control,
            alt,
            shift,
            ..Default::default()
        }
    }

    #[test]
    fn keydown_route_separates_physical_keys_from_text() {
        let none = mods(false, false, false);
        assert_eq!(
            classify_key(&test_keystroke("a", none, Some("a"))),
            KeyRoute::TextInput
        );
        assert_eq!(
            classify_key(&test_keystroke("a", mods(true, false, false), Some("a"))),
            KeyRoute::PtySequence
        );
        assert_eq!(
            classify_key(&test_keystroke("a", mods(false, true, false), Some("a"))),
            KeyRoute::PtySequence
        );
        assert_eq!(
            classify_key(&test_keystroke("enter", none, None)),
            KeyRoute::PtySequence
        );
        assert_eq!(
            classify_key(&test_keystroke("up", none, None)),
            KeyRoute::PtySequence
        );
        assert_eq!(
            classify_key(&test_keystroke("shift", mods(false, false, true), None)),
            KeyRoute::Ignore
        );
        assert_eq!(
            classify_key(&test_keystroke("f5", none, None)),
            KeyRoute::PtySequence
        );
    }

    #[test]
    fn ime_commit_single_ascii_char_and_punctuation_not_dropped() {
        let mut ime = ImeState::new();
        assert_eq!(ime.commit("1"), "1");
        assert_eq!(ime.commit("!"), "!");
        assert_eq!(ime.commit("a"), "a");
        assert_eq!(ime.commit("，"), "，");
        assert!(!ime.is_composing());
    }

    #[test]
    fn ime_preedit_pairing_never_leaks_to_pty() {
        let mut ime = ImeState::new();
        // 1) 开始拼音组合
        assert!(ime.set_preedit("zhong", Some(0..5)));
        assert_eq!(ime.marked_text_range(), Some(0..5));
        assert_eq!(ime.candidate_column_offset(), 5);
        assert!(ime.is_composing());
        // 2) 组合更新
        assert!(ime.set_preedit("zhongwen", Some(0..8)));
        assert_eq!(ime.candidate_column_offset(), 8);
        // 3) 取消 composition（unmark）：只清本地状态，无上屏
        assert!(ime.unmark());
        assert_eq!(ime.marked_text_range(), None);
        assert!(!ime.is_composing());
        assert!(!ime.unmark(), "重复 unmark 应无变化");
    }

    #[test]
    fn ime_commit_after_preedit_clears_marked_and_returns_final_text() {
        let mut ime = ImeState::new();
        ime.set_preedit("zhong", Some(0..5));
        assert_eq!(ime.commit("中文"), "中文");
        assert_eq!(ime.marked_text_range(), None);
        assert_eq!(ime.preedit, "");
        // 连续中文直接提交
        assert_eq!(ime.commit("输入法上屏"), "输入法上屏");
        assert_eq!(ime.commit(" GPUI"), " GPUI");
    }

    #[test]
    fn candidate_offset_uses_utf16_length_for_cjk() {
        let mut ime = ImeState::new();
        ime.set_preedit("中文", Some(0..2));
        assert_eq!(ime.candidate_column_offset(), 2);
    }
}
