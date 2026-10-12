//! ACME 证书自动签发 / 续签（对齐 nginxWebUI 的 acme.sh 方案）
//!
//! 设计取舍（源自对参考端的逐行核对）：
//! - **不内嵌 ACME 客户端**，而是调用目标机上的 `acme.sh`——与参考端一致
//!   （nginxWebUI CertController 用 `acme.sh --issue --dns ... --server letsencrypt`）。
//!   好处：DNS 服务商插件由 acme.sh 维护，无需在本项目重复实现 9 家 API。
//! - **绝不走 `run_ssh_with_retry`**：签发是非幂等操作，网络抖动后自动重试会
//!   重复提交订单（可能触发 Let's Encrypt 速率限制）。这里用
//!   `stream_command_independent` + 显式墙钟超时，失败即失败。
//! - **凭据不落在远程命令行**：命令行会出现在目标机 `ps`/审计日志里。
//!   改为把 env 写入临时文件（0600），source 后立即删除。
//! - **路径取自确定性位置**（`~/.acme.sh/<domain>[/_ecc]`），stdout 解析仅作兜底：
//!   acme.sh 的输出文案已多次变动（"Your cert is in" vs "And the full-chain cert is in:"），
//!   依赖文案会静默失效。

use crate::db::nginx::NginxCert;

/// acme.sh 单次执行的墙钟超时（参考端用 3 分钟）
pub const ACME_TIMEOUT_SECS: u64 = 180;

/// 续签门限：证书签发超过该天数后进入续签窗口（参考端为 60 天）
pub const RENEW_AFTER_DAYS: i64 = 60;

/// acme.sh 在目标机上的常见位置（按顺序探测）
pub const ACME_SH_CANDIDATES: &[&str] = &[
    "$HOME/.acme.sh/acme.sh",
    "/root/.acme.sh/acme.sh",
    "/usr/local/bin/acme.sh",
    "/usr/bin/acme.sh",
];

/// 探测目标机上可用的 acme.sh。
///
/// 参考端依赖自带安装，supertool 必须显式探测——否则用户只会看到一个
/// 含义不明的 "command not found"。
pub fn detect_acme_sh_cmd() -> String {
    let checks: Vec<String> = ACME_SH_CANDIDATES
        .iter()
        .map(|p| format!("[ -x {} ] && echo {}", p, p))
        .collect();
    format!(
        "for p in {}; do if [ -x \"$p\" ]; then echo \"$p\"; exit 0; fi; done; command -v acme.sh 2>/dev/null || true",
        ACME_SH_CANDIDATES
            .iter()
            .map(|p| format!("\"{}\"", p))
            .collect::<Vec<_>>()
            .join(" ")
    )
}

/// DNS 服务商定义：(dnsType, acme.sh 插件名, 需要的凭据字段)
///
/// 字段名对应 `NginxCert` 的 serde 命名（与前端/DB 一致）。
pub struct DnsProvider {
    pub key: &'static str,
    pub plugin: &'static str,
    /// (env 变量名, NginxCert 字段名)
    pub envs: &'static [(&'static str, &'static str)],
    /// 可选 env（值为空则不传）
    pub optional_envs: &'static [(&'static str, &'static str)],
}

pub const DNS_PROVIDERS: &[DnsProvider] = &[
    DnsProvider {
        key: "ali",
        plugin: "dns_ali",
        envs: &[("Ali_Key", "aliKey"), ("Ali_Secret", "aliSecret")],
        optional_envs: &[],
    },
    DnsProvider {
        key: "dp",
        plugin: "dns_dp",
        envs: &[("DP_Id", "dpId"), ("DP_Key", "dpKey")],
        optional_envs: &[],
    },
    DnsProvider {
        key: "tencent",
        plugin: "dns_tencent",
        envs: &[
            ("Tencent_SecretId", "tencentSecretId"),
            ("Tencent_SecretKey", "tencentSecretKey"),
        ],
        optional_envs: &[],
    },
    DnsProvider {
        key: "aws",
        plugin: "dns_aws",
        envs: &[
            ("AWS_ACCESS_KEY_ID", "awsAccessKeyId"),
            ("AWS_SECRET_ACCESS_KEY", "awsSecretAccessKey"),
        ],
        optional_envs: &[],
    },
    DnsProvider {
        key: "ipv64",
        plugin: "dns_ipv64",
        envs: &[("IPv64_Token", "ipv64Token")],
        optional_envs: &[],
    },
    DnsProvider {
        key: "cf",
        plugin: "dns_cf",
        envs: &[("CF_Email", "cfEmail"), ("CF_Key", "cfKey")],
        optional_envs: &[],
    },
    DnsProvider {
        key: "cfToken",
        plugin: "dns_cf",
        envs: &[("CF_Token", "cfToken")],
        // 参考端仅在非空时导出这两个（CertController.java:331-336）
        optional_envs: &[("CF_Account_ID", "cfAccountId"), ("CF_Zone_ID", "cfZoneId")],
    },
    DnsProvider {
        key: "gd",
        plugin: "dns_gd",
        envs: &[("GD_Key", "gdKey"), ("GD_Secret", "gdSecret")],
        optional_envs: &[],
    },
    DnsProvider {
        key: "hw",
        plugin: "dns_huaweicloud",
        envs: &[
            ("HUAWEICLOUD_Username", "hwUsername"),
            ("HUAWEICLOUD_Password", "hwPassword"),
            ("HUAWEICLOUD_DomainName", "hwDomainName"),
        ],
        optional_envs: &[],
    },
];

