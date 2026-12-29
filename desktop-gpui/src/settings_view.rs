//! 设置页：隔离与运行模式、生产库快照导入、主题切换、终端字号、AI 提示词与参数。

use gpui_kit::component::button::Button;
use super::bridge::CoreBridge;
use super::theme::{UiPrefs, apply_theme_with_prefs, load_prefs, save_prefs};
use super::ui_style::{card, muted_c, text_c};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Sizable, h_flex, label::Label, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AppContext, Context, IntoElement, Render, Window};

pub fn resolve_production_db() -> Option<std::path::PathBuf> {
    let home = dirs::home_dir()?;
    let dir_file = home.join(".supertool_dir");
    let base = std::fs::read_to_string(&dir_file)
        .ok()
        .map(|s| std::path::PathBuf::from(s.trim()))
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| home.join(".supertool"));
    Some(base.join("supertool.db"))
}

pub fn copy_production_snapshot(prod_db: &std::path::Path, lite_dir: &std::path::Path) -> Result<String, String> {
    if !prod_db.is_file() {
        return Err(format!("生产库不存在: {}", prod_db.display()));
    }
    std::fs::create_dir_all(lite_dir).map_err(|e| e.to_string())?;
    let tmp = lite_dir.join("supertool.db.lite-import-tmp");
    let target = lite_dir.join("supertool.db");
    let _ = std::fs::remove_file(&tmp);
    std::fs::copy(prod_db, &tmp).map_err(|e| format!("复制生产库只读快照失败: {}", e))?;
    std::fs::rename(&tmp, &target).map_err(|e| format!("原子替换 Lite 库失败: {}", e))?;
    for suffix in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(lite_dir.join(format!("supertool.db{}", suffix)));
    }
    Ok(format!(
        "已导入 {} 字节快照，重启 Lite 生效",
        std::fs::metadata(&target).map(|m| m.len()).unwrap_or(0)
    ))
}

#[derive(Clone)]
pub struct TerminalFontSizeEvent(pub f32);
impl gpui_kit::EventEmitter<TerminalFontSizeEvent> for SettingsView {}

pub struct SettingsView {
    bridge: CoreBridge,
    lite_dir: std::path::PathBuf,
    status: String,
    confirm_import: bool,
    prefs: UiPrefs,
    prompt_input: Option<gpui_kit::Entity<InputState>>,
    temp_input: Option<gpui_kit::Entity<InputState>>,
    tokens_input: Option<gpui_kit::Entity<InputState>>,
    inputs_filled: bool,
}

