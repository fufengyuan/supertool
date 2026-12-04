//! LocalSend 协议 v2.2 数据结构定义。
//!
//! 参考规范：<https://github.com/localsend/protocol>（v2.2，README 里是当前版本）
//!
//! ## 为什么单独一个文件
//!
//! 协议结构（字段名、可空性、枚举值）必须与官方严格一致，任何拼写差异都会导致
//! 手机端 App 解析失败。把它独立出来便于对照规范和写序列化测试。
//!
//! ## 关键约定（容易踩坑）
//!
//! - 字段名是 **camelCase**（`deviceModel` / `fileType` / `sessionId`），
//!   不是 Rust 惯用的 snake_case —— 必须 `#[serde(rename_all = "camelCase")]`。
//! - `deviceType` 是 `mobile | desktop | web | headless | server`，可空。
//! - `fileType` 是 **MIME 类型**（`image/jpeg`），v1 里是简写（`image`），
//!   收到时两种都要容忍（手机端不同版本行为不一）。
//! - `version` 是 `"major.minor"` 字符串（如 `"2.0"`），不是数字。
//! - `fingerprint` 只在 HTTP 模式下用于区分自己，HTTPS 模式下是证书哈希。

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// LocalSend 默认组播地址（官方文档：用 224.0.0.0/24 因为部分 Android 拒绝其他组）
pub const MULTICAST_ADDR: &str = "224.0.0.167";
/// 默认端口（UDP 发现 + HTTP 传输共用）
pub const DEFAULT_PORT: u16 = 53317;
/// 我们宣告的协议版本（与官方当前主版本一致）
pub const PROTOCOL_VERSION: &str = "2.0";

/// 设备类型（协议里的 `deviceType`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceType {
    Mobile,
    Desktop,
    Web,
    Headless,
    Server,
}

/// 传输协议（`protocol` 字段）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TransferProtocol {
    Http,
    Https,
}

impl Default for TransferProtocol {
    fn default() -> Self {
        Self::Http
    }
}

/// 设备信息（用于宣告与 register）。
///
/// 这个结构同时用在三处：UDP 组播的 announce、`/register` 请求体、HTTP 响应。
/// 官方文档里三处字段基本一致，只是 `announce` 字段只在 UDP 里有意义。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    /// 设备显示名（如 "Nice Orange"）
    pub alias: String,
    /// 协议版本 "2.0"
    #[serde(default = "default_version")]
    pub version: String,
    /// 设备型号，可空
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_model: Option<String>,
    /// 设备类型，可空
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_type: Option<DeviceType>,
    /// 指纹（区分自己用）
    pub fingerprint: String,
    /// HTTP 端口（默认 53317）
    #[serde(default = "default_port")]
    pub port: u16,
    /// http 或 https
    #[serde(default)]
    pub protocol: TransferProtocol,
    /// 是否开启下载 API（5.2/5.3），默认 false
    #[serde(default)]
    pub download: bool,
    /// ★ 仅 UDP 组播用：true = 我是来宣告的，请回复我；false = 这是我的回应
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub announce: Option<bool>,
}

fn default_version() -> String {
    PROTOCOL_VERSION.to_string()
}

fn default_port() -> u16 {
    DEFAULT_PORT
}

impl DeviceInfo {
    /// 构造本机宣告信息。
    pub fn new_local(alias: String, fingerprint: String, port: u16) -> Self {
        Self {
            alias,
            version: PROTOCOL_VERSION.to_string(),
            device_model: None,
            device_type: Some(DeviceType::Desktop),
            fingerprint,
            port,
            protocol: TransferProtocol::Http,
            download: false,
            announce: Some(true),
        }
    }

    /// 是否为"请求回应"的宣告（收到后应回复 register）。
    pub fn is_announcement(&self) -> bool {
        self.announce.unwrap_or(false)
    }
}

/// `/prepare-upload` 请求体。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrepareUploadRequest {
    pub info: DeviceInfo,
    /// 文件元数据，key 是文件 ID
    pub files: HashMap<String, FileMetadata>,
}

/// 单个文件的元数据。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileMetadata {
    pub id: String,
    pub file_name: String,
    /// 字节数
    pub size: u64,
    /// MIME 类型（v2）或简写（v1），保持 String 宽松兼容
    #[serde(default)]
    pub file_type: String,
    /// SHA-256，可空
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// 预览图（base64），可空；我们忽略它（体积大且非必需）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
}

