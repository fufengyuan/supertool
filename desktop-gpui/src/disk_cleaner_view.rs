//! W7 磁盘清理：对齐 DiskCleaner.vue（异步扫描进度、大文件/目录排行、风险标签、勾选与强确认删除）。
//! 安全：路径校验仅允许 /tmp/ 隔离测试目录，拒绝系统目录与家目录。

use gpui_kit::component::checkbox::Checkbox;
use super::bridge::CoreBridge;
use super::ui_style::{
    active_theme, card, color, is_light_mode, muted_c, secondary_btn, text_c, tinted,
};
use super::w7_state::{
    CleanItem, RiskLevel, classify_risk, deletion_list_text, format_bytes, load_clean_dirs,
    needs_non_tmp_second_confirm, save_clean_dirs, validate_custom_clean_dir, validate_scan_path,
    canonical_delete_target,
};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyWindowHandle, AppContext, Context, ElementId, FontWeight, Hsla, IntoElement, Render, Window, div, px,
};

/* ─────────────────────────── 主题对比度辅助（仅本页） ─────────────────────────── */

fn rel_luminance(hex: u32) -> f32 {
    let channel = |shift: u32| {
        let c = ((hex >> shift) & 0xff) as f32 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

fn contrast_ratio(a: u32, b: u32) -> f32 {
    let (hi, lo) = {
        let la = rel_luminance(a);
        let lb = rel_luminance(b);
        if la >= lb { (la, lb) } else { (lb, la) }
    };
    (hi + 0.05) / (lo + 0.05)
}

/// 主色上的高对比前景：浅色主题（如 aurora #0ea5e9）白字对比不足时改用深色字。
fn on_primary_fg() -> Hsla {
    let bg = active_theme().primary;
    if contrast_ratio(bg, 0x0b1220) > contrast_ratio(bg, active_theme().primary_content) {
        color(0x0b1220)
    } else {
        color(active_theme().primary_content)
    }
}

fn primary_btn(id: impl Into<ElementId>) -> Button {
    Button::new(id).primary().text_color(on_primary_fg())
}

fn danger_btn(id: impl Into<ElementId>) -> Button {
    let b = Button::new(id).danger();
    if is_light_mode() { b.text_color(color(0xb91c1c)) } else { b }
}

/// 语义色（风险标签、进度/占比条、提示文案）随主题适配：浅色用高对比深色，避免白底发灰。
fn semantic_c(hex: u32) -> Hsla {
    if !is_light_mode() {
        return color(hex);
    }
    match hex {
        0x10b981 => color(0x047857),
        0xf59e0b => color(0xb45309),
        0xf87171 => color(0xb91c1c),
        0x5fc8f5 => color(0x0369a1),
        _ => color(hex),
    }
}

fn accent_fg_c() -> Hsla {
    if is_light_mode() { color(0x0369a1) } else { color(0x5fc8f5) }
}

/// 浅色主题弱化文本改用更深的中性色（#475569），避免 muted_c 在浅底边缘对比不足。
fn muted_fg_c() -> Hsla {
    if is_light_mode() { color(0x475569) } else { muted_c() }
}

fn selected_chip_btn(id: impl Into<ElementId>, label: impl Into<gpui_kit::SharedString>, selected: bool) -> Button {
    let id: ElementId = id.into();
    let base = Button::new(id).secondary().label(label);
    if selected {
        base.bg(tinted(active_theme().primary, 0.18)).text_color(accent_fg_c())
    } else {
        base.text_color(text_c())
    }
}

/// 递归统计待删路径真实大小（目录不再误用条目数代替字节数）。
fn path_size(path: &std::path::Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else { return 0 };
    if meta.is_dir() {
        let mut total = 0u64;
        if let Ok(rd) = std::fs::read_dir(path) {
            for entry in rd.flatten() {
                total += path_size(&entry.path());
            }
        }
        total
    } else {
        meta.len()
    }
}

fn merge_risk(a: RiskLevel, b: RiskLevel) -> RiskLevel {
    match (a, b) {
        (RiskLevel::Dangerous, _) | (_, RiskLevel::Dangerous) => RiskLevel::Dangerous,
        (RiskLevel::Caution, _) | (_, RiskLevel::Caution) => RiskLevel::Caution,
        _ => RiskLevel::Safe,
    }
}

/// 勾选项去重：父目录已选中时不再重复计入其内部子项（与删除目标一致）。
fn effective_selected(items: &[CleanItem]) -> Vec<CleanItem> {
    let mut checked: Vec<&CleanItem> = items.iter().filter(|i| i.checked).collect();
    checked.sort_by_key(|i| i.path.len());
    let mut keep: Vec<String> = Vec::new();
    for it in checked {
        if !keep.iter().any(|root| it.path == *root || it.path.starts_with(&format!("{}/", root))) {
            keep.push(it.path.clone());
        }
    }
    items.iter().filter(|i| i.checked && keep.contains(&i.path)).cloned().collect()
}

pub struct DiskCleanerView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    pub path_input: gpui_kit::Entity<InputState>,
    pub path: String,
    custom_dir_input: gpui_kit::Entity<InputState>,
    whitelist: Vec<String>,
    non_tmp_step: bool,
    items: Vec<CleanItem>,
    risk_filter: String,
    scanning: bool,
    scanned_files: usize,
    current_dir: String,
    status: String,
    confirm_delete: bool,
    has_scanned: bool,
    post_clean_note: Option<String>,
}

impl DiskCleanerView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let path_input = cx.new(|cx| InputState::new(window, cx).placeholder("/tmp/disk-w7-test-*"));
        let custom_dir_input = cx.new(|cx| InputState::new(window, cx).placeholder("自定义清理目录（绝对路径，如 /mnt/tmp-clean）"));
        let whitelist = load_clean_dirs(bridge.core().app_dir());
        cx.subscribe(&path_input, |this, _i, ev, cx| match ev {
            InputEvent::Change | InputEvent::PressEnter { .. } => {
                this.path = this.path_input.read(cx).value().to_string();
                cx.notify();
            }
            _ => {}
        }).detach();
        Self {
            bridge, window: window.window_handle(), path_input, path: String::new(),
            custom_dir_input, whitelist, non_tmp_step: false,
            items: Vec::new(),
            risk_filter: String::new(), scanning: false, scanned_files: 0, current_dir: String::new(),
            status: "安全模式：/tmp 子目录默认允许；非 /tmp 目录需显式加入白名单并二次确认".into(), confirm_delete: false,
            has_scanned: false, post_clean_note: None,
        }
    }

    pub fn add_custom_dir(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.custom_dir_input.read(cx).value().to_string();
        match validate_custom_clean_dir(&raw) {
            Ok(dir) => {
                if !self.whitelist.contains(&dir) {
                    self.whitelist.push(dir.clone());
                }
                match save_clean_dirs(self.bridge.core().app_dir(), &self.whitelist) {
                    Ok(_) => {
                        let input = self.custom_dir_input.clone();
                        input.update(cx, |s, cx| s.set_value(String::new(), window, cx));
                        self.status = format!("已加入自定义清理白名单并持久化：{}（清理该目录须二次确认并列明清单）", dir);
                    }
                    Err(e) => self.status = format!("白名单持久化失败: {}", e),
                }
            }
            Err(e) => self.status = format!("拒绝添加目录: {}", e),
        }
        cx.notify();
    }

    pub fn remove_custom_dir(&mut self, dir: String, cx: &mut Context<Self>) {
        self.whitelist.retain(|d| d != &dir);
        if let Err(e) = save_clean_dirs(self.bridge.core().app_dir(), &self.whitelist) {
            self.status = format!("白名单持久化失败: {}", e);
        } else {
            self.status = format!("已移除白名单目录：{}", dir);
        }
        cx.notify();
    }

    pub fn demo_prepare(&mut self, path: &str, custom: &str, window: &mut Window, cx: &mut Context<Self>) {
        let p = path.to_string();
        let c = custom.to_string();
        let pin = self.path_input.clone();
        let cin = self.custom_dir_input.clone();
        pin.update(cx, |s, cx| s.set_value(p.clone(), window, cx));
        cin.update(cx, |s, cx| s.set_value(c, window, cx));
        self.path = p;
        self.add_custom_dir(window, cx);
        self.start_scan(cx);
        cx.notify();
    }

    pub fn start_scan(&mut self, cx: &mut Context<Self>) {
        let dir = match validate_scan_path(&self.path, &self.whitelist) {
            Ok(p) => p, Err(e) => { self.status = e; cx.notify(); return; }
        };
        self.scanning = true;
        self.scanned_files = 0;
        self.current_dir = dir.clone();
        self.items.clear();
        self.confirm_delete = false;
        self.non_tmp_step = false;
        self.has_scanned = false;
        self.status = format!("正在异步扫描 {} …", dir);
        cx.notify();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<ScanEvent>();
        let handle = cx.entity().clone();
        self.bridge.tokio_handle().spawn(async move {
            // 在独立 Tokio 线程递归统计（不阻塞 GPUI 主线程），逐目录回传进度事件
            let root = std::path::PathBuf::from(&dir);
            let mut files = 0usize;
            let mut items: Vec<CleanItem> = Vec::new();
            fn walk(path: &std::path::Path, root: &std::path::Path, files: &mut usize,
                    items: &mut Vec<CleanItem>, tx: &tokio::sync::mpsc::UnboundedSender<ScanEvent>) -> (u64, usize, RiskLevel) {
                let Ok(rd) = std::fs::read_dir(path) else { return (0, 0, RiskLevel::Safe) };
                let mut total = 0u64;
                let mut count = 0usize;
                let mut worst = RiskLevel::Safe;
                for entry in rd.flatten() {
                    let p = entry.path();
                    let Ok(meta) = entry.metadata() else { continue };
                    let _ = tx.send(ScanEvent::Progress { files: *files, dir: p.to_string_lossy().to_string() });
                    if meta.is_dir() {
                        let (sub_size, sub_files, sub_risk) = walk(&p, root, files, items, tx);
                        total += sub_size;
                        count += sub_files;
                        worst = merge_risk(worst, sub_risk);
                    } else {
                        *files += 1; count += 1;
                        total += meta.len();
                        if p != root.join("README.txt") {
                            let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                            let risk = classify_risk(p.to_string_lossy().strip_prefix("/tmp/").unwrap_or(""));
                            worst = merge_risk(worst, risk);
                            items.push(CleanItem { path: p.to_string_lossy().to_string(), name, size: meta.len(), files: 1, risk, checked: risk.default_checked() });
                        }
                    }
                }
                let out_risk = if path != root {
                    let rel = path.strip_prefix(root).unwrap_or(path).to_string_lossy().to_string();
                    let own_risk = classify_risk(&rel);
                    let risk = merge_risk(own_risk, worst);
                    items.push(CleanItem { path: path.to_string_lossy().to_string(), name: rel, size: total, files: count, risk, checked: risk.default_checked() });
                    risk
                } else {
                    worst
                };
                items.sort_by(|a, b| b.size.cmp(&a.size));
                if items.len() > 60 { items.truncate(60); }
                (total, count, out_risk)
            }
            let _ = walk(&root, &root, &mut files, &mut items, &tx);
            let _ = tx.send(ScanEvent::Done { files, items });
        });
        cx.spawn(async move |_this, app| {
            while let Some(ev) = rx.recv().await {
                app.update(|cx| {
                    handle.update(cx, |this, cx| {
                        match ev {
                            ScanEvent::Progress { files, dir } => {
                                this.scanned_files = files;
                                this.current_dir = dir;
                            }
                            ScanEvent::Done { files, items } => {
                                this.scanned_files = files;
                                this.items = items;
                                this.scanning = false;
                                this.has_scanned = true;
                                let base = format!("扫描完成：{} 个文件，{} 个排行项（仅 /tmp 隔离目录）", files, this.items.len());
                                this.status = match this.post_clean_note.take() {
                                    Some(prev) => format!("{} · {}", prev, base),
                                    None => base,
                                };
                            }
                        }
                        cx.notify();
                    });
                });
            }
        }).detach();
    }

    pub fn toggle_check(&mut self, idx: usize, cx: &mut Context<Self>) {
        if let Some(item) = self.items.get_mut(idx) { item.checked = !item.checked; }
        cx.notify();
    }

    pub fn delete_selected(&mut self, cx: &mut Context<Self>) {
        self.confirm_delete = false;
        let all_targets: Vec<String> = effective_selected(&self.items).into_iter().map(|i| i.path).collect();
        if all_targets.is_empty() {
            self.non_tmp_step = false;
            self.status = "请先勾选要清理的文件".into();
            cx.notify();
            return;
        }
        for p in &all_targets {
            if let Err(e) = validate_scan_path(p, &self.whitelist) {
                self.status = format!("安全拦截：拒绝删除 {}（{}）", p, e);
                cx.notify();
                return;
            }
            if let Err(e) = canonical_delete_target(&self.path, p, &self.whitelist) {
                self.status = format!("安全拦截：{}", e);
                cx.notify();
                return;
            }
        }
        // 非 /tmp 目录必须二次确认（第一次打开清单，第二次才真正删除）
        if needs_non_tmp_second_confirm(&self.path) && !self.non_tmp_step {
            self.non_tmp_step = true;
            self.confirm_delete = true;
            self.status = format!("已列出 {} 项待删清单，请核对后再次点击「确认永久删除」完成二次确认", all_targets.len());
            cx.notify();
            return;
        }
        self.non_tmp_step = false;
        // 勾选父目录时跳过其内部子项，避免重复删除/误报失败。
        let targets: Vec<String> = all_targets;
        let mut freed = 0u64;
        let mut deleted = 0usize;
        let mut failed = 0usize;
        for p in &targets {
            let path = std::path::Path::new(p);
            let Ok(meta) = std::fs::symlink_metadata(path) else { failed += 1; continue };
            let size = path_size(path);
            let res = if meta.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
            if res.is_ok() { deleted += 1; freed += size; } else { failed += 1; }
        }
        let note = if failed == 0 {
            format!("已清理 {} 项（释放约 {}）", deleted, format_bytes(freed))
        } else {
            format!("已清理 {} 项（释放约 {}），{} 项失败", deleted, format_bytes(freed), failed)
        };
        self.status = note.clone();
        self.post_clean_note = Some(note);
        self.start_scan(cx);
    }
}

