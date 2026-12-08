//! 本地 Markdown 笔记：文件是真源，索引只是缓存
//!
//! # 为什么笔记落在文件里，而不是数据库里
//! 用户在设置里指定一个**笔记根目录**，笔记就是一个普通的 `.md` 文件。这样它能被
//! Obsidian / Typora / VS Code 打开、被 Git 管理、被云盘同步。如果把正文搬进 SQLite
//! 再给个"导出"按钮，"保存路径可自定义"就退化成了它的降级版，而且同一篇观点会存在
//! 在两个地方——那是最难收拾的状态。
//!
//! 因此本模块的分工是：**文件所有内容变更由文件系统承担，SQLite 只保存"扫出来长什么样"**
//! （[`NoteMeta`]）与"谁引用了谁"（`note_links` 表）。索引随时可以丢弃重建，不会丢内容。
//!
//! # 与 `obsidian.rs` 的关系
//! `obsidian.rs` 负责把**文章**投影成 md 并写入 Vault，`projection` 用标记块区分
//! "机器内容"与"用户书写区"，重导出只替换块内。那些导出件同样会被本模块扫到
//! （`kind = article`），在应用里只读——因为在应用里改块内内容，下次重导出必丢。
//! 两者是同一批文件的两个视角，不是两套存储。
//!
//! # 外部改动怎么处理
//! **不做常驻文件监听**：inotify 有配额上限，且"我正在打字、外部改动覆盖了光标"
//! 是不可接受的失败模式。改为按需比对——打开时记下 `mtime`，保存时带上它；
//! 磁盘上的值变了就拒绝写入（[`write`] 返回 `CONFLICT:` 前缀），由前端让用户
//! 选择"重新载入"还是"仍然覆盖"。
//!
//! # 扫描的增量口径
//! `mtime` 未变的文件**不读内容**，直接跳过——笔记目录可能挂着云盘，全量读盘会很慢。
//! 代价是：新增一篇标题为 X 的笔记后，那些**早已存在**的、写着 `[[X]]` 的笔记，
//! 其双链要等它们自己被编辑或下一次 [`scan`] 全量重扫才会被识别。这是刻意接受的
//! 取舍：用"链接稍晚出现"换"每次进笔记页都全盘读一遍"。双链本来也随标题变化而失效，
//! 不存在严格一致的可能。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use sqlx::{FromRow, Row, SqlitePool};

use crate::db::Setting;

/// 设置键：笔记根目录的绝对路径
pub const KEY_ROOT: &str = "notes_root";

/// 删除笔记时的回收目录（相对根目录）
///
/// 不直接 `fs::remove_file`：笔记是用户的文件，误删没有第二份副本。移到回收目录后
/// 用户仍能在文件管理器里找回；同时它在扫描时被跳过，不会重新出现在列表里。
pub const TRASH_DIR: &str = ".readflow-trash";

/// 导入的 Markdown 资料落在笔记根目录下的这个子文件夹
///
/// 资料库只分两类：PDF（应用管副本）与 Markdown（就是笔记）。Markdown 导入后
/// 是一篇普通笔记——同一个编辑器、能被 `[[双链]]` 引用、有反链。单独放一个
/// 子文件夹只是为了不和用户手写的笔记混在一起；用户随时可以把它挪走，
/// 索引按相对路径跟随。
pub const IMPORT_DIR: &str = "导入";

/// 笔记附件的统一落点（相对根目录）
///
/// 与 Obsidian 的默认附件目录一致：截图粘贴进来后落在 `附件/`，用户在别处打开
/// 这篇笔记时图片路径仍然成立。不按笔记分子目录——`附件/` 里用
/// `<笔记名>-<时间戳>` 前缀区分来源，扁平比多层好找。
pub const ATTACH_DIR: &str = "附件";

/// 引用块里 `readflow://` 链接的前缀
const REF_SCHEME: &str = "readflow://";

/// 引文快照的最大长度（字符）
///
/// 索引里的 excerpt 只用于列表预览与反链提示，不承担"完整引文"的职责——完整引文
/// 就在 md 正文里。太长会让反链面板变成一篇小作文。
const MAX_EXCERPT: usize = 160;

// ─── 数据结构 ────────────────────────────────────────────────────────────────

/// 一篇笔记的索引行
///
/// 字段名与前端 `NoteMeta` 一一对应（serde 原样序列化，不做 camelCase 转换——
/// 本项目其余类型都走 snake_case，保持一致比"符合前端习惯"重要）。
#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct NoteMeta {
    pub id: i64,
    /// 相对笔记根目录的路径，统一用 `/` 分隔
    pub rel_path: String,
    pub title: String,
    /// `note` = 用户写的；`article` = 文章导出件（应用内只读）
    pub kind: String,
    /// `kind = article` 时归属的文章 id，其余为 0
    pub article_id: i64,
    /// 正文开头的一段纯文本，供列表预览
    pub excerpt: String,
    pub words: i64,
    /// 文件修改时间的秒级时间戳，用于判定外部改动
    pub mtime: i64,
    pub created_at: String,
    pub updated_at: String,
}

/// 读取单篇笔记的结果（正文 + 打开时刻的 mtime）
#[derive(Debug, Clone, Serialize)]
pub struct NoteFile {
    /// 索引行 id（0 = 尚未进索引，例如刚在文件管理器里创建、还没扫描）
    ///
    /// 反链查询需要它：按标题或路径反查会让"删了又建同名文件"串台。
    pub id: i64,
    pub rel_path: String,
    pub title: String,
    pub kind: String,
    pub content: String,
    /// 打开时的 mtime：保存时原样带回，用于冲突检测
    pub mtime: i64,
}

/// 一次扫描的结果
#[derive(Debug, Clone, Serialize)]
pub struct ScanReport {
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    pub total: usize,
}

/// 指向某篇笔记的一条反链（"谁引用了我"）
#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Backlink {
    /// 引用方的笔记 id
    pub note_id: i64,
    pub title: String,
    pub rel_path: String,
    /// 引用方写下的那段引文
    pub excerpt: String,
}

/// 汇编草稿：从一篇文章的高亮/批注生成 Markdown，尚未落盘
#[derive(Debug, Clone, Serialize)]
pub struct CompileDraft {
    /// 建议的笔记标题
    pub title: String,
    /// 完整 Markdown 文本
    pub markdown: String,
    /// 收进草稿的高亮条数
    pub highlight_count: usize,
}

/// 从正文里解析出的一条引用
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    /// `article` / `highlight` / `note`
    pub kind: &'static str,
    /// article_id / highlight_id；双链恒为 0（身份是标题文本）
    pub ref_id: i64,
    /// 引文快照；双链时是目标标题
    pub excerpt: String,
}

// ─── 根目录 ──────────────────────────────────────────────────────────────────

/// 读取笔记根目录
///
/// 未配置或配置的目录已不存在时返回 `None`——调用方据此提示"去设置里选一个目录"，
/// 而不是抛错。目录被用户删掉是正常情况（换了盘、清了文件夹），不该让整个笔记页崩掉。
pub async fn root(pool: &SqlitePool) -> Result<Option<PathBuf>, String> {
    let Some(raw) = Setting::get(pool, KEY_ROOT).await? else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let path = PathBuf::from(trimmed);
    if !path.is_dir() {
        return Ok(None);
    }
    Ok(Some(path))
}

/// 与 [`root`] 相同，但未配置时直接给出可读错误（写操作用）
async fn require_root(pool: &SqlitePool) -> Result<PathBuf, String> {
    root(pool).await?.ok_or_else(|| {
        "笔记根目录不可用：请在 设置 → 笔记 里选择一个已存在的文件夹".to_string()
    })
}

/// 清空索引（清除根目录配置时用）
///
/// 只删索引，磁盘上的笔记一个字节都不动。索引本来就是可重建的缓存，
/// 留着一批"旧根目录下的笔记"反而会让列表显示一批点不开的条目。
pub async fn clear_index(pool: &SqlitePool) -> Result<(), String> {
    sqlx::query("DELETE FROM note_links")
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM notes")
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

// ─── 路径安全 ────────────────────────────────────────────────────────────────

/// 把相对路径解析成根目录下的绝对路径
///
/// # 为什么必须校验
/// `rel_path` 一路从前端传进来，中间没有任何可信边界。一个 `../../.ssh/id_rsa`
/// 就能让"读笔记"变成"读任意文件"。这里做三件事：拒绝绝对路径、拒绝 `..` 段、
/// 拒绝空段与盘符残留；拼好之后再用 `starts_with(root)` 复核一次。
pub(crate) fn safe_join(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let rel = rel.trim().replace('\\', "/");
    if rel.is_empty() {
        return Err("路径为空".to_string());
    }
    if rel.starts_with('/') || rel.contains(':') {
        return Err(format!("不接受绝对路径：{}", rel));
    }
    let mut out = root.to_path_buf();
    for seg in rel.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err(format!("不接受越界路径：{}", rel));
        }
        out.push(seg);
    }
    if !out.starts_with(root) {
        return Err(format!("路径越界：{}", rel));
    }
    Ok(out)
}

