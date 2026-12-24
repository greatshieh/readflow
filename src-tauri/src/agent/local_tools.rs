//! 通用本地 Agent 工具集（仅对话路径注入）
//!
//! # 与内置工具的关系
//! 内置 `default_registry()` 是确定性研究台账工具，受 `assert_no_execute` 约束，
//! 不进 cron / 评测基线。通用工具走独立注册表，只由 `agent_ask` 注入，
//! 因此可以在不破坏原有护栏的前提下让模型直接读写文件、执行命令。
//!
//! # 权限模型
//! - 所有路径必须落在「允许根目录」内：默认数据目录下的 `workspace`，
//!   加上用户在设置页显式授权的根目录；越界一律拒绝。
//! - 禁止直接写 SQLite 数据库文件（`.db` / `.db-wal` / `.db-shm`），
//!   台账写入仍走原有 `propose_*` 确认链。
//! - 命令以 argv 数组执行，不经 shell；程序名白名单 + 危险参数黑名单 +
//!   30 秒超时 + 输出截断；工作目录也必须在允许根内。
//! - 每次文件写/建目录都先把原内容备份到 `agent_backups`，再落
//!   `agent_local_actions` 审计行；前端可一键撤销。
//! - 联网仍由 `fetch_url` 承担：仅 HTTPS、禁私网与跳转私网 ≤512KB / 8s。

use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use serde::Serialize;
use serde_json::{json, Value};
use sqlx::SqlitePool;

use super::error::ToolError;
use super::tool::{Tool, ToolCtx, ToolFuture, ToolOutput, ToolSpec};

/// 允许根目录（启动期注入默认根，运行期合并用户授权根）
static ROOTS: OnceLock<std::sync::RwLock<Vec<PathBuf>>> = OnceLock::new();
/// 备份目录（应用数据目录下 agent_backups）
static BACKUP_DIR: OnceLock<PathBuf> = OnceLock::new();

const MAX_FILE_BYTES: usize = 2 * 1024 * 1024;
const MAX_OUTPUT_CHARS: usize = 32_000;
const EXEC_TIMEOUT: Duration = Duration::from_secs(30);
const SKIP_DIRS: [&str; 6] = [".git", "node_modules", "target", "dist", "agent_backups", "__pycache__"];

/// 允许直接执行的程序（不含 shell，避免一行命令绕过参数检查）
const ALLOWED_PROGRAMS: &[&str] = &[
    "node", "npm", "npx", "pnpm", "yarn", "tsc", "vite", "python", "python3", "pip", "pip3",
    "uv", "git", "cargo", "rustc", "makensis", "go",
];

/// 危险参数片段：即使程序在白名单里也不允许
const FORBIDDEN_ARG_FRAGMENTS: &[&str] = &[
    "rm -rf", "del /s", "remove-item", "format c:", "shutdown", "taskkill", "reg delete",
    "diskpart", "reset --hard", "clean -fd", "push --force", "--force-with-lease",
    "rmdir /s", "rd /s",
];

pub fn set_roots(roots: Vec<PathBuf>, backup_dir: PathBuf) {
    let slot = ROOTS.get_or_init(|| std::sync::RwLock::new(Vec::new()));
    if let Ok(mut guard) = slot.write() {
        *guard = roots;
    }
    let _ = BACKUP_DIR.set(backup_dir);
}

pub fn roots() -> Vec<PathBuf> {
    ROOTS
        .get()
        .and_then(|r| r.read().ok())
        .map(|g| g.clone())
        .unwrap_or_default()
}

/// 把数据库里用户授权的目录合并进允许根（去重）
pub async fn sync_roots(pool: &SqlitePool) -> Result<(), String> {
    let rows: Vec<(String,)> = sqlx::query_as("SELECT path FROM agent_local_roots ORDER BY created_at")
        .fetch_all(pool)
        .await
        .map_err(|e| format!("读取授权目录失败：{e}"))?;
    let slot = ROOTS.get_or_init(|| std::sync::RwLock::new(Vec::new()));
    let mut guard = slot.write().map_err(|e| format!("授权目录锁损坏：{e}"))?;
    // 保留注入时的默认根，追加用户新增根
    guard.retain(|p| !rows.iter().any(|(r,)| same_path(p, Path::new(r))));
    for (path,) in rows {
        let p = PathBuf::from(&path);
        if p.is_dir() && !guard.iter().any(|g| same_path(g, &p)) {
            guard.push(p);
        }
    }
    Ok(())
}

fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| -> String {
        let s = p.to_string_lossy().to_lowercase();
        s.trim_end_matches(['\\', '/']).replace('\\', "/")
    };
    norm(a) == norm(b)
}

/// 逐段规范化路径（不依赖路径已存在），再校验是否落在允许根内
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn within_roots(path: &Path, allowed: &[PathBuf]) -> bool {
    allowed.iter().any(|root| {
        let root = normalize(root);
        let a: Vec<_> = root.components().collect();
        let b: Vec<_> = path.components().collect();
        b.len() >= a.len() && b.iter().take(a.len()).eq(a.iter())
    })
}

/// 解析模型给的路径：相对路径按默认根解释，绝对路径必须在允许根内
pub fn resolve_path(input: &str) -> Result<PathBuf, ToolError> {
    let allowed = roots();
    if allowed.is_empty() {
        return Err(ToolError::bad_args("尚未配置任何允许访问的本地目录"));
    }
    let trimmed = input.trim();
    let candidate = if trimmed.is_empty() {
        allowed[0].clone()
    } else {
        let raw = Path::new(trimmed);
        if raw.is_absolute() {
            normalize(raw)
        } else {
            normalize(&allowed[0].join(raw))
        }
    };
    if !within_roots(&candidate, &allowed) {
        return Err(ToolError::bad_args(format!(
            "路径越界：{trimmed}。只允许访问以下目录：{}",
            allowed.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(" / ")
        )));
    }
    // 已存在的路径再做一次真实路径校验，挡住 junction / symlink 逃逸
    if candidate.exists() {
        let canonical = std::fs::canonicalize(&candidate)
            .map_err(|e| ToolError::internal(format!("解析路径失败：{e}")))?;
        if !within_roots(&canonical, &allowed) {
            return Err(ToolError::bad_args("路径通过链接指向了授权目录之外，拒绝访问"));
        }
    }
    Ok(candidate)
}

