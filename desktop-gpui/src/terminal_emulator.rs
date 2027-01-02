//! `alacritty_terminal` 封装：字节流 → 网格/颜色/光标/scrollback/resize。
//!
//! 纯逻辑模块（无 GPUI 依赖），便于单测覆盖 ANSI 解析与中文宽字符列宽。
//! 快照导出沿用 MyXterm 的做法：基于 `renderable_content()` + `point_to_viewport`
//! 一次性遍历 `display_iter`，光标/行号统一换算到视口坐标，避免滚动回看时错位。

use alacritty_terminal::event::{EventListener, Event as TermEvent};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::{Config, Term, TermMode, point_to_viewport};
use alacritty_terminal::vte::ansi::Processor;
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};
use gpui_kit::{Hsla, Rgba};
use std::sync::{Arc, Mutex};

pub const DEFAULT_ROWS: usize = 30;
pub const DEFAULT_COLS: usize = 100;
pub const SCROLLBACK_HISTORY: usize = 10_000;

struct TermDims {
    rows: usize,
    cols: usize,
}

impl Dimensions for TermDims {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

/// 收集 alacritty 发出的副作用事件（PTY 写回、标题变化等）。
#[derive(Clone, Default)]
pub struct EventCollector(pub Arc<Mutex<Vec<TermEvent>>>);

impl EventListener for EventCollector {
    fn send_event(&self, event: TermEvent) {
        if let Ok(mut events) = self.0.lock() {
            events.push(event);
        }
    }
}

impl EventCollector {
    pub fn drain(&self) -> Vec<TermEvent> {
        self.0
            .lock()
            .map(|mut v| std::mem::take(&mut *v))
            .unwrap_or_default()
    }
}

/// 终端模拟器：持有 VTE 解析器 + alacritty Term，所有操作都在 GPUI 主线程调用。
pub struct TerminalEmulator {
    term: Term<EventCollector>,
    parser: Processor,
    events: EventCollector,
}

impl TerminalEmulator {
    pub fn new(rows: usize, cols: usize) -> Self {
        let config = Config {
            scrolling_history: SCROLLBACK_HISTORY,
            ..Default::default()
        };
        let events = EventCollector::default();
        let size = TermDims { rows, cols };
        let term = Term::new(config, &size, events.clone());
        Self {
            term,
            parser: Processor::new(),
            events,
        }
    }

