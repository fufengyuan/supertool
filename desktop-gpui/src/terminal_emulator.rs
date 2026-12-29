//! `alacritty_terminal` 封装：字节流 → 网格/颜色/光标/scrollback/resize。
//!
//! 纯逻辑模块（无 GPUI 依赖），便于单测覆盖 ANSI 解析与中文宽字符列宽。

use alacritty_terminal::event::{EventListener, Event as TermEvent};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::Point;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::{Config, Term, TermMode};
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
        self.term.scroll_display(Scroll::Bottom);
        self.term.scroll_display(Scroll::Delta(offset as i32));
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
                let cell = &grid[alacritty_terminal::index::Line(line)]
                    [alacritty_terminal::index::Column(col)];
                if cell.flags.contains(Flags::WIDE_CHAR_SPACER)
                    || cell.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                let c = if cell.c.is_control() { ' ' } else { cell.c };
                text.push(c);
            }
            lines.push(text.trim_end_matches(' ').to_string());
        }
        lines
    }

    /// 当前最旧可见行在 `all_lines()` 中的行号。
    pub fn top_visible_line_index(&self) -> usize {
        let grid = self.term.grid();
        (grid.topmost_line().0 + grid.display_offset() as i32).max(0) as usize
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
        let cursor = grid.cursor.point;
        let display_line = (cursor.line.0 + grid.display_offset() as i32).max(0) as usize;
        (cursor.column.0, display_line)
    }

    pub fn rows(&self) -> usize {
        self.term.grid().screen_lines()
    }

    pub fn cols(&self) -> usize {
        self.term.grid().columns()
    }
}

