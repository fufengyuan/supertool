//! 开发工具箱：对齐原版 DevTools.vue 左右布局/宫格门户，覆盖原版清单 38 个工具 + 2 个常用附加工具。
//! 全部为真实本地/联网逻辑；模式/算法/格式等选择使用标准下拉框（Fluent 2），不放假控件。

use super::bridge::CoreBridge;
use base64::Engine as _;
use super::devtools_extra::*;
use super::devtools_logic::*;
use super::dropdown::{Dropdown, on_select_confirm};
use super::file_picker::{attach_file_picker, FilePickerHost, FilePickerState};
use super::shell::NavId;
use super::ui_style::{card, chip_btn, color, page_header, primary_btn, secondary_btn};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, App, AppContext, Context, ElementId, IntoElement, Render, Window, div, px};
use std::path::PathBuf;

struct ToolUi {
    show_choice1: bool, label1: &'static str, options1: Vec<&'static str>,
    show_choice2: bool, label2: &'static str, options2: Vec<&'static str>,
    show_b: bool, b_label: &'static str, b_placeholder: &'static str,
    a_label: &'static str, a_placeholder: &'static str,
    show_opt: bool, opt_label: &'static str, opt_placeholder: &'static str,
    flag_a: Option<&'static str>, flag_b: Option<&'static str>,
}

fn base_ui() -> ToolUi {
    ToolUi {
        show_choice1: false, label1: "模式", options1: vec![],
        show_choice2: false, label2: "选项", options2: vec![],
        show_b: false, b_label: "", b_placeholder: "",
        a_label: "输入", a_placeholder: "请输入内容…",
        show_opt: false, opt_label: "", opt_placeholder: "",
        flag_a: None, flag_b: None,
    }
}

