//! W7 磁盘清理：对齐 DiskCleaner.vue（异步扫描进度、大文件/目录排行、风险标签、勾选与强确认删除）。
//! 安全：路径校验仅允许 /tmp/ 隔离测试目录，拒绝系统目录与家目录。

use gpui_kit::component::checkbox::Checkbox;
use super::bridge::CoreBridge;
use super::ui_style::{card, chip_btn, color, danger_btn, primary_btn, secondary_btn};
use super::w7_state::{
    CleanItem, classify_risk, deletion_list_text, format_bytes, load_clean_dirs, needs_non_tmp_second_confirm,
    save_clean_dirs, total_selected_size, validate_custom_clean_dir, validate_scan_path, canonical_delete_target,
};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, AppContext, Context, ElementId, IntoElement, Render, Window, div, px};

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
        }
    }

    pub fn add_custom_dir(&mut self, cx: &mut Context<Self>) {
        let raw = self.custom_dir_input.read(cx).value().to_string();
        match validate_custom_clean_dir(&raw) {
            Ok(dir) => {
                if !self.whitelist.contains(&dir) {
                    self.whitelist.push(dir.clone());
                }
                match save_clean_dirs(self.bridge.core().app_dir(), &self.whitelist) {
                    Ok(_) => {
                        let input = self.custom_dir_input.clone();
                        let _ = self.window.update(cx, |_, window, cx| input.update(cx, |s, cx| s.set_value(String::new(), window, cx)));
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
        self.add_custom_dir(cx);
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
                    items: &mut Vec<CleanItem>, tx: &tokio::sync::mpsc::UnboundedSender<ScanEvent>) {
                let Ok(rd) = std::fs::read_dir(path) else { return };
                let mut total = 0u64;
                let mut count = 0usize;
                for entry in rd.flatten() {
                    let p = entry.path();
                    let Ok(meta) = entry.metadata() else { continue };
                    let _ = tx.send(ScanEvent::Progress { files: *files, dir: p.to_string_lossy().to_string() });
                    if meta.is_dir() {
                        walk(&p, root, files, items, tx);
                        total += items.iter().filter(|i| i.path == p.to_string_lossy()).map(|i| i.size).sum::<u64>();
                    } else {
                        *files += 1; count += 1;
                        total += meta.len();
                        if p != root.join("README.txt") {
                            let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                            let risk = classify_risk(p.to_string_lossy().strip_prefix("/tmp/").unwrap_or(""));
                            items.push(CleanItem { path: p.to_string_lossy().to_string(), name, size: meta.len(), files: 1, risk, checked: risk.default_checked() });
                        }
                    }
                }
                if path != root {
                    let rel = path.strip_prefix(root).unwrap_or(path).to_string_lossy().to_string();
                    let risk = classify_risk(&rel);
                    items.push(CleanItem { path: path.to_string_lossy().to_string(), name: rel, size: total, files: count, risk, checked: risk.default_checked() });
                }
                items.sort_by(|a, b| b.size.cmp(&a.size));
                if items.len() > 60 { items.truncate(60); }
            }
            walk(&root, &root, &mut files, &mut items, &tx);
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
                                this.status = format!("扫描完成：{} 个文件，{} 个排行项（仅 /tmp 隔离目录）", files, this.items.len());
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
        let targets: Vec<String> = self.items.iter().filter(|i| i.checked).map(|i| i.path.clone()).collect();
        for p in &targets {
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
            self.status = format!("已列出 {} 项待删清单，请核对后再次点击「确认永久删除」完成二次确认", targets.len());
            cx.notify();
            return;
        }
        self.non_tmp_step = false;
        let mut freed = 0u64;
        for p in &targets {
            let Ok(meta) = std::fs::symlink_metadata(p) else { continue };
            let size = if meta.is_dir() { std::fs::read_dir(p).map(|rd| rd.count() as u64).unwrap_or(0) } else { meta.len() };
            let res = if meta.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
            if res.is_ok() { freed += size; }
        }
        self.status = format!("已清理 {} 项（释放约 {}）", targets.len(), format_bytes(freed));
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
        let selected = total_selected_size(&self.items);
        let selected_count = self.items.iter().filter(|i| i.checked).count();
        let visible: Vec<(usize, CleanItem)> = self.items.iter().enumerate()
            .filter(|(_, i)| self.risk_filter.is_empty() || i.risk.label() == self.risk_filter)
            .map(|(i, item)| (i, item.clone())).collect();
        let max_size = self.items.first().map(|i| i.size.max(1)).unwrap_or(1);

        v_flex().size_full().bg(super::ui_style::page_bg()).p_4().gap_3().overflow_y_scrollbar()
            .child(super::ui_style::page_header(
                "disk-header",
                "系统", "disk-eyebrow",
                "磁盘清理", "disk-title",
                "占用排行、风险标签与勾选清理（/tmp 或显式白名单目录）", "disk-subtitle",
                None,
                Some(
                    h_flex().items_center()
                        .child(primary_btn("disk-scan").label("扫描目录")
                            .on_click(cx.listener(|v, _, _, cx| v.start_scan(cx))))
                        .into_any_element(),
                ),
            ))
            .child(card("disk-path-card").flex().items_center().gap_2().flex_wrap()
                .child(Label::new("扫描路径:").text_sm().text_color(super::ui_style::text_c()))
                .child(Input::new(&self.path_input).w(px(460.)))
                .child(Label::new("/tmp 子目录默认允许；非 /tmp 目录须加白名单并二次确认；禁区永不放行").text_xs().text_color(color(0xf59e0b))))
            .child(card("disk-whitelist-card").flex().flex_col().gap_2()
                .child(Label::new("自定义清理目录白名单（持久化到 Lite 配置）").text_sm().text_color(super::ui_style::text_c()))
                .child(h_flex().gap_2().items_center().flex_wrap()
                    .child(Input::new(&self.custom_dir_input).w(px(460.)))
                    .child(primary_btn("disk-add-custom-dir").xsmall().label("添加目录")
                        .on_click(cx.listener(|v, _, _, cx| v.add_custom_dir(cx))))
                    .child(Label::new("禁区：/ /etc /usr /bin /lib /boot /var/lib ~/.ssh ~/.gnupg ~/.supertool 等").text_xs().text_color(super::ui_style::muted_c())))
                .when(self.whitelist.is_empty(), |p| p.child(Label::new("尚未添加自定义目录").text_xs().text_color(super::ui_style::muted_c())))
                .children(self.whitelist.iter().map(|dir| {
                    let d = dir.clone();
                    h_flex().gap_2().items_center()
                        .child(Label::new(dir.clone()).text_xs().text_color(super::ui_style::text_c()))
                        .child(secondary_btn(ElementId::Name(format!("disk-remove-dir-{}", d).into())).xsmall().label("移除")
                            .on_click(cx.listener(move |v, _, _, cx| v.remove_custom_dir(d.clone(), cx))))
                })))
            .when(self.scanning, |p| p.child(
                card("disk-scan-progress").flex().flex_col().gap_2()
                    .child(Label::new(format!("扫描中 · 已扫描 {} 个文件 · 当前: {}", self.scanned_files, self.current_dir))
                        .text_xs().text_color(color(0x5fc8f5)))
                    .child(div().h(px(8.)).w_full().rounded(px(4.)).bg(super::ui_style::border_c())
                        .child(div().h_full().w(px(((self.scanned_files % 100) as f32 + 1.0) * 6.0)).rounded(px(4.)).bg(color(0x5fc8f5)))),
            ))
            .child(
                card("disk-filter-bar").flex().items_center().gap_2().flex_wrap()
                    .child(Label::new("风险筛选:").text_xs().text_color(super::ui_style::muted_c()))
                    .children([("", "全部"), ("安全可清", "安全可清"), ("谨慎确认", "谨慎确认"), ("不建议清理", "不建议清理")]
                        .into_iter().enumerate().map(|(i, (k, lbl))| {
                            let key = k.to_string();
                            chip_btn(ElementId::Name(format!("disk-risk-{}", i).into()), lbl, self.risk_filter == *k)
                                .on_click(cx.listener(move |v, _, _, cx| { v.risk_filter = key.clone(); cx.notify(); }))
                        }))
                    .child(div().flex_1())
                    .child(Label::new(format!("已选 {} 项 · 合计 {}", selected_count, format_bytes(selected)))
                        .text_sm().text_color(color(0x5fc8f5)))
                    .child(danger_btn("disk-clean-btn").label("清理已选…")
                        .on_click(cx.listener(|v, _, _, cx| { v.confirm_delete = true; cx.notify(); }))),
            )
            .child(
                card("disk-rank").flex().flex_col().gap_1()
                    .child(Label::new(format!("目录 / 大文件占用排行 ({})", visible.len())).text_sm().text_color(super::ui_style::text_c()))
                    .when(visible.is_empty(), |p| p.child(
                        Label::new("尚未扫描（输入 /tmp/disk-w7-test-* 后点「扫描目录」）").text_xs().text_color(super::ui_style::muted_c()).id("disk-empty"),
                    ))
                    .children(visible.iter().map(|(idx_ref, item)| {
                        let idx = *idx_ref;
                        let ratio = item.size as f64 / max_size as f64;
                        h_flex().id(ElementId::Name(format!("disk-row-{}", idx).into())).gap_2().items_center()
                            .px_2().py_1().rounded(px(4.)).bg(super::ui_style::card_bg())
                            .child(Checkbox::new(ElementId::Name(format!("disk-check-{}", idx).into()))
                                .checked(item.checked)
                                .on_click(cx.listener(move |v, _, _, cx| v.toggle_check(idx, cx))))
                            .child(Label::new(item.risk.label()).text_xs().w(px(80.)).text_color(color(item.risk.color())))
                            .child(Label::new(item.name.clone()).text_xs().w(px(180.)).text_color(super::ui_style::text_c()))
                            .child(div().flex_1().h(px(8.)).rounded(px(4.)).bg(super::ui_style::border_c())
                                .child(div().h_full().w(px((ratio * 300.0).max(1.0) as f32)).rounded(px(4.)).bg(color(item.risk.color()))))
                            .child(Label::new(format!("{} · {} 文件", format_bytes(item.size), item.files))
                                .text_xs().text_color(super::ui_style::muted_c()))
                    })),
            )
            .when(self.confirm_delete, |p| {
                let non_tmp = needs_non_tmp_second_confirm(&self.path);
                let list = deletion_list_text(&self.items);
                p.child(
                    super::ui_style::modal_overlay(
                        "disk-confirm-overlay",
                        super::ui_style::modal_card("disk-confirm").w(px(560.))
                            .child(super::ui_style::modal_header(
                                super::ui_style::modal_title(if non_tmp { "二次强确认（非 /tmp 目录）" } else { "强确认删除" }).id("disk-confirm-title"),
                                super::ui_style::modal_close_btn("disk-confirm-close")
                                    .on_click(cx.listener(|v, _, _, cx| { v.confirm_delete = false; v.non_tmp_step = false; cx.notify(); })),
                            ))
                            .child(v_flex().w_full().px(px(24.)).py(px(18.)).gap(px(10.))
                                .child(Label::new(format!(
                                    "总计 {} 项（合计 {}），路径 {}，此操作不可逆！",
                                    selected_count, format_bytes(selected), self.path
                                )).text_sm().text_color(color(0xf87171)).id("disk-confirm-msg"))
                                .when(non_tmp, |p| p.child(Label::new("请逐条核对下方将删文件清单；需再次点击「确认永久删除」才会执行。").text_xs().text_color(color(0xf59e0b))))
                                .child(div().id("disk-delete-list").max_h(px(160.)).overflow_y_scroll().px_2().py_1()
                                    .bg(super::ui_style::card_bg()).rounded(px(6.))
                                    .child(Label::new(if list.is_empty() { "（未勾选任何文件）".into() } else { list }).text_xs().text_color(super::ui_style::text_c()))))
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
            .child(Label::new(status).text_xs().text_color(super::ui_style::muted_c()))
    }
}