enum ScanEvent {
    Progress { files: usize, dir: String },
    Done { files: usize, items: Vec<CleanItem> },
}

impl Render for DiskCleanerView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.status.clone();
        let effective = effective_selected(&self.items);
        let selected: u64 = effective.iter().map(|i| i.size).sum();
        let selected_count = effective.len();
        let visible: Vec<(usize, CleanItem)> = self.items.iter().enumerate()
            .filter(|(_, i)| self.risk_filter.is_empty() || i.risk.label() == self.risk_filter)
            .map(|(i, item)| (i, item.clone())).collect();
        let max_size = self.items.first().map(|i| i.size.max(1)).unwrap_or(1);

        let empty_text = if self.scanning {
            "正在扫描目录…".to_string()
        } else if self.has_scanned {
            "扫描完成：目录为空或无可清理条目".to_string()
        } else {
            "尚未扫描（输入隔离测试目录后点「扫描目录」）".to_string()
        };

        v_flex().size_full().bg(super::ui_style::page_bg()).p_4().gap_3().overflow_y_scrollbar()
            .child(
                h_flex().id("disk-header").w_full().items_start().justify_between().flex_wrap().gap(px(12.)).mb(px(4.))
                    .child(v_flex().min_w(px(0.)).gap(px(2.))
                        .child(Label::new("系统").text_size(px(10.)).line_height(px(14.)).font_weight(FontWeight::SEMIBOLD)
                            .text_color(muted_fg_c()).id("disk-eyebrow"))
                        .child(Label::new("磁盘清理").text_size(px(22.)).line_height(px(28.)).font_weight(FontWeight::BOLD)
                            .text_color(text_c()).id("disk-title"))
                        .child(Label::new("占用排行、风险标签与勾选清理（/tmp 或显式白名单目录）").text_size(px(13.)).line_height(px(20.))
                            .text_color(muted_fg_c()).id("disk-subtitle")))
                    .child(h_flex().items_center().gap(px(8.)).flex_shrink_0()
                        .child(primary_btn("disk-scan").label("扫描目录")
                            .on_click(cx.listener(|v, _, _, cx| v.start_scan(cx))))),
            )
            .child(card("disk-path-card").flex().items_center().gap_2().flex_wrap()
                .child(Label::new("扫描路径:").text_sm().text_color(text_c()))
                .child(Input::new(&self.path_input).w(px(460.)))
                .child(Label::new("/tmp 子目录默认允许；非 /tmp 目录须加白名单并二次确认；禁区永不放行").text_xs().text_color(semantic_c(0xf59e0b))))
            .child(card("disk-whitelist-card").flex().flex_col().gap_2()
                .child(Label::new("自定义清理目录白名单（持久化到 Lite 配置）").text_sm().text_color(text_c()))
                .child(h_flex().gap_2().items_center().flex_wrap()
                    .child(Input::new(&self.custom_dir_input).w(px(460.)))
                    .child(primary_btn("disk-add-custom-dir").xsmall().label("添加目录")
                        .on_click(cx.listener(|v, _, window, cx| v.add_custom_dir(window, cx))))
                    .child(Label::new("禁区：/ /etc /usr /bin /lib /boot /var/lib ~/.ssh ~/.gnupg ~/.supertool 等").text_xs().text_color(muted_fg_c())))
                .when(self.whitelist.is_empty(), |p| p.child(Label::new("尚未添加自定义目录").text_xs().text_color(muted_fg_c())))
                .children(self.whitelist.iter().enumerate().map(|(wi, dir)| {
                    let d = dir.clone();
                    h_flex().gap_2().items_center()
                        .child(Label::new(dir.clone()).text_xs().text_color(text_c())
                            .id(ElementId::Name(format!("disk-whitelist-label-{}", wi).into())))
                        .child(secondary_btn(ElementId::Name(format!("disk-remove-dir-{}", d).into())).xsmall().label("移除")
                            .on_click(cx.listener(move |v, _, _, cx| v.remove_custom_dir(d.clone(), cx))))
                })))
            .when(self.scanning, |p| p.child(
                card("disk-scan-progress").flex().flex_col().gap_2()
                    .child(Label::new(format!("扫描中 · 已扫描 {} 个文件 · 当前: {}", self.scanned_files, self.current_dir))
                        .text_xs().text_color(semantic_c(0x5fc8f5)))
                    .child(div().h(px(8.)).w_full().rounded(px(4.)).bg(super::ui_style::border_c())
                        .child(div().h_full().w(px(((self.scanned_files % 100) as f32 + 1.0) * 6.0)).rounded(px(4.)).bg(semantic_c(0x5fc8f5)))),
            ))
            .child(
                card("disk-filter-bar").flex().items_center().gap_2().flex_wrap()
                    .child(Label::new("风险筛选:").text_xs().text_color(muted_fg_c()))
                    .children([("", "全部"), ("安全可清", "安全可清"), ("谨慎确认", "谨慎确认"), ("不建议清理", "不建议清理")]
                        .into_iter().enumerate().map(|(i, (k, lbl))| {
                            let key = k.to_string();
                            selected_chip_btn(ElementId::Name(format!("disk-risk-{}", i).into()), lbl, self.risk_filter == *k)
                                .on_click(cx.listener(move |v, _, _, cx| { v.risk_filter = key.clone(); cx.notify(); }))
                        }))
                    .child(div().flex_1())
                    .child(Label::new(format!("已选 {} 项 · 合计 {}", selected_count, format_bytes(selected)))
                        .text_sm().text_color(accent_fg_c()))
                    .child(danger_btn("disk-clean-btn").label("清理已选…")
                        .on_click(cx.listener(|v, _, _, cx| {
                            if v.items.iter().all(|i| !i.checked) {
                                v.status = "请先勾选要清理的文件".into();
                                cx.notify();
                            } else {
                                v.non_tmp_step = false;
                                v.confirm_delete = true;
                                cx.notify();
                            }
                        }))),
            )
            .child(
                card("disk-rank").flex().flex_col().gap_1()
                    .child(Label::new(format!("目录 / 大文件占用排行 ({})", visible.len())).text_sm().text_color(text_c()))
                    .when(visible.is_empty(), |p| p.child(
                        Label::new(empty_text).text_xs().text_color(muted_fg_c()).id("disk-empty"),
                    ))
                    .children(visible.iter().map(|(idx_ref, item)| {
                        let idx = *idx_ref;
                        let ratio = item.size as f64 / max_size as f64;
                        let risk_color = semantic_c(item.risk.color());
                        h_flex().id(ElementId::Name(format!("disk-row-{}", idx).into())).gap_2().items_center()
                            .px_2().py_1().rounded(px(4.)).bg(super::ui_style::card_bg())
                            .child(Checkbox::new(ElementId::Name(format!("disk-check-{}", idx).into()))
                                .checked(item.checked)
                                .on_click(cx.listener(move |v, _, _, cx| v.toggle_check(idx, cx))))
                            .child(Label::new(item.risk.label()).text_xs().w(px(80.)).text_color(risk_color)
                                .id(ElementId::Name(format!("disk-risk-label-{}", idx).into())))
                            .child(Label::new(item.name.clone()).text_xs().w(px(180.)).text_color(text_c())
                                .id(ElementId::Name(format!("disk-name-{}", idx).into())))
                            .child(div().flex_1().h(px(8.)).rounded(px(4.)).bg(super::ui_style::border_c())
                                .child(div().h_full().w(px((ratio * 300.0).max(1.0) as f32)).rounded(px(4.)).bg(risk_color)))
                            .child(Label::new(format!("{} · {} 文件", format_bytes(item.size), item.files))
                                .text_xs().text_color(muted_fg_c())
                                .id(ElementId::Name(format!("disk-size-{}", idx).into())))
                    })),
            )
            .when(self.confirm_delete, |p| {
                let non_tmp = needs_non_tmp_second_confirm(&self.path);
                let list = deletion_list_text(&effective);
                p.child(
                    super::ui_style::modal_overlay(
                        "disk-confirm-overlay",
                        super::ui_style::modal_card("disk-confirm").w(px(560.))
                            .child(super::ui_style::modal_header(
                                super::ui_style::modal_title(if non_tmp && self.non_tmp_step { "二次强确认（非 /tmp 目录）" } else { "强确认删除" }).id("disk-confirm-title"),
                                super::ui_style::modal_close_btn("disk-confirm-close")
                                    .on_click(cx.listener(|v, _, _, cx| { v.confirm_delete = false; v.non_tmp_step = false; cx.notify(); })),
                            ))
                            .child(v_flex().w_full().px(px(24.)).py(px(18.)).gap(px(10.))
                                .child(Label::new(format!(
                                    "总计 {} 项（合计 {}），路径 {}，此操作不可逆！",
                                    selected_count, format_bytes(selected), self.path
                                )).text_sm().text_color(semantic_c(0xf87171)).id("disk-confirm-msg"))
                                .when(non_tmp, |p| p.child(Label::new("请逐条核对下方将删文件清单；需再次点击「确认永久删除」才会执行。").text_xs().text_color(semantic_c(0xf59e0b)).id("disk-confirm-warning")))
                                .child(div().id("disk-delete-list").max_h(px(160.)).overflow_y_scroll().px_2().py_1()
                                    .bg(super::ui_style::card_bg()).rounded(px(6.))
                                    .child(Label::new(if list.is_empty() { "（未勾选任何文件）".into() } else { list }).text_xs().text_color(text_c()).id("disk-delete-list-label"))))
                            .child(super::ui_style::modal_footer(
                                h_flex().gap(px(8.)).items_center()
                                    .child(secondary_btn("disk-confirm-no").label("取消")
                                        .on_click(cx.listener(|v, _, _, cx| { v.confirm_delete = false; v.non_tmp_step = false; cx.notify(); })))
                                    .child(danger_btn("disk-confirm-yes").label(if non_tmp && !self.non_tmp_step { "列出清单并进入二次确认" } else { "确认永久删除" })
                                        .on_click(cx.listener(|v, _, _, cx| v.delete_selected(cx)))),
                            )),
                    ),
                )
            })
            .child(Label::new(status).text_xs().text_color(muted_fg_c()).id("disk-status"))
    }
}