    /// 喂入原始 PTY 字节（可分块，支持跨块的多字节 UTF-8 与转义序列）。
    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.term, bytes);
        // 与 MyXterm 相同的防崩溃兜底：滚动区域滚动时 alacritty 0.26 可能把
        // display_offset 推到 history_size 之上，继续按视口索引会 panic。
        let out_of_range = {
            let grid = self.term.grid();
            grid.display_offset() > grid.history_size()
        };
        if out_of_range {
            self.term.scroll_display(Scroll::Delta(0));
        }
    }

    /// 调整终端行列；同步会触发 scrollback 重排。
    pub fn resize(&mut self, rows: usize, cols: usize) {
        if rows == 0 || cols == 0 {
            return;
        }
        let size = TermDims { rows, cols };
        self.term.resize(size);
    }

    pub fn scroll(&mut self, lines: i32) {
        if lines == 0 {
            return;
        }
        self.term.scroll_display(Scroll::Delta(lines));
    }

    #[allow(dead_code)]
    pub fn scroll_to_bottom(&mut self) {
        self.term.scroll_display(Scroll::Bottom);
    }

    /// 把可见窗口滚动到指定绝对 display_offset（0 = 底部）。
    pub fn set_display_offset(&mut self, offset: usize) {
        let history = self.term.grid().history_size();
        let offset = offset.min(history);
        self.term.scroll_display(Scroll::Bottom);
        if offset > 0 {
            self.term.scroll_display(Scroll::Delta(offset as i32));
        }
    }

    /// 导出全部回滚+可见区文本行（按最旧→最新顺序），供搜索高亮/跳转使用。
    pub fn all_lines(&self) -> Vec<String> {
        let grid = self.term.grid();
        let top = grid.topmost_line();
        let bottom = grid.bottommost_line();
        let mut lines = Vec::new();
        for line in top.0..=bottom.0 {
            let mut text = String::new();
            for col in 0..grid.columns() {
                let cell = &grid[Line(line)][Column(col)];
                if cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER | Flags::HIDDEN)
                {
                    continue;
                }
                let c = if cell.c.is_control() { ' ' } else { cell.c };
                text.push(c);
                if let Some(zw) = cell.zerowidth() {
                    for ch in zw {
                        if !ch.is_control() {
                            text.push(*ch);
                        }
                    }
                }
            }
            lines.push(text.trim_end_matches(' ').to_string());
        }
        lines
    }

    /// 当前最旧可见行在 `all_lines()` 中的行号。
    pub fn top_visible_line_index(&self) -> usize {
        let grid = self.term.grid();
        // 可见区顶行在网格坐标中是 `-display_offset`；all_lines 从 topmost_line
        // （`-history_size`）开始编号。
        let top = grid.topmost_line().0;
        let visible_top = -(grid.display_offset() as i32);
        (visible_top - top).max(0) as usize
    }

    pub fn display_offset(&self) -> usize {
        self.term.grid().display_offset()
    }

    pub fn term(&self) -> &Term<EventCollector> {
        &self.term
    }

    pub fn mode(&self) -> &TermMode {
        self.term.mode()
    }

    pub fn drain_events(&self) -> Vec<TermEvent> {
        self.events.drain()
    }

    /// 当前光标在可见显示区中的坐标（列、行，从 0 起）。
    pub fn cursor_display_position(&self) -> (usize, usize) {
        let grid = self.term.grid();
        match point_to_viewport(grid.display_offset(), grid.cursor.point) {
            Some(vp) => (vp.column.0, vp.line),
            None => {
                let cursor = grid.cursor.point;
                (cursor.column.0, cursor.line.0.max(0) as usize)
            }
        }
    }

    pub fn rows(&self) -> usize {
        self.term.grid().screen_lines()
    }

    pub fn cols(&self) -> usize {
        self.term.grid().columns()
    }

    /// 导出当前可见帧的渲染快照（行文本 + 样式 run + 光标）。
    /// 一次性遍历 `display_iter`，以 `point_to_viewport` 换算视口行号。
    pub fn snapshot(&self) -> TerminalSnapshot {
        let content = self.term.renderable_content();
        let grid = self.term.grid();
        let cols = grid.columns();
        let rows_count = grid.screen_lines();
        let display_offset = content.display_offset;
        let default_bg = color_to_rgb(Color::Named(NamedColor::Background), false);

        struct CellSnap {
            col: usize,
            width: usize,
            text: String,
            fg: Rgb,
            bg: Rgb,
            underline: bool,
            bold: bool,
            italic: bool,
        }
        let mut cells_by_row: Vec<Vec<CellSnap>> = (0..rows_count).map(|_| Vec::new()).collect();
        for indexed in content.display_iter {
            let Some(vp) = point_to_viewport(display_offset, indexed.point) else {
                continue;
            };
            if vp.line >= rows_count || vp.column.0 >= cols {
                continue;
            }
            let cell = indexed.cell;
            if cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER | Flags::HIDDEN)
            {
                continue;
            }
            let (fg, bg) = resolve_cell_colors(cell);
            let bg = if bg == default_bg { default_bg } else { bg };
            let width = if cell.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
            let mut text = String::new();
            let c = if cell.c.is_control() { ' ' } else { cell.c };
            text.push(c);
            if let Some(zw) = cell.zerowidth() {
                for ch in zw {
                    if !ch.is_control() {
                        text.push(*ch);
                    }
                }
            }
            cells_by_row[vp.line].push(CellSnap {
                col: vp.column.0,
                width,
                text,
                fg,
                bg,
                underline: cell
                    .flags
                    .intersects(Flags::UNDERLINE | Flags::DOUBLE_UNDERLINE | Flags::UNDERCURL),
                bold: cell.flags.contains(Flags::BOLD),
                italic: cell.flags.contains(Flags::ITALIC),
            });
        }

        let mut rows = Vec::with_capacity(rows_count);
        for cells in cells_by_row {
            // 行尾纯默认样式的空格不参与绘制；带背景色/下划线/文字的空格保留。
            let mut last_col = 0usize;
            for cell in &cells {
                let blank = cell.text.chars().all(|ch| ch == ' ');
                let default_style = cell.bg == default_bg && !cell.underline;
                let keep = !blank || !default_style;
                if keep {
                    last_col = last_col.max(cell.col + cell.width);
                }
            }
            let mut text = String::new();
            let mut runs: Vec<StyledRun> = Vec::new();
            let mut current: Option<StyledRun> = None;
            for cell in cells {
                if cell.col >= last_col {
                    break;
                }
                let byte_start = text.len();
                text.push_str(&cell.text);
                let byte_end = text.len();
                let col_start = cell.col;
                let col_end = (cell.col + cell.width).min(last_col);
                let same = current.as_ref().is_some_and(|run| {
                    run.fg == cell.fg
                        && run.bg == cell.bg
                        && run.underline == cell.underline
                        && run.bold == cell.bold
                        && run.italic == cell.italic
                        && run.col_end == col_start
                        && run.end == byte_start
                });
                if same {
                    if let Some(run) = current.as_mut() {
                        run.end = byte_end;
                        run.col_end = col_end;
                    }
                } else {
                    if let Some(run) = current.take() {
                        runs.push(run);
                    }
                    current = Some(StyledRun {
                        start: byte_start,
                        end: byte_end,
                        col_start,
                        col_end,
                        fg: cell.fg,
                        bg: cell.bg,
                        underline: cell.underline,
                        bold: cell.bold,
                        italic: cell.italic,
                    });
                }
            }
            if let Some(run) = current.take() {
                runs.push(run);
            }
            rows.push(StyledRow { text, runs });
        }

        let cursor = point_to_viewport(display_offset, content.cursor.point)
            .filter(|p| p.line < rows_count && p.column.0 < cols)
            .map(|p| (p.column.0, p.line));
        let cursor_visible = display_offset == 0
            && content.mode.intersects(TermMode::SHOW_CURSOR | TermMode::VI);

        TerminalSnapshot {
            rows,
            cursor,
            cursor_visible,
            display_offset,
        }
    }
}