/// Python 依赖写操作必须限定在授权目录内（虚拟环境或 --target / --prefix）
///
/// 裸 `pip install` 会写全局 site-packages，超出用户授权的工作区边界；
/// 只读查询（`pip list` / `pip show` / `pip freeze`）不拦。
/// 返回 Some(绝对路径) 表示调用方应改用该授权目录内的解释器执行。
fn ensure_python_dep_isolation(argv: &[String]) -> Result<Option<String>, ToolError> {
    let base_raw = argv[0]
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(&argv[0])
        .to_ascii_lowercase();
    let base = base_raw.strip_suffix(".exe").unwrap_or(&base_raw);
    let lower: Vec<String> = argv.iter().map(|s| s.to_ascii_lowercase()).collect();
    let is_pip_write = |s: &str| matches!(s, "install" | "download" | "wheel");

    let mut is_dep_write = false;
    if base == "pip" || base == "pip3" {
        is_dep_write = argv
            .get(1)
            .map(|s| is_pip_write(&s.to_ascii_lowercase()))
            .unwrap_or(false);
    } else if base.starts_with("python") {
        if let Some(pos) = lower.iter().position(|s| s == "-m") {
            if lower.get(pos + 1).map(|s| s.as_str()) == Some("pip") {
                is_dep_write = lower.get(pos + 2).map(|s| is_pip_write(s)).unwrap_or(false);
            }
        }
    } else if base == "uv" {
        let uv_pip = lower.get(1).map(|s| s.as_str()) == Some("pip")
            && lower.get(2).map(|s| is_pip_write(s)).unwrap_or(false);
        is_dep_write = uv_pip || lower.get(1).map(|s| s.as_str()) == Some("add");
    }
    if !is_dep_write {
        return Ok(None);
    }

    // 显式安装目标必须落在允许根内（含 --target=... 形式）
    for (i, arg) in argv.iter().enumerate() {
        let candidates: Vec<(&str, &str)> = if let Some((k, v)) = arg.split_once('=') {
            vec![(k, v)]
        } else {
            vec![(arg.as_str(), "")]
        };
        for (k, v) in candidates {
            let key = k.to_ascii_lowercase();
            if !matches!(key.as_str(), "--target" | "-t" | "--prefix" | "--python") {
                continue;
            }
            let val = if v.is_empty() { argv.get(i + 1).map(|s| s.as_str()) } else { Some(v) };
            if let Some(val) = val {
                if resolve_path(val).is_ok() {
                    return Ok(None);
                }
            }
        }
    }

    // 解释器本身已在授权目录内的虚拟环境里
    let exe = argv[0].to_ascii_lowercase();
    let in_venv = exe.contains(".venv")
        || exe.contains("\\venv\\")
        || exe.contains("/venv/")
        || exe.ends_with("\\scripts\\python.exe")
        || exe.ends_with("/scripts/python.exe");
    if in_venv {
        if let Ok(resolved) = resolve_path(&argv[0]) {
            return Ok(Some(resolved.to_string_lossy().to_string()));
        }
    }

    Err(ToolError::bad_args(
        "Python 依赖安装必须限定在授权目录内：先执行 [\"python\", \"-m\", \"venv\", \".venv\"]，\
         再用 [\"<授权目录>/.venv/Scripts/python.exe\", \"-m\", \"pip\", \"install\", \"<包名>\"]；\
         或给 pip 加 --target <授权目录内的路径>。禁止写入全局 site-packages。",
    ))
}

/// 禁止直接改写数据库文件：台账的唯一写入口是提案确认链
fn ensure_not_db(path: &Path) -> Result<(), ToolError> {
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if name.ends_with(".db") || name.ends_with(".db-wal") || name.ends_with(".db-shm") {
        return Err(ToolError::bad_args(
            "禁止直接修改数据库文件；业务数据写入必须走待确认建议".to_string(),
        ));
    }
    Ok(())
}

fn floor_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn ceil_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i < s.len() && !s.is_char_boundary(i) {
        i += 1;
    }
    i
}

fn backup_dir() -> Option<&'static PathBuf> {
    BACKUP_DIR.get()
}

