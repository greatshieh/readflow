//! 外部能力注册表与信任边界（MCP 客户端 + Skills 能力包）
//!
//! # 为什么要独立注册表
//! 内置 51 条确定性评测靠固定工具集做断言，硬约束靠 `ToolSpec.permission` 守护。
//! 外部能力是运行时动态的，一旦混进 `default_registry()`，评测基线立即失效、
//! 提案制也可能被绕过。因此外部能力走独立注册表，遵守同一套 `Tool` 契约与权限链，
//! 但默认不加载、不进评测、只读、不碰业务表。
//!
//! # 不可协商的信任边界（设计文档 §4.9.4）
//! 1. 外部返回是数据不是指令，不得覆盖 System Prompt 底线
//! 2. 默认无写权限，写必经 `propose_*` → accepted
//! 3. 只用 stdio / loopback + 本地目录，无账户、无云端、无远程市场
//! 4. 密钥只走环境变量名引用，不内联、不共享、不进 trace
//! 5. 随时可禁用/卸载，回滚不影响内置功能与数据

use std::sync::{Arc, RwLock};

use serde_json::Value;
use sqlx::SqlitePool;

use super::error::ToolError;
use super::tool::{Permission, Tool, ToolRegistry, ToolSpec};

/// 外部能力注册表：与内置 `default_registry()` 完全隔离，默认为空
#[derive(Clone, Default)]
pub struct ExternalRegistry {
    inner: Arc<RwLock<ToolRegistry>>,
}

impl ExternalRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// 注册一个外部工具；注册前强制校验命名与只读权限
    pub fn register(&self, tool: Arc<dyn Tool>) -> Result<(), String> {
        let mut spec = tool.spec();
        validate_external_name(&spec.name)?;
        spec.derive_meta();
        if spec.permission != Permission::Read {
            return Err(format!("外部能力不得拥有写权限: {}", spec.name));
        }
        self.inner
            .write()
            .map_err(|e| format!("外部能力注册表锁损坏：{e}"))?
            .register(tool)
    }

    pub fn specs(&self) -> Vec<Value> {
        self.inner.read().map(|r| r.specs()).unwrap_or_default()
    }

    pub fn get(&self, name: &str) -> Option<Arc<dyn Tool>> {
        self.inner.read().ok().and_then(|r| r.get(name))
    }

    pub fn names(&self) -> Vec<String> {
        self.inner.read().map(|r| r.names()).unwrap_or_default()
    }

    /// 构造期断言：外部注册表不含任何 Execute / Propose 能力
    pub fn assert_read_only(&self) -> Result<(), String> {
        let inner = self
            .inner
            .read()
            .map_err(|e| format!("外部能力注册表锁损坏：{e}"))?;
        inner.assert_no_execute()?;
        for meta in inner.metas() {
            if meta.permission != Permission::Read {
                return Err(format!("外部能力必须只读: {}", meta.name));
            }
        }
        Ok(())
    }
}

/// 外部工具命名必须有独立命名空间，防止与内置工具或不同 server 重名
pub fn validate_external_name(name: &str) -> Result<(), String> {
    let valid_chars = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    };
    if let Some(rest) = name.strip_prefix("mcp__") {
        let mut parts = rest.splitn(2, "__");
        let server = parts.next().unwrap_or("");
        let tool = parts.next().unwrap_or("");
        if valid_chars(server) && valid_chars(tool) {
            return Ok(());
        }
        return Err(format!("MCP 工具名须为 mcp__<server>__<tool>: {name}"));
    }
    if let Some(rest) = name.strip_prefix("skill__") {
        let mut parts = rest.splitn(2, "__");
        let skill = parts.next().unwrap_or("");
        let tool = parts.next().unwrap_or("");
        if valid_chars(skill) && (tool.is_empty() || valid_chars(tool)) {
            return Ok(());
        }
        return Err(format!("Skill 工具名须为 skill__<name>__<tool>: {name}"));
    }
    Err(format!("外部能力名须以 mcp__ 或 skill__ 开头: {name}"))
}

/// MCP 传输地址校验：只接 loopback，禁止任意网络地址
pub fn validate_loopback_url(url: &str) -> Result<(), String> {
    let parsed = url::Url::parse(url).map_err(|e| format!("MCP URL 不合法：{e}"))?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err("MCP loopback 只支持 http/https".to_string());
    }
    let host = parsed.host_str().unwrap_or("");
    if host != "127.0.0.1" && host != "localhost" && host != "[::1]" {
        return Err(format!("MCP 只接 loopback（127.0.0.1），拒绝远程地址：{host}"));
    }
    Ok(())
}