impl SettingsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let dir = bridge.core().app_dir().to_path_buf();
        let prefs = load_prefs(&dir);
        let prompt_input = cx.new(|cx| InputState::new(window, cx).placeholder("AI 系统提示词（留空则不注入）"));
        let temp_input = cx.new(|cx| InputState::new(window, cx).placeholder("temperature 0.0-2.0"));
        let tokens_input = cx.new(|cx| InputState::new(window, cx).placeholder("max tokens 如 2048"));
        let mut view = Self {
            bridge,
            lite_dir: dir,
            status: "只读展示，点击按钮前不会修改任何数据".to_string(),
            confirm_import: false,
            prefs,
            prompt_input: Some(prompt_input),
            temp_input: Some(temp_input),
            tokens_input: Some(tokens_input),
            inputs_filled: false,
        };
        view
    }

    pub fn set_light(&mut self, light: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.prefs.light_theme = light;
        apply_theme_with_prefs(cx, &self.prefs);
        let _ = save_prefs(&self.lite_dir, &self.prefs);
        self.status = if light { "已切换为浅色 cupcake 主题（已保存）" } else { "已切换为深色 supertool 主题（已保存）" }.to_string();
        let _ = window;
        cx.notify();
    }

    pub fn set_term_font(&mut self, size: f32, cx: &mut Context<Self>) {
        self.prefs.terminal_font_size = size;
        let _ = save_prefs(&self.lite_dir, &self.prefs);
        cx.emit(TerminalFontSizeEvent(size));
        self.status = format!("终端字号已设为 {}（新开终端 Tab 生效）", size);
        cx.notify();
    }

    pub fn save_ai_prefs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(i) = &self.prompt_input { self.prefs.ai_system_prompt = i.read(cx).value().to_string(); }
        if let Some(i) = &self.temp_input { self.prefs.ai_temperature = i.read(cx).value().to_string(); }
        if let Some(i) = &self.tokens_input { self.prefs.ai_max_tokens = i.read(cx).value().to_string(); }
        match save_prefs(&self.lite_dir, &self.prefs) {
            Ok(_) => self.status = "AI 系统提示词与参数已保存（新发送消息生效）".to_string(),
            Err(e) => self.status = format!("保存偏好失败: {}", e),
        }
        let _ = window;
        cx.notify();
    }

    pub fn do_import(&mut self, cx: &mut Context<Self>) {
        self.confirm_import = false;
        let Some(prod_db) = resolve_production_db() else {
            self.status = "无法解析生产数据目录".to_string();
            cx.notify();
            return;
        };
        match copy_production_snapshot(&prod_db, &self.lite_dir) {
            Ok(msg) => self.status = msg,
            Err(e) => self.status = format!("导入失败: {}", e),
        }
        cx.notify();
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let prod = resolve_production_db();
        let this = cx.entity().clone();
        let status = self.status.clone();
        let light = self.prefs.light_theme;
        let font_size = self.prefs.terminal_font_size;
        let handle_for_theme = this.clone();
        let handle_for_theme_light = this.clone();
        
        let handle_for_ai = this.clone();
        // 首次渲染把 prefs 填进输入框（Window 上下文可安全 set_value）
        if !self.inputs_filled {
            self.inputs_filled = true;
                if let Some(i) = self.prompt_input.clone() { let v = self.prefs.ai_system_prompt.clone(); i.update(cx, |s, cx| s.set_value(v, window, cx)); }
                if let Some(i) = self.temp_input.clone() { let v = self.prefs.ai_temperature.clone(); i.update(cx, |s, cx| s.set_value(v, window, cx)); }
                if let Some(i) = self.tokens_input.clone() { let v = self.prefs.ai_max_tokens.clone(); i.update(cx, |s, cx| s.set_value(v, window, cx)); }
        }

        v_flex()
            .size_full()
            .bg(super::ui_style::page_bg())
            .p_4()
            .gap_4()
            .child(Label::new("设置 · 主题与运行参数").text_lg().text_color(text_c()).id("settings-title"))
            .child(
                card("settings-theme")
                    .flex().flex_col().gap_2()
                    .child(Label::new("外观与终端").text_sm().text_color(text_c()).id("settings-theme-title"))
                    .child(
                        h_flex().id("settings-theme-btns").gap_2().items_center()
                            .child(Button::new("theme-dark").when(!light, |b| b.primary()).label("深色科技 supertool")
                                .on_click(move |_, window, cx| {
                                    let _ = handle_for_theme.update(cx, |v, cx| v.set_light(false, window, cx));
                                }))
                            .child(Button::new("theme-light").when(light, |b| b.primary()).label("浅色 cupcake")
                                .on_click(move |_, window, cx| {
                                    let _ = handle_for_theme_light.update(cx, |v, cx| v.set_light(true, window, cx));
                                }))
                            .child(Label::new("终端字号:").text_xs().text_color(muted_c()))
                            .children([12.0f32, 13.0, 14.0, 16.0, 18.0].into_iter().enumerate().map(|(i, s)| {
                                let h = this.clone();
                                Button::new(gpui_kit::ElementId::Name(format!("term-font-{}", i).into()))
                                    .xsmall()
                                    .when((font_size - s).abs() < 0.1, |b| b.primary())
                                    .label(format!("{}", s as i32))
                                    .on_click(move |_, _, cx| {
                                        let _ = h.update(cx, |v, cx| v.set_term_font(s, cx));
                                    })
                            })),
                    ),
            )
            .child(
                card("settings-ai-prefs")
                    .flex().flex_col().gap_2()
                    .child(Label::new("AI 提示词与参数（不存 API Key）").text_sm().text_color(text_c()).id("settings-ai-title"))
                    .child(Input::new(self.prompt_input.as_ref().unwrap()))
                    .child(
                        h_flex().id("settings-ai-params").gap_2()
                            .child(Input::new(self.temp_input.as_ref().unwrap()).w(gpui_kit::px(200.)))
                            .child(Input::new(self.tokens_input.as_ref().unwrap()).w(gpui_kit::px(200.)))
                            .child(Button::new("save-ai-prefs").primary().label("保存 AI 偏好")
                                .on_click(move |_, window, cx| {
                                    let _ = handle_for_ai.update(cx, |v, cx| v.save_ai_prefs(window, cx));
                                })),
                    ),
            )
            .child(
                card("settings-isolation")
                    .flex().flex_col().gap_2()
                    .child(Label::new(format!("Lite 数据目录: {}", self.lite_dir.display())).text_xs().text_color(text_c()).id("settings-dir"))
                    .child(Label::new("CoreService 直连（不经 HTTP）；不启动内嵌 Web 14200、auto_backup 与 single_instance；不与原版抢端口。").text_xs().text_color(muted_c()).id("settings-mode")),
            )
            .child(
                card("settings-import")
                    .flex().flex_col().gap_2()
                    .child(Label::new("从生产库复制一份数据快照到 Lite 目录").text_sm().text_color(text_c()).id("settings-import-title"))
                    .child(Label::new(prod.as_ref().map(|p| format!("生产库（只读）: {}", p.display())).unwrap_or_default()).text_xs().text_color(muted_c()).id("settings-prod-path"))
                    .child(
                        h_flex().id("settings-import-actions").gap_2()
                            .child(
                                Button::new("settings-import-btn").label("复制生产库快照…")
                                    .on_click(cx.listener(|view, _, _, cx| { view.confirm_import = true; cx.notify(); })),
                            )
                            .when(self.confirm_import, |panel| {
                                panel.child(Label::new("将覆盖 Lite 库（不写生产库），确认？").text_xs().text_color(text_c()))
                                    .child(Button::new("settings-import-yes").danger().xsmall().label("确认覆盖")
                                        .on_click(cx.listener(|view, _, _, cx| view.do_import(cx))))
                                    .child(Button::new("settings-import-no").xsmall().label("取消")
                                        .on_click(cx.listener(|view, _, _, cx| { view.confirm_import = false; cx.notify(); })))
                            }),
                    ),
            )
            .child(Label::new(status).text_xs().text_color(muted_c()).id("settings-status"))
    }
}