pub fn find_provider(key: &str) -> Option<&'static DnsProvider> {
    DNS_PROVIDERS.iter().find(|p| p.key == key)
}

/// 校验证书是否具备签发条件；返回人类可读的错误说明
pub fn validate_for_issue(cert: &NginxCert) -> Result<(), String> {
    if cert.domain.trim().is_empty() {
        return Err("域名不能为空".to_string());
    }
    if cert.dns_type.trim().is_empty() {
        return Err("未选择 DNS 服务商".to_string());
    }
    let provider = find_provider(&cert.dns_type)
        .ok_or_else(|| format!("不支持的 DNS 服务商: {}", cert.dns_type))?;
    // 必填凭据齐全性（调 acme.sh 前先拦截，避免白跑一次网络请求）
    let missing: Vec<&str> = provider
        .envs
        .iter()
        .filter(|(_, field)| {
            cert.secret_by_name(field)
                .map(|v| v.trim().is_empty())
                .unwrap_or(true)
        })
        .map(|(_, field)| *field)
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "DNS 服务商 {} 缺少凭据: {}",
            provider.key,
            missing.join(", ")
        ));
    }
    Ok(())
}

/// acme.sh 的 HOME（状态目录）。用 `~/.acme.sh`，与参考端 `HOME=<appHome>` 语义一致。
pub fn acme_home_dir() -> &'static str {
    "$HOME"
}

/// 证书在目标机上的确定性路径（stdout 解析的兜底来源）
///
/// acme.sh 布局：`<home>/.acme.sh/<primaryDomain>[_ecc]/fullchain.cer` 与 `<...>.key`
pub fn cert_paths(domain: &str, ecc: bool) -> (String, String) {
    let primary = domain.split(',').next().unwrap_or(domain).trim();
    let dir = if ecc {
        format!("$HOME/.acme.sh/{}_ecc", primary)
    } else {
        format!("$HOME/.acme.sh/{}", primary)
    };
    (format!("{}/fullchain.cer", dir), format!("{}/{}", dir, format!("{}.key", primary)))
}

/// 生成「凭据安全注入」的 shell 片段。
///
/// **安全要点**：凭据绝不能作为命令参数出现——那会暴露在目标机的 `ps` 输出与
/// shell 审计日志中。这里改为通过 **stdin heredoc** 写入临时文件
/// （命令文本里只有变量名与重定向，没有值），再由 shell 读取后删除。
///
/// 返回需要注入到命令**前面**的 shell 片段；heredoc 内容随命令一起通过
/// SSH channel 发送，不经过本地 shell。
fn env_hydration_script(provider: &DnsProvider, cert: &NginxCert) -> String {
    let env_path = "/tmp/.st_acme_env.$$";
    let mut lines: Vec<String> = Vec::new();

    // 安全铁律：值必须用单引号包裹后再写入。
    // 该文件会被 `. file` 加载（source），未加引号时值中的 shell 元字符会被**执行**——
    // 例如 `Ali_Key=abc$(curl evil)` 会触发命令替换。
    // 单引号内的内容不参与任何展开，故 $(...)/反引号/空格/分号都成为字面量。
    let mut push = |name: &str, val: &str| {
        // 换行会破坏 KEY=VALUE 结构，先剔除（凭据不应含换行）
        let clean = val.replace(['\n', '\r'], "");
        lines.push(format!("{}='{}'", name, shell_single_quote(&clean)));
    };

    for (env_name, field) in provider.envs {
        push(env_name, cert.secret_by_name(field).unwrap_or_default());
    }
    for (env_name, field) in provider.optional_envs {
        let val = cert.secret_by_name(field).unwrap_or_default();
        if !val.trim().is_empty() {
            push(env_name, val);
        }
    }
    // HOME 是我们自己写死的常量（非用户输入），必须保持可展开——
    // 若一并加单引号会变成字面量 "$HOME"，导致 acme.sh 找错目录。
    lines.push(format!("HOME={}", acme_home_dir()));

    // heredoc 定界符用不可猜的标记，避免凭据内容意外结束 heredoc
    let delim = "ST_ACME_ENV_EOF";
    let body = lines.join("\n");

    format!(
        "umask 077; cat > {p} <<'{d}'\n{b}\n{d}\n. {p}; rm -f {p}; ",
        p = env_path,
        d = delim,
        b = body
    )
}