fn tool_ui(id: &str) -> ToolUi {
    let mut u = base_ui();
    match id {
        "crypto" => {
            u.show_choice1 = true; u.label1 = "哈希算法";
            u.options1 = vec!["全部算法", "MD5", "SHA1", "SHA224", "SHA256", "SHA384", "SHA512", "KECCAK512", "RIPEMD160", "SM3", "批量哈希（每行 SHA256 + SM3）"];
            u.a_label = "文本 / 批量文本（每行一条）"; u.a_placeholder = "输入需要计算哈希的文本…";
            u.flag_a = Some("Base64 输出");
            u.flag_b = Some("大写 HEX");
        }
        "hmac" => {
            u.show_choice1 = true; u.label1 = "哈希算法";
            u.options1 = vec!["MD5", "SHA1", "SHA256", "SHA512"];
            u.a_label = "消息"; u.a_placeholder = "输入消息文本…";
            u.show_b = true; u.b_label = "密钥"; u.b_placeholder = "输入 HMAC 密钥…";
            u.flag_b = Some("大写 HEX");
        }
        "encrypt" => {
            u.show_choice1 = true; u.label1 = "算法";
            u.options1 = vec!["AES-ECB", "AES-CBC", "SM4-ECB", "SM4-CBC", "RC4", "SM3", "DES-ECB", "DES-CBC", "3DES-ECB", "3DES-CBC", "Rabbit", "SM2", "RSA"];
            u.show_choice2 = true; u.label2 = "操作"; u.options2 = vec!["加密", "解密"];
            u.a_label = "输入"; u.a_placeholder = "明文（加密）或密文（解密）；密文支持 base64/hex 自动识别…";
            u.show_b = true; u.b_label = "密钥 / IV（每行一个，前缀 hex:/base64:/utf8:）";
            u.b_placeholder = "第一行密钥，第二行 IV（CBC 需要）；SM2/RSA 填公钥/私钥";
            u.show_opt = true; u.opt_label = "附加选项（可选）"; u.opt_placeholder = "SM2: c1c2c3 表示旧排列，no04 表示不带 04 前缀";
            u.flag_b = Some("HEX 格式（关闭=Base64）");
        }
        "openapi" => {
            u.show_choice1 = true; u.label1 = "操作";
            u.options1 = vec!["MD5 签名", "MD5 验签", "AES-ECB 字段加密", "AES-ECB 字段解密"];
            u.a_label = "请求/响应 JSON 或字段内容"; u.a_placeholder = "{\"partnerId\":\"...\",\"outTradeNo\":\"...\"}";
            u.show_b = true; u.b_label = "签名密钥 / AES 密钥（32 位 hex）"; u.b_placeholder = "签名 key 或 AES 32 位 hex 密钥";
        }
        "smpacket" => {
            u.show_choice1 = true; u.label1 = "操作";
            u.options1 = vec!["报文加密（SM4 补零 + SM3 签名）", "报文解密（含验签）", "报文签名/验签", "Web 加密（SM4 PKCS7）", "Web 解密（SM4 PKCS7）"];
            u.a_label = "报文 JSON / biz_content 明文 / 密文"; u.a_placeholder = "输入 biz_content 或报文 JSON…";
            u.show_b = true; u.b_label = "密钥（第一行 secret，第二行签名 key；Web 模式填 16 位密钥）";
            u.b_placeholder = "0123456789abcdef0123456789abcdef\nsignkey";
        }
        "navicat" => {
            u.show_choice1 = true; u.label1 = "操作"; u.options1 = vec!["加密", "解密"];
            u.a_label = "密码 / 密文（每行一条）"; u.a_placeholder = "123456";
        }
        "base64" => {
            u.show_choice1 = true; u.label1 = "模式"; u.options1 = vec!["编码", "解码"];
            u.a_label = "文本"; u.a_placeholder = "输入要编码的文本或要解码的 Base64…";
            u.show_opt = true; u.opt_label = "解码为文件时的文件名"; u.opt_placeholder = "默认 decoded_file.bin";
            u.flag_b = Some("URL-safe（- _，去填充）");
        }
        "url" => {
            u.show_choice1 = true; u.label1 = "模式"; u.options1 = vec!["编码", "解码"];
            u.show_choice2 = true; u.label2 = "编码策略";
            u.options2 = vec!["Component (%20)", "URI (保留结构字符)", "Form (空格→+)"];
            u.a_label = "文本"; u.a_placeholder = "输入 URL 或编码文本…";
        }
        "unicode" => {
            u.show_choice1 = true; u.label1 = "操作";
            u.options1 = vec!["编码", "解码", "HTML 实体编码", "HTML 实体解码", "CSS 实体编码", "CSS 实体解码"];
            u.a_label = "文本"; u.a_placeholder = "中文ABC😀 或 \\u4e2d\\u6587 / &#128512; / \\1F600";
        }
        "hex" => {
            u.show_choice1 = true; u.label1 = "模式"; u.options1 = vec!["字符串 → Hex", "Hex → 字符串"];
            u.a_label = "内容"; u.a_placeholder = "输入字符串或十六进制串…";
            u.flag_b = Some("大写 HEX");
        }
        "html" => {
            u.show_choice1 = true; u.label1 = "模式"; u.options1 = vec!["编码", "解码"];
            u.a_label = "内容"; u.a_placeholder = "<div class=\"demo\">A & B</div>";
        }
        "jwt" => {
            u.a_label = "JWT Token"; u.a_placeholder = "eyJhbGciOiJIUzI1NiJ9.eyJ...";
        }
        "time" => {
            u.show_choice1 = true; u.label1 = "模式"; u.options1 = vec!["时间戳 → 日期", "日期 → 时间戳"];
            u.a_label = "时间戳 / 日期"; u.a_placeholder = "1700000000 或 2023-11-14 22:13:20";
            u.flag_a = Some("毫秒（13 位）");
        }
        "timecalc" => {
            u.show_choice1 = true; u.label1 = "模式"; u.options1 = vec!["日期加减", "日期间隔", "工作日计算"];
            u.show_choice2 = true; u.label2 = "方向"; u.options2 = vec!["加 / 向后", "减 / 向前"];
            u.a_label = "输入（格式见说明）";
            u.a_placeholder = "日期加减：2026-01-01,10,days/months/years；间隔：2026-01-01,2026-12-31；工作日：2026-01-01,10";
        }
        "crontab" => {
            u.a_label = "Cron 表达式"; u.a_placeholder = "*/5 * * * *";
        }
        "codeformat" => {
            u.show_choice1 = true; u.label1 = "语言";
            u.options1 = vec!["JavaScript (js)", "TypeScript (ts)", "HTML (html)", "CSS (css)", "LESS (less)", "SCSS (scss)", "Vue (vue)", "JSON (json)", "YAML (yaml)", "SQL (sql)", "Markdown (markdown)"];
            u.a_label = "代码"; u.a_placeholder = "粘贴代码…";
            u.show_opt = true; u.opt_label = "缩进宽度"; u.opt_placeholder = "默认 4";
            u.flag_a = Some("压缩(minify)");
        }
        "json" => {
            u.a_label = "JSON"; u.a_placeholder = "{\"name\":\"demo\",\"ok\":true}";
            u.show_opt = true; u.opt_label = "缩进空格(2/4)"; u.opt_placeholder = "默认 2";
            u.flag_a = Some("压缩(minify)");
            u.flag_b = Some("4 空格缩进");
        }
        "serial" => {
            u.show_choice1 = true; u.label1 = "转换方向";
            u.options1 = vec!["JSON → XML", "XML → JSON", "JSON → YAML", "YAML → JSON", "JSON → PHP Array", "PHP Array → JSON", "JSON → PHP Serialize", "PHP Serialize → JSON", "JSON → Properties", "Properties → JSON"];
            u.a_label = "待转换内容"; u.a_placeholder = "{\"name\":\"demo\",\"tags\":[\"a\",\"b\"]}";
        }
        "regex" => {
            u.show_choice1 = true; u.label1 = "模式"; u.options1 = vec!["查找匹配", "替换"];
            u.a_label = "正则表达式"; u.a_placeholder = "\\d+";
            u.show_b = true; u.b_label = "待匹配文本"; u.b_placeholder = "order 123 and 456";
            u.show_opt = true; u.opt_label = "替换文本（替换模式）"; u.opt_placeholder = "替换为…（支持 $1）";
            u.flag_a = Some("忽略大小写(i)");
        }
        "text" => {
            u.show_choice1 = true; u.label1 = "操作";
            u.options1 = vec!["转大写", "转小写", "标题大写", "驼峰命名", "蛇形命名", "句首大写", "交替大小写", "反转大小写", "中文标点转英文", "英文标点转中文", "行去重", "行排序", "逆序排序", "反转行序", "随机打乱行", "按长度排序行", "去除首尾空白", "删除空行", "添加行号", "删除行号", "反转文本", "合并行", "逗号转行", "单词去重", "文本统计"];
            u.a_label = "文本"; u.a_placeholder = "输入待处理文本…";
        }
        "diff" => {
            u.a_label = "左侧文本"; u.a_placeholder = "line1\nline2";
            u.show_b = true; u.b_label = "右侧文本"; u.b_placeholder = "line1\nLINE2";
        }
        "variable" => {
            u.a_label = "变量名"; u.a_placeholder = "userName";
        }
        "pinyin" => {
            u.show_choice1 = true; u.label1 = "模式"; u.options1 = vec!["带声调", "不带声调", "首字母"];
            u.show_choice2 = true; u.label2 = "分隔符"; u.options2 = vec!["空格", "逗号", "横线", "无分隔"];
            u.a_label = "中文文本"; u.a_placeholder = "重庆银行";
            u.show_opt = true; u.opt_label = "自定义分隔符（可选）"; u.opt_placeholder = "留空则使用右侧下拉；可填任意自定义字符";
        }
        "ascii" => {
            u.a_label = "文本 / ASCII 字符"; u.a_placeholder = "ABC";
        }
        "ip" => {
            u.a_label = "IP / 域名（留空查本机公网 IP）"; u.a_placeholder = "8.8.8.8 或 example.com";
        }
        "ipcalc" => {
            u.a_label = "IP / CIDR"; u.a_placeholder = "192.168.1.10/24";
        }
        "armhex" => {
            u.show_choice1 = true; u.label1 = "方向"; u.options1 = vec!["HEX → 汇编", "汇编 → HEX"];
            u.a_label = "HEX 或 ARM 汇编"; u.a_placeholder = "E0800000 或 MOV R0, #0";
        }
        "ws" => {
            u.a_label = "WebSocket 地址"; u.a_placeholder = "ws://127.0.0.1:8080/echo";
            u.show_b = true; u.b_label = "要发送的消息（可选）"; u.b_placeholder = "hello";
        }
        "baseconv" => {
            u.show_choice1 = true; u.label1 = "目标进制"; u.options1 = vec!["2", "8", "10", "16", "32", "64"];
            u.a_label = "数值"; u.a_placeholder = "255 / FF / -255 或 9007199254740993";
            u.show_opt = true; u.opt_label = "源进制(2~64)"; u.opt_placeholder = "默认 10";
        }
        "color" => {
            u.a_label = "颜色值"; u.a_placeholder = "#0ea5e9 / rgb(14,165,233) / hsl(199,89%,48%)";
        }
        "unit" => {
            u.a_label = "数值"; u.a_placeholder = "1";
            u.show_opt = true; u.opt_label = "单位（从>到）"; u.opt_placeholder = "m>km、kg>lb、C>F、GB>MiB";
        }
        "complement" => {
            u.show_choice1 = true; u.label1 = "位宽"; u.options1 = vec!["8", "16", "32", "64"];
            u.a_label = "十进制整数"; u.a_placeholder = "-1 或 42";
        }
        "qrcode" => {
            u.show_choice1 = true; u.label1 = "容错级别";
            u.options1 = vec!["L (7%)", "M (15%)", "Q (25%)", "H (30%)"];
            u.a_label = "二维码内容"; u.a_placeholder = "https://example.com";
            u.show_opt = true; u.opt_label = "尺寸（像素，100~1000）"; u.opt_placeholder = "默认 256";
        }
        "barcode" => {
            u.show_choice1 = true; u.label1 = "条形码格式";
            u.options1 = vec!["CODE128", "CODE39", "EAN13", "EAN8", "UPC-A", "ITF14", "MSI", "Pharmacode", "Codabar"];
            u.a_label = "条形码内容"; u.a_placeholder = "123456789012";
        }
        "image" => {
            u.a_label = "图片文件路径"; u.a_placeholder = "点击下方「选择图片…」或输入路径";
            u.show_opt = true; u.opt_label = "宽x高,格式,质量"; u.opt_placeholder = "如 800x600,jpg,80；留空=原尺寸 PNG";
        }
        "calculator" => {
            u.a_label = "数学表达式"; u.a_placeholder = "sqrt(16)+5! 或 (1+2)*3^2";
        }
        "random" => {
            u.a_label = "自定义附加字符（可选）"; u.a_placeholder = "可留空；例如 _-";
            u.show_opt = true; u.opt_label = "长度,数量,字符集"; u.opt_placeholder = "默认 16,5,ULD（U大写 L小写 D数字 S符号）";
            u.flag_a = Some("排除易混淆 0O1lI");
            u.flag_b = Some("不重复字符");
        }
        "uuid" => {
            u.a_label = "（输入框不使用，可留空）"; u.a_placeholder = "数量在下方参数填写";
            u.show_opt = true; u.opt_label = "数量(1~100)"; u.opt_placeholder = "默认 1";
            u.flag_a = Some("去横线");
            u.flag_b = Some("大写");
        }
        "html2md" => {
            u.a_label = "网页 URL 或 HTML"; u.a_placeholder = "https://example.test 或粘贴 <h1>标题</h1>…";
        }
        "loan" => {
            u.a_label = "贷款参数 JSON（留空使用默认：100万/4.2%/30年/已还12期）";
            u.a_placeholder = "{\"amount\":1000000,\"rate\":4.2,\"years\":30,\"method\":\"equalPI\",\"paidMonths\":12,\"plan\":[{\"year\":1,\"amount\":50000,\"strategy\":\"shorten\"}]}";
        }
        _ => {}
    }
    u
}

pub struct DevToolsView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    category: String,
    query: String,
    query_input: gpui_kit::Entity<InputState>,
    selected: &'static str,
    input: gpui_kit::Entity<TextareaState>,
    input_b: gpui_kit::Entity<TextareaState>,
    option: gpui_kit::Entity<InputState>,
    output: String,
    output_error: bool,
    status: String,
    flag_a: bool,
    flag_b: bool,
    portal: bool,
    shell: gpui_kit::Entity<super::shell::LiteShell>,
    ui: ToolUi,
    choice1: Option<Dropdown>,
    choice2: Option<Dropdown>,
    picker: FilePickerState,
    picker_action: String,
    graphic: Option<MatrixGraphic>,
    needs_sync: bool,
    pending_inputs: std::cell::RefCell<Vec<(gpui_kit::Entity<InputState>, String)>>,
    pending_textareas: std::cell::RefCell<Vec<(gpui_kit::Entity<TextareaState>, String)>>,
}