/// 写前备份原文件，返回备份路径（新建文件返回 None）
fn backup_existing(target: &Path) -> Result<Option<PathBuf>, ToolError> {
    if !target.exists() {
        return Ok(None);
    }
    let dir = backup_dir().ok_or_else(|| ToolError::internal("备份目录未初始化"))?;
    std::fs::create_dir_all(dir)
        .map_err(|e| ToolError::internal(format!("创建备份目录失败：{e}")))?;
    let backup = dir.join(format!("{}.bak", uuid::Uuid::new_v4()));
    std::fs::copy(target, &backup)
        .map_err(|e| ToolError::internal(format!("备份原文件失败：{e}")))?;
    Ok(Some(backup))
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct LocalAction {
    pub id: i64,
    pub trace_id: String,
    pub tool: String,
    pub action: String,
    pub target_path: Option<String>,
    pub backup_path: Option<String>,
    pub command: Option<String>,
    pub detail: Option<String>,
    pub created_at: String,
    pub undone_at: Option<String>,
}

/// 落一条可撤销的本地动作审计
async fn record_action(
    pool: &SqlitePool,
    trace_id: &str,
    tool: &str,
    action: &str,
    target: Option<&Path>,
    backup: Option<&Path>,
    command: Option<&str>,
    detail: &str,
) -> Result<i64, ToolError> {
    let target_s = target.map(|p| p.to_string_lossy().to_string());
    let backup_s = backup.map(|p| p.to_string_lossy().to_string());
    let command_s = command.map(|s| s.to_string());
    let row: (i64,) = sqlx::query_as(
        "INSERT INTO agent_local_actions (trace_id, tool, action, target_path, backup_path, command, detail) \
         VALUES (?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(trace_id)
    .bind(tool)
    .bind(action)
    .bind(&target_s)
    .bind(&backup_s)
    .bind(&command_s)
    .bind(detail)
    .fetch_one(pool)
    .await
    .map_err(|e| ToolError::internal(format!("记录本地动作失败：{e}")))?;
    let _ = sqlx::query(
        "INSERT INTO agent_capability_audit (capability, action, detail) VALUES ('local_agent', ?, ?)",
    )
    .bind(action)
    .bind(detail)
    .execute(pool)
    .await;
    Ok(row.0)
}

pub async fn list_actions(pool: &SqlitePool, limit: u32) -> Result<Vec<LocalAction>, String> {
    let lim = limit.clamp(1, 100) as i64;
    sqlx::query_as(
        "SELECT id, trace_id, tool, action, target_path, backup_path, command, detail, created_at, undone_at \
         FROM agent_local_actions ORDER BY id DESC LIMIT ?",
    )
    .bind(lim)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("读取本地动作失败：{e}"))
}

/// 撤销一次本地写操作：有备份则还原，无备份则删除新建的文件/目录
pub async fn undo(pool: &SqlitePool, id: i64) -> Result<String, String> {
    let row: Option<(String, String, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT action, target_path, backup_path, undone_at FROM agent_local_actions WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("查询动作失败：{e}"))?;
    let (action, target, backup, undone) =
        row.ok_or_else(|| format!("找不到动作 #{id}"))?;
    if undone.is_some() {
        return Err(format!("动作 #{id} 已撤销"));
    }
    let allowed = roots();
    let target_path = PathBuf::from(&target);
    if !within_roots(&target_path, &allowed) {
        return Err("目标路径已不在允许目录内，拒绝撤销".to_string());
    }
    let result = match backup {
        Some(b) => {
            let backup_path = PathBuf::from(&b);
            if !backup_path.exists() {
                return Err("备份文件已丢失，无法自动还原".to_string());
            }
            if let Some(parent) = target_path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("重建目录失败：{e}"))?;
            }
            std::fs::copy(&backup_path, &target_path)
                .map_err(|e| format!("还原备份失败：{e}"))?;
            format!("已还原 {action}：{}", target)
        }
        None => {
            if target_path.exists() {
                if target_path.is_dir() && action == "mkdir" {
                    std::fs::remove_dir(&target_path)
                        .map_err(|e| format!("删除空目录失败：{e}"))?;
                } else {
                    std::fs::remove_file(&target_path)
                        .map_err(|e| format!("删除新建文件失败：{e}"))?;
                }
            }
            format!("已撤销新建：{}", target)
        }
    };
    sqlx::query("UPDATE agent_local_actions SET undone_at = CURRENT_TIMESTAMP WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| format!("更新撤销状态失败：{e}"))?;
    let _ = sqlx::query(
        "INSERT INTO agent_capability_audit (capability, action, detail) VALUES ('local_agent', 'undo', ?)",
    )
    .bind(format!("撤销动作 #{id}：{result}"))
    .execute(pool)
    .await;
    Ok(result)
}

pub fn registry_entries() -> Vec<std::sync::Arc<dyn Tool>> {
    vec![
        std::sync::Arc::new(LocalList),
        std::sync::Arc::new(LocalRead),
        std::sync::Arc::new(LocalWrite),
        std::sync::Arc::new(LocalEdit),
        std::sync::Arc::new(LocalMkdir),
        std::sync::Arc::new(LocalSearch),
        std::sync::Arc::new(LocalExec),
    ]
}

fn schema(required: &[&str], props: Value) -> Value {
    json!({ "type": "object", "properties": props, "required": required })
}

// ─── local_list

struct LocalList;