/// 当前可见帧快照。
#[derive(Debug, Clone, Default)]
pub struct TerminalSnapshot {
    pub rows: Vec<StyledRow>,
    /// 视口坐标（列、行）。滚动回看时可能为 `None` 或超出可见行。
    pub cursor: Option<(usize, usize)>,
    pub cursor_visible: bool,
    pub display_offset: usize,
}

/// ANSI 16 色调色板：MyXterm Night（原版 MyXterm 默认深色终端方案）。
pub const ANSI_PALETTE: [Rgb; 16] = [
    Rgb { r: 0x23, g: 0x2A, b: 0x35 }, // black
    Rgb { r: 0xEF, g: 0x7B, b: 0x72 }, // red
    Rgb { r: 0x7F, g: 0xCB, b: 0x8A }, // green
    Rgb { r: 0xE3, g: 0xBE, b: 0x6C }, // yellow
    Rgb { r: 0x6F, g: 0xA8, b: 0xF5 }, // blue
    Rgb { r: 0xC7, g: 0x92, b: 0xE0 }, // magenta
    Rgb { r: 0x55, g: 0xC4, b: 0xC8 }, // cyan
    Rgb { r: 0xBA, g: 0xC3, b: 0xCF }, // white
    Rgb { r: 0x6E, g: 0x7A, b: 0x8C }, // bright black
    Rgb { r: 0xFF, g: 0x9C, b: 0x91 }, // bright red
    Rgb { r: 0xA2, g: 0xE3, b: 0xAA }, // bright green
    Rgb { r: 0xF6, g: 0xD5, b: 0x8E }, // bright yellow
    Rgb { r: 0x98, g: 0xC3, b: 0xFF }, // bright blue
    Rgb { r: 0xDD, g: 0xB3, b: 0xF2 }, // bright magenta
    Rgb { r: 0x86, g: 0xDE, b: 0xE0 }, // bright cyan
    Rgb { r: 0xF3, g: 0xF6, b: 0xFA }, // bright white
];