impl DevToolsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge, shell: gpui_kit::Entity<super::shell::LiteShell>) -> Self {
        let query_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索工具…"));
        cx.subscribe(&query_input, |this, _i, ev, cx| match ev {
            InputEvent::Change => { this.query = this.query_input.read(cx).value().to_string(); cx.notify(); }
            _ => {}
        }).detach();
        let mut v = Self {
            bridge, window: window.window_handle(), category: "全部".into(), query: String::new(), query_input,
            selected: "json", input: cx.new(|cx| TextareaState::new(window, cx)),
            input_b: cx.new(|cx| TextareaState::new(window, cx)),
            option: cx.new(|cx| InputState::new(window, cx).placeholder("选项参数")),
            output: String::new(), output_error: false, status: "选择工具后点「执行」".into(),
            flag_a: false, flag_b: false, portal: true, shell,
            ui: tool_ui("json"), choice1: None, choice2: None,
            picker: FilePickerState::new("dt-fp"), picker_action: String::new(), graphic: None,
            needs_sync: false,
            pending_inputs: std::cell::RefCell::new(Vec::new()),
            pending_textareas: std::cell::RefCell::new(Vec::new()),
        };
        v.recreate_dropdowns(window, cx);
        v
    }

    fn recreate_dropdowns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ui = tool_ui(self.selected);
        self.choice1 = if self.ui.show_choice1 {
            let opts: Vec<String> = self.ui.options1.iter().map(|s| s.to_string()).collect();
            // 二维码容错级别沿原版默认 M（列表顺序 L/M/Q/H，取下标 1）
            let initial = if self.selected == "qrcode" && opts.len() > 1 { Some(1) } else { Some(0) };
            Some(Dropdown::new(opts, initial, window, cx))
        } else { None };
        self.choice2 = if self.ui.show_choice2 {
            let opts: Vec<String> = self.ui.options2.iter().map(|s| s.to_string()).collect();
            Some(Dropdown::new(opts, Some(0), window, cx))
        } else { None };
        if let Some(d) = &self.choice1 {
            on_select_confirm(&d.state, cx, |_, _, cx| cx.notify());
        }
        if let Some(d) = &self.choice2 {
            on_select_confirm(&d.state, cx, |_, _, cx| cx.notify());
        }
        let ph = if self.ui.show_opt {
            if self.ui.opt_placeholder.is_empty() { "选项参数".to_string() } else { self.ui.opt_placeholder.to_string() }
        } else { "（当前工具无需额外参数）".to_string() };
        let opt = self.option.clone();
        opt.update(cx, |s, cx| s.set_placeholder(ph, window, cx));
    }

    fn sel1(&self, cx: &App) -> String {
        self.choice1.as_ref().and_then(|d| d.selected(cx))
            .unwrap_or_else(|| self.ui.options1.first().copied().unwrap_or("").to_string())
    }
    fn sel2(&self, cx: &App) -> String {
        self.choice2.as_ref().and_then(|d| d.selected(cx))
            .unwrap_or_else(|| self.ui.options2.first().copied().unwrap_or("").to_string())
    }

    fn set_textarea(&self, e: &gpui_kit::Entity<TextareaState>, value: &str, cx: &mut Context<Self>) {
        self.pending_textareas.borrow_mut().push((e.clone(), value.to_string()));
        cx.notify();
    }
    fn set_input(&self, e: &gpui_kit::Entity<InputState>, value: &str, cx: &mut Context<Self>) {
        self.pending_inputs.borrow_mut().push((e.clone(), value.to_string()));
        cx.notify();
    }
    fn text(&self, e: &gpui_kit::Entity<TextareaState>, cx: &mut Context<Self>) -> String { e.read(cx).value().to_string() }
    fn opt(&self, cx: &mut Context<Self>) -> String { self.option.read(cx).value().trim().to_string() }

    pub fn select_tool(&mut self, id: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = id;
        self.portal = false;
        self.output.clear();
        self.output_error = false;
        self.graphic = None;
        self.flag_a = false;
        self.flag_b = false;
        self.set_textarea(&self.input, "", cx);
        self.set_textarea(&self.input_b, "", cx);
        self.set_input(&self.option, "", cx);
        self.recreate_dropdowns(window, cx);
        self.status = format!("已切换工具: {}", TOOLS.iter().find(|(i, _, _)| *i == id).map(|(_, _, n)| *n).unwrap_or(id));
        cx.notify();
    }

    pub fn select_tool_deferred(&mut self, id: &'static str, cx: &mut Context<Self>) {
        self.selected = id;
        self.portal = false;
        self.output.clear();
        self.output_error = false;
        self.graphic = None;
        self.flag_a = false;
        self.flag_b = false;
        self.set_textarea(&self.input, "", cx);
        self.set_textarea(&self.input_b, "", cx);
        self.set_input(&self.option, "", cx);
        self.needs_sync = true;
        self.status = format!("已切换工具: {}", TOOLS.iter().find(|(i, _, _)| *i == id).map(|(_, _, n)| *n).unwrap_or(id));
        cx.notify();
    }

    pub fn back_to_portal(&mut self, cx: &mut Context<Self>) {
        self.portal = true;
        self.graphic = None;
        cx.notify();
    }

    pub fn load_example(&mut self, cx: &mut Context<Self>) {
        let s1 = self.sel1(cx);
        let sm_env = r#"{"biz_content":"35474249A1C65E9C53B46F9236D43636DF441FD94E44AB0BEA8E0CAC1DCCA30E9D3A12EE2806F42F960495CEC6444019","charset":"UTF-8","encrypt_type":"SM4","method":"api.xxx","org_code":"1000000001","request_id":"7484de8b-f4bf-472e-afa8-4e433906a3d1","sign_type":"SM3","time_stamp":"1788714000819","sign":"32EF151D0515EA9D045D8E2E25A45A19C52E98C69CEB4AF24741AC06C14FFE54"}"#;
        let override_ex: Option<(String, String, String)> = match (self.selected, s1.as_str()) {
            ("smpacket", "报文解密（含验签）") | ("smpacket", "报文签名/验签") =>
                Some((sm_env.to_string(), "00112233445566778899aabbccddeeff\nsignkey".into(), "".into())),
            ("smpacket", "报文加密（SM4 补零 + SM3 签名）") =>
                Some((r#"{"orderNo":"202609070001","amt":1}"#.into(), "00112233445566778899aabbccddeeff\nsignkey".into(), "".into())),
            ("smpacket", "Web 加密（SM4 PKCS7）") =>
                Some((r#"{"a":1}"#.into(), "0123456789abcdef\n".into(), "".into())),
            ("smpacket", "Web 解密（SM4 PKCS7）") =>
                Some(("b530431ba319d61616353194c688691f".into(), "0123456789abcdef\n".into(), "".into())),
            ("openapi", "MD5 签名") =>
                Some((r#"{"partnerId":"C1740965852","outTradeNo":"VQ1","faceValue":10,"buyCount":2}"#.into(), "k".into(), "".into())),
            ("openapi", "MD5 验签") =>
                Some((r#"{"code":0,"data":{"orderNo":"VQ1","status":"OK"},"msg":"","sign":"5ec7672be49908188ccf69a65615abee"}"#.into(), "k".into(), "".into())),
            ("openapi", "AES-ECB 字段加密") =>
                Some(("13800000000".into(), "238be0efdc748197317021efdbc9ecde".into(), "".into())),
            ("openapi", "AES-ECB 字段解密") =>
                Some(("/T7IcquR2VtRpr1T0G52WA==".into(), "238be0efdc748197317021efdbc9ecde".into(), "".into())),
            ("barcode", "EAN8") => Some(("9638507".into(), "".into(), "".into())),
            ("barcode", "ITF14") => Some(("1234567890123".into(), "".into(), "".into())),
            ("barcode", "Pharmacode") => Some(("1234".into(), "".into(), "".into())),
            ("barcode", "Codabar") => Some(("12345".into(), "".into(), "".into())),
            ("barcode", "CODE39") => Some(("ABC-123".into(), "".into(), "".into())),
            ("time", "日期 → 时间戳") => Some(("2023-11-15 06:13:20".into(), "".into(), "".into())),
            ("timecalc", "日期间隔") => Some(("2026-01-01,2026-12-31".into(), "".into(), "".into())),
            ("timecalc", "工作日计算") => Some(("2026-01-01,10".into(), "".into(), "".into())),
            ("serial", "XML → JSON") => Some(("<root><name>demo</name><age>30</age><tag>a</tag><tag>b</tag></root>".into(), "".into(), "".into())),
            ("serial", "YAML → JSON") => Some(("name: demo\nage: 30\ntags:\n  - a\n  - b".into(), "".into(), "".into())),
            ("serial", "PHP Array → JSON") => Some(("['name' => 'demo', 'age' => 30, 'ok' => true]".into(), "".into(), "".into())),
            ("serial", "PHP Serialize → JSON") => Some(("a:2:{s:4:\"name\";s:4:\"demo\";s:3:\"age\";i:30;}".into(), "".into(), "".into())),
            ("serial", "Properties → JSON") => Some(("name=demo\nage=30\nnested.ok=true".into(), "".into(), "".into())),
            ("encrypt", "AES-CBC") | ("encrypt", "SM4-CBC") =>
                Some(("Hello World".into(), "000102030405060708090a0b0c0d0e0f\n101112131415161718191a1b1c1d1e1f".into(), "".into())),
            ("encrypt", "DES-ECB") => Some(("Hello World".into(), "0123456789abcdef".into(), "".into())),
            ("encrypt", "DES-CBC") => Some(("Hello World".into(), "0123456789abcdef\n1011121314151617".into(), "".into())),
            ("encrypt", "3DES-ECB") => Some(("Hello World".into(), "0123456789abcdeffedcba98765432100123456789abcdef".into(), "".into())),
            ("encrypt", "3DES-CBC") => Some(("Hello World".into(), "0123456789abcdeffedcba98765432100123456789abcdef\n1011121314151617".into(), "".into())),
            ("encrypt", "Rabbit") => Some(("hello rabbit".into(), "passphrase".into(), "".into())),
            ("base64", "解码") => Some(("SGVsbG8gU3VwZXJUb29sIFc3".into(), "".into(), "".into())),
            ("hex", "Hex → 字符串") => Some(("5375706572546f6f6c".into(), "".into(), "".into())),
            _ => None,
        };
        let (a, b, opt): (String, String, String) = if let Some(v) = override_ex { v } else {
            let (a, b, opt) = match self.selected {
                "crypto" => ("abc", "", ""),
                "hmac" => ("Hi There", "key", ""),
                "encrypt" => ("Hello World", "000102030405060708090a0b0c0d0e0f", ""),
                "openapi" => (r#"{"partnerId":"C1740965852","outTradeNo":"VQ1","faceValue":10,"buyCount":2}"#, "k", ""),
                "smpacket" => ("hello", "0123456789abcdef0123456789abcdef\nsignkey", ""),
                "navicat" => ("123456", "", ""),
                "json" => (r#"{"name":"demo","tags":["gpui","w7"],"ok":true}"#, "", "2"),
                "serial" => (r#"{"name":"demo","tags":["gpui","w7"],"ok":true}"#, "", ""),
                "codeformat" => (r#"{"name":"demo","tags":["gpui","w7"],"ok":true}"#, "", "2"),
                "text" => ("Hello World\nhello world\nHELLO WORLD", "", ""),
                "base64" => ("Hello SuperTool W7", "", ""),
                "url" => ("https://example.test/search?q=super tool&lang=zh", "", ""),
                "hex" => ("SuperTool", "", ""),
                "html" => ("<div class=\"demo\">A & B</div>", "", ""),
                "unicode" => ("中文ABC😀", "", ""),
                "jwt" => ("eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJkZW1vIiwicm9sZSI6InVzZXIifQ.signature", "", ""),
                "regex" => (r"\d+", "order 123 and 456", ""),
                "diff" => ("line1\nline2\nline3", "line1\nLINE2\nline4", ""),
                "variable" => ("userName", "", ""),
                "pinyin" => ("重庆银行", "", ""),
                "ascii" => ("ABC", "", ""),
                "baseconv" => ("255", "", "10"),
                "color" => ("#0ea5e9", "", ""),
                "time" => ("1700000000", "", ""),
                "timecalc" => ("2026-01-01,10,days", "", ""),
                "crontab" => ("*/5 * * * *", "", ""),
                "ip" => ("8.8.8.8", "", ""),
                "ipcalc" => ("192.168.1.10/24", "", ""),
                "armhex" => ("E0800000", "", ""),
                "ws" => ("ws://127.0.0.1:8080/echo", "hello", ""),
                "unit" => ("1", "", "m>km"),
                "complement" => ("-1", "", ""),
                "qrcode" => ("https://example.com", "", "256"),
                "barcode" => ("123456789012", "", ""),
                "image" => ("", "", "800x600,jpg,80"),
                "calculator" => ("sqrt(16)+5!", "", ""),
                "random" => ("", "", "16,5,ULDS"),
                "uuid" => ("", "", "3"),
                "html2md" => ("<h1>标题</h1><p>你好 <b>世界</b> <a href=\"https://example.com\">链接</a></p>", "", ""),
                "loan" => (r#"{"amount":1000000,"rate":4.2,"years":30,"method":"equalPI","paidMonths":12,"plan":[{"year":1,"amount":50000,"strategy":"shorten"}]}"#, "", ""),
                _ => ("", "", ""),
            };
            (a.to_string(), b.to_string(), opt.to_string())
        };
        self.set_textarea(&self.input, &a, cx);
        self.set_textarea(&self.input_b, &b, cx);
        self.set_input(&self.option, &opt, cx);
        self.status = "已填充示例输入".into();
        cx.notify();
    }

    pub fn swap(&mut self, cx: &mut Context<Self>) {
        let out = self.output.clone();
        if !out.is_empty() && !self.output_error {
            let inp = self.text(&self.input, cx);
            self.set_textarea(&self.input, &out, cx);
            self.output = inp;
            self.status = "已交换输入与输出".into();
            cx.notify();
        }
    }

    fn open_picker_for(&mut self, action: &'static str, directories: bool, filters: &[&str], title: &'static str, cx: &mut Context<Self>) {
        let existing = self.text(&self.input, cx);
        self.picker_action = action.to_string();
        self.picker.open(title, directories, filters, &existing);
        cx.notify();
    }

    pub fn save_graphic(&mut self, cx: &mut Context<Self>) {
        let Some(g) = self.graphic.clone() else { return; };
        let dir = download_dir_path();
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(&g.suggested_name);
        match save_graphic_png(&g, &path.to_string_lossy()) {
            Ok(msg) => { self.status = msg.clone(); self.output.push_str(&format!("\n{}", msg)); self.output_error = false; }
            Err(e) => { self.status = format!("保存 PNG 失败: {}", e); }
        }
        cx.notify();
    }

    pub fn run(&mut self, cx: &mut Context<Self>) {
        let a = self.text(&self.input, cx);
        let b = self.text(&self.input_b, cx);
        let opt = self.opt(cx);
        let s1 = self.sel1(cx);
        let s2 = self.sel2(cx);
        if !matches!(self.selected, "qrcode" | "barcode") {
            self.graphic = None;
        }
        let res = match self.selected {
            "json" => json_tool(&a, opt.parse().unwrap_or(if self.flag_b { 4 } else { 2 }), self.flag_a),
            "base64" => base64_tool(&a, s1 == "解码", self.flag_b),
            "url" => {
                let strategy = match s2.as_str() {
                    "URI (保留结构字符)" => "uri",
                    "Form (空格→+)" => "form",
                    _ => "component",
                };
                url_tool_strategy(&a, s1 == "解码", strategy)
            }
            "hex" => hex_tool(&a, s1 == "Hex → 字符串", self.flag_b),
            "html" => Ok(html_tool(&a, s1 == "解码")),
            "unicode" => match s1.as_str() {
                "解码" => unicode_tool(&a, true),
                "HTML 实体编码" => Ok(html_entity_encode_tool(&a)),
                "HTML 实体解码" => Ok(html_entity_decode_tool(&a)),
                "CSS 实体编码" => Ok(css_entity_encode_tool(&a)),
                "CSS 实体解码" => Ok(css_entity_decode_tool(&a)),
                _ => unicode_tool(&a, false),
            },
            "crypto" => (|| -> Result<String, String> {
                if a.trim().is_empty() {
                    Err("请输入需要计算哈希的文本，或使用「选择文件计算哈希…」".into())
                } else if s1 == "批量哈希（每行 SHA256 + SM3）" {
                    let mut lines_out = Vec::new();
                    for line in a.lines().filter(|l| !l.trim().is_empty()) {
                        let sha = hash_bytes_tool(line.as_bytes(), "SHA256", false)?;
                        let sm3 = hash_bytes_tool(line.as_bytes(), "SM3", false)?;
                        lines_out.push(format!("{}
SHA256: {}
SM3: {}", line, encode_digest(&sha, self.flag_b, self.flag_a), encode_digest(&sm3, self.flag_b, self.flag_a)));
                    }
                    if lines_out.is_empty() { Err("请至少输入一行文本".into()) } else { Ok(lines_out.join("\n\n")) }
                } else if s1.is_empty() || s1 == "全部算法" {
                    let algos = ["MD5", "SHA1", "SHA224", "SHA256", "SHA384", "SHA512", "KECCAK512", "RIPEMD160", "SM3"];
                    let mut out = Vec::new();
                    for algo in algos {
                        let h = hash_bytes_tool(a.as_bytes(), algo, false)?;
                        out.push(format!("{}: {}", algo, encode_digest(&h, self.flag_b, self.flag_a)));
                    }
                    Ok(out.join("\n"))
                } else {
                    let h = hash_bytes_tool(a.as_bytes(), &s1, false)?;
                    Ok(encode_digest(&h, self.flag_b, self.flag_a))
                }
            })(),
            "hmac" => hmac_tool(&a, &b, if s1.is_empty() { "SHA256" } else { &s1 }, self.flag_b),
            "jwt" => jwt_decode(&a),
            "regex" => {
                let replace = if s1 == "替换" { Some(opt.as_str()) } else { None };
                regex_tool(&a, &b, if self.flag_a { "i" } else { "" }, replace)
            }
            "diff" => Ok(diff_tool(&a, &b)),
            "variable" => variable_tool(&a),
            "baseconv" => {
                let from = if opt.trim().is_empty() { Ok(10u32) } else {
                    opt.trim().parse::<u32>().map_err(|_| format!("源进制须为 2~64 的整数: {}", opt))
                };
                match from { Ok(f) => base_convert(&a, f, s1.parse().unwrap_or(16)), Err(e) => Err(e) }
            }
            "color" => color_tool(&a),
            "time" => timestamp_tool(&a, self.flag_a, s1 != "日期 → 时间戳"),
            "uuid" => uuid_tool(opt.parse().unwrap_or(1), self.flag_b, self.flag_a),
            "encrypt" => run_encrypt(&a, &b, &opt, &s1, &s2, self.flag_b),
            "openapi" => {
                let mode = match s1.as_str() {
                    "MD5 验签" => "verify",
                    "AES-ECB 字段加密" => "aes-encrypt",
                    "AES-ECB 字段解密" => "aes-decrypt",
                    _ => "sign",
                };
                openapi_tool(mode, &a, &b)
            }
            "smpacket" => {
                let mode = match s1.as_str() {
                    "报文解密（含验签）" => "decrypt",
                    "报文签名/验签" => "sign",
                    "Web 加密（SM4 PKCS7）" => "web-encrypt",
                    "Web 解密（SM4 PKCS7）" => "web-decrypt",
                    _ => "encrypt",
                };
                smpacket_tool(mode, &a, &b)
            }
            "navicat" => navicat_process(&a, s1 == "解密"),
            "pinyin" => {
                let mode = match s1.as_str() { "不带声调" => "notone", "首字母" => "initials", _ => "tone" };
                let sep = if !opt.is_empty() {
                    opt.clone()
                } else {
                    match s2.as_str() {
                        "逗号" => ",".to_string(),
                        "横线" => "-".to_string(),
                        "无分隔" => String::new(),
                        _ => " ".to_string(),
                    }
                };
                pinyin_convert(&a, mode, &sep)
            }
            "ascii" => ascii_tool(&a),
            "ip" => ip_lookup_tool(&a),
            "ipcalc" => ipcalc_tool(&a),
            "armhex" => armhex_tool(&a, s1 == "汇编 → HEX"),
            "timecalc" => {
                let mode = match s1.as_str() { "日期间隔" => "diff", "工作日计算" => "workday", _ => "add" };
                timecalc_tool(mode, &a, s2 == "减 / 向前")
            }
            "crontab" => crontab_tool(&a),
            "codeformat" => {
                let lang = s1.split_whitespace().next().unwrap_or("js").to_ascii_lowercase();
                let width = opt.parse::<usize>().unwrap_or(4);
                format_code_tool(&a, &lang, width, self.flag_a)
            }
            "serial" => {
                let mode = match s1.as_str() {
                    "XML → JSON" => "xml2json",
                    "JSON → YAML" => "json2yaml",
                    "YAML → JSON" => "yaml2json",
                    "JSON → PHP Array" => "json2php",
                    "PHP Array → JSON" => "php2json",
                    "JSON → PHP Serialize" => "json2serialize",
                    "PHP Serialize → JSON" => "serialize2json",
                    "JSON → Properties" => "json2properties",
                    "Properties → JSON" => "properties2json",
                    _ => "json2xml",
                };
                serialize_tool(&a, mode)
            }
            "text" => {
                let op = match s1.as_str() {
                    "转大写" => "upper", "转小写" => "lower", "标题大写" => "title",
                    "驼峰命名" => "camel", "蛇形命名" => "snake", "句首大写" => "sentence",
                    "交替大小写" => "alternating", "反转大小写" => "inverse",
                    "中文标点转英文" => "cn2en", "英文标点转中文" => "en2cn",
                    "行去重" => "dedup", "行排序" => "sort", "逆序排序" => "sort_desc",
                    "反转行序" => "reverse_lines",
                    "随机打乱行" => "shuffle", "按长度排序行" => "sort_length",
                    "去除首尾空白" => "trim", "删除空行" => "remove_empty",
                    "添加行号" => "add_line_numbers", "删除行号" => "remove_line_numbers",
                    "反转文本" => "reverse", "合并行" => "merge_lines",
                    "逗号转行" => "split_comma", "单词去重" => "unique_words",
                    "文本统计" => "stats", _ => "upper",
                };
                text_transform_tool(&a, op)
            }
            "ws" => ws_tool(&a, &b),
            "unit" => unit_convert(&a, &opt),
            "complement" => complement_tool(&a, s1.parse().unwrap_or(8)),
            "qrcode" => {
                let size_raw = opt.split(',').next().map(|s| s.trim()).unwrap_or("");
                let size = if size_raw.is_empty() { Ok(256u32) } else {
                    size_raw.parse::<u32>().map_err(|_| "尺寸须为 100~1000 的整数".to_string())
                        .and_then(|n| if (100..=1000).contains(&n) { Ok(n) } else { Err("尺寸需在 100~1000 之间".to_string()) })
                };
                let ecc = match s1.chars().next().unwrap_or('M').to_ascii_uppercase() {
                    'L' => "L", 'Q' => "Q", 'H' => "H", _ => "M",
                };
                match size.and_then(|size| generate_graphic(&a, &format!("QR,{},{}", size, ecc))) {
                    Ok(g) => { let msg = g.label.clone(); self.graphic = Some(g); Ok(msg) }
                    Err(e) => Err(e),
                }
            }
            "barcode" => {
                let fmt = if s1.is_empty() { "CODE128" } else { s1.as_str() };
                match generate_graphic(&a, fmt) {
                    Ok(g) => { let msg = g.label.clone(); self.graphic = Some(g); Ok(msg) }
                    Err(e) => Err(e),
                }
            }
            "image" => image_process(&a, &opt),
            "calculator" => calc_expr(&a),
            "random" => random_tool(&a, &opt, self.flag_a, self.flag_b),
            "html2md" => html_to_md_tool(&a),
            "loan" => loan_calc_tool(&a),
            _ => Err("未知工具".into()),
        };
        match res {
            Ok(v) => { self.output = v; self.output_error = false; self.status = "执行完成".into(); }
            Err(e) => { self.output = e; self.output_error = true; self.status = "输入或参数有误".into(); self.graphic = None; }
        }
        cx.notify();
    }

    pub fn copy_output(&mut self, cx: &mut Context<Self>) {
        if self.output.is_empty() { return; }
        let text = self.output.clone();
        let _ = self.window.update(cx, |_, _, app| app.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text)));
        self.status = "输出已复制到剪贴板".into();
        cx.notify();
    }
    pub fn clear_all(&mut self, cx: &mut Context<Self>) {
        self.set_textarea(&self.input, "", cx);
        self.set_textarea(&self.input_b, "", cx);
        self.set_input(&self.option, "", cx);
        self.output.clear(); self.output_error = false; self.graphic = None;
        self.status = "已清空".into(); cx.notify();
    }

    pub fn generate_sm2_keys(&mut self, cx: &mut Context<Self>) {
        match sm2_generate_key_pair() {
            Ok((pubk, privk)) => {
                self.set_textarea(&self.input_b, &format!("{}\n{}", pubk, privk), cx);
                self.status = "已生成 SM2 密钥对：密钥框第一行公钥（04 开头），第二行私钥；加密用公钥，解密自动取第二行私钥".into();
            }
            Err(e) => { self.status = format!("生成 SM2 密钥对失败: {}", e); }
        }
        cx.notify();
    }

    pub fn generate_rsa_keys(&mut self, cx: &mut Context<Self>) {
        match rsa_generate_key_pair() {
            Ok((pubpem, privpem)) => {
                self.set_textarea(&self.input_b, &format!("{}\n{}", pubpem.trim_end(), privpem.trim_end()), cx);
                self.status = "已生成 RSA 2048 密钥对：公钥与私钥 PEM 已填入密钥框；加密用 PUBLIC KEY，解密自动用 PRIVATE KEY".into();
            }
            Err(e) => { self.status = format!("生成 RSA 密钥对失败: {}", e); }
        }
        cx.notify();
    }

    pub fn save_base64_decoded(&mut self, cx: &mut Context<Self>) {
        let a = self.text(&self.input, cx);
        if a.trim().is_empty() { self.status = "Base64 输入为空".into(); cx.notify(); return; }
        let bytes = if self.flag_b {
            base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(a.trim())
                .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(a.trim()))
        } else {
            base64::engine::general_purpose::STANDARD.decode(a.trim())
        };
        match bytes {
            Ok(data) => {
                let name = self.opt(cx);
                let filename: String = if name.is_empty() { "decoded_file.bin".to_string() } else { name.chars().filter(|c| *c != '/' && *c != '\\').collect() };
                let dir = download_dir_path();
                let _ = std::fs::create_dir_all(&dir);
                let path = dir.join(&filename);
                match std::fs::write(&path, &data) {
                    Ok(_) => {
                        let msg = format!("已解码并保存文件: {}（{} 字节）", path.display(), data.len());
                        self.output.push_str(&format!("\n{}", msg));
                        self.status = msg;
                    }
                    Err(e) => { self.status = format!("保存文件失败: {}", e); }
                }
            }
            Err(e) => { self.status = format!("Base64 解码失败: {}", e); }
        }
        cx.notify();
    }

    fn render_graphic(&self) -> Option<gpui_kit::AnyElement> {
        let g = self.graphic.as_ref()?;
        match g.kind {
            GraphicKind::Qr => {
                let n = g.modules.len();
                if n == 0 { return None; }
                let cell = (260.0 / n as f32).floor().max(2.0);
                let mut rows: Vec<gpui_kit::AnyElement> = Vec::new();
                for row in &g.modules {
                    let mut r = h_flex().gap_0();
                    for &black in row {
                        r = r.child(div().w(px(cell)).h(px(cell))
                            .bg(if black { color(0x111827) } else { color(0xffffff) }));
                    }
                    rows.push(r.into_any_element());
                }
                Some(v_flex().id("dt-qr-preview").gap_0().p_2().bg(color(0xffffff)).rounded(px(6.))
                    .border_1().border_color(super::ui_style::border_c()).children(rows).into_any_element())
            }
            GraphicKind::Barcode => {
                if g.bits.is_empty() { return None; }
                let mut bars = h_flex().gap_0().items_start();
                for b in g.bits.chars() {
                    bars = bars.child(div().w(px(2.)).h(px(90.))
                        .bg(if b == '1' { color(0x111827) } else { color(0xffffff) }));
                }
                Some(v_flex().id("dt-barcode-preview").p_2().bg(color(0xffffff)).rounded(px(6.))
                    .border_1().border_color(super::ui_style::border_c()).child(bars).into_any_element())
            }
        }
    }
}

/// 保存目录：优先系统下载目录；无 XDG/Downloads 配置时回退到 ~/Downloads 并自动创建
/// （浏览器下载语义；隔离环境 HOME 下即 <HOME>/Downloads）。
fn download_dir_path() -> PathBuf {
    if let Some(d) = dirs::download_dir() {
        if !d.as_os_str().is_empty() { return d; }
    }
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/tmp"));
    home.join("Downloads")
}

fn encode_digest(hexstr: &str, upper: bool, base64_out: bool) -> String {
    if upper {
        if base64_out {
            hex::decode(hexstr).map(|b| base64::engine::general_purpose::STANDARD.encode(b)).unwrap_or_else(|_| hexstr.to_uppercase())
        } else { hexstr.to_uppercase() }
    } else if base64_out {
        hex::decode(hexstr).map(|b| base64::engine::general_purpose::STANDARD.encode(b)).unwrap_or_else(|_| hexstr.to_lowercase())
    } else {
        hexstr.to_lowercase()
    }
}

fn run_encrypt(input: &str, key_data: &str, opt: &str, algo: &str, op: &str, hex_out: bool) -> Result<String, String> {
    let decrypt = op == "解密";
    if algo == "SM3" {
        if decrypt { return Err("SM3 是摘要算法，不支持解密".into()); }
        return Ok(sm3_hex(input.as_bytes()).to_lowercase());
    }
    if algo == "DES-ECB" || algo == "DES-CBC" || algo == "3DES-ECB" || algo == "3DES-CBC" {
        return encrypt_legacy_tool(input, key_data, algo, decrypt, hex_out);
    }
    if algo == "Rabbit" {
        return rabbit_tool(input, key_data, opt, decrypt, hex_out);
    }
    if algo == "SM2" {
        return sm2_tool(input, key_data, decrypt, opt, hex_out);
    }
    if algo == "RSA" {
        return rsa_tool(input, key_data, decrypt, opt, hex_out);
    }
    encrypt_tool(input, key_data, algo, decrypt, hex_out)
}

impl FilePickerHost for DevToolsView {
    fn picker_mut(&mut self) -> &mut FilePickerState { &mut self.picker }
    fn apply_file_picked(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let p = path.to_string_lossy().to_string();
        let action = self.picker_action.clone();
        match action.as_str() {
            "image" => {
                self.set_textarea(&self.input, &p, cx);
                if self.opt(cx).is_empty() { self.set_input(&self.option, "0x0,png,80", cx); }
                self.status = format!("已选择图片: {}", p);
            }
            "base64-file" => {
                match std::fs::read(&path) {
                    Ok(bytes) => {
                        let enc = base64::engine::general_purpose::STANDARD.encode(&bytes);
                        self.output = enc;
                        self.output_error = false;
                        self.status = format!("已读取文件 {}（{} 字节），Base64 输出已生成，可点「复制输出」", p, bytes.len());
                    }
                    Err(e) => { self.status = format!("读取文件失败: {}", e); }
                }
            }
            "crypto-file" => {
                match std::fs::read(&path) {
                    Ok(bytes) => {
                        let algos = ["MD5", "SHA1", "SHA256", "SHA512", "SM3"];
                        let mut lines = vec![format!("文件: {}（{} 字节）", p, bytes.len())];
                        for algo in algos {
                            match hash_bytes_tool(&bytes, algo, false) {
                                Ok(v) => lines.push(format!("{}: {}", algo, encode_digest(&v, self.flag_b, self.flag_a))),
                                Err(e) => lines.push(format!("{}: {}", algo, e)),
                            }
                        }
                        self.output = lines.join("\n");
                        self.output_error = false;
                        self.status = "文件哈希计算完成".into();
                    }
                    Err(e) => { self.output = format!("读取文件失败: {}", e); self.output_error = true; self.status = "读取文件失败".into(); }
                }
            }
            _ => {}
        }
        self.picker_action.clear();
        cx.notify();
    }
}

impl Render for DevToolsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.pending_textareas.borrow().is_empty() {
            let pairs = std::mem::take(&mut *self.pending_textareas.borrow_mut());
            cx.defer_in(window, move |_v, win, app| {
                for (e, val) in pairs {
                    e.update(app, |s, cx| s.set_value(val.clone(), win, cx));
                }
            });
        }
        if !self.pending_inputs.borrow().is_empty() {
            let pairs = std::mem::take(&mut *self.pending_inputs.borrow_mut());
            cx.defer_in(window, move |_v, win, app| {
                for (e, val) in pairs {
                    e.update(app, |s, cx| s.set_value(val.clone(), win, cx));
                }
            });
        }
        if self.needs_sync {
            self.needs_sync = false;
            self.recreate_dropdowns(window, cx);
        }
        let this = cx.entity().clone();
        let status = self.status.clone();
        let q = self.query.to_lowercase();
        let tools: Vec<(&str, &str, &str)> = TOOLS.iter().copied()
            .filter(|(id, cat, name)| (self.category == "全部" || *cat == self.category)
                && (q.is_empty() || name.to_lowercase().contains(&q) || id.contains(&q)))
            .collect();
        let cur_name = TOOLS.iter().find(|(i, _, _)| *i == self.selected).map(|(_, _, n)| *n).unwrap_or("");
        let cur_cat = TOOLS.iter().find(|(i, _, _)| *i == self.selected).map(|(_, c, _)| *c).unwrap_or("");
        let s1_now = self.sel1(cx);
        let show_a = !matches!(self.selected, "diff" | "regex" | "hmac" | "ws");
        let show_opt = self.ui.show_opt;
        let show_b = self.ui.show_b;
        let picker_btn_label = match self.selected {
            "image" => Some(("选择图片…", "image", false, vec!["png", "jpg", "jpeg", "webp", "gif", "bmp"], "选择图片文件")),
            "base64" => Some(("选择文件转 Base64…", "base64-file", false, vec![], "选择要编码的文件")),
            "crypto" => Some(("选择文件计算哈希…", "crypto-file", false, vec![], "选择要计算哈希的文件")),
            _ => None,
        };

        let opts1: Vec<(&'static str, &'static str)> = if self.ui.show_choice1 {
            self.ui.options1.iter().map(|o| (*o, *o)).collect()
        } else { vec![] };
        let opts2: Vec<(&'static str, &'static str)> = if self.ui.show_choice2 {
            self.ui.options2.iter().map(|o| (*o, *o)).collect()
        } else { vec![] };
        let _ = (opts1, opts2);

        let portal = v_flex().id("devtools-portal").flex_1().gap_3().overflow_y_scrollbar()
            .child(page_header(
                "devtools-portal-header",
                "开发", "devtools-portal-eyebrow",
                "开发工具", "devtools-portal-title",
                &format!("{} 个工具 · 覆盖原版 DevTools 清单（离线计算 + 联网工具真实调用）", TOOLS.len()), "devtools-portal-subtitle",
                Some(super::icons::tabler_icon("tool", 18.)),
                Some(
                    h_flex().items_center().gap_2()
                        .child(secondary_btn("dt-portal-back-hub").xsmall().label("← 返回更多功能")
                            .on_click(cx.listener(|v, _, _, cx| v.shell.update(cx, |sh, cx| sh.open_nav(NavId::MoreHub, cx)))))
                        .child(Input::new(&self.query_input).w(px(360.)))
                        .into_any_element(),
                ),
            ))
            .children(CATEGORIES.iter().enumerate().map(|(ci, cat)| {
                let list: Vec<(&str, &str, &str)> = tools.iter().copied().filter(|(_, c, _)| *c == *cat).collect();
                if list.is_empty() { return div().into_any_element(); }
                let mut rows: Vec<gpui_kit::AnyElement> = Vec::new();
                let make_card = |tid: &'static str, tname: &str, offline: bool, h: gpui_kit::Entity<DevToolsView>, window_id: String| {
                    v_flex().w(px(180.)).h(px(100.)).gap_2().p_3().rounded(px(8.))
                        .border_1().border_color(super::ui_style::border_c()).bg(super::ui_style::card_bg())
                        .hover(|s| s.border_color(super::ui_style::color(0x5fc8f5)))
                        .child(super::icons::tabler_icon("tool", 20.))
                        .child(Label::new(tname.to_string()).text_sm().text_color(super::ui_style::text_c()))
                        .child(Label::new(if offline { "本地计算" } else { "联网调用" }).text_xs().text_color(super::ui_style::muted_c()))
                        .id(ElementId::Name(window_id.into()))
                        .on_click(move |_, window, cx| {
                            let _ = h.update(cx, |v, cx| v.select_tool(tid, window, cx));
                        })
                };
                let mut chunk: Vec<(&'static str, &'static str, bool)> = Vec::new();
                for (id, _, name) in list {
                    let offline = !matches!(id, "ip" | "ws" | "html2md");
                    chunk.push((id, name, offline));
                    if chunk.len() == 5 {
                        let mut row = h_flex().gap_2();
                        for (tid, tname, off) in chunk.drain(..) {
                            row = row.child(make_card(tid, tname, off, this.clone(), format!("dt-portal-{}-{}", ci, tid)));
                        }
                        rows.push(row.into_any_element());
                    }
                }
                if !chunk.is_empty() {
                    let mut row = h_flex().gap_2();
                    for (tid, tname, off) in chunk {
                        row = row.child(make_card(tid, tname, off, this.clone(), format!("dt-portal-tail-{}", tid)));
                    }
                    rows.push(row.into_any_element());
                }
                v_flex().gap_2().id(ElementId::Name(format!("dt-portal-cat-{}", ci).into()))
                    .child(Label::new(*cat).text_sm().text_color(super::ui_style::text_c()))
                    .children(rows).into_any_element()
            }));

        let workspace = v_flex().size_full().bg(super::ui_style::page_bg()).p_4().gap_3().overflow_y_scrollbar()
            .child(page_header(
                "devtools-header",
                "开发", "devtools-eyebrow",
                "开发工具", "devtools-title",
                &format!("{} · {}", cur_cat, cur_name), "devtools-subtitle",
                Some(super::icons::tabler_icon("tool", 18.)),
                Some(
                    h_flex().items_center().gap_2()
                        .child(secondary_btn("dt-back-hub").xsmall().label("← 返回更多功能")
                            .on_click(cx.listener(|v, _, _, cx| v.shell.update(cx, |sh, cx| sh.open_nav(NavId::MoreHub, cx)))))
                        .child(Input::new(&self.query_input).w(px(220.)))
                        .into_any_element(),
                ),
            ))
            .child(
                h_flex().id("devtools-main").gap_3().items_start()
                    .child(
                        v_flex().id("devtools-left").w(px(250.)).gap_2()
                            .child(card("devtools-cats").flex().flex_col().gap_1()
                                .child(Label::new("工具分类").text_sm().text_color(super::ui_style::text_c()))
                                .child(chip_btn("dt-cat-all", &format!("全部 ({})", TOOLS.len()), self.category == "全部")
                                    .on_click(cx.listener(|v, _, _, cx| { v.category = "全部".into(); cx.notify(); })))
                                .children(CATEGORIES.iter().enumerate().map(|(i, c)| {
                                    let cat = c.to_string();
                                    chip_btn(ElementId::Name(format!("dt-cat-{}", i).into()), *c, self.category == *c)
                                        .on_click(cx.listener(move |v, _, _, cx| { v.category = cat.clone(); cx.notify(); }))
                                })))
                            .child(card("devtools-list").flex().flex_col().gap_1().max_h(px(560.)).overflow_y_scrollbar()
                                .when(tools.is_empty(), |p| p.child(Label::new("无匹配工具").text_xs().text_color(super::ui_style::muted_c()).id("dt-no-tools")))
                                .children(tools.iter().enumerate().map(|(i, (id, cat, name))| {
                                    let tid = *id;
                                    let sel = self.selected == *id;
                                    let bg = if sel { super::ui_style::tinted(0x5fc8f5, 0.18) } else { super::ui_style::card_bg() };
                                    v_flex().id(ElementId::Name(format!("dt-tool-{}", i).into())).gap_0().p_2().rounded(px(4.)).bg(bg)
                                        .child(Label::new(*name).text_xs().text_color(super::ui_style::text_c()))
                                        .child(Label::new(*cat).text_xs().text_color(super::ui_style::muted_c()))
                                        .on_click(cx.listener(move |v, _, window, cx| v.select_tool(tid, window, cx)))
                                }))),
                    )
                    .child(
                        v_flex().id("devtools-right").flex_1().min_w(px(420.)).gap_2()
                            .child(card("devtools-work-head").flex().flex_col().gap_1()
                                .child(Label::new(format!("{} · {}", cur_cat, cur_name)).text_lg().text_color(super::ui_style::text_c()))
                                .child(h_flex().gap_2().flex_wrap().items_center()
                                    .child(secondary_btn("dt-back-portal").label("← 返回宫格")
                                        .on_click(cx.listener(|v, _, _, cx| v.back_to_portal(cx))))
                                    .child(primary_btn("dt-run").label("执行").on_click(cx.listener(|v, _, _, cx| v.run(cx))))
                                    .child(secondary_btn("dt-example").label("填充示例").on_click(cx.listener(|v, _, _, cx| v.load_example(cx))))
                                    .child(secondary_btn("dt-copy").label("复制输出").on_click(cx.listener(|v, _, _, cx| v.copy_output(cx))))
                                    .child(secondary_btn("dt-swap").label("输入↔输出交换").on_click(cx.listener(|v, _, _, cx| v.swap(cx))))
                                    .child(secondary_btn("dt-clear").label("清空").on_click(cx.listener(|v, _, _, cx| v.clear_all(cx))))),
                            )
                            .child(card("devtools-input").flex().flex_col().gap_2()
                                .child(Label::new(self.ui.a_label).text_sm().text_color(super::ui_style::text_c()))
                                .when(show_a, |p| p.child(div().w_full().h(px(100.)).overflow_y_scrollbar()
                                    .child(Textarea::new(&self.input).h(px(100.)).w_full())))
                                .when(!show_a && !matches!(self.selected, "diff" | "regex" | "hmac" | "ws"), |p| p)
                                .when(self.selected == "diff" || self.selected == "regex" || self.selected == "hmac" || self.selected == "ws", |p| p
                                    .child(div().w_full().h(px(80.)).overflow_y_scrollbar()
                                        .child(Textarea::new(&self.input).h(px(80.)).w_full())))
                                .when(show_b, |p| p.child(
                                    v_flex().gap_1()
                                        .child(Label::new(self.ui.b_label).text_xs().text_color(super::ui_style::muted_c()))
                                        .child(div().w_full().h(px(72.)).overflow_y_scrollbar()
                                            .child(Textarea::new(&self.input_b).h(px(72.)).w_full())),
                                ))
                                .when(self.ui.show_choice1 || self.ui.show_choice2 || show_opt, |p| p
                                    .child(h_flex().gap_3().items_end().flex_wrap()
                                        .when(self.ui.show_choice1, |p2| p2.child(
                                            v_flex().gap_1()
                                                .child(Label::new(self.ui.label1).text_xs().text_color(super::ui_style::muted_c()))
                                                .child(self.choice1.as_ref().map(|d| d.element("dt-choice1", 220.).into_any_element()).unwrap_or_else(|| div().into_any_element())),
                                        ))
                                        .when(self.ui.show_choice2, |p2| p2.child(
                                            v_flex().gap_1()
                                                .child(Label::new(self.ui.label2).text_xs().text_color(super::ui_style::muted_c()))
                                                .child(self.choice2.as_ref().map(|d| d.element("dt-choice2", 160.).into_any_element()).unwrap_or_else(|| div().into_any_element())),
                                        ))
                                        .when(show_opt, |p2| p2.child(
                                            v_flex().gap_1()
                                                .child(Label::new(self.ui.opt_label).text_xs().text_color(super::ui_style::muted_c()))
                                                .child(Input::new(&self.option).w(px(260.))),
                                        ))))
                                .child(h_flex().gap_2().items_center().flex_wrap()
                                    .when(picker_btn_label.is_some(), |p| {
                                        let (label, action, dirs, filters, title) = picker_btn_label.unwrap();
                                        let id = format!("dt-pick-{}", action);
                                        p.child(secondary_btn(ElementId::Name(id.into())).label(label)
                                            .on_click(cx.listener(move |v, _, _, cx| {
                                                let f: Vec<&str> = filters.clone();
                                                v.open_picker_for(action, dirs, &f, title, cx);
                                            })))
                                    })
                                    .when(self.ui.flag_a.is_some(), |p| p.child(chip_btn("dt-flag-a", self.ui.flag_a.unwrap(), self.flag_a)
                                        .on_click(cx.listener(|v, _, _, cx| { v.flag_a = !v.flag_a; cx.notify(); }))))
                                    .when(self.ui.flag_b.is_some(), |p| p.child(chip_btn("dt-flag-b", self.ui.flag_b.unwrap(), self.flag_b)
                                        .on_click(cx.listener(|v, _, _, cx| { v.flag_b = !v.flag_b; cx.notify(); }))))
                                    .when(self.selected == "base64", |p| p.child(secondary_btn("dt-b64-save").xsmall().label("Base64 解码为文件")
                                        .on_click(cx.listener(|v, _, _, cx| v.save_base64_decoded(cx)))))
                                    .when(self.selected == "encrypt" && s1_now == "SM2", |p| p.child(secondary_btn("dt-sm2-gen").xsmall().label("生成 SM2 密钥对")
                                        .on_click(cx.listener(|v, _, _, cx| v.generate_sm2_keys(cx)))))
                                    .when(self.selected == "encrypt" && s1_now == "RSA", |p| p.child(secondary_btn("dt-rsa-gen").xsmall().label("生成 RSA 密钥对")
                                        .on_click(cx.listener(|v, _, _, cx| v.generate_rsa_keys(cx)))))),
                            )
                            .child(card("devtools-output").flex().flex_col().gap_2()
                                .child(h_flex().gap_2().items_center().justify_between()
                                    .child(Label::new(if self.output_error { "输出（错误）" } else { "输出区" })
                                        .text_sm().text_color(if self.output_error { super::ui_style::error_c() } else { super::ui_style::primary_c() }))
                                    .when(self.graphic.is_some(), |p| p.child(secondary_btn("dt-save-png").xsmall().label("保存 PNG")
                                        .on_click(cx.listener(|v, _, _, cx| v.save_graphic(cx))))))
                                .when(self.graphic.is_some(), |p| p.child(self.render_graphic().unwrap_or_else(|| div().into_any_element())))
                                .child(div().w_full().min_h(px(120.)).max_h(px(340.)).overflow_y_scrollbar().p_2()
                                    .rounded(px(4.)).bg(super::ui_style::surface_alt_c())
                                    .child(Label::new(if self.output.is_empty() { "（点击「执行」查看结果）".to_string() } else { self.output.clone() })
                                        .text_xs().text_color(if self.output_error { super::ui_style::error_c() } else { super::ui_style::code_fg_c() }))),
                            )
                            .child(Label::new("功能边界：二维码图片解析（需视觉解码库）不做假按钮；其余 38 项清单工具与 AES/DES/3DES/RC4/Rabbit/SM4/SM2/RSA 等算法均为真实实现。")
                                .text_xs().text_color(super::ui_style::muted_c())),
                    ),
            )
            .child(Label::new(status.clone()).text_xs().text_color(super::ui_style::muted_c()))
            .into_any_element();

        let root = if self.portal {
            v_flex().size_full().bg(super::ui_style::page_bg()).p_4().overflow_y_scrollbar()
                .child(portal)
                .child(Label::new(status).text_xs().text_color(super::ui_style::muted_c()))
                .into_any_element()
        } else {
            workspace
        };
        attach_file_picker(root, &self.picker, cx)
    }
}

#[cfg(test)]
mod view_tests {
    use super::*;

    #[test]
    fn dropdown_options_real_and_bounds() {
        let qr = tool_ui("qrcode");
        assert_eq!(qr.options1, vec!["L (7%)", "M (15%)", "Q (25%)", "H (30%)"]);
        let url = tool_ui("url");
        assert_eq!(url.options2, vec!["Component (%20)", "URI (保留结构字符)", "Form (空格→+)"]);
        let uni = tool_ui("unicode");
        assert_eq!(uni.options1.len(), 6);
        assert!(uni.options1.contains(&"HTML 实体编码") && uni.options1.contains(&"CSS 实体解码"));
        let bc = tool_ui("barcode");
        assert_eq!(bc.options1.len(), 9);
        assert!(bc.options1.contains(&"CODE128") && bc.options1.contains(&"UPC-A") && bc.options1.contains(&"Pharmacode"));
        let pin = tool_ui("pinyin");
        assert_eq!(pin.options2, vec!["空格", "逗号", "横线", "无分隔"]);
        let bconv = tool_ui("baseconv");
        assert_eq!(bconv.options1, vec!["2", "8", "10", "16", "32", "64"]);
        let comp = tool_ui("complement");
        assert_eq!(comp.options1, vec!["8", "16", "32", "64"]);
        let enc = tool_ui("encrypt");
        assert_eq!(enc.options1.len(), 13);
        assert!(!enc.options1.iter().any(|o| o.to_uppercase().contains("BCRYPT")), "边界：不伪造 Bcrypt");
        assert_eq!(enc.options2, vec!["加密", "解密"]);
        let sm = tool_ui("smpacket");
        assert_eq!(sm.options1.len(), 5);
        let openapi = tool_ui("openapi");
        assert_eq!(openapi.options1.len(), 4);
        let time = tool_ui("time");
        assert_eq!(time.options1, vec!["时间戳 → 日期", "日期 → 时间戳"]);
        let tc = tool_ui("timecalc");
        assert_eq!(tc.options1, vec!["日期加减", "日期间隔", "工作日计算"]);
        let text = tool_ui("text");
        assert!(text.options1.contains(&"逆序排序") && text.options1.contains(&"文本统计"));
        let serial = tool_ui("serial");
        assert_eq!(serial.options1.len(), 10);
        // 二维码容错默认 M（下拉列表下标 1），其余工具默认第一项由 recreate_dropdowns 处理
        let qr_opts: Vec<String> = qr.options1.iter().map(|s| s.to_string()).collect();
        assert_eq!(qr_opts[1], "M (15%)");
    }
}