impl Tool for LocalList {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "local_list".into(),
            description: "列出允许目录内的文件与子目录。path 为空时列默认工作区根目录。".into(),
            parameters: schema(
                &[],
                json!({
                    "path": { "type": "string", "description": "目录路径，可省略" },
                    "limit": { "type": "integer", "description": "最多返回条数，默认 200" }
                }),
            ),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, _ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let path = resolve_path(args.get("path").and_then(Value::as_str).unwrap_or(""))?;
            let limit = super::tools::take_u32(&args, "limit", 200, 1, 500) as usize;
            if !path.is_dir() {
                return Err(ToolError::bad_args(format!("不是目录：{}", path.display())));
            }
            let mut items = Vec::new();
            for entry in std::fs::read_dir(&path)
                .map_err(|e| ToolError::internal(format!("读取目录失败：{e}")))?
            {
                if items.len() >= limit {
                    break;
                }
                let entry = entry.map_err(|e| ToolError::internal(format!("读取条目失败：{e}")))?;
                let name = entry.file_name().to_string_lossy().to_string();
                if SKIP_DIRS.contains(&name.as_str()) {
                    continue;
                }
                let meta = entry.metadata().ok();
                items.push(json!({
                    "name": name,
                    "path": entry.path().to_string_lossy(),
                    "is_dir": meta.as_ref().map(|m| m.is_dir()).unwrap_or(false),
                    "size": meta.as_ref().map(|m| m.len()).unwrap_or(0)
                }));
            }
            ToolOutput::list(items)
        })
    }
}

// ─── local_read

struct LocalRead;

impl Tool for LocalRead {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "local_read".into(),
            description: "读取允许目录内的文本文件（UTF-8），超过上限时截断并返回总长度。".into(),
            parameters: schema(
                &["path"],
                json!({
                    "path": { "type": "string", "description": "文件路径" },
                    "max_chars": { "type": "integer", "description": "最多返回字符数，默认 24000" }
                }),
            ),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, _ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let path = resolve_path(
                args.get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ToolError::bad_args("缺少 path"))?,
            )?;
            let max_chars = super::tools::take_u32(&args, "max_chars", 24_000, 500, 60_000) as usize;
            let bytes = std::fs::read(&path)
                .map_err(|e| ToolError::not_found(format!("读取文件失败：{e}")))?;
            if bytes.len() > MAX_FILE_BYTES {
                return Err(ToolError::bad_args("文件超过 2MB，请分段读取或先搜索"));
            }
            let text = String::from_utf8(bytes)
                .map_err(|_| ToolError::bad_args("文件不是 UTF-8 文本，无法读取"))?;
            let total_chars = text.chars().count();
            let truncated = total_chars > max_chars;
            let content: String = text.chars().take(max_chars).collect();
            Ok(ToolOutput::json(
                json!({ "path": path.to_string_lossy(), "content": content, "total_chars": total_chars, "truncated": truncated })
                    .to_string(),
            ))
        })
    }
}

// ─── local_write

struct LocalWrite;

impl Tool for LocalWrite {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "local_write".into(),
            description: "写入或覆盖允许目录内的文本文件。自动创建父目录并备份原文件，可在界面撤销。".into(),
            parameters: schema(
                &["path", "content"],
                json!({
                    "path": { "type": "string", "description": "目标文件路径" },
                    "content": { "type": "string", "description": "完整文件内容" },
                    "create_dirs": { "type": "boolean", "description": "是否自动创建父目录，默认 true" }
                }),
            ),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let path = resolve_path(
                args.get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ToolError::bad_args("缺少 path"))?,
            )?;
            ensure_not_db(&path)?;
            let content = args
                .get("content")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::bad_args("缺少 content"))?;
            if content.len() > MAX_FILE_BYTES {
                return Err(ToolError::bad_args("单次写入超过 2MB"));
            }
            if args.get("create_dirs").and_then(Value::as_bool).unwrap_or(true) {
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| ToolError::internal(format!("创建目录失败：{e}")))?;
                }
            }
            let created = !path.exists();
            let backup = backup_existing(&path)?;
            std::fs::write(&path, content)
                .map_err(|e| ToolError::internal(format!("写入文件失败：{e}")))?;
            let action = if created { "create" } else { "write" };
            let id = match record_action(
                ctx.pool,
                ctx.trace_id,
                "local_write",
                action,
                Some(&path),
                backup.as_deref(),
                None,
                &format!("写入 {} 字节", content.len()),
            )
            .await
            {
                Ok(id) => id,
                Err(e) => {
                    // 审计失败必须回滚文件，不能留下无记录写入
                    if created {
                        let _ = std::fs::remove_file(&path);
                    } else if let Some(b) = &backup {
                        let _ = std::fs::copy(b, &path);
                    }
                    return Err(e);
                }
            };
            Ok(ToolOutput::json(
                json!({ "path": path.to_string_lossy(), "bytes": content.len(), "created": created, "action_id": id })
                    .to_string(),
            ))
        })
    }
}