/// MyXterm Day（浅色主题）ANSI 16 色。
pub const ANSI_PALETTE_DAY: [Rgb; 16] = [
    Rgb { r: 0x1E, g: 0x24, b: 0x2D },
    Rgb { r: 0xB3, g: 0x26, b: 0x2E },
    Rgb { r: 0x1D, g: 0x7A, b: 0x3A },
    Rgb { r: 0x8A, g: 0x5A, b: 0x00 },
    Rgb { r: 0x24, g: 0x57, b: 0xB8 },
    Rgb { r: 0x8B, g: 0x3C, b: 0xA8 },
    Rgb { r: 0x0F, g: 0x6E, b: 0x76 },
    Rgb { r: 0x5C, g: 0x65, b: 0x73 },
    Rgb { r: 0x64, g: 0x6D, b: 0x7B },
    Rgb { r: 0xC4, g: 0x34, b: 0x3A },
    Rgb { r: 0x1A, g: 0x74, b: 0x39 },
    Rgb { r: 0x8F, g: 0x5D, b: 0x00 },
    Rgb { r: 0x2F, g: 0x5F, b: 0xC0 },
    Rgb { r: 0x94, g: 0x44, b: 0xB2 },
    Rgb { r: 0x0F, g: 0x70, b: 0x78 },
    Rgb { r: 0x3A, g: 0x41, b: 0x4C },
];

fn ansi_palette() -> &'static [Rgb; 16] {
    if super::mx_style::is_light() {
        &ANSI_PALETTE_DAY
    } else {
        &ANSI_PALETTE
    }
}

pub fn rgb_to_hsla(rgb: Rgb) -> Hsla {
    Rgba {
        r: rgb.r as f32 / 255.0,
        g: rgb.g as f32 / 255.0,
        b: rgb.b as f32 / 255.0,
        a: 1.0,
    }
    .into()
}

/// 把 alacritty 的 Color 解析成屏幕 RGB，供每行 TextRun 着色使用。
pub fn color_to_rgb(color: Color, is_fg: bool) -> Rgb {
    // MyXterm Night / Day 默认前景与背景。
    let (fg, bg) = if super::mx_style::is_light() {
        (
            Rgb { r: 0x1E, g: 0x24, b: 0x2D },
            Rgb { r: 0xF0, g: 0xEF, b: 0xEB },
        )
    } else {
        (
            Rgb { r: 0xDC, g: 0xE2, b: 0xEA },
            Rgb { r: 0x0E, g: 0x0F, b: 0x12 },
        )
    };
    let default_rgb = if is_fg { fg } else { bg };
    match color {
        Color::Spec(rgb) => rgb,
        Color::Named(name) => {
            let idx = name as usize;
            ansi_palette().get(idx).copied().unwrap_or(default_rgb)
        }
        Color::Indexed(idx) => {
            let palette = ansi_palette();
            if idx < 16 {
                palette[idx as usize]
            } else if idx < 232 {
                // xterm 6x6x6 色立方
                let n = (idx - 16) as u8;
                let levels = [0u8, 95, 135, 175, 215, 255];
                Rgb {
                    r: levels[(n / 36) as usize],
                    g: levels[((n / 6) % 6) as usize],
                    b: levels[(n % 6) as usize],
                }
            } else {
                // 灰度斜坡 8..238
                let v = 8 + (idx - 232) * 10;
                Rgb { r: v, g: v, b: v }
            }
        }
    }
}