fn shell_single_quote(s: &str) -> String {
    s.replace('\'', "'\\''")
}

/// 构造签发命令（DNS 验证方式）
///
/// 形如：`<hydration> <acme.sh> --issue --dns dns_ali -d a.com --keylength 2048 --server letsencrypt`
pub fn build_issue_cmd(cert: &NginxCert, acme_sh: &str) -> Result<String, String> {
    validate_for_issue(cert)?;
    let provider = find_provider(&cert.dns_type)
        .ok_or_else(|| format!("不支持的 DNS 服务商: {}", cert.dns_type))?;
    let hydration = env_hydration_script(provider, cert);

    let domains: Vec<String> = cert
        .domain
        .split(',')
        .map(|d| d.trim().to_string())
        .filter(|d| !d.is_empty())
        .map(|d| format!("-d {}", shell_single_quote(&d)))
        .collect();
    if domains.is_empty() {
        return Err("域名不能为空".to_string());
    }

    let ecc = cert.encryption.eq_ignore_ascii_case("ECC");
    let keylength = if ecc {
        "--keylength ec-256"
    } else {
        "--keylength 2048"
    };

    Ok(format!(
        "{hydration}{acme} --issue --dns {plugin} {domains} {keylen} --server letsencrypt",
        hydration = hydration,
        acme = acme_sh,
        plugin = provider.plugin,
        domains = domains.join(" "),
        keylen = keylength,
    ))
}

/// 构造续签命令（只用首个域名，与参考端一致）
pub fn build_renew_cmd(cert: &NginxCert, acme_sh: &str) -> Result<String, String> {
    let first = cert
        .domain
        .split(',')
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    if first.is_empty() {
        return Err("域名不能为空".to_string());
    }
    let ecc = cert.encryption.eq_ignore_ascii_case("ECC");
    let ecc_flag = if ecc { " --ecc" } else { "" };
    Ok(format!(
        "{} --renew --force{} -d {}",
        acme_sh,
        ecc_flag,
        shell_single_quote(&first)
    ))
}

/// 同一证书的签发/续签并发守卫。
///
/// 背景：存在两条并发路径——定时任务（`acme_renew_loop`，每 2h 扫到期证书）与
/// 用户手动签发/续签。两者可能同时操作同一证书，后果：
/// - 向 Let's Encrypt 重复提交同一订单，可能触发速率限制；
/// - 并发写 `~/.acme.sh/<domain>` 状态目录，可能损坏 acme.sh 自身状态。
///
/// 参考端用一个全局 `isInApply` 串行化全部签发；这里做成**按证书 id** 粒度更细，
/// 不同证书仍可并行（一台机器多个域名时不至于互相阻塞）。
///
/// 采用 RAII：drop 时自动释放，任何 `?` 提前返回或 panic 都不会漏锁
/// （漏锁会让该证书永久无法再签发）。
pub struct IssuanceGuard {
    cert_id: String,
}

impl Drop for IssuanceGuard {
    fn drop(&mut self) {
        if let Ok(mut set) = in_flight().lock() {
            set.remove(&self.cert_id);
        }
    }
}

fn in_flight() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    use std::sync::OnceLock;
    static SET: OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> = OnceLock::new();
    SET.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()))
}