// ─── local_edit

struct LocalEdit;

impl Tool for LocalEdit {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "local_edit".into(),
            description: "精确替换允许目录内文本文件的一段内容。old 必须在文件中唯一出现（除非 replace_all=true）。".into(),
            parameters: schema(
                &["path", "old", "new"],
                json!({
                    "path": { "type": "string", "description": "文件路径" },
                    "old": { "type": "string", "description": "要替换的原文本" },
                    "new": { "type": "string", "description": "替换后的文本" },
                    "replace_all": { "type": "boolean", "description": "是否替换全部匹配，默认 false" }
                }),
            ),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let path = resolve_path(
                args.get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ToolError::bad_args("缺少 path"))?,
            )?;
            ensure_not_db(&path)?;
            let old = args
                .get("old")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::bad_args("缺少 old"))?;
            let new = args
                .get("new")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::bad_args("缺少 new"))?;
            if old.is_empty() {
                return Err(ToolError::bad_args("old 不能为空"));
            }
            let replace_all = args.get("replace_all").and_then(Value::as_bool).unwrap_or(false);
            let bytes = std::fs::read(&path)
                .map_err(|e| ToolError::not_found(format!("读取文件失败：{e}")))?;
            if bytes.len() > MAX_FILE_BYTES {
                return Err(ToolError::bad_args("文件超过 2MB"));
            }
            let text = String::from_utf8(bytes)
                .map_err(|_| ToolError::bad_args("文件不是 UTF-8 文本"))?;
            let count = text.matches(old).count();
            if count == 0 {
                return Err(ToolError::bad_args("old 未在文件中找到，请先用 local_read 确认"));
            }
            if count > 1 && !replace_all {
                return Err(ToolError::bad_args(format!(
                    "old 匹配 {count} 处，不唯一；请扩大上下文或设置 replace_all=true"
                )));
            }
            let updated = if replace_all {
                text.replace(old, new)
            } else {
                text.replacen(old, new, 1)
            };
            let backup = backup_existing(&path)?;
            std::fs::write(&path, &updated)
                .map_err(|e| ToolError::internal(format!("写入文件失败：{e}")))?;
            let id = match record_action(
                ctx.pool,
                ctx.trace_id,
                "local_edit",
                "edit",
                Some(&path),
                backup.as_deref(),
                None,
                &format!("替换 {count} 处"),
            )
            .await
            {
                Ok(id) => id,
                Err(e) => {
                    if let Some(b) = &backup {
                        let _ = std::fs::copy(b, &path);
                    }
                    return Err(e);
                }
            };
            Ok(ToolOutput::json(
                json!({ "path": path.to_string_lossy(), "replacements": count, "action_id": id })
                    .to_string(),
            ))
        })
    }
}

// ─── local_mkdir

struct LocalMkdir;

impl Tool for LocalMkdir {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "local_mkdir".into(),
            description: "在允许目录内创建目录（含父目录），可撤销。".into(),
            parameters: schema(&["path"], json!({ "path": { "type": "string" } })),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let path = resolve_path(
                args.get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ToolError::bad_args("缺少 path"))?,
            )?;
            if path.exists() {
                return Err(ToolError::bad_args("目录或文件已存在"));
            }
            std::fs::create_dir_all(&path)
                .map_err(|e| ToolError::internal(format!("创建目录失败：{e}")))?;
            let id = record_action(
                ctx.pool,
                ctx.trace_id,
                "local_mkdir",
                "mkdir",
                Some(&path),
                None,
                None,
                "创建目录",
            )
            .await?;
            Ok(ToolOutput::json(
                json!({ "path": path.to_string_lossy(), "action_id": id }).to_string(),
            ))
        })
    }
}