/// 解析单元格前景/背景（含 INVERSE 反显、粗体提亮）。
pub fn resolve_cell_colors(cell: &Cell) -> (Rgb, Rgb) {
    let inverse = cell.flags.contains(Flags::INVERSE);
    let bold = cell.flags.contains(Flags::BOLD);
    let fg = color_to_rgb(cell.fg, true);
    let bg = color_to_rgb(cell.bg, false);
    let (fg, bg) = if inverse { (bg, fg) } else { (fg, bg) };
    let fg = if bold {
        brighten_if_ansi(cell.fg, fg)
    } else {
        fg
    };
    (fg, bg)
}

fn brighten_if_ansi(color: Color, rgb: Rgb) -> Rgb {
    if let Color::Named(n) = color
        && (n as usize) < 8
    {
        return ansi_palette()[n as usize + 8];
    }
    rgb
}

/// 合并后的样式 run：字节区间 + 列区间（背景绘制与文本变形共用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StyledRun {
    /// UTF-8 字节区间 `[start, end)`
    pub start: usize,
    pub end: usize,
    /// 列区间 `[col_start, col_end)`
    pub col_start: usize,
    pub col_end: usize,
    pub fg: Rgb,
    pub bg: Rgb,
    pub underline: bool,
    pub bold: bool,
    pub italic: bool,
}

/// 一行可见文本与样式 run。
#[derive(Debug, Clone, Default)]
pub struct StyledRow {
    pub text: String,
    pub runs: Vec<StyledRun>,
}