/// `/prepare-upload` 成功响应。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrepareUploadResponse {
    pub session_id: String,
    /// 每个文件的 token，key 是文件 ID
    pub files: HashMap<String, String>,
}

/// 错误响应体（部分客户端会读 message）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorResponse {
    pub message: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ★ 协议字段名必须是 camelCase —— 写错一个字母手机就解析不了。
    #[test]
    fn device_info_serializes_with_camel_case() {
        let info = DeviceInfo::new_local("MyPC".into(), "fp123".into(), DEFAULT_PORT);
        let json = serde_json::to_value(&info).expect("serialize");

        assert_eq!(json["alias"], "MyPC");
        assert_eq!(json["version"], "2.0");
        assert_eq!(json["deviceType"], "desktop", "必须是 deviceType 不是 device_type");
        assert_eq!(json["fingerprint"], "fp123");
        assert_eq!(json["port"], DEFAULT_PORT);
        assert_eq!(json["protocol"], "http");
        assert_eq!(json["announce"], true);
        // 可空字段不输出
        assert!(json.get("deviceModel").is_none(), "deviceModel 为 None 时不应出现");
    }

    /// 兼容 v1 的简写 fileType（"image"）与 v2 的 MIME（"image/jpeg"）。
    #[test]
    fn file_metadata_accepts_both_file_type_styles() {
        let v1 = r#"{"id":"a","fileName":"x.png","size":10,"fileType":"image"}"#;
        let v2 = r#"{"id":"a","fileName":"x.png","size":10,"fileType":"image/jpeg"}"#;

        let m1: FileMetadata = serde_json::from_str(v1).expect("v1 简写应可解析");
        let m2: FileMetadata = serde_json::from_str(v2).expect("v2 MIME 应可解析");
        assert_eq!(m1.file_type, "image");
        assert_eq!(m2.file_type, "image/jpeg");
    }

    /// 解析真实的手机端 announce 报文（字段齐全）。
    #[test]
    fn parses_realistic_announcement() {
        let raw = r#"{
            "alias": "Pixel 8",
            "version": "2.0",
            "deviceModel": "Google Pixel 8",
            "deviceType": "mobile",
            "fingerprint": "abc123",
            "port": 53317,
            "protocol": "http",
            "download": false,
            "announce": true
        }"#;
        let info: DeviceInfo = serde_json::from_str(raw).expect("应能解析");
        assert_eq!(info.alias, "Pixel 8");
        assert_eq!(info.device_type, Some(DeviceType::Mobile));
        assert!(info.is_announcement());
    }

    /// 最小报文（只有必填字段）也要能解析 —— 不同客户端精简程度不同。
    #[test]
    fn parses_minimal_announcement() {
        let raw = r#"{"alias":"X","fingerprint":"f","announce":true}"#;
        let info: DeviceInfo = serde_json::from_str(raw).expect("必填字段即可解析");
        assert_eq!(info.version, PROTOCOL_VERSION, "缺 version 应用默认值");
        assert_eq!(info.port, DEFAULT_PORT, "缺 port 应用默认值");
    }

    /// prepare-upload 请求的往返序列化。
    #[test]
    fn prepare_upload_round_trip() {
        let raw = r#"{
            "info": {"alias":"PC","version":"2.0","fingerprint":"f","port":53317,"protocol":"http"},
            "files": {
                "f1": {"id":"f1","fileName":"a.jpg","size":1024,"fileType":"image/jpeg"}
            }
        }"#;
        let req: PrepareUploadRequest = serde_json::from_str(raw).expect("解析");
        assert_eq!(req.files.len(), 1);
        assert_eq!(req.files["f1"].file_name, "a.jpg");

        let back = serde_json::to_value(&req).expect("序列化");
        assert!(back["files"]["f1"]["fileName"].is_string(), "必须保持 camelCase");
    }

    /// 响应体字段名。
    #[test]
    fn prepare_upload_response_uses_session_id() {
        let mut files = HashMap::new();
        files.insert("f1".to_string(), "tok1".to_string());
        let resp = PrepareUploadResponse {
            session_id: "sess1".into(),
            files,
        };
        let json = serde_json::to_value(&resp).expect("序列化");
        assert_eq!(json["sessionId"], "sess1", "必须是 sessionId");
        assert_eq!(json["files"]["f1"], "tok1");
    }
}