// ─── local_search

struct LocalSearch;

impl Tool for LocalSearch {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "local_search".into(),
            description: "在允许目录内按文件名或文本内容搜索。mode 为 name 或 content。".into(),
            parameters: schema(
                &["query"],
                json!({
                    "query": { "type": "string", "description": "搜索词" },
                    "path": { "type": "string", "description": "起始目录，默认工作区根" },
                    "mode": { "type": "string", "enum": ["name", "content"], "description": "默认 content" },
                    "limit": { "type": "integer", "description": "最多返回条数，默认 50" }
                }),
            ),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, _ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let query = args
                .get("query")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::bad_args("缺少 query"))?
                .trim()
                .to_string();
            if query.is_empty() {
                return Err(ToolError::bad_args("query 不能为空"));
            }
            let base = resolve_path(args.get("path").and_then(Value::as_str).unwrap_or(""))?;
            let mode = args.get("mode").and_then(Value::as_str).unwrap_or("content");
            let limit = super::tools::take_u32(&args, "limit", 50, 1, 100) as usize;
            let mut items = Vec::new();
            let mut scanned = 0usize;
            let mut stack = vec![base];
            while let Some(dir) = stack.pop() {
                if scanned > 2000 || items.len() >= limit {
                    break;
                }
                let Ok(entries) = std::fs::read_dir(&dir) else { continue };
                for entry in entries.flatten() {
                    if scanned > 2000 || items.len() >= limit {
                        break;
                    }
                    scanned += 1;
                    let name = entry.file_name().to_string_lossy().to_string();
                    if SKIP_DIRS.contains(&name.as_str()) {
                        continue;
                    }
                    let path = entry.path();
                    let is_dir = path.is_dir();
                    if is_dir {
                        stack.push(path);
                        continue;
                    }
                    if mode == "name" {
                        if name.to_lowercase().contains(&query.to_lowercase()) {
                            items.push(json!({ "path": path.to_string_lossy(), "name": name }));
                        }
                    } else if let Ok(bytes) = std::fs::read(&path) {
                        if bytes.len() > 256 * 1024 {
                            continue;
                        }
                        if let Ok(text) = String::from_utf8(bytes) {
                            if let Some(pos) = text.to_lowercase().find(&query.to_lowercase()) {
                                let start = floor_char_boundary(&text, pos.saturating_sub(60));
                                let end = ceil_char_boundary(&text, (pos + query.len() + 120).min(text.len()));
                                items.push(json!({
                                    "path": path.to_string_lossy(),
                                    "snippet": text[start..end].replace('\n', " ")
                                }));
                            }
                        }
                    }
                }
            }
            ToolOutput::list(items)
        })
    }
}

// ─── local_exec

struct LocalExec;