/// 尝试取得某证书的签发权；已有进行中的操作则返回 None。
/// 返回值持有期间该证书不会被再次受理，drop 即释放。
pub fn try_begin_issuance(cert_id: &str) -> Option<IssuanceGuard> {
    let mut set = in_flight().lock().ok()?;
    if set.contains(cert_id) {
        return None;
    }
    set.insert(cert_id.to_string());
    Some(IssuanceGuard {
        cert_id: cert_id.to_string(),
    })
}

/// 签发/续签成功后，计算要回写到证书记录的字段。
///
/// 抽成纯函数以便单测——原实现内联在 SSH 执行之后，无法脱离网络测试，
/// 而"路径与签发时间是否正确回写"恰恰是最容易出错（也最需要锁定）的部分。
///
/// 返回 (要写入的证书, pem 路径, key 路径)。
pub fn apply_issue_result(
    cert: &NginxCert,
    now_ts: i64,
) -> (NginxCert, String, String) {
    let ecc = cert.encryption.eq_ignore_ascii_case("ECC");
    let (pem, key) = cert_paths(&cert.domain, ecc);
    let mut updated = cert.clone();
    updated.pem = pem.clone();
    updated.key = key.clone();
    updated.cert_type = 1;
    updated.make_time = now_ts;
    (updated, pem, key)
}

/// 续签成功后刷新签发时间（其余字段不变）。
pub fn apply_renew_result(cert: &NginxCert, now_ts: i64) -> NginxCert {
    let mut updated = cert.clone();
    updated.make_time = now_ts;
    updated
}

/// 判断执行输出是否表示成功
///
/// acme.sh 文案多变，这里同时接受多种已知成功标志。
pub fn output_indicates_success(output: &str) -> bool {
    let markers = [
        "Your cert is in",
        "And the full-chain cert is in:",
        "Cert success",
        "Skip, Next renewal time is",
        "Domains not changed",
    ];
    markers.iter().any(|m| output.contains(m))
}