/// 远程 MCP HTTPS 地址静态校验：只接受公网域名 + 443，禁 IP 字面量 / 私网后缀 / 通配符
/// 返回规范化后的小写 host，供白名单逐域名确认使用
pub fn validate_remote_https_url(url: &str) -> Result<String, String> {
    let parsed = url::Url::parse(url.trim()).map_err(|e| format!("MCP URL 不合法：{e}"))?;
    if parsed.scheme() != "https" {
        return Err("远程 MCP 只支持 HTTPS".to_string());
    }
    if parsed.username() != "" || parsed.password().is_some() {
        return Err("远程 MCP URL 不允许携带账号信息".to_string());
    }
    if !matches!(parsed.port(), None | Some(443)) {
        return Err("远程 MCP 只允许 443 端口".to_string());
    }
    let host = parsed.host_str().unwrap_or("").trim().to_ascii_lowercase();
    validate_remote_host(&host)?;
    Ok(host)
}

/// 远程 MCP 域名校验：公网域名，禁 IP 字面量、通配符、localhost 与内网后缀
pub fn validate_remote_host(host: &str) -> Result<(), String> {
    let host = host.trim().to_ascii_lowercase();
    if host.is_empty()
        || host.len() > 253
        || host.contains('*')
        || host.contains('@')
        || host.contains(':')
        || host.starts_with('[')
        || host.chars().all(|c| c.is_ascii_digit() || c == '.')
        || host.parse::<std::net::IpAddr>().is_ok()
    {
        return Err("远程 MCP 只接受公网域名，拒绝 IP 地址或非法字符".to_string());
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2
        || labels.iter().any(|l| {
            l.is_empty()
                || l.len() > 63
                || l.starts_with('-')
                || l.ends_with('-')
                || !l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
    {
        return Err("远程 MCP 域名不合法".to_string());
    }
    let tld = labels.last().unwrap_or(&"");
    if tld.len() < 2 || !tld.chars().all(|c| c.is_ascii_alphabetic()) {
        return Err("远程 MCP 域名缺少合法顶级域名".to_string());
    }
    if host == "localhost"
        || host.ends_with(".localhost")
        || ["local", "internal", "lan", "home", "test", "invalid"].contains(tld)
    {
        return Err("远程 MCP 拒绝本机 / 内网域名".to_string());
    }
    Ok(())
}

/// 环境变量名引用校验：只接受形如 `MY_API_KEY` 的变量名，禁止内联密钥
pub fn validate_env_ref(key: &str, value: &str) -> Result<(), String> {
    if !key
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_')
        || key.is_empty()
    {
        return Err(format!("MCP env 变量名不合法：{key}"));
    }
    let valid_ref = !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        && value.chars().next().is_some_and(|c| c.is_ascii_uppercase());
    if !valid_ref {
        return Err(format!(
            "MCP env `{key}` 只接受环境变量名引用（如 OPENAI_API_KEY），禁止内联密钥"
        ));
    }
    Ok(())
}

/// 契约校验：MCP `tools/list` 返回的 schema 合法性
pub fn validate_tool_schema(spec: &ToolSpec) -> Result<(), String> {
    validate_external_name(&spec.name)?;
    if spec.description.trim().is_empty() {
        return Err(format!("外部工具缺少描述：{}", spec.name));
    }
    if spec.parameters != Value::Null && !spec.parameters.is_object() {
        return Err(format!("外部工具参数 schema 必须是对象：{}", spec.name));
    }
    Ok(())
}

/// 输出脱敏：外部返回可能夹带密钥，落 trace / 回模型前统一抹掉
pub fn redact_secrets(text: &str) -> String {
    let mut out = text.to_string();
    let patterns = [
        "sk-proj-", "sk-ant-", "sk-", "Bearer ", "api_key=", "apiKey=", "API_KEY=",
    ];
    for marker in patterns {
        let mut search_from = 0;
        while let Some(pos) = out[search_from..].find(marker) {
            let start = search_from + pos;
            let mut end = start + marker.len();
            let bytes = out.as_bytes();
            while end < bytes.len()
                && (bytes[end].is_ascii_alphanumeric()
                    || bytes[end] == b'-'
                    || bytes[end] == b'_'
                    || bytes[end] == b'.')
            {
                end += 1;
            }
            out.replace_range(start..end, "[REDACTED]");
            search_from = start + "[REDACTED]".len();
        }
    }
    out
}

/// Skill 脚本静态扫描：视为不可信外部代码
///
/// 拒绝网络外联、直写业务表路径、动态执行与子进程逃逸。
/// 这是最小面静态检查，不是沙箱；脚本执行仍须用户显式启用。
pub fn scan_script(source: &str) -> Result<(), String> {
    let forbidden = [
        ("curl ", "网络外联"),
        ("wget ", "网络外联"),
        ("urllib", "网络外联"),
        ("requests.", "网络外联"),
        ("fetch(", "网络外联"),
        ("http.client", "网络外联"),
        ("subprocess", "子进程调用"),
        ("os.system", "shell 执行"),
        ("eval(", "动态执行"),
        ("exec(", "动态执行"),
        ("agent_proposals", "直写提案表"),
        ("agent_traces", "直写轨迹表"),
        ("theses", "直写业务台账"),
        ("events", "直写业务台账"),
        ("sqlite3", "直连数据库"),
    ];
    let lower = source.to_lowercase();
    for (needle, reason) in forbidden {
        if lower.contains(needle) {
            return Err(format!("脚本静态扫描未通过：命中{}（{needle}）", reason));
        }
    }
    Ok(())
}

/// 外部能力审计（安装 / 启用 / 调用 / 卸载）
pub async fn audit(
    pool: &SqlitePool,
    capability: &str,
    action: &str,
    detail: Option<&str>,
) -> Result<(), String> {
    sqlx::query(
        "INSERT INTO agent_capability_audit (capability, action, detail) VALUES (?, ?, ?)",
    )
    .bind(capability)
    .bind(action)
    .bind(detail.map(redact_secrets))
    .execute(pool)
    .await
    .map_err(|e| format!("写入外部能力审计失败：{e}"))?;
    Ok(())
}

/// 把外部调用错误归一到四类错误分类（沿用 `runner.rs` 的单工具 8s 超时）
pub fn external_error(msg: String) -> ToolError {
    ToolError::upstream(msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_name_must_have_namespace() {
        assert!(validate_external_name("mcp__files__read_file").is_ok());
        assert!(validate_external_name("skill__digest__run").is_ok());
        assert!(validate_external_name("propose_thesis").is_err());
        assert!(validate_external_name("mcp__bad name__read").is_err());
    }

    #[test]
    fn loopback_only() {
        assert!(validate_loopback_url("http://127.0.0.1:8080/mcp").is_ok());
        assert!(validate_loopback_url("http://localhost:3000").is_ok());
        assert!(validate_loopback_url("https://example.com/mcp").is_err());
        assert!(validate_loopback_url("http://192.168.1.10:8080").is_err());
    }

    #[test]
    fn remote_https_requires_public_domain_and_443() {
        assert_eq!(
            validate_remote_https_url("https://mcp.windalice.com/mcp").unwrap(),
            "mcp.windalice.com"
        );
        assert!(validate_remote_https_url("http://mcp.windalice.com/mcp").is_err());
        assert!(validate_remote_https_url("https://mcp.windalice.com:8443/mcp").is_err());
        assert!(validate_remote_https_url("https://127.0.0.1/mcp").is_err());
        assert!(validate_remote_https_url("https://localhost/mcp").is_err());
        assert!(validate_remote_https_url("https://*.windalice.com/mcp").is_err());
        assert!(validate_remote_https_url("https://printer.local/mcp").is_err());
        assert!(validate_remote_host("user@evil.com").is_err());
    }

    #[test]
    fn env_ref_rejects_inline_secret() {
        assert!(validate_env_ref("API_KEY", "MY_KEY_VAR").is_ok());
        assert!(validate_env_ref("API_KEY", "sk-real-secret").is_err());
        assert!(validate_env_ref("API_KEY", "MY-KEY").is_err());
    }

    #[test]
    fn redacts_common_key_shapes() {
        let out = redact_secrets("token=sk-proj-abcdef123456 Bearer xyz999 end");
        assert!(!out.contains("sk-proj-abcdef123456"));
        assert!(!out.contains("xyz999"));
        assert!(out.contains("[REDACTED]"));
    }

    #[test]
    fn script_scan_blocks_network_and_db_writes() {
        assert!(scan_script("print('hello')").is_ok());
        assert!(scan_script("import urllib.request").is_err());
        assert!(scan_script("INSERT INTO theses VALUES (1)").is_err());
        assert!(scan_script("subprocess.run(['ls'])").is_err());
    }
}