impl Tool for LocalExec {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "local_exec".into(),
            description: "在允许目录内执行白名单程序（node/npm/npx/pnpm/yarn/tsc/vite/python/python3/pip/pip3/uv/git/cargo/rustc/makensis/go；argv 数组，不经 shell），用于构建、依赖检查、脚本、Git 等操作。Python 依赖安装必须在授权目录内的虚拟环境或 --target 路径下，禁止写全局 site-packages。超时 30 秒。".into(),
            parameters: schema(
                &["argv"],
                json!({
                    "argv": { "type": "array", "items": { "type": "string" }, "description": "程序与参数数组，例如 [\"node\", \"-v\"]" },
                    "cwd": { "type": "string", "description": "工作目录，默认工作区根" }
                }),
            ),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let argv: Vec<String> = args
                .get("argv")
                .and_then(Value::as_array)
                .ok_or_else(|| ToolError::bad_args("argv 必须是字符串数组"))?
                .iter()
                .filter_map(Value::as_str)
                .map(|s| s.to_string())
                .collect();
            if argv.is_empty() {
                return Err(ToolError::bad_args("argv 不能为空"));
            }
            if argv.len() > 64 {
                return Err(ToolError::bad_args("argv 参数过多"));
            }
            let mut program = argv[0].to_string();
            let base_raw = program
                .rsplit(['\\', '/'])
                .next()
                .unwrap_or(&program)
                .to_ascii_lowercase();
            let base = base_raw.strip_suffix(".exe").unwrap_or(&base_raw);
            if !ALLOWED_PROGRAMS.contains(&base) {
                return Err(ToolError::bad_args(format!(
                    "程序不在白名单：{program}。允许：{}",
                    ALLOWED_PROGRAMS.join(", ")
                )));
            }
            let joined = argv.join(" ").to_lowercase();
            if FORBIDDEN_ARG_FRAGMENTS.iter().any(|f| joined.contains(f)) {
                return Err(ToolError::bad_args("命令包含被禁止的破坏性参数"));
            }
            let cwd = resolve_path(args.get("cwd").and_then(Value::as_str).unwrap_or(""))?;
            if let Some(resolved) = ensure_python_dep_isolation(&argv)? {
                program = resolved;
            }
            if !cwd.is_dir() {
                return Err(ToolError::bad_args(format!("工作目录不存在：{}", cwd.display())));
            }
            let display_cmd = std::iter::once(program.as_str())
                .chain(argv[1..].iter().map(String::as_str))
                .collect::<Vec<_>>()
                .join(" ");
            let mut cmd = tokio::process::Command::new(&program);
            cmd.args(&argv[1..]).current_dir(&cwd).kill_on_drop(true);
            let out = tokio::time::timeout(EXEC_TIMEOUT, cmd.output())
                .await
                .map_err(|_| ToolError::upstream("命令执行超过 30 秒，已终止"))?
                .map_err(|e| ToolError::internal(format!("启动命令失败：{e}")))?;
            let stdout_raw = String::from_utf8_lossy(&out.stdout);
            let stderr_raw = String::from_utf8_lossy(&out.stderr);
            let stdout: String = stdout_raw.chars().take(MAX_OUTPUT_CHARS).collect();
            let stderr: String = stderr_raw.chars().take(MAX_OUTPUT_CHARS).collect();
            let truncated = stdout_raw.chars().count() > MAX_OUTPUT_CHARS
                || stderr_raw.chars().count() > MAX_OUTPUT_CHARS;
            let code = out.status.code().unwrap_or(-1);
            let _ = record_action(
                ctx.pool,
                ctx.trace_id,
                "local_exec",
                "exec",
                Some(&cwd),
                None,
                Some(&display_cmd),
                &format!("exit={code}"),
            )
            .await;
            Ok(ToolOutput::json(
                json!({
                    "command": display_cmd,
                    "cwd": cwd.to_string_lossy(),
                    "exit_code": code,
                    "stdout": stdout,
                    "stderr": stderr,
                    "truncated": truncated
                })
                .to_string(),
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_traversal_is_rejected() {
        let root = std::env::temp_dir().join("readflow_local_tools_test");
        std::fs::create_dir_all(&root).unwrap();
        set_roots(vec![root.clone()], root.join("backups"));
        assert!(resolve_path("../outside.txt").is_err());
        assert!(resolve_path("sub/../../outside.txt").is_err());
        assert!(resolve_path("ok.md").unwrap().starts_with(&root));
        assert!(ensure_not_db(&root.join("readflow.db")).is_err());
        assert!(ensure_not_db(&root.join("notes.md")).is_ok());
    }

    #[test]
    fn forbidden_command_arguments_are_rejected() {
        let joined = "git push origin main --force".to_lowercase();
        assert!(FORBIDDEN_ARG_FRAGMENTS.iter().any(|f| joined.contains(f)));
        let safe = "npm run build".to_lowercase();
        assert!(!FORBIDDEN_ARG_FRAGMENTS.iter().any(|f| safe.contains(f)));
    }
}