#[cfg(test)]
mod disk_cleaner_tests {
    use super::*;

    fn clean_item(path: &str, size: u64, risk: RiskLevel, checked: bool) -> CleanItem {
        CleanItem {
            path: path.into(),
            name: path.rsplit('/').next().unwrap_or(path).into(),
            size,
            files: 1,
            risk,
            checked,
        }
    }

    #[test]
    fn effective_selected_dedups_nested_paths_and_total() {
        let items = vec![
            clean_item("/tmp/x/cache", 7000, RiskLevel::Safe, true),
            clean_item("/tmp/x/cache/old.log", 7000, RiskLevel::Safe, true),
            clean_item("/tmp/x/a.log", 12000, RiskLevel::Safe, true),
            clean_item("/tmp/x/notes.md", 3000, RiskLevel::Caution, false),
        ];
        let eff = effective_selected(&items);
        let paths: Vec<&str> = eff.iter().map(|i| i.path.as_str()).collect();
        assert_eq!(paths, vec!["/tmp/x/cache", "/tmp/x/a.log"]);
        assert_eq!(eff.iter().map(|i| i.size).sum::<u64>(), 19000);
    }

    #[test]
    fn merge_risk_promotes_worst_child_risk() {
        assert_eq!(merge_risk(RiskLevel::Safe, RiskLevel::Caution), RiskLevel::Caution);
        assert_eq!(merge_risk(RiskLevel::Caution, RiskLevel::Dangerous), RiskLevel::Dangerous);
        assert_eq!(merge_risk(RiskLevel::Safe, RiskLevel::Safe), RiskLevel::Safe);
    }

    #[test]
    fn path_size_recurses_directory_contents() {
        let dir = std::env::temp_dir().join(format!("lite-disk-size-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("cache")).unwrap();
        std::fs::write(dir.join("a.log"), vec![0u8; 100]).unwrap();
        std::fs::write(dir.join("cache/old.log"), vec![0u8; 250]).unwrap();
        assert_eq!(path_size(&dir), 350);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