/// 便捷判断：单元格是否占据 2 列宽（宽字符）。
#[allow(dead_code)]
pub fn is_wide_cell(cell: &Cell) -> bool {
    cell.flags.contains(Flags::WIDE_CHAR)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell_at(em: &TerminalEmulator, line: i32, col: usize) -> Cell {
        em.term().grid()[Line(line)][Column(col)].clone()
    }

    #[test]
    fn sgr_colors_and_clear_screen() {
        let mut em = TerminalEmulator::new(6, 20);
        em.feed(b"\x1b[31;42mRedOnGreen\x1b[0m\x1b[2J\x1b[HSimple");
        let c0 = cell_at(&em, 0, 0);
        assert_eq!(c0.c, 'S');
        assert_eq!(resolve_cell_colors(&c0).0, Rgb { r: 0xDC, g: 0xE2, b: 0xEA });
        assert_eq!(em.cursor_display_position(), (6, 0));

        em.feed(b"\x1b[31;42mX");
        let cx = cell_at(&em, 0, 6);
        assert_eq!(cx.c, 'X');
        assert_eq!(resolve_cell_colors(&cx).0, ANSI_PALETTE[1]);
        assert_eq!(resolve_cell_colors(&cx).1, ANSI_PALETTE[2]);
    }

    #[test]
    fn wide_cjk_characters_occupy_two_columns() {
        let mut em = TerminalEmulator::new(4, 20);
        em.feed("中文abc".as_bytes());
        let c0 = cell_at(&em, 0, 0);
        let c1 = cell_at(&em, 0, 1);
        let c2 = cell_at(&em, 0, 2);
        assert_eq!(c0.c, '中');
        assert!(is_wide_cell(&c0));
        assert!(c1.flags.contains(Flags::WIDE_CHAR_SPACER));
        assert_eq!(c2.c, '文');
        assert!(is_wide_cell(&c2));
        assert_eq!(cell_at(&em, 0, 4).c, 'a');
        assert_eq!(em.cursor_display_position().0, 7);
        let snap = em.snapshot();
        assert_eq!(snap.rows[0].text, "中文abc");
        assert_eq!(snap.rows[0].runs[0].col_end, 7);
    }

    #[test]
    fn cursor_movement_and_resize() {
        let mut em = TerminalEmulator::new(6, 20);
        em.feed(b"\x1b[3;5HHi");
        let (col, row) = em.cursor_display_position();
        assert_eq!((col, row), (6, 2));
        assert_eq!(cell_at(&em, 2, 4).c, 'H');
        em.resize(10, 40);
        assert_eq!((em.rows(), em.cols()), (10, 40));
    }

    #[test]
    fn scrollback_and_scroll_offset() {
        let mut em = TerminalEmulator::new(5, 20);
        for i in 0..30 {
            em.feed(format!("line-{}\r\n", i).as_bytes());
        }
        assert!(
            em.term().grid().total_lines() > em.term().grid().screen_lines(),
            "应有回滚历史"
        );
        assert_eq!(em.display_offset(), 0, "输出后默认跟随底部");
        let lines = em.all_lines();
        let bottom_top = em.top_visible_line_index();
        em.scroll(3);
        assert_eq!(em.display_offset(), 3);
        // 滚动回看时视口第一行应随 display_offset 变化（越往旧看索引越小）
        let after = em.top_visible_line_index();
        assert_eq!(after + 3, bottom_top, "回滚 3 行后顶行索引应提前 3 行");
        assert!(after < lines.len());
        assert_eq!(lines[after], lines[bottom_top - 3]);
        em.scroll_to_bottom();
        assert_eq!(em.display_offset(), 0);
        assert_eq!(em.top_visible_line_index(), bottom_top);
    }

    #[test]
    fn styled_runs_group_consecutive_cells_and_keep_backgrounds() {
        let mut em = TerminalEmulator::new(3, 20);
        em.feed(b"\x1b[31mAAA\x1b[32mBB\x1b[0mC");
        let snapshot = em.snapshot();
        let row = &snapshot.rows[0];
        assert_eq!(row.text, "AAABBC");
        assert_eq!(row.runs.len(), 3);
        assert_eq!(&row.text[row.runs[0].start..row.runs[0].end], "AAA");
        assert_eq!(row.runs[0].fg, ANSI_PALETTE[1]);
        assert_eq!(row.runs[0].col_start, 0);
        assert_eq!(row.runs[0].col_end, 3);
        assert_eq!(row.runs[1].fg, ANSI_PALETTE[2]);
        assert_eq!(row.runs[2].col_end, 6);

        // 行尾纯空格但带背景色时必须保留（vim/top 状态栏依赖）
        em.feed(b"\x1b[2J\x1b[H\x1b[41m   \x1b[0m");
        let snapshot = em.snapshot();
        let row = &snapshot.rows[0];
        assert_eq!(row.text, "   ");
        assert_eq!(row.runs[0].bg, ANSI_PALETTE[1]);
        assert_eq!(row.runs[0].col_end, 3);
    }

    #[test]
    fn snapshot_trims_default_trailing_spaces_and_hides_cursor_scrolled_back() {
        let mut em = TerminalEmulator::new(3, 10);
        em.feed(b"Hi");
        let snapshot = em.snapshot();
        assert_eq!(snapshot.rows[0].text, "Hi");
        assert_eq!(snapshot.cursor, Some((2, 0)));
        assert!(snapshot.cursor_visible);
        em.resize(2, 10);
        for i in 0..10 {
            em.feed(format!("x{}\r\n", i).as_bytes());
        }
        em.scroll(1);
        let snapshot = em.snapshot();
        assert_eq!(snapshot.display_offset, 1);
        assert!(!snapshot.cursor_visible);
        assert!(snapshot.cursor.is_none() || snapshot.cursor.unwrap().1 >= 2);
    }
}
