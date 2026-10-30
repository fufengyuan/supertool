pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace("'", "'\\''"))
}

/// 检测高危命令 —— **实现已下沉 core**（`logic::ssh_guard`），
/// 这里只是薄委托：CLI / MCP / Web / Tauri 必须用**同一份判据**，
/// 否则又会出现"CLI 拦、Web 不拦"的分叉（2026-10-15 实测发现）。
pub fn is_dangerous_command(cmd: &str) -> bool {
    supertool_core::logic::ssh_guard::is_dangerous_command(cmd)
}

/// 命中黑名单时的**可执行替代写法**（同样下沉 core，三端共用一份）。
/// 只拦不给路会让调用方改写成等价的危险命令，见 core 侧说明。
pub fn danger_hint(cmd: &str) -> Option<&'static str> {
    supertool_core::logic::ssh_guard::danger_hint(cmd)
}

pub fn format_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{}B", bytes)
    } else if bytes < 1024 * 1024 {
        format!("{:.1}K", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1}M", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.1}G", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

pub fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    // Simple base64 decoder (standard + URL-safe)
    let table = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut result = Vec::new();
    let mut buf = [0u8; 4];
    let mut idx = 0;
    for c in input.bytes() {
        if c == b'=' || c == b'\n' || c == b'\r' || c == b' ' {
            continue;
        }
        let pos = table
            .iter()
            .position(|&b| b == c)
            .ok_or_else(|| "Invalid base64".to_string())?;
        buf[idx] = pos as u8;
        idx += 1;
        if idx == 4 {
            result.push((buf[0] << 2) | (buf[1] >> 4));
            if buf[2] < 64 {
                result.push((buf[1] << 4) | (buf[2] >> 2));
            }
            if buf[3] < 64 {
                result.push((buf[2] << 6) | buf[3]);
            }
            idx = 0;
        }
    }
    Ok(result)
}