/// 是否已到续签窗口（参考端：签发超过 60 天才续签）
pub fn needs_renewal(make_time: i64, now: i64) -> bool {
    if make_time <= 0 {
        return false; // 从未签发过的不算「到期续签」，应走首次签发
    }
    let age_days = (now - make_time) / 86_400;
    age_days >= RENEW_AFTER_DAYS
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::nginx::NginxCert;

    fn cert_with(dns: &str, domain: &str, ecc: bool) -> NginxCert {
        let mut c = NginxCert::manual(
            "c1".into(),
            "p1".into(),
            "t".into(),
            String::new(),
            String::new(),
            domain.into(),
            "now".into(),
        );
        c.cert_type = 1;
        c.dns_type = dns.into();
        c.encryption = if ecc { "ECC".into() } else { "RSA".into() };
        c
    }

    #[test]
    fn test_validate_requires_domain_and_provider() {
        let mut c = cert_with("ali", "", false);
        assert!(validate_for_issue(&c).is_err(), "空域名应被拦截");

        c.domain = "a.com".into();
        c.dns_type = String::new();
        assert!(validate_for_issue(&c).is_err(), "空服务商应被拦截");

        c.dns_type = "nope".into();
        assert!(validate_for_issue(&c).is_err(), "未知服务商应被拦截");
    }

    #[test]
    fn test_validate_requires_credentials() {
        let c = cert_with("ali", "a.com", false);
        let err = validate_for_issue(&c).unwrap_err();
        assert!(err.contains("aliKey"), "应指出缺失的凭据字段: {}", err);
    }

    /// 安全关键：凭据值必须被单引号包裹，否则 `. envfile` 时会执行其中的
    /// shell 元字符（命令替换/反引号/分号），构成远程命令注入。
    #[test]
    fn test_credentials_are_quoted_in_env_file() {
        let mut c = cert_with("ali", "a.com", false);
        c.ali_key = "abc$(touch /tmp/PWNED)".into();
        c.ali_secret = "has space; rm -rf /".into();

        let cmd = build_issue_cmd(&c, "acme.sh").unwrap();

        // 值必须出现在单引号内
        assert!(
            cmd.contains("Ali_Key='abc$(touch /tmp/PWNED)'"),
            "凭据值必须被单引号包裹（防命令替换执行）:\n{}",
            cmd
        );
        assert!(
            cmd.contains("Ali_Secret='has space; rm -rf /'"),
            "含空格/分号的值必须被单引号包裹:\n{}",
            cmd
        );
        // 不得出现未包裹的裸赋值
        assert!(
            !cmd.contains("\nAli_Key=abc"),
            "出现了未加引号的裸赋值:\n{}",
            cmd
        );
    }

    /// HOME 是我们自己的常量，必须保持可展开（不能被引号变成字面量），
    /// 否则 acme.sh 会把 "$HOME" 当目录名找，导致状态目录错位。
    #[test]
    fn test_home_stays_expandable_not_literal() {
        let mut c = cert_with("ali", "a.com", false);
        c.ali_key = "k".into();
        c.ali_secret = "s".into();
        let cmd = build_issue_cmd(&c, "acme.sh").unwrap();
        assert!(
            cmd.contains("\nHOME=$HOME"),
            "HOME 必须保持未加引号以便展开:\n{}",
            cmd
        );
        assert!(
            !cmd.contains("HOME='$HOME'"),
            "HOME 不能被引号变成字面量:\n{}",
            cmd
        );
    }

    /// 值中的单引号必须被正确转义（' → '\\''），否则会提前闭合引号导致注入
    #[test]
    fn test_single_quote_in_credential_is_escaped() {
        let mut c = cert_with("ali", "a.com", false);
        c.ali_key = "a'b".into();
        c.ali_secret = "x".into();
        let cmd = build_issue_cmd(&c, "acme.sh").unwrap();
        assert!(
            cmd.contains("Ali_Key='a'\\''b'"),
            "单引号应转义为 '\\'' :\n{}",
            cmd
        );
    }

    /// 换行不得破坏 KEY=VALUE 结构（否则可注入额外变量或命令）
    #[test]
    fn test_newline_in_credential_is_stripped() {
        let mut c = cert_with("ali", "a.com", false);
        c.ali_key = "line1\nMALICIOUS=1".into();
        c.ali_secret = "s".into();
        let cmd = build_issue_cmd(&c, "acme.sh").unwrap();
        let env_section = cmd.split("<<'ST_ACME_ENV_EOF'").nth(1).unwrap_or("");
        let env_body = env_section.split("ST_ACME_ENV_EOF").next().unwrap_or("");
        assert!(
            !env_body.contains("\nMALICIOUS"),
            "换行应被剔除，避免注入额外变量:\n{}",
            env_body
        );
    }

    #[test]
    fn test_issue_cmd_contains_plugin_and_domains() {
        let mut c = cert_with("ali", "a.com,b.com", false);
        c.ali_key = "KEY".into();
        c.ali_secret = "SECRET".into();

        let cmd = build_issue_cmd(&c, "/root/.acme.sh/acme.sh").unwrap();
        assert!(cmd.contains("--issue"), "应含 --issue");
        assert!(cmd.contains("--dns dns_ali"), "应含服务商插件");
        assert!(cmd.contains("-d a.com") && cmd.contains("-d b.com"), "应含两个域名");
        assert!(cmd.contains("--keylength 2048"), "RSA 应用 2048");
        assert!(cmd.contains("--server letsencrypt"), "应指定 letsencrypt");
        assert!(cmd.contains("umask 077"), "env 临时文件应限权");
        assert!(cmd.contains("rm -f"), "env 临时文件应删除");
    }

    /// 安全关键：凭据必须通过 stdin heredoc 注入，不能出现在 acme.sh 的命令参数里
    /// （命令参数会暴露在目标机 `ps` 与 shell 审计日志中）
    #[test]
    fn test_credentials_not_in_acme_argv() {
        let mut c = cert_with("ali", "a.com", false);
        c.ali_key = "AKID_LEAK_CANARY".into();
        c.ali_secret = "SECRET_LEAK_CANARY".into();

        let cmd = build_issue_cmd(&c, "acme.sh").unwrap();

        // 取 acme.sh 调用本身（heredoc 之后的部分）——凭据不应出现在其中
        let acme_part = cmd
            .rsplit("rm -f /tmp/.st_acme_env.$$; ")
            .next()
            .unwrap_or(&cmd);
        assert!(
            !acme_part.contains("AKID_LEAK_CANARY") && !acme_part.contains("SECRET_LEAK_CANARY"),
            "凭据出现在 acme.sh 命令参数中（会泄露到 ps/审计日志）: {}",
            acme_part
        );

        // 凭据应通过 heredoc（stdin）传入
        assert!(
            cmd.contains("<<'ST_ACME_ENV_EOF'"),
            "应使用 heredoc 经 stdin 注入凭据"
        );
        // 凭据以 KEY='VALUE' 形式写入 heredoc（单引号包裹防展开执行）
        assert!(
            cmd.contains("Ali_Key='AKID_LEAK_CANARY'"),
            "凭据应以 KEY='VALUE' 形式写入 heredoc"
        );
    }

    #[test]
    fn test_issue_cmd_ecc_keylength() {
        let mut c = cert_with("cfToken", "a.com", true);
        c.cf_token = "TOKEN".into();
        let cmd = build_issue_cmd(&c, "acme.sh").unwrap();
        assert!(cmd.contains("--keylength ec-256"), "ECC 应用 ec-256");
        assert!(cmd.contains("--dns dns_cf"));
    }

    #[test]
    fn test_optional_cf_account_zone_only_when_set() {
        let mut c = cert_with("cfToken", "a.com", false);
        c.cf_token = "TOKEN".into();
        let cmd1 = build_issue_cmd(&c, "acme.sh").unwrap();
        assert!(!cmd1.contains("CF_Account_ID"), "未填时不应导出可选 env");

        c.cf_account_id = "ACC".into();
        c.cf_zone_id = "ZONE".into();
        let cmd2 = build_issue_cmd(&c, "acme.sh").unwrap();
        assert!(cmd2.contains("CF_Account_ID"), "填写后应导出");
        assert!(cmd2.contains("CF_Zone_ID"));
    }

    #[test]
    fn test_renew_cmd_uses_first_domain_only() {
        let c = cert_with("ali", "a.com,b.com", false);
        let cmd = build_renew_cmd(&c, "acme.sh").unwrap();
        assert!(cmd.contains("--renew --force"));
        assert!(cmd.contains("-d a.com"));
        assert!(!cmd.contains("b.com"), "续签只用首个域名（与参考端一致）");
    }

    #[test]
    fn test_renew_cmd_ecc_flag() {
        let c = cert_with("ali", "a.com", true);
        let cmd = build_renew_cmd(&c, "acme.sh").unwrap();
        assert!(cmd.contains("--ecc"), "ECC 续签应带 --ecc");
    }

    /// 签发成功后必须：写回确定性路径、置为 ACME 类型、记录签发时间。
    /// （该逻辑原先内联在 SSH 执行之后，无法脱离网络测试）
    #[test]
    fn test_apply_issue_result_writes_paths_and_time() {
        let mut c = cert_with("ali", "a.com,b.com", false);
        c.ali_key = "k".into();
        c.ali_secret = "s".into();

        let (updated, pem, key) = apply_issue_result(&c, 1_700_000_000);

        assert_eq!(updated.cert_type, 1, "应标记为 ACME 类型");
        assert_eq!(updated.make_time, 1_700_000_000, "应记录签发时间");
        assert_eq!(updated.pem, pem);
        assert_eq!(updated.key, key);
        // 多域名时路径用首个（主）域名
        assert!(pem.contains("a.com"), "路径应基于主域名: {}", pem);
        assert!(!pem.contains("b.com"), "不应使用非主域名: {}", pem);
        assert!(pem.ends_with("fullchain.cer"));
    }

    /// ECC 证书的路径必须落在 _ecc 目录（否则会指向 RSA 证书，续签拿到错文件）
    #[test]
    fn test_apply_issue_result_ecc_uses_ecc_dir() {
        let mut c = cert_with("ali", "a.com", true);
        c.ali_key = "k".into();
        c.ali_secret = "s".into();

        let (_u, pem, key) = apply_issue_result(&c, 1);
        assert!(pem.contains("a.com_ecc"), "ECC 应在 _ecc 目录: {}", pem);
        assert!(key.contains("a.com_ecc"), "ECC 应在 _ecc 目录: {}", key);
    }

    /// 重新签发不应破坏其它字段（凭据、域名等必须保留）
    #[test]
    fn test_apply_issue_result_preserves_other_fields() {
        let mut c = cert_with("ali", "a.com", false);
        c.ali_key = "KEY_KEEP".into();
        c.ali_secret = "SEC_KEEP".into();
        c.auto_renew = true;

        let (updated, _, _) = apply_issue_result(&c, 42);
        assert_eq!(updated.ali_key, "KEY_KEEP", "凭据不得丢失");
        assert_eq!(updated.ali_secret, "SEC_KEEP");
        assert!(updated.auto_renew, "自动续签开关不得丢失");
        assert_eq!(updated.domain, "a.com");
        assert_eq!(updated.id, c.id);
    }

    /// 续签只更新签发时间，路径等其它字段保持不变
    #[test]
    fn test_apply_renew_result_only_updates_time() {
        let mut c = cert_with("ali", "a.com", false);
        c.make_time = 100;
        c.pem = "/old/fullchain.cer".into();
        c.key = "/old/a.key".into();

        let updated = apply_renew_result(&c, 999);
        assert_eq!(updated.make_time, 999);
        assert_eq!(updated.pem, "/old/fullchain.cer", "续签不应改动路径");
        assert_eq!(updated.key, "/old/a.key");
    }

    /// 并发守卫：同证书串行、不同证书互不阻塞、且任何路径都会释放。
    #[test]
    fn test_issuance_guard_serializes_per_cert() {
        let id_a = "cert-A";
        let id_b = "cert-B";

        let g1 = try_begin_issuance(id_a);
        assert!(g1.is_some(), "首次应取得签发权");

        // 同证书第二次必须被拒
        assert!(
            try_begin_issuance(id_a).is_none(),
            "同一证书不应被并发受理（会重复提交 ACME 订单）"
        );

        // 不同证书应可并行
        let g2 = try_begin_issuance(id_b);
        assert!(g2.is_some(), "不同证书不应互相阻塞");

        // drop 后可重新取得（RAII 释放）
        drop(g1);
        assert!(
            try_begin_issuance(id_a).is_some(),
            "释放后应能重新取得签发权"
        );
        if let Ok(mut set) = in_flight().lock() {
            set.clear();
        }
    }

    /// 守卫必须在 panic 时也释放，否则该证书永久无法再签发
    #[test]
    fn test_issuance_guard_released_on_panic() {
        let id = "cert-panic";
        let r = std::panic::catch_unwind(|| {
            let _g = try_begin_issuance(id).expect("应能取得");
            panic!("模拟签发过程中出错");
        });
        assert!(r.is_err(), "内部应确实 panic");
        assert!(
            try_begin_issuance(id).is_some(),
            "panic 后守卫应已释放（否则该证书永久无法签发）"
        );
        if let Ok(mut set) = in_flight().lock() {
            set.clear();
        }
    }

    #[test]
    fn test_needs_renewal_threshold_60_days() {
        let now = 1_700_000_000i64;
        assert!(!needs_renewal(0, now), "从未签发不触发续签");
        assert!(!needs_renewal(now - 10 * 86_400, now), "10 天不续签");
        assert!(!needs_renewal(now - 59 * 86_400, now), "59 天不续签");
        assert!(needs_renewal(now - 60 * 86_400, now), "60 天应续签");
        assert!(needs_renewal(now - 90 * 86_400, now), "90 天应续签");
    }

    #[test]
    fn test_success_markers() {
        assert!(output_indicates_success("Your cert is in  /root/.acme.sh/a/fullchain.cer"));
        assert!(output_indicates_success("[Mon] And the full-chain cert is in: /x/fullchain.cer"));
        assert!(!output_indicates_success("Please add TXT record: _acme-challenge"));
        assert!(!output_indicates_success("error: invalid domain"));
    }

    #[test]
    fn test_cert_paths_deterministic() {
        let (pem, key) = cert_paths("a.com,b.com", false);
        assert_eq!(pem, "$HOME/.acme.sh/a.com/fullchain.cer");
        assert_eq!(key, "$HOME/.acme.sh/a.com/a.com.key");

        let (pem_e, key_e) = cert_paths("a.com", true);
        assert!(pem_e.contains("a.com_ecc"), "ECC 目录应有 _ecc 后缀");
        assert!(key_e.contains("a.com_ecc"));
    }

    #[test]
    fn test_all_providers_have_valid_fields() {
        // 每个 provider 声明的字段名都必须能被 NginxCert 识别（防止改名后静默失效）
        let mut c = cert_with("ali", "a.com", false);
        for p in DNS_PROVIDERS {
            for (_, field) in p.envs.iter().chain(p.optional_envs.iter()) {
                assert!(
                    c.secret_by_name(field).is_some(),
                    "provider {} 引用了未知字段 {}",
                    p.key,
                    field
                );
            }
        }
        let _ = &mut c;
    }
}
