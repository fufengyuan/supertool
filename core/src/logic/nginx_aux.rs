//! nginx 周边基础设施文件（B-3）
//!
//! 生成配置会输出 `include mime.types;`（`nginx_generator.rs` 的 http 块默认指令），
//! 但此前部署链路从不铺设该文件。在全新 / 精简环境（自编译安装、Docker 空镜像）下，
//! nginx 会因找不到 `mime.types` 而 `nginx -t` 失败，进而触发部署回滚。
//!
//! 参考端通过解压 `conf.zip` 把 8 个基础设施文件铺到 nginx 目录
//! （nginxWebUI `ConfService.java:1019-1021`），本模块提供等价能力。
//!
//! 设计要点：
//! - **内嵌而非随包分发**：用 `include_str!` 编译进二进制，保持 CLI 独立可执行
//!   （与项目「CLI is fully standalone」原则一致，无需外部资源目录）。
//! - **不存在才写**：部署时逐文件判断，已存在则跳过，避免覆盖用户自定义内容
//!   （很多发行版的 mime.types 含本地扩充条目）。

/// nginx 周边基础设施文件：(文件名, 内容)
///
/// 与参考端 `conf.zip` 保持同一集合，便于行为对齐。
pub const NGINX_AUX_FILES: &[(&str, &str)] = &[
    ("mime.types", include_str!("../../assets/nginx/mime.types")),
    ("fastcgi.conf", include_str!("../../assets/nginx/fastcgi.conf")),
    (
        "fastcgi_params",
        include_str!("../../assets/nginx/fastcgi_params"),
    ),
    ("scgi_params", include_str!("../../assets/nginx/scgi_params")),
    ("uwsgi_params", include_str!("../../assets/nginx/uwsgi_params")),
    ("koi-utf", include_str!("../../assets/nginx/koi-utf")),
    ("koi-win", include_str!("../../assets/nginx/koi-win")),
    ("win-utf", include_str!("../../assets/nginx/win-utf")),
];

/// 生成「不存在才写」某个文件的 shell 片段。
///
/// 用 base64 传输内容，避免引号 / 换行 / 反斜杠带来的转义问题
/// （与部署链路写主配置、子文件的既有做法一致）。
///
/// `dest_path` 需已做过 shell 单引号转义。
pub fn write_if_absent_cmd(dest_path: &str, content: &str) -> String {
    use base64::Engine;
    let encoded = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, content);
    // [ -f ] 判断已存在则跳过；不存在则 base64 解码写入
    format!(
        "[ -f '{p}' ] || printf '%s' '{c}' | base64 -d > '{p}' 2>&1",
        p = dest_path,
        c = encoded
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_aux_files_present_and_non_empty() {
        assert_eq!(NGINX_AUX_FILES.len(), 8, "应与参考端 conf.zip 的 8 个文件一致");
        for (name, content) in NGINX_AUX_FILES {
            assert!(!content.is_empty(), "{} 内容为空", name);
            assert!(content.len() > 100, "{} 内容异常短", name);
        }
    }

    #[test]
    fn test_mime_types_is_valid_types_block() {
        let mime = NGINX_AUX_FILES
            .iter()
            .find(|(n, _)| *n == "mime.types")
            .map(|(_, c)| *c)
            .expect("应包含 mime.types");
        assert!(
            mime.contains("types {") && mime.contains("}"),
            "mime.types 应是完整的 types 块"
        );
        assert!(mime.contains("text/html"), "mime.types 应含常见类型映射");
    }

    #[test]
    fn test_write_if_absent_skips_existing() {
        let cmd = write_if_absent_cmd("/etc/nginx/mime.types", "types { }");
        assert!(cmd.starts_with("[ -f '/etc/nginx/mime.types' ] ||"), "必须先判断存在性");
        assert!(cmd.contains("base64 -d"), "内容应经 base64 解码写入");
    }
}