/// ANSI 16 色调色板（经典 xterm 配色，与 xterm-256color 对齐）。
pub const ANSI_PALETTE: [Rgb; 16] = [
    Rgb { r: 0, g: 0, b: 0 },
    Rgb { r: 205, g: 0, b: 0 },
    Rgb { r: 0, g: 205, b: 0 },
    Rgb { r: 205, g: 205, b: 0 },
    Rgb { r: 0, g: 0, b: 238 },
    Rgb { r: 205, g: 0, b: 205 },
    Rgb { r: 0, g: 205, b: 205 },
    Rgb { r: 229, g: 229, b: 229 },
    Rgb { r: 127, g: 127, b: 127 },
    Rgb { r: 255, g: 0, b: 0 },
    Rgb { r: 0, g: 255, b: 0 },
    Rgb { r: 255, g: 255, b: 0 },
    Rgb { r: 92, g: 92, b: 255 },
    Rgb { r: 255, g: 0, b: 255 },
    Rgb { r: 0, g: 255, b: 255 },
    Rgb { r: 255, g: 255, b: 255 },
];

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
    let default_rgb = if is_fg {
        Rgb { r: 220, g: 220, b: 220 }
    } else {
        Rgb { r: 20, g: 20, b: 24 }
    };
    match color {
        Color::Spec(rgb) => rgb,
        Color::Named(name) => {
            let idx = name as usize;
            ANSI_PALETTE.get(idx).copied().unwrap_or(default_rgb)
        }
        Color::Indexed(idx) => {
            if idx < 16 {
                ANSI_PALETTE[idx as usize]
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
        return ANSI_PALETTE[n as usize + 8];
    }
    rgb
}

/// 汇总某可见行的字符串与按单元格颜色分组的 run（UTF-8 字节区间）。
#[derive(Debug, Clone)]
pub struct StyledRow {
    pub text: String,
    /// (byte_start, byte_end, fg_rgb, bg_rgb, underline)
    pub runs: Vec<(usize, usize, Rgb, Rgb, bool)>,
    /// 每个字符起点对应的列号（用于宽字符对齐；这里记录 display column）
    pub points: Vec<(usize, Point)>,
}

/// 从 display_iter 的指定行收集渲染数据；跳过 WIDE_CHAR_SPACER，由 WIDE_CHAR 自身占两列。
pub fn build_styled_row<'a>(
    point: Point,
    cells: impl Iterator<Item = (Point, &'a Cell)>,
    cols: usize,
    default_bg: Rgb,
) -> StyledRow {
    let mut row = StyledRow {
        text: String::new(),
        runs: Vec::new(),
        points: Vec::new(),
    };
    let mut last_key: Option<(Rgb, Rgb, bool)> = None;
    for (p, cell) in cells {
        if p.line != point.line || p.column.0 >= cols {
            continue;
        }
        if cell.flags.contains(Flags::WIDE_CHAR_SPACER) || cell.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        if cell.flags.contains(Flags::HIDDEN) {
            continue;
        }
        let c = if cell.c.is_control() { ' ' } else { cell.c };
        let start = row.text.len();
        row.text.push(c);
        let end = row.text.len();
        row.points.push((start, p));
        let (fg, bg) = resolve_cell_colors(cell);
        let bg = if bg == color_to_rgb(Color::Named(NamedColor::Background), false) {
            default_bg
        } else {
            bg
        };
        let underline = cell.flags.intersects(Flags::UNDERLINE | Flags::DOUBLE_UNDERLINE | Flags::UNDERCURL);
        let key = (fg, bg, underline);
        if last_key == Some(key) {
            if let Some(run) = row.runs.last_mut() {
                run.1 = end;
            }
        } else {
            row.runs.push((start, end, fg, bg, underline));
            last_key = Some(key);
        }
    }
    // 去掉行尾默认空格，减少无意义绘制与 run 数
    let trim_len = row.text.trim_end_matches(' ').len();
    if trim_len < row.text.len() {
        row.text.truncate(trim_len);
        for run in &mut row.runs {
            run.1 = run.1.min(trim_len);
        }
        row.runs.retain(|r| r.1 > r.0);
        row.points.retain(|(b, _)| *b < trim_len);
    }
    row
}

/// 便捷判断：单元格是否占据 2 列宽（宽字符）。
#[allow(dead_code)]
pub fn is_wide_cell(cell: &Cell) -> bool {
    cell.flags.contains(Flags::WIDE_CHAR)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::index::{Column, Line};

    fn cell_at(em: &TerminalEmulator, line: i32, col: usize) -> Cell {
        em.term().grid()[Line(line)][Column(col)].clone()
    }

    #[test]
    fn sgr_colors_and_clear_screen() {
        let mut em = TerminalEmulator::new(6, 20);
        em.feed(b"\x1b[31;42mRedOnGreen\x1b[0m\x1b[2J\x1b[HSimple");
        let c0 = cell_at(&em, 0, 0);
        assert_eq!(c0.c, 'S');
        assert_eq!(resolve_cell_colors(&c0).0, Rgb { r: 220, g: 220, b: 220 });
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
        em.scroll(3);
        assert_eq!(em.display_offset(), 3);
        em.scroll_to_bottom();
        assert_eq!(em.display_offset(), 0);
    }

    #[test]
    fn styled_row_groups_consecutive_runs() {
        let mut em = TerminalEmulator::new(3, 20);
        em.feed(b"\x1b[31mAAA\x1b[32mBB\x1b[0mC");
        let grid = em.term().grid();
        let cells: Vec<_> = grid.display_iter().map(|i| (i.point, i.cell)).collect();
        let row = build_styled_row(Point::new(Line(0), Column(0)), cells.into_iter(), 20, ANSI_PALETTE[0]);
        assert_eq!(row.text, "AAABBC");
        assert_eq!(row.runs.len(), 3);
        assert_eq!(&row.text[row.runs[0].0..row.runs[0].1], "AAA");
        assert_eq!(row.runs[0].2, ANSI_PALETTE[1]);
        assert_eq!(row.runs[1].2, ANSI_PALETTE[2]);
    }
}