/// 绝对路径 → 相对根目录的 `/` 分隔路径
fn rel_of(root: &Path, abs: &Path) -> Option<String> {
    let rel = abs.strip_prefix(root).ok()?;
    let mut parts: Vec<String> = Vec::new();
    for seg in rel.components() {
        parts.push(seg.as_os_str().to_string_lossy().to_string());
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

/// 文件修改时间（秒级）
fn mtime_secs(meta: &fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

// ─── 解析（纯函数，便于测试）─────────────────────────────────────────────────

/// 拆出 YAML frontmatter 与正文
///
/// 返回 `(frontmatter, body)`；没有 frontmatter 时前者为 `None`、后者是全文。
/// 用户手写的笔记很可能没有 frontmatter，调用方必须能接受这种情况。
pub(crate) fn split_frontmatter(content: &str) -> (Option<&str>, &str) {
    let mut lines = content.lines();
    // 首行必须是 `---`（允许前置空行，有些编辑器会自动补）
    let mut offset = 0usize;
    let mut first = None;
    for line in content.split_inclusive('\n') {
        let t = line.trim_end_matches(['\r', '\n']);
        if t.trim().is_empty() {
            offset += line.len();
            continue;
        }
        first = Some(t);
        break;
    }
    if first != Some("---") {
        return (None, content);
    }
    let _ = lines.next();
    let body_start = offset;
    let mut pos = offset + 3;
    if content[body_start..].starts_with("---\n") {
        pos = body_start + 4;
    } else if content[body_start..].starts_with("---\r\n") {
        pos = body_start + 5;
    } else if content[body_start..].len() == 3 {
        return (Some(""), "");
    }
    let rest = &content[pos..];
    // 找闭合的 `---` 行
    let mut cursor = 0usize;
    for line in rest.split_inclusive('\n') {
        let t = line.trim_end_matches(['\r', '\n']);
        if t.trim() == "---" {
            return (Some(&rest[..cursor]), &rest[cursor + line.len()..]);
        }
        cursor += line.len();
    }
    // 没有闭合：当成没有 frontmatter，整篇都是正文（宁可多显示，不要吞内容）
    (None, content)
}

/// 从 frontmatter 里取一个键的原始值（去掉包裹引号）
fn fm_value<'a>(frontmatter: &'a str, key: &str) -> Option<&'a str> {
    for line in frontmatter.lines() {
        let Some(rest) = line.trim().strip_prefix(key) else {
            continue;
        };
        let Some(rest) = rest.strip_prefix(':') else {
            continue;
        };
        let v = rest.trim().trim_matches('"').trim_matches('\'').trim();
        if !v.is_empty() {
            return Some(v);
        }
    }
    None
}

/// 判定笔记类型与归属文章
fn detect_kind(frontmatter: Option<&str>) -> (String, i64) {
    let Some(fm) = frontmatter else {
        return ("note".to_string(), 0);
    };
    let Some(id) = fm_value(fm, "readflow_id") else {
        return ("note".to_string(), 0);
    };
    if let Some(num) = id.strip_prefix("article:") {
        if let Ok(v) = num.trim().parse::<i64>() {
            return ("article".to_string(), v);
        }
    }
    ("note".to_string(), 0)
}

/// 取标题：frontmatter `title` → 正文第一个 `# ` → 文件名
fn extract_title(frontmatter: Option<&str>, body: &str, fallback: &str) -> String {
    if let Some(fm) = frontmatter {
        if let Some(t) = fm_value(fm, "title") {
            return t.to_string();
        }
    }
    for line in body.lines() {
        let t = line.trim_end();
        if let Some(rest) = t.strip_prefix("# ") {
            let title = rest.trim();
            if !title.is_empty() {
                return title.to_string();
            }
        }
    }
    // 文件名去掉扩展名
    let name = fallback
        .rsplit('/')
        .next()
        .unwrap_or(fallback)
        .trim_end_matches(".md")
        .trim_end_matches(".MD");
    if name.is_empty() {
        "未命名".to_string()
    } else {
        name.to_string()
    }
}

/// 去掉代码块与行内标记，只留可读正文（用于字数与摘要）
pub(crate) fn plain_body(body: &str) -> String {
    let mut out = String::new();
    let mut in_fence = false;
    for line in body.lines() {
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        // 图片与链接只留文字
        let cleaned = strip_inline(line);
        let trimmed = cleaned.trim();
        if trimmed.is_empty() {
            continue;
        }
        if out.is_empty() {
            out.push_str(trimmed);
        } else {
            out.push('\n');
            out.push_str(trimmed);
        }
    }
    out
}

/// 去掉一行里的 Markdown 标记（粗体、行内代码、链接语法、标题井号、引用符、列表符）
fn strip_inline(line: &str) -> String {
    let mut s = line.to_string();
    for mark in ["**", "__", "~~", "`"] {
        s = s.replace(mark, "");
    }
    s = s.replace("![[", "[[");
    // [文字](url) → 文字
    let mut out = String::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '[' {
            if let Some(close) = find_char(&chars, i + 1, ']') {
                let text: String = chars[i + 1..close].iter().collect();
                if chars.get(close + 1) == Some(&'(') {
                    if let Some(paren) = find_char(&chars, close + 2, ')') {
                        out.push_str(&text);
                        i = paren + 1;
                        continue;
                    }
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    let mut t = out
        .trim_start_matches('#')
        .trim_start_matches('>')
        .trim_start_matches(&['-', '*', '+', ' '][..]);
    // 任务列表的 `[ ]` / `[x]`
    t = t
        .trim_start_matches("[ ]")
        .trim_start_matches("[x]")
        .trim_start_matches("[X]");
    t.trim().to_string()
}

fn find_char(chars: &[char], from: usize, target: char) -> Option<usize> {
    let mut i = from;
    while i < chars.len() {
        if chars[i] == target {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// 统计字数：非空白字符数
///
/// 不用"按词计数"——中文没有空格分词，按词算会把一篇 3000 字的中文报成 300。
/// 字符数对中英混排也是最直观的口径，与阅读区「N 字」的算法一致。
fn count_words(plain: &str) -> i64 {
    plain.chars().filter(|c| !c.is_whitespace()).count() as i64
}

/// 生成一段用于列表预览的摘要
fn make_excerpt(plain: &str) -> String {
    let flat = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    for (n, ch) in flat.chars().enumerate() {
        if n >= MAX_EXCERPT {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

/// 解析正文里的引用
///
/// 支持两种写法，都来自 [`crate::notes`] 自己的产物，用户在 Obsidian 里手写也成立：
/// - `readflow://article/1234` 或 `readflow://article/1234?h=5678`（引用整篇 / 某句）
/// - `[[笔记标题]]` / `[[笔记标题|别名]]`（双链）
///
/// # 为什么引文要向上回看
/// 引用块写成
/// ```text
/// > 北方华创拿下两条产线……
/// > —— [芯智讯《…》](readflow://article/1234)
/// ```
/// 引文在链接的**上一行**，不在同一行。所以匹配到链接后向上收集连续的 `>` 行，
/// 取第一条作为快照。这样反链面板能直接显示"你当时引的是哪句话"，不必回原文取。
fn parse_references(content: &str) -> Vec<Reference> {
    let lines: Vec<&str> = content.lines().collect();
    let mut out: Vec<Reference> = Vec::new();

    for (idx, line) in lines.iter().enumerate() {
        // ① readflow:// 链接
        let mut search_from = 0usize;
        while let Some(pos) = line[search_from..].find(REF_SCHEME) {
            let start = search_from + pos + REF_SCHEME.len();
            let tail = &line[start..];
            let (kind, after) = if let Some(rest) = tail.strip_prefix("article/") {
                ("article", rest)
            } else if let Some(rest) = tail.strip_prefix("highlight/") {
                ("highlight", rest)
            } else {
                search_from = start;
                continue;
            };
            let (num, after) = take_digits(after);
            if num.is_empty() {
                search_from = start;
                continue;
            }
            let Ok(article_id) = num.parse::<i64>() else {
                search_from = start;
                continue;
            };
            // 高亮引用：`?h=` 给出高亮 id，此时 doc 指向文章、h 指向那一句
            let mut ref_id = article_id;
            let mut kind = kind;
            if kind == "article" {
                if let Some(rest) = after.strip_prefix("?h=") {
                    let (hid, _) = take_digits(rest);
                    if let Ok(v) = hid.parse::<i64>() {
                        kind = "highlight";
                        ref_id = v;
                    }
                }
            }
            let excerpt = quoted_above(&lines, idx);
            push_unique(&mut out, kind, ref_id, excerpt);
            search_from = start;
        }

        // ② 双链
        let mut from = 0usize;
        while let Some(pos) = line[from..].find("[[") {
            let begin = from + pos + 2;
            let Some(end_rel) = line[begin..].find("]]") else {
                break;
            };
            let inner = &line[begin..begin + end_rel];
            // `[[标题|别名]]` 只认标题部分
            let title = inner.split('|').next().unwrap_or(inner).trim();
            if !title.is_empty() {
                push_unique(&mut out, "note", 0, title.to_string());
            }
            from = begin + end_rel + 2;
        }
    }
    out
}

/// 读一段连续数字
fn take_digits(s: &str) -> (&str, &str) {
    let end = s
        .char_indices()
        .find(|(_, c)| !c.is_ascii_digit())
        .map(|(i, _)| i)
        .unwrap_or(s.len());
    s.split_at(end)
}

/// 向上收集引用块的正文，取第一条非"——"开头的行
fn quoted_above(lines: &[&str], idx: usize) -> String {
    let mut collected: Vec<String> = Vec::new();
    let mut i = idx;
    while i > 0 {
        i -= 1;
        let t = lines[i].trim();
        let Some(rest) = t.strip_prefix('>') else {
            break;
        };
        let cleaned = strip_inline(rest);
        if cleaned.is_empty() {
            continue;
        }
        collected.push(cleaned);
    }
    // collected 是自下而上收集的，最后一条才是引文首行
    let first = collected
        .iter()
        .rev()
        .find(|s| !s.starts_with('—') && !s.starts_with('-'))
        .cloned()
        .unwrap_or_default();
    let mut out = String::new();
    for (n, ch) in first.chars().enumerate() {
        if n >= MAX_EXCERPT {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

fn push_unique(out: &mut Vec<Reference>, kind: &'static str, ref_id: i64, excerpt: String) {
    if let Some(slot) = out
        .iter_mut()
        .find(|r| r.kind == kind && r.ref_id == ref_id && r.excerpt == excerpt)
    {
        // 同一条重复出现：保留第一次的 excerpt（通常是更完整的那段）
        if slot.excerpt.is_empty() && !excerpt.is_empty() {
            slot.excerpt = excerpt;
        }
        return;
    }
    out.push(Reference {
        kind,
        ref_id,
        excerpt,
    });
}

// ─── 扫描 ────────────────────────────────────────────────────────────────────

/// 扫描笔记目录，增量更新索引
///
/// # 参数
/// * `full` - `true` 时忽略 mtime 全部重解析（"修复索引"入口用）
///
/// # 返回值
/// 增/改/删的条数与当前总数
pub async fn scan(pool: &SqlitePool, full: bool) -> Result<ScanReport, String> {
    let root = require_root(pool).await?;

    // 1. 收集磁盘上的全部 .md（跳过隐藏目录与回收站）
    let mut found: Vec<(String, PathBuf, i64)> = Vec::new();
    walk(&root, &root, &mut found)?;

    // 2. 现有索引：rel_path → (id, mtime)；另按 uid 建一份反查表
    //
    // uid 反查表用于识别"同一篇笔记换了路径"（应用外改名 / 移动）。没有它，改名
    // 会被当成"删旧建新"，旧行上的批注与双链随旧行一起消失——用户在 Obsidian 里
    // 整理一次目录，高亮就静默丢光。
    let mut existing: Vec<(i64, String, i64, String)> = sqlx::query_as(
        "SELECT id, rel_path, mtime, note_uid FROM notes",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut existing_map: std::collections::HashMap<String, (i64, i64)> =
        std::collections::HashMap::new();
    let mut uid_map: std::collections::HashMap<String, (i64, String)> =
        std::collections::HashMap::new();
    for (id, rel, mtime, uid) in existing.drain(..) {
        existing_map.insert(rel.clone(), (id, mtime));
        if !uid.trim().is_empty() {
            uid_map.insert(uid, (id, rel));
        }
    }

    let mut added = 0usize;
    let mut updated = 0usize;
    // (旧行 id, 新行 id)：文件换了路径但 uid 没变，稍后把批注与双链搬过去
    let mut rebind: Vec<(i64, i64)> = Vec::new();

    for (rel, abs, mtime) in &found {
        let hit = existing_map.remove(rel);
        let need = match hit {
            Some((_, old)) if !full && old == *mtime => false,
            _ => true,
        };
        if !need {
            continue;
        }
        let content = match fs::read_to_string(abs) {
            Ok(c) => c,
            Err(_) => {
                // 读不出来（权限、坏了、正在被写）就跳过，不中断整次扫描
                continue;
            }
        };
        let new_id = upsert(pool, rel, &content, *mtime).await?;
        if hit.is_some() {
            updated += 1;
        } else {
            added += 1;
            // 新路径：看看有没有"同一篇"的旧行还挂在别的路径上
            let (fm, _) = split_frontmatter(&content);
            let uid = note_uid_of(fm);
            if !uid.is_empty() {
                if let Some((old_id, old_rel)) = uid_map.remove(&uid) {
                    if old_id != new_id {
                        // 旧行不再算"已删除"：它只是换了名字
                        existing_map.remove(&old_rel);
                        rebind.push((old_id, new_id));
                    }
                }
            }
        }
    }

    // 3. 先处理"改了名但还在"的行：把批注与双链搬到新行，再删旧行
    //
    // 顺序必须在删除之前：`delete_annotations_of_note` 一旦跑过，批注就找不回来了。
    for (old_id, new_id) in rebind {
        crate::documents::rebind_annotations(pool, old_id, new_id).await?;
        sqlx::query("UPDATE note_links SET note_id = ? WHERE note_id = ?")
            .bind(new_id)
            .bind(old_id)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
        sqlx::query("DELETE FROM notes WHERE id = ?")
            .bind(old_id)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
    }

    // 4. 剩下的是磁盘上已不存在的 → 连 links 一起删
    let mut removed = 0usize;
    for (_, (id, _)) in existing_map.drain() {
        sqlx::query("DELETE FROM note_links WHERE note_id = ?")
            .bind(id)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
        sqlx::query("DELETE FROM notes WHERE id = ?")
            .bind(id)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
        // 文件在应用外被移走或改名：旧路径的索引行消失，挂在它上面的高亮批注
        // 一起清掉（新路径是一行新记录，接不回旧批注）
        crate::documents::delete_annotations_of_note(pool, id).await?;
        removed += 1;
    }

    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM notes")
        .fetch_one(pool)
        .await
        .map_err(|e| e.to_string())?;

    Ok(ScanReport {
        added,
        updated,
        removed,
        total: total as usize,
    })
}

/// 递归收集 .md 文件
fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, PathBuf, i64)>) -> Result<(), String> {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return Ok(()),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            // 隐藏目录：.obsidian（Obsidian 配置）、.git、.readflow-trash
            continue;
        }
        if path.is_dir() {
            walk(&path, root, out)?;
            continue;
        }
        let is_md = name.to_lowercase().ends_with(".md");
        if !is_md {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let Some(rel) = rel_of(root, &path) else {
            continue;
        };
        out.push((rel, path, mtime_secs(&meta)));
    }
    Ok(())
}

/// 写入或更新一篇笔记的索引行与出边
async fn upsert(
    pool: &SqlitePool,
    rel: &str,
    content: &str,
    mtime: i64,
) -> Result<i64, String> {
    let (fm, body) = split_frontmatter(content);
    let (kind, article_id) = detect_kind(fm);
    let title = extract_title(fm, body, rel);
    let plain = plain_body(body);
    let words = count_words(&plain);
    let excerpt = make_excerpt(&plain);
    let uid = note_uid_of(fm);

    let id: i64 = sqlx::query(
        "INSERT INTO notes (rel_path, title, kind, article_id, excerpt, words, mtime, note_uid, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, CURRENT_TIMESTAMP) \
         ON CONFLICT(rel_path) DO UPDATE SET \
           title = excluded.title, kind = excluded.kind, article_id = excluded.article_id, \
           excerpt = excluded.excerpt, words = excluded.words, mtime = excluded.mtime, \
           note_uid = excluded.note_uid, \
           updated_at = CURRENT_TIMESTAMP \
         RETURNING id",
    )
    .bind(rel)
    .bind(&title)
    .bind(&kind)
    .bind(article_id)
    .bind(&excerpt)
    .bind(words)
    .bind(mtime)
    .bind(&uid)
    .fetch_one(pool)
    .await
    .map_err(|e| e.to_string())?
    .get::<i64, _>("id");

    // 出边整组重建：解析结果就是当前文件的完整真相，增量合并反而容易留脏边
    sqlx::query("DELETE FROM note_links WHERE note_id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;

    for r in parse_references(body) {
        sqlx::query(
            "INSERT OR IGNORE INTO note_links (note_id, kind, ref_id, excerpt) VALUES (?, ?, ?, ?)",
        )
        .bind(id)
        .bind(r.kind)
        .bind(r.ref_id)
        .bind(&r.excerpt)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    }

    Ok(id)
}

// ─── 读写 ────────────────────────────────────────────────────────────────────

/// 读一篇笔记
pub async fn read(pool: &SqlitePool, rel: &str) -> Result<NoteFile, String> {
    let root = require_root(pool).await?;
    let abs = safe_join(&root, rel)?;
    let meta = fs::metadata(&abs).map_err(|e| format!("读不到这篇笔记：{}", e))?;
    if meta.is_dir() {
        return Err("这是一个文件夹，不是笔记".to_string());
    }
    let content = fs::read_to_string(&abs).map_err(|e| format!("读不到这篇笔记：{}", e))?;
    let (fm, body) = split_frontmatter(&content);
    let (kind, _) = detect_kind(fm);
    let title = extract_title(fm, body, rel);
    let id: i64 = sqlx::query_scalar("SELECT id FROM notes WHERE rel_path = ?")
        .bind(rel)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
        .unwrap_or(0);
    Ok(NoteFile {
        id,
        rel_path: rel.to_string(),
        title,
        kind,
        content,
        mtime: mtime_secs(&meta),
    })
}

/// 保存一篇笔记（原子写 + 冲突检测）
///
/// # 参数
/// * `expect_mtime` - 打开时读到的 mtime。与磁盘上的值不一致即判定"文件被外部修改"，
///   返回以 `CONFLICT:` 开头的错误，由前端让用户选择重新载入或覆盖。
///   传 0 表示"不校验"（新建后的首次写入）。
///
/// # 返回值
/// 写入后的新 mtime
pub async fn write(
    pool: &SqlitePool,
    rel: &str,
    content: &str,
    expect_mtime: i64,
) -> Result<i64, String> {
    let root = require_root(pool).await?;
    let abs = safe_join(&root, rel)?;

    if expect_mtime > 0 {
        if let Ok(meta) = fs::metadata(&abs) {
            let disk = mtime_secs(&meta);
            if disk != expect_mtime {
                return Err(format!(
                    "CONFLICT:文件已被外部修改（磁盘 {} / 打开时 {}），未写入",
                    disk, expect_mtime
                ));
            }
        }
    }

    // 临时文件与目标同目录：跨目录 rename 会退化成"复制 + 删"，不再原子
    let tmp = abs.with_extension("md.tmp");
    fs::write(&tmp, content).map_err(|e| format!("写入失败：{}", e))?;
    fs::rename(&tmp, &abs).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("保存失败：{}", e)
    })?;

    let mtime = fs::metadata(&abs).map(|m| mtime_secs(&m)).unwrap_or(0);
    upsert(pool, rel, content, mtime).await?;
    Ok(mtime)
}

/// 新建一篇笔记，返回相对路径
///
/// # 参数
/// * `title` - 笔记标题，同时用于生成文件名
/// * `folder` - 相对根目录的子目录（空 = 根目录）
///
/// # 为什么默认放根目录
/// 用户随时能在文件管理器或 Obsidian 里把它移到任何目录——索引按相对路径跟踪，
/// 移动后旧路径被识别为"已删除"、新路径被识别为"新增"，内容不受影响。
/// 这就是"文件是真源"的红利：应用不需要提供一个"移动笔记"的功能。
pub async fn create(pool: &SqlitePool, title: &str, folder: &str) -> Result<String, String> {
    let root = require_root(pool).await?;
    let clean_title = title.trim();
    let title = if clean_title.is_empty() {
        "未命名".to_string()
    } else {
        clean_title.to_string()
    };
    let stem = sanitize_filename(&title);
    let dir_rel = folder.trim().trim_matches('/');
    let dir_abs = if dir_rel.is_empty() {
        root.clone()
    } else {
        safe_join(&root, dir_rel)?
    };
    fs::create_dir_all(&dir_abs).map_err(|e| format!("创建目录失败：{}", e))?;
    let name = unique_name(&dir_abs, &stem)?;

    let rel = if dir_rel.is_empty() {
        name.clone()
    } else {
        format!("{}/{}", dir_rel, name)
    };
    let abs = dir_abs.join(&name);

    let content = format!(
        "---\nreadflow_id: note:{}\ncreated: {}\ntitle: \"{}\"\n---\n\n# {}\n\n",
        new_note_id(),
        chrono::Local::now().format("%Y-%m-%d"),
        title.replace('"', "'"),
        title
    );
    fs::write(&abs, &content).map_err(|e| format!("新建失败：{}", e))?;
    let mtime = fs::metadata(&abs).map(|m| mtime_secs(&m)).unwrap_or(0);
    upsert(pool, &rel, &content, mtime).await?;
    Ok(rel)
}

/// 新建一篇带正文的笔记（正文接在骨架之后），返回相对路径
///
/// 与 [`create`] 的区别只有一点：调用方给的是**正文**，不是整篇内容。
/// frontmatter 仍由本模块生成——`readflow_id` 是索引与批注的稳定身份，交给调用方
/// （尤其是前端）自己编，等于让两个地方各自发明 ID 格式。
///
/// # 为什么先写骨架再追加
/// 目录创建、文件名净化、重名序号这三件事在 [`create`] 里已经完整实现过一遍。
/// 复制一份出来只为了省一次文件读写，会让"重名规则改两处"变成必然的将来事故。
///
/// # 为什么落在「对话沉淀」
/// 这是**自产**内容（Agent 问答的整理），不是外部导入的 Markdown。全塞进「导入」会让
/// 资料库分不清哪份是原文、哪份是自己的推论，而研究场景恰恰最忌讳把两者混为一谈。
///
/// # 参数
/// * `pool` - 数据库连接池
/// * `title` - 笔记标题
/// * `body` - Markdown 正文（不含 frontmatter 与 H1）
///
/// # 返回值
/// 新笔记的相对路径
///
/// # 错误
/// 笔记根目录不可用、创建或写入失败时返回错误信息
pub async fn create_with_body(
    pool: &SqlitePool,
    title: &str,
    body: &str,
) -> Result<String, String> {
    let rel = create(pool, title, "对话沉淀").await?;
    let root = require_root(pool).await?;
    let abs = safe_join(&root, &rel)?;
    // 骨架末尾已经有一个空行，直接拼接正文即可
    let head = fs::read_to_string(&abs).map_err(|e| format!("读取新笔记失败：{}", e))?;
    let content = format!("{head}{}", body.trim_start_matches('\n'));
    fs::write(&abs, &content).map_err(|e| format!("写入正文失败：{}", e))?;
    let mtime = fs::metadata(&abs).map(|m| mtime_secs(&m)).unwrap_or(0);
    upsert(pool, &rel, &content, mtime).await?;
    Ok(rel)
}

/// 重命名笔记：改文件名 + frontmatter 的 `title:` + 正文首个 `# `
///
/// # 为什么三处一起改
/// 文件名、frontmatter、H1 是同一件事的三个副本。只改文件名，Obsidian 里的标题
/// 仍是旧的；只改 H1，列表排序（按 title）不会变。三者不一致时，用户会以为改名失败。
///
/// # 为什么用 UPDATE 而不是删旧建新
/// 笔记行 id 是批注（`doc_annotations.note_id`）与双链（`note_links.note_id`）的
/// 外键目标。删旧建新会让 id 变化，批注与双链就断了。这里只改 `rel_path`。
///
/// # 断链说明
/// 双链身份是**标题文本**（`[[标题]]`），改名后别人指向旧标题的链接自然失效。
/// 这是既有决定（见 `notes.rs` 关于双链身份的注释），不做全库重写。
///
/// # 参数
/// * `rel` - 当前相对路径
/// * `new_title` - 新标题；净化后为空时返回错误（不允许把笔记名改成空白）
///
/// # 返回值
/// 新的相对路径（与旧路径相同表示标题没变）
///
/// # 错误
/// 根目录不可用、文件不存在、新标题非法、重名超限、改名失败时返回错误
pub async fn rename(pool: &SqlitePool, rel: &str, new_title: &str) -> Result<String, String> {
    let root = require_root(pool).await?;
    let abs = safe_join(&root, rel)?;
    if !abs.exists() {
        return Err("笔记文件不存在（可能已被外部删除或移动）".to_string());
    }

    let raw = fs::read_to_string(&abs).map_err(|e| format!("读取笔记失败：{}", e))?;
    let stem = sanitize_filename(new_title);
    let dir_rel = rel.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    let dir_abs = if dir_rel.is_empty() {
        root.clone()
    } else {
        safe_join(&root, dir_rel)?
    };

    let current_stem = abs
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    if stem == current_stem {
        // 文件名没变，但 title / H1 可能不一致：仍走一遍正文同步，路径原样返回
        let content = rewrite_title(&raw, &stem);
        let tmp = abs.with_extension("md.tmp");
        fs::write(&tmp, &content).map_err(|e| format!("写入失败：{}", e))?;
        fs::rename(&tmp, &abs).map_err(|e| format!("保存失败：{}", e))?;
        let mtime = fs::metadata(&abs).map(|m| mtime_secs(&m)).unwrap_or(0);
        upsert(pool, rel, &content, mtime).await?;
        return Ok(rel.to_string());
    }

    let name = unique_name(&dir_abs, &stem)?;
    let new_rel = if dir_rel.is_empty() {
        name.clone()
    } else {
        format!("{}/{}", dir_rel, name)
    };
    let new_abs = dir_abs.join(&name);

    let content = rewrite_title(&raw, stem.trim_end_matches(".md"));
    let tmp = new_abs.with_extension("md.tmp");
    fs::write(&tmp, &content).map_err(|e| format!("写入失败：{}", e))?;
    fs::rename(&tmp, &new_abs).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("改名失败：{}", e)
    })?;
    // 旧文件删掉：先写新文件再删旧的，中途失败最多留一份副本，不会两边都没有
    let _ = fs::remove_file(&abs);

    let mtime = fs::metadata(&new_abs).map(|m| mtime_secs(&m)).unwrap_or(0);
    // 只改路径，保住行 id —— 批注与双链都挂在 id 上
    let affected = sqlx::query(
        "UPDATE notes SET rel_path = ?, title = ?, mtime = ?, updated_at = CURRENT_TIMESTAMP \
         WHERE rel_path = ?",
    )
    .bind(&new_rel)
    .bind(stem.trim_end_matches(".md"))
    .bind(mtime)
    .bind(rel)
    .execute(pool)
    .await
    .map_err(|e| format!("更新索引失败：{}", e))?
    .rows_affected();

    if affected == 0 {
        // 索引里没有这行（刚被清理过）：补一行，别让笔记在列表里消失
        upsert(pool, &new_rel, &content, mtime).await?;
    } else {
        // 重建出边：正文里的 `readflow://article/N` 与 `[[双链]]` 没变，但 excerpt
        // 与标题相关字段可能变，整组重建最省心
        upsert(pool, &new_rel, &content, mtime).await?;
    }
    Ok(new_rel)
}

/// 同步 frontmatter 的 `title:` 与正文首个 `# ` 行
///
/// 只动这两处，其余内容一个字节不改：笔记是用户的文件，任何"顺手规范化"都是越界。
fn rewrite_title(content: &str, title: &str) -> String {
    let (fm, body) = split_frontmatter(content);
    let escaped = title.replace('"', "'");

    let new_fm = match fm {
        Some(fm) => {
            let mut lines: Vec<String> = Vec::new();
            let mut replaced = false;
            for line in fm.lines() {
                if line.trim_start().starts_with("title:") {
                    lines.push(format!("title: \"{}\"", escaped));
                    replaced = true;
                } else {
                    lines.push(line.to_string());
                }
            }
            if !replaced {
                lines.push(format!("title: \"{}\"", escaped));
            }
            format!("---\n{}\n---\n", lines.join("\n"))
        }
        None => format!("---\ntitle: \"{}\"\n---\n", escaped),
    };

    let mut out = String::with_capacity(content.len() + 32);
    out.push_str(&new_fm);

    let mut done = false;
    for line in body.lines() {
        if !done && line.trim_end().starts_with("# ") {
            out.push_str(&format!("# {}\n", title));
            done = true;
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if !done {
        out.push_str(&format!("\n# {}\n", title));
    }
    out
}

/// 让模型根据正文起一个标题
///
/// # 为什么只给前 2000 字
/// 标题只需要"这篇在讲什么"，不需要全部细节。全文送进去既慢又贵，长笔记还会
/// 挤掉真正有用的开头。
///
/// # 提示词约束
/// 只要标题本身：不带引号书名号、不带「标题：」前缀、不加句号、12–20 字、
/// 陈述式名词短语。模型经常无视这些，所以返回后还要在代码里清一遍——**提示词
/// 负责要求，代码负责保证**。
///
/// # 参数
/// * `pool` - 连接池（读 AI 配置）
/// * `content` - 笔记正文（可含 frontmatter，内部会剥掉）
///
/// # 返回值
/// 清理后的标题
///
/// # 错误
/// AI 未配置、调用失败、返回内容清理后为空时返回错误
pub async fn suggest_title(pool: &SqlitePool, content: &str) -> Result<String, String> {
    let (_fm, body) = split_frontmatter(content);
    let plain = plain_body(body);
    let excerpt: String = plain.chars().take(2000).collect();
    if excerpt.trim().chars().count() < 20 {
        return Err("正文太短，先写几句再起标题".to_string());
    }

    let provider = crate::ai::load_provider(pool, "agnes")
        .await
        .map_err(|_| {
            "需要配置 AI 提供商的 URL / Key / 模型，请在「设置 → AI」中完善".to_string()
        })?;

    let prompt = format!(
        "下面是一篇笔记的正文。请为它起一个标题。\n\n         要求：\n         1. 只输出标题本身，不要任何解释、引号、书名号、Markdown 标记；\n         2. 不要以「标题：」「题目：」开头，结尾不加句号；\n         3. 12–20 个字，陈述式名词短语，能看出这篇在讲什么；\n         4. 不要用「本文」「浅谈」「漫谈」这类空词。\n\n         正文：\n{}",
        excerpt
    );

    let raw = crate::ai::chat_completion(&provider, &prompt, Some(0.3), "起标题").await?;
    let title = clean_title(&raw);
    if title.is_empty() {
        return Err("模型没有给出可用的标题，请再试一次".to_string());
    }
    Ok(title)
}

/// 清理模型返回的标题
///
/// 模型经常带着引号、《》、`#`、前缀一起返回；这些进了文件名就是脏字符。
/// 清理是确定性的，不依赖模型听话。
fn clean_title(raw: &str) -> String {
    let line = raw
        .lines()
        .map(|l| l.trim())
        .find(|l| !l.is_empty())
        .unwrap_or("");

    let mut t = line.trim_start_matches(['#', '*', '-', ' ']).to_string();
    for prefix in ["标题：", "标题:", "题目：", "题目:", "Title:", "title:"] {
        if let Some(rest) = t.strip_prefix(prefix) {
            t = rest.trim().to_string();
        }
    }
    let t = t.trim_matches(|c: char| {
        matches!(
            c,
            '"' | '\'' | '《' | '》' | '「' | '」' | '“' | '”' | '‘' | '’' | '【' | '】' | ' '
        )
    });
    let t = t.trim_end_matches(['。', '.', '，', ',', '；', ';', '！', '!', '？', '?']);
    t.chars().take(40).collect::<String>().trim().to_string()
}

/// 在目录里给词干找一个没用过的文件名：重名加序号，绝不覆盖已有笔记
fn unique_name(dir_abs: &Path, stem: &str) -> Result<String, String> {
    unique_file(dir_abs, stem, "md")
}

/// 同 [`unique_name`]，但扩展名可指定（附件用）
fn unique_file(dir_abs: &Path, stem: &str, ext: &str) -> Result<String, String> {
    let mut name = format!("{}.{}", stem, ext);
    let mut n = 2;
    while dir_abs.join(&name).exists() {
        name = format!("{} ({}).{}", stem, n, ext);
        n += 1;
        if n > 999 {
            return Err("同名文件过多，换个名字吧".to_string());
        }
    }
    Ok(name)
}

/// 导入一份 Markdown 文件，返回它的相对路径
///
/// 文件被**复制**进 `导入/` 子文件夹（原文件不动），之后就是一篇普通笔记。
/// 内容一字不改——不加 frontmatter、不换行符转换：用户在别处写好的文档应当
/// 原样进来，任何"顺手规范化"都是对用户文件的擅自修改。
///
/// 非法文件名（净化后为空）与编码问题在落盘前就拒绝：笔记目录是用户的
/// Vault，不该出现一个打不开的坏文件。
pub async fn import_file(pool: &SqlitePool, src: &Path) -> Result<String, String> {
    let root = require_root(pool).await?;
    let file_name = src
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .ok_or("不是有效的文件路径")?;
    let stem_src = src
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let stem = sanitize_filename(&stem_src);

    let bytes = fs::read(src).map_err(|e| format!("{}：读取失败：{}", file_name, e))?;
    let content = String::from_utf8(bytes)
        .map_err(|_| format!("{}：不是 UTF-8 编码的文本，无法作为笔记打开", file_name))?;

    let dir_abs = root.join(IMPORT_DIR);
    fs::create_dir_all(&dir_abs).map_err(|e| format!("创建「{}」目录失败：{}", IMPORT_DIR, e))?;
    let name = unique_name(&dir_abs, &stem)?;
    let abs = dir_abs.join(&name);
    fs::write(&abs, &content).map_err(|e| format!("{}：写入笔记目录失败：{}", file_name, e))?;

    let rel = format!("{}/{}", IMPORT_DIR, name);
    let mtime = fs::metadata(&abs).map(|m| mtime_secs(&m)).unwrap_or(0);
    upsert(pool, &rel, &content, mtime).await?;
    Ok(rel)
}

/// 保存一张图片附件，返回它在笔记根目录下的相对路径
///
/// # 落点与命名
/// 统一放 `附件/`，文件名 `<笔记名>-<时间戳>.<ext>`，重名自动加序号。用笔记名做
/// 前缀是为了在文件管理器里一眼看出这张图是从哪篇笔记来的——`附件/` 是扁平的，
/// 不按笔记分目录（翻笔记时不用来回跳文件夹）。
///
/// # 为什么内容走字节而不是路径
/// 粘贴板里的图片没有路径；拖拽虽然在桌面端能拿到路径，但 WebView 关掉原生拖放
/// 后拿到的也只有 `File` 对象。两条入口都只有字节，接口就按字节设计，前端不需要
/// 为两种来源写两套逻辑。
///
/// # 返回值
/// `/` 分隔的相对路径（如 `附件/周报-20261206-144000.png`），前端直接拼进
/// `![](<路径>)`。**不返回绝对路径**：md 里写绝对路径，换台机器就全是裂图。
pub async fn save_attachment(
    pool: &SqlitePool,
    note_rel: &str,
    file_name: &str,
    data: &[u8],
) -> Result<String, String> {
    if data.is_empty() {
        return Err("图片内容为空".to_string());
    }
    if data.len() > 32 * 1024 * 1024 {
        return Err("图片过大（上限 32 MB）".to_string());
    }
    let ext = Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !crate::asset::is_allowed_ext(&ext) {
        return Err(format!("不支持的图片格式：{}", if ext.is_empty() { "未知" } else { &ext }));
    }

    let root = require_root(pool).await?;
    let note_stem = Path::new(note_rel)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let stem = sanitize_filename(&note_stem);
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();

    let dir_abs = root.join(ATTACH_DIR);
    fs::create_dir_all(&dir_abs).map_err(|e| format!("创建「{}」目录失败：{}", ATTACH_DIR, e))?;
    let name = unique_file(&dir_abs, &format!("{}-{}", stem, stamp), &ext)?;
    fs::write(dir_abs.join(&name), data).map_err(|e| format!("写入附件失败：{}", e))?;

    Ok(format!("{}/{}", ATTACH_DIR, name))
}

/// 删除一篇笔记：移进回收目录，不真删
///
/// 若这篇笔记已纳入研究时间线，影子文章与它的事件一并删除：笔记都进回收站了，
/// 时间线上还留着"来自某篇笔记"的事件，点开来源是死链。删除前先把映射清掉，
/// 删除后可就在 notes 表里查不到 uid 了。
pub async fn delete(pool: &SqlitePool, rel: &str) -> Result<(), String> {
    crate::local::detach_note(pool, rel).await?;
    let root = require_root(pool).await?;
    let abs = safe_join(&root, rel)?;
    if !abs.exists() {
        // 文件已经不在了：清掉索引即可，不报错
        purge_index(pool, rel).await?;
        return Ok(());
    }
    let trash = root.join(TRASH_DIR);
    fs::create_dir_all(&trash).map_err(|e| format!("创建回收目录失败：{}", e))?;
    let filename = abs
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "note.md".to_string());
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let mut dest = trash.join(format!("{}-{}", stamp, filename));
    let mut n = 2;
    while dest.exists() {
        dest = trash.join(format!("{}-{}-{}", stamp, n, filename));
        n += 1;
    }
    fs::rename(&abs, &dest).map_err(|e| format!("移动到回收目录失败：{}", e))?;
    purge_index(pool, rel).await?;
    Ok(())
}

async fn purge_index(pool: &SqlitePool, rel: &str) -> Result<(), String> {
    if let Some(id) = sqlx::query("SELECT id FROM notes WHERE rel_path = ?")
        .bind(rel)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
        .map(|r| r.get::<i64, _>("id"))
    {
        sqlx::query("DELETE FROM note_links WHERE note_id = ?")
            .bind(id)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
        // 批注离开原文没有独立存在的意义；文件进了回收目录也带不回去
        crate::documents::delete_annotations_of_note(pool, id).await?;
    }
    sqlx::query("DELETE FROM notes WHERE rel_path = ?")
        .bind(rel)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// 文件名净化：去掉路径分隔符与 Windows 非法字符，限长
fn sanitize_filename(title: &str) -> String {
    let mut out = String::new();
    for ch in title.chars() {
        if matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\n' | '\r' | '\t') {
            out.push(' ');
            continue;
        }
        out.push(ch);
    }
    let trimmed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut limited: String = trimmed.chars().take(80).collect();
    limited = limited.trim().trim_end_matches('.').to_string();
    if limited.is_empty() {
        "未命名".to_string()
    } else {
        limited
    }
}

/// 读 frontmatter 里的 `readflow_id`（形如 `note:1a2b3c`）
///
/// 这是笔记的**身份**，与路径无关。文件在应用外被改名 / 移动时，路径变了但 uid
/// 不变——扫描据此把批注与双链接回同一行，而不是"删旧建新"把批注一起清掉。
/// 没有 uid（外部导入的旧文件）时返回空串，调用方按"接不回"处理。
fn note_uid_of(frontmatter: Option<&str>) -> String {
    frontmatter
        .and_then(|fm| fm_value(fm, "readflow_id"))
        .map(|v| v.trim().to_string())
        .unwrap_or_default()
}

/// 生成笔记身份标识（毫秒时间戳，创建是串行的，碰撞概率可忽略）
fn new_note_id() -> String {
    let millis = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("{:x}", millis)
}

// ─── 列表 ────────────────────────────────────────────────────────────────────

/// 从索引读笔记列表
///
/// # 参数
/// * `kind` - `note` / `article` / 空串表示全部
/// * `query` - 标题与摘要的关键字（空串表示不过滤）
pub async fn list(
    pool: &SqlitePool,
    kind: &str,
    query: &str,
) -> Result<Vec<NoteMeta>, String> {
    let like = format!("%{}%", query.trim());
    let rows = match (kind.trim().is_empty(), query.trim().is_empty()) {
        (true, true) => {
            sqlx::query_as::<_, NoteMeta>(
                "SELECT id, rel_path, title, kind, article_id, excerpt, words, mtime, \
                 created_at, updated_at FROM notes ORDER BY updated_at DESC, id DESC",
            )
            .fetch_all(pool)
            .await
        }
        (true, false) => {
            sqlx::query_as::<_, NoteMeta>(
                "SELECT id, rel_path, title, kind, article_id, excerpt, words, mtime, \
                 created_at, updated_at FROM notes \
                 WHERE title LIKE ? OR excerpt LIKE ? \
                 ORDER BY updated_at DESC, id DESC",
            )
            .bind(&like)
            .bind(&like)
            .fetch_all(pool)
            .await
        }
        (false, true) => {
            sqlx::query_as::<_, NoteMeta>(
                "SELECT id, rel_path, title, kind, article_id, excerpt, words, mtime, \
                 created_at, updated_at FROM notes WHERE kind = ? \
                 ORDER BY updated_at DESC, id DESC",
            )
            .bind(kind.trim())
            .fetch_all(pool)
            .await
        }
        (false, false) => {
            sqlx::query_as::<_, NoteMeta>(
                "SELECT id, rel_path, title, kind, article_id, excerpt, words, mtime, \
                 created_at, updated_at FROM notes WHERE kind = ? AND (title LIKE ? OR excerpt LIKE ?) \
                 ORDER BY updated_at DESC, id DESC",
            )
            .bind(kind.trim())
            .bind(&like)
            .bind(&like)
            .fetch_all(pool)
            .await
        }
    };
    rows.map_err(|e| e.to_string())
}

/// 按标题模糊查笔记（内联引用搜索用）
pub async fn search_titles(pool: &SqlitePool, query: &str, limit: i64) -> Result<Vec<NoteMeta>, String> {
    let like = format!("%{}%", query.trim());
    sqlx::query_as::<_, NoteMeta>(
        "SELECT id, rel_path, title, kind, article_id, excerpt, words, mtime, \
         created_at, updated_at FROM notes \
         WHERE title LIKE ? ORDER BY updated_at DESC LIMIT ?",
    )
    .bind(&like)
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())
}

// ─── 反链 ────────────────────────────────────────────────────────────────────

/// 哪些笔记引用了这篇文章（或这篇文章里的某句高亮）
pub async fn backlinks_of_article(
    pool: &SqlitePool,
    article_id: i64,
) -> Result<Vec<Backlink>, String> {
    sqlx::query_as::<_, Backlink>(
        "SELECT n.id AS note_id, n.title AS title, n.rel_path AS rel_path, \
                l.excerpt AS excerpt \
         FROM note_links l JOIN notes n ON n.id = l.note_id \
         WHERE (l.kind = 'article' AND l.ref_id = ?) \
            OR (l.kind = 'highlight' AND l.ref_id IN \
                (SELECT id FROM highlights WHERE article_id = ?)) \
         GROUP BY n.id \
         ORDER BY n.updated_at DESC",
    )
    .bind(article_id)
    .bind(article_id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())
}

/// 哪些笔记链到了这篇笔记
///
/// 双链的身份是标题文本，所以查询按标题匹配——标题改了旧链接自然失效，
/// 与 Obsidian 的行为一致，不需要维护一层"重命名传播"。
pub async fn backlinks_of_note(pool: &SqlitePool, note_id: i64) -> Result<Vec<Backlink>, String> {
    sqlx::query_as::<_, Backlink>(
        "SELECT n.id AS note_id, n.title AS title, n.rel_path AS rel_path, \
                l.excerpt AS excerpt \
         FROM note_links l JOIN notes n ON n.id = l.note_id \
         WHERE l.kind = 'note' AND l.ref_id = 0 \
           AND l.excerpt = (SELECT title FROM notes WHERE id = ?) \
           AND n.id <> ? \
         ORDER BY n.updated_at DESC",
    )
    .bind(note_id)
    .bind(note_id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())
}

/// 一篇笔记在索引里的正向引用（打开笔记时显示"引用了什么"）
pub async fn links_of_note(
    pool: &SqlitePool,
    note_id: i64,
) -> Result<Vec<(String, i64, String)>, String> {
    let rows = sqlx::query(
        "SELECT kind, ref_id, excerpt FROM note_links WHERE note_id = ? ORDER BY id",
    )
    .bind(note_id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|r| {
            (
                r.get::<String, _>("kind"),
                r.get::<i64, _>("ref_id"),
                r.get::<String, _>("excerpt"),
            )
        })
        .collect())
}

// ─── 汇编 ────────────────────────────────────────────────────────────────────

/// 把一篇文章的高亮与批注汇编成一篇笔记草稿
///
/// # 为什么这是"读"转"写"的唯一出口
/// 高亮如果只有"存下来"、没有"被消费"，用户点两次就不再点了——它变成了第二个
/// 收藏夹。汇编把散落在库里的批注按原文顺序排成骨架，用户接着写自己的判断，
/// 一批标注才真正变成观点。
///
/// 草稿只生成文本、不落盘：写到哪里（根目录还是某个子目录）、叫什么名字，
/// 交给用户在前端决定。
pub async fn compile_article(
    pool: &SqlitePool,
    article_id: i64,
) -> Result<CompileDraft, String> {
    let row = sqlx::query(
        "SELECT a.title AS title, a.link AS link, a.published_at AS published_at, \
                f.name AS feed_name \
         FROM articles a LEFT JOIN feeds f ON f.id = a.feed_id WHERE a.id = ?",
    )
    .bind(article_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?
    .ok_or_else(|| "这篇文章不存在（可能已被清理）".to_string())?;

    let title: String = row.get("title");
    let link: String = row.get("link");
    let feed_name: String = row.try_get("feed_name").unwrap_or_default();
    let published: Option<String> = row.try_get("published_at").ok().flatten();

    let highlights = sqlx::query(
        "SELECT id, text, note FROM highlights WHERE article_id = ? ORDER BY start_offset ASC, id ASC",
    )
    .bind(article_id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;

    let mut body = String::new();
    body.push_str(&format!("# {}\n\n", title.replace('\n', " ")));
    let mut meta_line = String::new();
    if !feed_name.is_empty() {
        meta_line.push_str(&feed_name);
    }
    if let Some(p) = published.as_deref() {
        let day = p.split('T').next().unwrap_or(p).split(' ').next().unwrap_or(p);
        if !meta_line.is_empty() {
            meta_line.push_str(" · ");
        }
        meta_line.push_str(day);
    }
    if !link.is_empty() {
        if !meta_line.is_empty() {
            meta_line.push_str(" · ");
        }
        meta_line.push_str(&format!("[原文]({})", link));
    }
    if !meta_line.is_empty() {
        body.push_str(&format!("{}\n\n", meta_line));
    }

    if highlights.is_empty() {
        body.push_str("## 摘录\n\n（这篇文章还没有批注。回到原文划一段、写一句，再回来汇编。）\n\n");
    } else {
        body.push_str("## 摘录\n\n");
        for h in &highlights {
            let text: String = h.get("text");
            let note: String = h.try_get("note").unwrap_or_default();
            let hid: i64 = h.get("id");
            let quote = text.trim().replace('\n', " ");
            body.push_str(&format!(
                "> {}\n> —— [{}](readflow://article/{}?h={})\n",
                quote,
                if note.trim().is_empty() {
                    "原文".to_string()
                } else {
                    note.trim().to_string()
                },
                article_id,
                hid
            ));
            if !note.trim().is_empty() {
                body.push_str(&format!("\n我的批注：{}\n", note.trim()));
            }
            body.push('\n');
        }
    }

    body.push_str("## 我的判断\n\n");
    body.push_str("（在这里写。上面每条引文都能点回原文的那一句。）\n");

    let markdown = format!(
        "---\nreadflow_id: note:{}\ncreated: {}\nsource_article: {}\ntitle: \"{}\"\n---\n\n{}",
        new_note_id(),
        chrono::Local::now().format("%Y-%m-%d"),
        article_id,
        title.replace('"', "'"),
        body
    );

    Ok(CompileDraft {
        title: format!("{} · 摘录", title.chars().take(40).collect::<String>()),
        markdown,
        highlight_count: highlights.len(),
    })
}

// ─── 测试 ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    /// 临时目录，drop 时递归删除
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let stamp = std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let dir = std::env::temp_dir().join(format!(
                "rf-notes-{}-{}-{}",
                tag,
                std::process::id(),
                stamp
            ));
            fs::create_dir_all(&dir).expect("建临时目录失败");
            TempDir(dir)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// 建内存库并复用真实 schema（不手抄表结构，避免加列时静默漂移）
    async fn pool_with_tables() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:")
            .await
            .expect("内存库连接失败");
        crate::db::create_tables(&pool)
            .await
            .expect("建表失败");
        pool
    }

    /// 建库 + 指向临时目录
    async fn setup(tag: &str) -> (SqlitePool, TempDir) {
        let pool = pool_with_tables().await;
        let dir = TempDir::new(tag);
        Setting::set(&pool, KEY_ROOT, &dir.path().to_string_lossy())
            .await
            .expect("写根目录失败");
        (pool, dir)
    }

    // ─── 重命名与起标题 ──────────────────────────────────────────────────

    /// 三处标题同步：frontmatter、H1、文件名
    #[test]
    fn rewrite_title_syncs_frontmatter_and_h1() {
        let src = "---\nreadflow_id: note:abc\ntitle: \"旧标题\"\n---\n\n# 旧标题\n\n正文不动\n";
        let out = rewrite_title(src, "新标题");
        assert!(out.contains("title: \"新标题\""), "frontmatter 要改：{out}");
        assert!(out.contains("# 新标题"), "H1 要改：{out}");
        assert!(out.contains("正文不动"), "正文不能被碰：{out}");
        assert!(out.contains("readflow_id: note:abc"), "uid 必须保留：{out}");
    }

    /// 没有 frontmatter 时补一个，不能把 H1 当正文漏掉
    #[test]
    fn rewrite_title_adds_frontmatter_when_missing() {
        let out = rewrite_title("# 旧标题\n\n正文\n", "新标题");
        assert!(out.starts_with("---\n"), "应补 frontmatter：{out}");
        assert!(out.contains("title: \"新标题\""));
        assert!(out.contains("# 新标题"));
        assert_eq!(out.matches("新标题").count(), 2, "只应有 frontmatter 与 H1 两处：{out}");
    }

    /// 模型返回的脏标题要清干净
    #[test]
    fn clean_title_strips_noise() {
        assert_eq!(clean_title("《半导体设备国产化进展》"), "半导体设备国产化进展");
        assert_eq!(clean_title("标题：台积电扩产的影响。"), "台积电扩产的影响");
        assert_eq!(clean_title("## \"存储涨价周期\""), "存储涨价周期");
        assert_eq!(clean_title("\n\nAI 芯片需求跟踪\n\n补充说明"), "AI 芯片需求跟踪");
        // 只剩标点：清完为空，调用方会报"没有可用标题"
        assert_eq!(clean_title("《》。"), "");
    }

    /// uid 从 frontmatter 取；没有时为空串（外部导入的旧文件走这条）
    #[test]
    fn note_uid_is_read_from_frontmatter() {
        let (fm, _) = split_frontmatter("---\nreadflow_id: note:1a2b\n---\n正文");
        assert_eq!(note_uid_of(fm), "note:1a2b");
        let (fm, _) = split_frontmatter("# 没有 frontmatter\n");
        assert_eq!(note_uid_of(fm), "");
    }

    /// 改名后行 id 不变：批注与双链靠它挂住
    #[tokio::test]
    async fn rename_keeps_note_row_id() {
        let (pool, dir) = setup("rename").await;
        let rel = create(&pool, "未命名", "").await.expect("新建失败");
        let before: i64 = sqlx::query_scalar("SELECT id FROM notes WHERE rel_path = ?")
            .bind(&rel)
            .fetch_one(&pool)
            .await
            .expect("查 id 失败");

        let next = rename(&pool, &rel, "存储涨价周期").await.expect("改名失败");
        assert_eq!(next, "存储涨价周期.md");
        assert!(!dir.path().join(&rel).exists(), "旧文件应已删除");
        assert!(dir.path().join(&next).exists(), "新文件应存在");

        let after: i64 = sqlx::query_scalar("SELECT id FROM notes WHERE rel_path = ?")
            .bind(&next)
            .fetch_one(&pool)
            .await
            .expect("查新 id 失败");
        assert_eq!(before, after, "行 id 必须保持不变");

        let text = fs::read_to_string(dir.path().join(&next)).expect("读文件失败");
        assert!(text.contains("title: \"存储涨价周期\""), "frontmatter 未同步：{text}");
        assert!(text.contains("# 存储涨价周期"), "H1 未同步：{text}");
    }

    /// 重名不覆盖：自动加序号
    #[tokio::test]
    async fn rename_avoids_overwriting_existing_note() {
        let (pool, _dir) = setup("rename-dup").await;
        create(&pool, "已有笔记", "").await.expect("建第一篇失败");
        let rel = create(&pool, "未命名", "").await.expect("建第二篇失败");
        let next = rename(&pool, &rel, "已有笔记").await.expect("改名失败");
        assert_eq!(next, "已有笔记 (2).md", "重名应加序号，不能覆盖");
    }

    /// 外部改名：扫描按 uid 接回批注，不静默丢失
    #[tokio::test]
    async fn scan_rebinds_annotations_after_external_rename() {
        let (pool, dir) = setup("scan-rebind").await;
        let rel = create(&pool, "原名", "").await.expect("新建失败");
        scan(&pool, false).await.expect("首次扫描失败");
        let old_id: i64 = sqlx::query_scalar("SELECT id FROM notes WHERE rel_path = ?")
            .bind(&rel)
            .fetch_one(&pool)
            .await
            .expect("查 id 失败");

        // 挂一条批注（doc_id 走 0，测试只关心 note_id 是否被搬走）
        sqlx::query(
            "INSERT INTO doc_annotations (doc_id, note_id, page, text) VALUES (0, ?, 0, '高亮')",
        )
        .bind(old_id)
        .execute(&pool)
        .await
        .expect("插批注失败");

        // 模拟用户在文件管理器里改名
        fs::rename(dir.path().join(&rel), dir.path().join("新名字.md")).expect("外部改名失败");
        scan(&pool, false).await.expect("二次扫描失败");

        let new_id: i64 = sqlx::query_scalar("SELECT id FROM notes WHERE rel_path = '新名字.md'")
            .fetch_one(&pool)
            .await
            .expect("查新 id 失败");
        let kept: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM doc_annotations WHERE note_id = ?")
            .bind(new_id)
            .fetch_one(&pool)
            .await
            .expect("查批注失败");
        assert_eq!(kept, 1, "批注应被接到新行上");
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM notes WHERE id = ?")
            .bind(old_id)
            .fetch_one(&pool)
            .await
            .expect("查旧行失败");
        assert_eq!(left, 0, "旧行应被清理");
    }

    // ─── 解析 ────────────────────────────────────────────────────────────

    #[test]
    fn frontmatter_is_split_and_tolerates_missing_closer() {
        let (fm, body) = split_frontmatter("---\ntitle: 甲\n---\n\n正文");
        // frontmatter 段保留行尾换行（逐行取值的解析方不在乎），比较时只看内容
        assert_eq!(fm.map(str::trim), Some("title: 甲"));
        assert_eq!(body, "\n正文");

        // 没有 frontmatter：整篇都是正文
        let (fm, body) = split_frontmatter("# 只有标题\n\n正文");
        assert!(fm.is_none());
        assert_eq!(body, "# 只有标题\n\n正文");

        // 开了头没闭合：不能吞掉内容
        let raw = "---\ntitle: 甲\n\n正文没闭合";
        let (fm, body) = split_frontmatter(raw);
        assert!(fm.is_none(), "未闭合时不应认成 frontmatter");
        assert_eq!(body, raw);
    }

    #[test]
    fn title_falls_back_through_three_levels() {
        assert_eq!(
            extract_title(Some("title: \"自定义标题\""), "# 正文标题", "a.md"),
            "自定义标题"
        );
        assert_eq!(extract_title(None, "# 正文标题\n\n正文", "a.md"), "正文标题");
        assert_eq!(extract_title(None, "没有标题的正文", "目录/文件名.md"), "文件名");
    }

    #[test]
    fn kind_comes_from_frontmatter_anchor() {
        assert_eq!(detect_kind(Some("readflow_id: article:42")), ("article".into(), 42));
        assert_eq!(detect_kind(Some("readflow_id: note:abc")), ("note".into(), 0));
        assert_eq!(detect_kind(Some("title: 无锚点")), ("note".into(), 0));
        assert_eq!(detect_kind(None), ("note".into(), 0));
    }

    #[test]
    fn references_parse_both_syntaxes() {
        let content = "\
> 北方华创拿下两条产线
> —— [芯智讯《国产刻蚀设备中标三条 12 英寸产线》](readflow://article/12?h=34)

正文里继续讨论 [[我的判断]]，以及 [[另一篇|别名]]。
整篇引用：![x](readflow://article/77)
";
        let refs = parse_references(content);

        // 高亮引用带引文快照（从链接上一行收集）
        let h = refs
            .iter()
            .find(|r| r.kind == "highlight")
            .expect("应解析出高亮引用");
        assert_eq!(h.ref_id, 34);
        assert_eq!(h.excerpt, "北方华创拿下两条产线");

        // 整篇引用
        let a = refs
            .iter()
            .find(|r| r.kind == "article" && r.ref_id == 77)
            .expect("应解析出整篇引用");
        assert_eq!(a.excerpt, "");

        // 双链：别名只取标题部分，且同一标题只留一条
        let notes: Vec<&Reference> = refs.iter().filter(|r| r.kind == "note").collect();
        assert_eq!(notes.len(), 2, "两条不同的双链，别名不产生额外条目");
        assert!(notes.iter().any(|r| r.excerpt == "我的判断"));
        assert!(notes.iter().any(|r| r.excerpt == "另一篇"));
        assert!(notes.iter().all(|r| r.ref_id == 0), "双链身份是标题，不是 id");
    }

    #[test]
    fn reference_dedupes_identical_entries() {
        let content = "[[甲]]\n再链一次 [[甲]]\n";
        let refs = parse_references(content);
        assert_eq!(refs.len(), 1);
    }

    #[test]
    fn path_escape_is_rejected() {
        let root = Path::new("/tmp/root");
        assert!(safe_join(root, "a/b.md").is_ok());
        assert!(safe_join(root, "../etc/passwd").is_err(), "越界必须拒绝");
        assert!(safe_join(root, "/etc/passwd").is_err(), "绝对路径必须拒绝");
        assert!(safe_join(root, "a/../../b.md").is_err());
        assert!(safe_join(root, "C:/x.md").is_err(), "盘符残留必须拒绝");
        assert!(safe_join(root, "").is_err());
    }

    #[test]
    fn filename_is_sanitized() {
        assert_eq!(sanitize_filename("a/b:c*d?e"), "a b c d e");
        assert_eq!(sanitize_filename("   "), "未命名");
        assert_eq!(sanitize_filename("末尾有点."), "末尾有点");
        assert_eq!(sanitize_filename(&"长".repeat(200)).chars().count(), 80);
    }

    // ─── 扫描 ────────────────────────────────────────────────────────────

    #[tokio::test]
    async fn scan_adds_updates_and_removes() {
        let (pool, dir) = setup("scan").await;

        fs::write(
            dir.path().join("第一篇.md"),
            "---\nreadflow_id: note:1\ntitle: 第一篇\n---\n\n# 第一篇\n\n正文内容",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("子目录")).unwrap();
        fs::write(dir.path().join("子目录/第二篇.md"), "# 第二篇\n\n内容").unwrap();
        // 非 md 与隐藏目录都不应进索引
        fs::write(dir.path().join("忽略.txt"), "x").unwrap();
        fs::create_dir_all(dir.path().join(".obsidian")).unwrap();
        fs::write(dir.path().join(".obsidian/cfg.md"), "# 配置").unwrap();

        let r = scan(&pool, false).await.unwrap();
        assert_eq!(r.added, 2, "只应扫到两篇 md");
        assert_eq!(r.removed, 0);
        assert_eq!(r.total, 2);

        let rows = list(&pool, "", "").await.unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().any(|n| n.rel_path == "子目录/第二篇.md"), "子目录相对路径要用 / 分隔");
        let first = rows.iter().find(|n| n.rel_path == "第一篇.md").unwrap();
        assert_eq!(first.title, "第一篇", "frontmatter 的 title 优先");
        assert!(first.words > 0);

        // 二次扫描：mtime 未变，不产生变更
        let r2 = scan(&pool, false).await.unwrap();
        assert_eq!((r2.added, r2.updated, r2.removed), (0, 0, 0));

        // 改内容后再扫：识别为更新
        fs::write(
            dir.path().join("第一篇.md"),
            "# 第一篇\n\n换了内容，字数明显变多了很多很多",
        )
        .unwrap();
        let r3 = scan(&pool, true).await.unwrap();
        assert_eq!(r3.updated, 2, "全量模式两篇都重解析");
        let rows = list(&pool, "", "").await.unwrap();
        let first = rows.iter().find(|n| n.rel_path == "第一篇.md").unwrap();
        assert_eq!(first.title, "第一篇", "frontmatter 被删后回落到一级标题");

        // 删文件后再扫：索引同步删除
        fs::remove_file(dir.path().join("第一篇.md")).unwrap();
        let r4 = scan(&pool, false).await.unwrap();
        assert_eq!(r4.removed, 1);
        assert_eq!(r4.total, 1);
    }

    #[tokio::test]
    async fn scan_requires_configured_root() {
        let pool = pool_with_tables().await;
        // 未配置：不是报错，而是明确提示去哪配（scan 走 require_root，必须报错）
        let err = scan(&pool, false).await.unwrap_err();
        assert!(err.contains("设置 → 笔记"), "错误信息要指路，实际：{}", err);
        assert!(root(&pool).await.unwrap().is_none());
    }

    // ─── 读写 ────────────────────────────────────────────────────────────

    #[tokio::test]
    async fn write_detects_external_modification() {
        let (pool, dir) = setup("conflict").await;
        fs::write(dir.path().join("a.md"), "# a\n\n原始").unwrap();
        scan(&pool, false).await.unwrap();

        let opened = read(&pool, "a.md").await.unwrap();

        // 模拟用户在 Obsidian 里改了同一个文件（mtime 一定变）
        std::thread::sleep(std::time::Duration::from_millis(1100));
        fs::write(dir.path().join("a.md"), "# a\n\n外部改过").unwrap();

        let err = write(&pool, "a.md", "# a\n\n我的版本", opened.mtime)
            .await
            .unwrap_err();
        assert!(err.starts_with("CONFLICT:"), "必须是可识别的冲突错误，实际：{}", err);

        // 磁盘内容没被覆盖
        let disk = fs::read_to_string(dir.path().join("a.md")).unwrap();
        assert!(disk.contains("外部改过"));

        // 传 0 表示不校验（用户选择"仍然覆盖"）
        let new_mtime = write(&pool, "a.md", "# a\n\n我的版本", 0).await.unwrap();
        assert!(new_mtime > 0);
        let disk = fs::read_to_string(dir.path().join("a.md")).unwrap();
        assert!(disk.contains("我的版本"));
    }

    #[tokio::test]
    async fn write_is_atomic_and_indexes_links() {
        let (pool, dir) = setup("write").await;
        fs::write(
            dir.path().join("a.md"),
            "# 甲\n\n引用 [[乙]] 和 [原文](readflow://article/5)",
        )
        .unwrap();
        scan(&pool, false).await.unwrap();

        let id: i64 = sqlx::query_scalar("SELECT id FROM notes WHERE rel_path = 'a.md'")
            .fetch_one(&pool)
            .await
            .unwrap();
        let links = links_of_note(&pool, id).await.unwrap();
        assert_eq!(links.len(), 2, "双链与文章引用各一条");
        assert!(links.iter().any(|(k, r, e)| k == "note" && *r == 0 && e == "乙"));
        assert!(links.iter().any(|(k, r, _)| k == "article" && *r == 5));

        // 保存后旧出边应被整组替换，而不是累加
        write(
            &pool,
            "a.md",
            "# 甲\n\n只引用 [原文](readflow://article/6)",
            0,
        )
        .await
        .unwrap();
        let links = links_of_note(&pool, id).await.unwrap();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].1, 6);

        // 临时文件不残留
        assert!(!dir.path().join("a.md.tmp").exists());
    }

    #[tokio::test]
    async fn create_avoids_overwrite_and_writes_frontmatter() {
        let (pool, _dir) = setup("create").await;
        let rel = create(&pool, "测试/标题", "").await.unwrap();
        assert_eq!(rel, "测试 标题.md", "非法字符要替换，不能当路径分隔符");
        let file = read(&pool, &rel).await.unwrap();
        assert!(file.content.contains("readflow_id: note:"));
        assert_eq!(file.title, "测试/标题", "标题保留原样，只有文件名被净化");

        // 同名再建：加序号，不覆盖
        let rel2 = create(&pool, "测试/标题", "").await.unwrap();
        assert_ne!(rel, rel2);
        assert!(rel2.contains("(2)"));
    }

    #[tokio::test]
    async fn delete_moves_file_to_trash() {
        let (pool, dir) = setup("delete").await;
        fs::write(dir.path().join("要删的.md"), "# 要删的\n\n内容").unwrap();
        scan(&pool, false).await.unwrap();

        delete(&pool, "要删的.md").await.unwrap();

        assert!(!dir.path().join("要删的.md").exists(), "原位置应已移走");
        let trash = dir.path().join(TRASH_DIR);
        let names: Vec<String> = fs::read_dir(&trash)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(names.len(), 1);
        assert!(names[0].ends_with("要删的.md"), "回收文件名要能看出原文，实际：{}", names[0]);

        // 索引同步清掉，且回收目录不参与扫描
        assert!(list(&pool, "", "").await.unwrap().is_empty());
        let r = scan(&pool, false).await.unwrap();
        assert_eq!(r.total, 0, "回收目录必须被跳过");
    }

    // ─── 反链与汇编 ──────────────────────────────────────────────────────

    #[tokio::test]
    async fn backlinks_point_from_notes_to_article() {
        let (pool, dir) = setup("backlink").await;
        // 造一篇真实文章与一条高亮（反链查询要联表）
        sqlx::query(
            "INSERT INTO feeds (id, name, url) VALUES (1, '芯智讯', 'https://e.com/rss')",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO articles (id, feed_id, guid, link, title) \
             VALUES (9, 1, 'g9', 'https://e.com/9', '国产刻蚀设备中标三条产线')",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO highlights (id, article_id, text, note) VALUES (31, 9, '北方华创拿下两条', '')",
        )
        .execute(&pool)
        .await
        .unwrap();

        fs::write(
            dir.path().join("我的判断.md"),
            "# 我的判断\n\n> 北方华创拿下两条\n> —— [原文](readflow://article/9?h=31)\n",
        )
        .unwrap();
        scan(&pool, false).await.unwrap();

        let backs = backlinks_of_article(&pool, 9).await.unwrap();
        assert_eq!(backs.len(), 1, "引用文章里的高亮也算引用这篇文章");
        assert_eq!(backs[0].title, "我的判断");
        assert_eq!(backs[0].excerpt, "北方华创拿下两条");
    }

    #[tokio::test]
    async fn compile_article_lists_highlights_in_order() {
        let (pool, _dir) = setup("compile").await;
        sqlx::query("INSERT INTO feeds (id, name, url) VALUES (1, '芯智讯', 'https://e.com/rss')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO articles (id, feed_id, guid, link, title) \
             VALUES (9, 1, 'g9', 'https://e.com/9', '国产刻蚀设备中标三条产线')",
        )
        .execute(&pool)
        .await
        .unwrap();
        for (id, off, text, note) in [
            (31i64, 10i64, "第一句摘录", "这条很关键"),
            (32i64, 50i64, "第二句摘录", ""),
        ] {
            sqlx::query(
                "INSERT INTO highlights (id, article_id, text, note, start_offset) VALUES (?, 9, ?, ?, ?)",
            )
            .bind(id)
            .bind(text)
            .bind(note)
            .bind(off)
            .execute(&pool)
            .await
            .unwrap();
        }

        let draft = compile_article(&pool, 9).await.unwrap();
        assert_eq!(draft.highlight_count, 2);
        assert!(draft.title.contains("摘录"));
        let md = &draft.markdown;
        assert!(md.contains("# 国产刻蚀设备中标三条产线"));
        assert!(md.contains("## 摘录"));
        assert!(md.contains("## 我的判断"), "必须给用户留书写区");
        assert!(md.contains("readflow://article/9?h=31"));
        assert!(md.contains("我的批注：这条很关键"));
        let first = md.find("第一句摘录").unwrap();
        let second = md.find("第二句摘录").unwrap();
        assert!(first < second, "摘录要按原文位置排序");
    }

    #[tokio::test]
    async fn compile_article_without_highlights_still_works() {
        let (pool, _dir) = setup("compile-empty").await;
        sqlx::query("INSERT INTO feeds (id, name, url) VALUES (1, '甲', 'https://e.com/rss')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO articles (id, feed_id, guid, link, title) VALUES (9, 1, 'g9', 'u', '标题')",
        )
        .execute(&pool)
        .await
        .unwrap();

        let draft = compile_article(&pool, 9).await.unwrap();
        assert_eq!(draft.highlight_count, 0);
        assert!(draft.markdown.contains("还没有批注"), "空状态要告诉用户下一步做什么");
    }

    #[tokio::test]
    async fn import_file_copies_into_import_dir_and_indexes_as_note() {
        let (pool, dir) = setup("import").await;
        // 原文件放在根目录之外（导入目录的上一层），模拟"从别处导入"
        let src = dir.path().parent().unwrap().join("rf-import-src-调研纪要.md");
        let body = "---\ntitle: 原样保留\n---\n\n# 纪要\n\n正文**不改**。\n";
        fs::write(&src, body).unwrap();

        let rel = import_file(&pool, &src).await.unwrap();
        fs::remove_file(&src).unwrap();

        // 落盘名 = 源文件名去扩展名（标题仍从 frontmatter 取，两者互不影响）
        assert_eq!(rel, format!("{}/rf-import-src-调研纪要.md", IMPORT_DIR));
        let copied = dir.path().join(&rel);
        assert_eq!(fs::read_to_string(&copied).unwrap(), body, "内容必须一字不改");

        let rows = list(&pool, "", "").await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].rel_path, rel);
        assert_eq!(rows[0].kind, "note", "导入的 Markdown 就是一篇普通笔记");
        assert_eq!(rows[0].title, "原样保留", "标题从 frontmatter 取");

        // 再导一份同名文件：加序号，不覆盖前一份
        fs::write(&src, "第二份").unwrap();
        let rel2 = import_file(&pool, &src).await.unwrap();
        fs::remove_file(&src).unwrap();
        assert_eq!(rel2, format!("{}/rf-import-src-调研纪要 (2).md", IMPORT_DIR));
        assert_eq!(fs::read_to_string(&copied).unwrap(), body, "前一份不能被覆盖");

        // 非 UTF-8：落盘前拒绝，目录里不留坏文件
        let bad = dir.path().parent().unwrap().join("rf-import-src-坏文件.md");
        fs::write(&bad, [0xFF, 0xFE, 0x00, 0x80]).unwrap();
        let err = import_file(&pool, &bad).await.unwrap_err();
        fs::remove_file(&bad).unwrap();
        assert!(err.contains("UTF-8"), "实际错误：{}", err);
        assert_eq!(fs::read_dir(dir.path().join(IMPORT_DIR)).unwrap().count(), 2);
    }

    #[tokio::test]
    async fn deleting_a_note_removes_its_annotations() {
        let (pool, _dir) = setup("ann-cascade").await;
        let rel = create(&pool, "带高亮", "").await.unwrap();
        let id: i64 = sqlx::query_scalar("SELECT id FROM notes WHERE rel_path = ?")
            .bind(&rel)
            .fetch_one(&pool)
            .await
            .unwrap();
        crate::documents::annotation_add(
            &pool,
            crate::documents::Target::Note(id),
            0,
            Vec::new(),
            "",
            "",
            "yellow",
            "被标的话",
            "",
        )
        .await
        .unwrap();

        delete(&pool, &rel).await.unwrap();
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM doc_annotations")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(left, 0, "笔记删掉后批注不该留下");
    }
}
