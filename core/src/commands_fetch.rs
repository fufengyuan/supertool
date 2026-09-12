//! fetch 命令层下沉：fetch_page_content（reqwest 抓取 + SSRF 防护）。
//!
//! 自 `tauri/src/commands/fetch.rs` 下沉，业务逻辑逐字搬运，SSRF 防护逐字节保留
//! （防内网/回环/云元数据，这是安全关键）。桌面端 IPC 契约（命令名 / 参数名 /
//! 参数序 / 返回值）逐字节不变。
//!
//! ## 与桌面端的差异
//! - `validate_fetch_url` 为 pub：tauri 侧 `fetch_page_content_js`（WebView 渲染版）
//!   仍需复用同一套 SSRF 校验（防止 WebView 入口被用于探测内网/回环/云元数据）。
//! - `fetch_page_content_js` / `fetch_rendered_html` / `eval_js_string` 依赖
//!   tauri::WebviewWindow（GUI 专用），不下沉，保留在 tauri 薄壳。

use url::Url;

/// 校验抓取 URL：仅允许公网 http/https（reqwest 主路径与 WebView 次路径共用，
/// 防止任一入口被用于探测内网/回环/云元数据服务）
pub fn validate_fetch_url(url: &str) -> Result<(), String> {
    let parsed = Url::parse(url).map_err(|e| format!("无效的 URL: {}", e))?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err("仅支持 http/https 协议".into());
    }
    if let Some(host) = parsed.host() {
        if is_blocked_host(&host) {
            return Err(format!("不支持抓取内网/回环地址（{}）", host));
        }
    }
    Ok(())
}

pub async fn fetch_page_content_core(url: String) -> Result<String, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        // 禁用自动重定向：手动逐跳跟随并重新校验（防 302 跳转绕过 SSRF 拦截到内网/元数据端点）
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
        .build()
        .map_err(|e| format!("创建 HTTP 客户端失败: {}", e))?;

    let mut current = url;
    for _ in 0..5 {
        validate_fetch_url(&current)?;
        let response = client
            .get(&current)
            .send()
            .await
            .map_err(|e| format!("请求失败: {}", e))?;

        // 302/301 重定向：仅跳转状态码才解析 Location 进入下一跳（每跳重新校验目标地址）
        if response.status().is_redirection() {
            if let Some(loc) = response.headers().get(reqwest::header::LOCATION) {
                let loc_str = loc.to_str().map_err(|e| format!("无效的重定向地址: {}", e))?;
                if !loc_str.trim().is_empty() {
                    current = response
                        .url()
                        .join(loc_str)
                        .map_err(|e| format!("解析重定向地址失败: {}", e))?
                        .to_string();
                    continue;
                }
            }
        }

        let text = response.text().await.map_err(|e| format!("读取响应失败: {}", e))?;
        return Ok(text);
    }
    Err("重定向次数过多（超过 5 次）".into())
}

/// IPv4 私网/回环/链路本地/CGNAT 段判定（IPv4 直连与 IPv4-mapped IPv6 共用）
pub(crate) fn is_blocked_v4(o: [u8; 4]) -> bool {
    if o[0] == 127 || o[0] == 0 {
        return true; // 回环 + 未指定
    }
    // 私网：10/8、172.16/12、192.168/16；链路本地：169.254/16；
    // CGNAT 共享地址段 100.64/10（阿里云元数据端点 100.100.100.200 在此）
    o[0] == 10
        || (o[0] == 172 && (16..=31).contains(&o[1]))
        || (o[0] == 192 && o[1] == 168)
        || (o[0] == 169 && o[1] == 254)
        || (o[0] == 100 && (64..=127).contains(&o[1]))
}

/// 拒绝回环/私网/链路本地/CGNAT 地址（防 SSRF 类：恶意 URL 触发本地服务或云元数据端点）。
/// 接收 `Url::host()` 的 `Host<&str>` 枚举（注意：host_str() 对 IPv6 返回带方括号的
/// 字符串 "[::1]"，直接 parse<IpAddr> 会失败导致绕过——必须用 Host 枚举匹配）。
/// 注：仅拦截字面 IP/localhost；域名 DNS 重绑定到内网无法静态识别，属已知局限。
pub(crate) fn is_blocked_host(host: &url::Host<&str>) -> bool {
    match host {
        url::Host::Domain(domain) => {
            let h = domain.to_lowercase();
            h == "localhost" || h.ends_with(".localhost")
        }
        url::Host::Ipv4(v4) => is_blocked_v4(v4.octets()),
        url::Host::Ipv6(v6) => {
            // IPv4-mapped IPv6（::ffff:10.0.0.1 等）按 V4 判定，防绕过
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_blocked_v4(v4.octets());
            }
            // IPv4-compatible IPv6（::127.0.0.1 等，前 6 段全 0）同样按 V4 判定
            let seg = v6.segments();
            if seg[0] == 0 && seg[1] == 0 && seg[2] == 0 && seg[3] == 0 && seg[4] == 0 && seg[5] == 0 {
                let v4 = [
                    (seg[6] >> 8) as u8,
                    (seg[6] & 0xff) as u8,
                    (seg[7] >> 8) as u8,
                    (seg[7] & 0xff) as u8,
                ];
                return is_blocked_v4(v4);
            }
            if v6.is_loopback() || v6.is_unspecified() {
                return true;
            }
            // ULA fc00::/7；链路本地 fe80::/10；site-local fec0::/10（已废弃，顺带拦截）
            (0xfc00..=0xfdff).contains(&seg[0])
                || (0xfe80..=0xfebf).contains(&seg[0])
                || (0xfec0..=0xfeff).contains(&seg[0])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_rejects_internal_hosts() {
        // IPv4 私网/回环/链路本地/CGNAT
        for u in [
            "http://127.0.0.1:8080/",
            "http://localhost/",
            "http://10.0.0.1/",
            "http://172.16.0.1/",
            "http://192.168.1.1/",
            "http://169.254.169.254/latest/meta-data/",
            "http://100.100.100.200/",   // 阿里云元数据
            "http://100.64.0.1/",        // CGNAT 段起点
            "http://100.127.255.255/",   // CGNAT 段终点
            // IPv6 回环/私网/mapped/compatible
            "http://[::1]/",
            "http://[::ffff:127.0.0.1]/",
            "http://[::ffff:10.0.0.1]/",
            "http://[::127.0.0.1]/",
            "http://[fd00::1]/",
            "http://[fe80::1]/",
            "http://[fec0::1]/",  // site-local（已废弃）
        ] {
            assert!(validate_fetch_url(u).is_err(), "应拦截: {}", u);
        }
    }

    #[test]
    fn validate_allows_public_hosts() {
        for u in [
            "https://example.com/",
            "http://8.8.8.8/",
            "http://114.114.114.114/",
            "https://opendocs.alipay.com/pre-open/07wrzc",
            "http://172.32.0.1/",   // 私网段外
            "http://100.128.0.1/",  // CGNAT 段外
            "http://169.255.0.1/",  // 链路本地段外
            // 公网 IPv6（防新分支过度拦截回归）
            "http://[2606:4700::1111]/",
            "http://[::ffff:8.8.8.8]/",
        ] {
            assert!(validate_fetch_url(u).is_ok(), "应放行: {}", u);
        }
    }

    #[test]
    fn validate_rejects_bad_scheme() {
        assert!(validate_fetch_url("file:///etc/passwd").is_err());
        assert!(validate_fetch_url("ftp://example.com/").is_err());
        assert!(validate_fetch_url("javascript:alert(1)").is_err());
    }
}