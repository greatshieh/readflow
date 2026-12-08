//! 本地 PDF 文档：研究资料（研报、公告）的导入、存储与高亮批注
//!
//! # 设计意图
//! 投研工作台的资料不止 RSS 文章，还有研报、公告、内部文档与截图。资料库按
//! **能不能在应用内改**分成两类：能改的（`.md`）是笔记，走 [`crate::notes`]；
//! 不能改的原件——PDF、Word、Excel、PowerPoint、图片——由本模块保管：
//! - **副本是应用内的唯一真源**：导入即把文件复制进应用数据目录（`documents/`
//!   子目录），不移动不改动用户的原始文件；应用内的一切（列表、批注、全文检索）
//!   都挂在这份副本上。删除文档 = 删副本 + 删库行，用户的原文件永远不受影响；
//!   反过来，用户在自己的文件夹里删掉原文件，应用内的资料照样在、照样能读。
//! - **哪些能读、哪些只能开**：PDF 由 pdf.js 在应用内渲染；图片直接贴出来看；
//!   Word / Excel / PowerPoint 交给系统里装了的那款软件（[`open_with_system`]）。
//!   应用不解析后三者的正文——它们本质是压缩包里的 XML，解析要引依赖，而抽出来
//!   的纯文本丢掉了表格结构、图表与排版，检索能命中、读起来却不是那份文件。
//!   宁可把"打开"这件事交还给专业软件，也不做半截渲染。
//! - **Markdown 不走这里**：导入即变成笔记，落进笔记目录的 `导入/` 子文件夹
//!   （见 [`crate::notes::import_file`]），复用笔记的编辑器、双链与反链。
//! - **批注不回写文件**：高亮与批注全部存在 `doc_annotations` 表，原 PDF 保持
//!   只读。理由与笔记"文件是真源"一致——用户可能还要把这份 PDF 发给别人，
//!   回写批注会产生意外的"污染版"。
//! - **全文抽取在打开时做**：PDF 的文本由前端 pdf.js 渲染时天然拿到文本层，
//!   通过 [`save_pdf_text`] 回传入库——省掉一个 Rust PDF 解析依赖，文本坐标
//!   与查看器完全同源。结果存 `documents.body_text`，FTS5 触发器自动进索引。
//! - **错误隔离**：多文件导入时单个文件失败不影响其余文件，逐条返回结果，
//!   由前端汇总提示。
//!
//! # 批注的两种锚点
//! 同一张表服务两种载体，`page` 与 `rects` 只对 PDF 有意义：
//! - PDF（`doc_id`）：页码 + 归一化矩形（选区几何）；
//! - 笔记（`note_id`）：**引文锚点**——选中的文字本身（`text`）加上紧邻的
//!   前后文（`prefix` / `suffix`）。渲染后在正文里按文字定位。选它而不是文本
//!   偏移，是因为笔记可以被编辑：只要被标的那句话还在，前后增删几段都不影响
//!   定位；存偏移则改一个字就全错位。
//!
//! # 批注表为什么不用外键级联
//! 一张表要同时指向 `documents` 与 `notes`，而 `notes` 是"文件为真源"的索引
//! 缓存，行会随文件移动被删除重建。外键级联只对有 FK 的那一列生效，两列语义
//! 容易不一致，所以统一由各自主人显式删除（[`delete`] 与
//! [`delete_annotations_of_note`]）。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sqlx::{FromRow, Row, SqlitePool};

use crate::db;

/// 文档存储目录名（相对应用数据目录）
const STORAGE_DIR: &str = "documents";

/// 能进资料库的文件格式
///
/// 不包含 `md`——Markdown 在 [`crate::notes::import_file`] 就分流成笔记了，
/// 根本到不了这里；列进来只会让人误以为它也能当资料存一份。
const DOC_EXTS: [&str; 14] = [
    "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "csv", "png", "jpg", "jpeg", "webp",
    "gif", "bmp",
];

/// 扩展名是否可入资料库（大小写不敏感，调用方传入已转小写的扩展名）
fn is_doc_ext(ext: &str) -> bool {
    DOC_EXTS.contains(&ext)
}

/// 单篇文档全文抽取的字符上限
///
/// 超长直接截断：全文检索不需要一本完整的书，200 万字符（约一部中长篇）远超
/// 单份研报的体量；不设上限则一份超大文档会把库里塞进几十 MB 文本，
/// 拖慢所有读这条表的查询。
const MAX_BODY_CHARS: usize = 2_000_000;

/// 高亮摘录的最大字符数（与文章高亮同一量级口径）
const MAX_EXCERPT_CHARS: usize = 2000;

/// 引文锚点前后文各取的字符数
///
/// 32 个字符足够把一处引文与全文里其他相同字样区分开（纯短句如"综上"除外，
/// 那种本就该多选几个字）；再长只是白占存储。
const ANCHOR_CONTEXT_CHARS: usize = 32;

// ─── 数据结构 ────────────────────────────────────────────────────────────────

/// 一条文档的元数据行
///
/// 字段名与前端 `DocumentMeta` 一一对应（snake_case 原样序列化，与全项目约定一致）。
#[derive(Debug, Clone, Serialize, FromRow)]
pub struct DocumentMeta {
    pub id: i64,
    /// 展示标题 = 原始文件名去扩展名
    pub title: String,
    /// 用户导入时的原始文件名（含扩展名）
    pub file_name: String,
    /// 相对 `documents/` 存储目录的副本路径（`/` 分隔）
    pub rel_path: String,
    /// 副本文件字节数
    pub size: i64,
    /// 页数（pdf.js 打开后回传），未打开过恒为 0
    pub pages: i64,
    /// 全文是否已入索引（0/1）。前端回传全文前置 0
    pub indexed: i64,
    pub created_at: String,
}

/// 一条高亮的矩形区域（页面归一化坐标）
///
/// 坐标全部除以当时渲染出的页面宽高得到（0~1），渲染时再乘回当前缩放下的
/// 页面尺寸。这样缩放、窗口尺寸变化都不需要重算——存像素才是错的做法。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HlRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// 一条高亮/批注（PDF 与笔记共用）
#[derive(Debug, Clone, Serialize)]
pub struct DocAnnotation {
    pub id: i64,
    /// 所属 PDF 文档 id；笔记批注为 0
    pub doc_id: i64,
    /// 所属笔记的索引 id；PDF 批注为 0
    pub note_id: i64,
    /// 1 起的页码；笔记批注恒为 0
    pub page: i64,
    /// 归一化矩形列表（PDF 选区跨行时会有多个）；笔记批注为空数组
    pub rects: Vec<HlRect>,
    /// 引文锚点：选中文字之前紧邻的若干字符（笔记用；PDF 为空串）
    pub prefix: String,
    /// 引文锚点：选中文字之后紧邻的若干字符（笔记用；PDF 为空串）
    pub suffix: String,
    /// 高亮颜色键（yellow/green/blue/pink，与文章高亮共用一套变量）
    pub color: String,
    /// 摘录文本（选中的原文）。笔记下同时是定位依据
    pub text: String,
    /// 用户批注（可空）
    pub note: String,
    pub created_at: String,
    pub updated_at: String,
}

/// 批注挂在谁身上：一份 PDF 文档，或一篇笔记
#[derive(Debug, Clone, Copy)]
pub enum Target {
    Doc(i64),
    Note(i64),
}

impl Target {
    /// 落到表的两列上：不在场的一方为 0
    fn columns(self) -> (i64, i64) {
        match self {
            Target::Doc(id) => (id, 0),
            Target::Note(id) => (0, id),
        }
    }
}

// ─── 存储目录 ────────────────────────────────────────────────────────────────

/// 文档存储目录的绝对路径（不存在则创建）
fn storage_dir(app: &tauri::AppHandle) -> PathBuf {
    let dir = db::get_data_dir(app).join(STORAGE_DIR);
    if !dir.exists() {
        std::fs::create_dir_all(&dir).expect("无法创建文档存储目录");
    }
    dir
}

/// 库内存放的副本相对路径 → 绝对路径，并复核仍在存储目录内
///
/// 所有读、写、删副本的出口都必须经过这里：`rel_path` 虽然来自库，但库内容
/// 不应当被信任到可以直接拼路径——越界一次就是"读写任意文件"。
fn resolve_copy(app: &tauri::AppHandle, rel: &str) -> Result<PathBuf, String> {
    let dir = storage_dir(app);
    let abs = dir.join(rel);
    if !abs.starts_with(&dir) {
        return Err("文档路径越界，已阻止访问".to_string());
    }
    Ok(abs)
}

/// 副本文件名净化：保留扩展名，正文部分去掉路径分隔符与保留字符，限长
///
/// 与笔记的 sanitize 逻辑同源但保留扩展名——副本名形如 `{时间戳}_{净化名}.pdf`，
/// 扩展名必须活着。
fn sanitize_name(name: &str) -> String {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) => (s, Some(e)),
        None => (name, None),
    };
    let mut clean = String::new();
    for ch in stem.chars() {
        if matches!(
            ch,
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\n' | '\r' | '\t'
        ) {
            clean.push(' ');
            continue;
        }
        clean.push(ch);
    }
    let mut stem_out = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    if stem_out.chars().count() > 80 {
        stem_out = stem_out.chars().take(80).collect();
    }
    if stem_out.is_empty() {
        stem_out = "未命名".to_string();
    }
    match ext {
        Some(e) => format!("{}.{}", stem_out, e),
        None => stem_out,
    }
}

/// 生成毫秒时间戳的十六进制前缀（导入是用户手动触发的串行操作，同毫秒碰撞靠序号兜底）
fn millis_hex() -> String {
    format!(
        "{:x}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    )
}

// ─── 导入 ────────────────────────────────────────────────────────────────────

/// 限长收尾：截到 MAX_BODY_CHARS 并保证不在多字节字符中间切断
fn clamp_body(s: String) -> String {
    if s.chars().count() <= MAX_BODY_CHARS {
        return s;
    }
    s.chars().take(MAX_BODY_CHARS).collect()
}

/// 单个文件的导入结果（多选导入时逐条汇总给前端）
#[derive(Debug, Serialize)]
pub struct ImportResult {
    pub ok: bool,
    /// 成功时的文档元数据；失败或 Markdown 落成笔记时为 None
    pub document: Option<DocumentMeta>,
    /// 成功落成笔记时的相对路径；其余为 None
    pub note_path: Option<String>,
    /// 失败原因（成功时为空串）
    pub error: String,
}

/// 导入一批文件：复制进存储目录、写入元数据。格式不在白名单内的在复制前拒绝
///
/// 单文件失败不中断整批——用户一次拖十个文件，一个坏的不该让九个白选。
/// 返回值顺序与入参一致。
pub async fn import(
    app: &tauri::AppHandle,
    pool: &SqlitePool,
    paths: &[String],
) -> Result<Vec<ImportResult>, String> {
    let dir = storage_dir(app);
    let mut out = Vec::new();

    for raw in paths {
        let src = PathBuf::from(raw);
        let result = import_one(pool, &dir, &src).await;
        out.push(match result {
            Ok(document) => ImportResult {
                ok: true,
                document: Some(document),
                note_path: None,
                error: String::new(),
            },
            Err(error) => ImportResult {
                ok: false,
                document: None,
                note_path: None,
                error,
            },
        });
    }
    Ok(out)
}

/// 导入单个文件（复制 + 落库）。PDF 的全文不在这里抽，等前端 pdf.js 打开后回传
async fn import_one(pool: &SqlitePool, dir: &Path, src: &Path) -> Result<DocumentMeta, String> {
    let file_name = src
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .ok_or_else(|| format!("不是有效的文件路径：{}", src.display()))?;
    let ext = src
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    // 先验格式再复制：不支持的文件连副本都不该落盘
    if !is_doc_ext(&ext) {
        let shown = if ext.is_empty() { "没有扩展名".to_string() } else { format!(".{}", ext) };
        return Err(format!(
            "{}：不支持的格式（{}），可导入 PDF / Word / Excel / PowerPoint / 图片",
            file_name, shown
        ));
    }

    let sanitized = sanitize_name(&file_name);
    let mut copy_name = format!("{}_{}", millis_hex(), sanitized);
    let mut n = 2;
    while dir.join(&copy_name).exists() {
        // 同毫秒重名的防御性兜底：序号插在时间戳与净化名之间，扩展名不受影响
        copy_name = format!("{}_{}_{}", millis_hex(), n, sanitized);
        n += 1;
    }
    let dest = dir.join(&copy_name);
    tokio::fs::copy(src, &dest)
        .await
        .map_err(|e| format!("{}：复制失败：{}", file_name, e))?;

    let size = tokio::fs::metadata(&dest)
        .await
        .map(|m| m.len() as i64)
        .unwrap_or(0);

    let title = file_name
        .rsplit_once('.')
        .map(|(s, _)| s.to_string())
        .unwrap_or_else(|| file_name.clone());
    let rel_path = copy_name.clone();

    let id: i64 = sqlx::query(
        "INSERT INTO documents (title, file_name, rel_path, size, pages, indexed, body_text) \
         VALUES (?, ?, ?, ?, 0, 0, '') RETURNING id",
    )
    .bind(&title)
    .bind(&file_name)
    .bind(&rel_path)
    .bind(size)
    .fetch_one(pool)
    .await
    .map_err(|e| format!("{}：写入文档记录失败：{}", file_name, e))?
    .try_get::<i64, _>("id")
    .map_err(|e| e.to_string())?;

    Ok(DocumentMeta {
        id,
        title,
        file_name,
        rel_path,
        size,
        pages: 0,
        indexed: 0,
        created_at: String::new(),
    })
}

// ─── 查询与删除 ──────────────────────────────────────────────────────────────

/// 全部文档列表（按导入时间倒序）
pub async fn list(pool: &SqlitePool) -> Result<Vec<DocumentMeta>, String> {
    sqlx::query_as::<_, DocumentMeta>(
        "SELECT id, title, file_name, rel_path, size, pages, indexed, created_at \
         FROM documents ORDER BY created_at DESC, id DESC",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())
}

/// 按 id 取单条元数据（回传全文后把最新状态返回给前端）
pub(crate) async fn get_meta(pool: &SqlitePool, id: i64) -> Result<DocumentMeta, String> {
    sqlx::query_as::<_, DocumentMeta>(
        "SELECT id, title, file_name, rel_path, size, pages, indexed, created_at \
         FROM documents WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?
    .ok_or_else(|| "文档不存在（可能已被删除）".to_string())
}

/// 按页拆出文档正文
///
/// 分隔符是 [`PAGE_SEP`]，由 `save_pdf_text` 写入。**旧数据没有分隔符**
/// （历史版本用 `\n` 拼接）：这时返回"整篇一页"，让分段抽取退回按字数切窗口，
/// 而不是假装可以按页定位——把 700 页当一页去切，窗口会和页面边界错位。
///
/// 空正文返回空列表（调用方据此提示"先打开一次提取正文"）。
pub async fn pages(pool: &SqlitePool, id: i64) -> Result<Vec<String>, String> {
    let body: String =
        sqlx::query_scalar("SELECT COALESCE(body_text, '') FROM documents WHERE id = ?")
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "文档不存在（可能已被删除）".to_string())?;
    if body.trim().is_empty() {
        return Ok(Vec::new());
    }
    let pages: Vec<String> = body
        .split(PAGE_SEP)
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect();
    Ok(pages)
}

/// 删除文档：删副本文件 + 删库行 + 删批注（FTS 触发器自动清索引）
///
/// 副本文件读不到（被用户手动清了目录）时照删库行——列表里留着一条点不开的
/// 文档比"文件丢了"更误导。批注离开原文没有独立存在的意义，随文档一起删。
///
/// 若这份文档已纳入研究时间线，影子文章与它的事件也随之删除：留着一条没有
/// 源文件的文章，用户点开"来源"是死链，而且重新纳入会再产一份重复事件。
pub async fn delete(
    app: &tauri::AppHandle,
    pool: &SqlitePool,
    id: i64,
) -> Result<(), String> {
    let rel: Option<String> = sqlx::query_scalar("SELECT rel_path FROM documents WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;
    if let Some(rel) = rel {
        let abs = resolve_copy(app, &rel)?;
        let _ = tokio::fs::remove_file(&abs).await;
    }
    sqlx::query("DELETE FROM doc_annotations WHERE doc_id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    // 影子文章先删：`documents` 行一删，映射就再也查不到该删哪篇（ref_key 里有 id，
    // 但要靠映射行才能定位 article_id）。删文章会级联清事件与主题归属。
    crate::local::detach(pool, crate::local::KIND_DOC, &id.to_string()).await?;
    sqlx::query("DELETE FROM documents WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// 读取资料副本的原始字节（PDF 交给 pdf.js 渲染，图片转 blob URL 直接显示）
///
/// 走 Tauri 2 的裸二进制 IPC（`ipc::Response`）而不是 base64 字符串：
/// 几 MB 的 PDF 序列化成 JSON 数字数组会膨胀十几倍，base64 也有 1.33 倍开销
/// 加上一次前端解码；裸字节前端直接拿到的就是 ArrayBuffer，零转换。
pub async fn read_bytes(
    app: &tauri::AppHandle,
    pool: &SqlitePool,
    id: i64,
) -> Result<Vec<u8>, String> {
    let rel: String = sqlx::query_scalar("SELECT rel_path FROM documents WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
        .ok_or("文档不存在（可能已被删除）")?;
    let abs = resolve_copy(app, &rel)?;
    std::fs::read(&abs).map_err(|e| format!("读取资料失败：{}", e))
}

/// 把副本交给系统里默认的程序打开（Word / Excel / PowerPoint 这类应用内不渲染的格式）
///
/// 只打开存储目录内的副本，不碰用户的原文件：这样"在应用里打开一份 docx"
/// 不会因为用户后来挪动或改名了源文件而失效。
///
/// # 参数
/// * `id` - 文档库行 id
///
/// # 错误
/// 文档不存在、副本已被手动清理、系统没有可用的打开方式
pub async fn open_with_system(
    app: &tauri::AppHandle,
    pool: &SqlitePool,
    id: i64,
) -> Result<(), String> {
    let rel: String = sqlx::query_scalar("SELECT rel_path FROM documents WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
        .ok_or("文档不存在（可能已被删除）")?;
    let abs = resolve_copy(app, &rel)?;
    if !abs.exists() {
        return Err("这份资料的副本已不在存储目录里，可能被手动清理过".to_string());
    }
    crate::spawn_system_open(&abs.to_string_lossy())
}

/// 页与页之间的分隔符（form feed，PDF 原生的换页字符）
///
/// 不能用 `\n`：页内本来就有大量换行，混在一起就再也分不出页边界了。
/// 而页边界是分段抽取的唯一依据——一本 500 页的招股书要按页切窗口送给模型，
/// 切错了窗口就等于把两段不相干的内容拼进同一个提示词。
pub const PAGE_SEP: char = '\u{0C}';

/// 回传 PDF 全文（前端 pdf.js 逐页抽取后调用）
///
/// 按页数组传入，页间用 [`PAGE_SEP`] 分隔存进 `body_text`，同时更新页数与
/// indexed 标记。前端本来就是逐页取文本的，页边界在这里保留下来即可，
/// 不需要后端再解析 PDF。
pub async fn save_pdf_text(
    pool: &SqlitePool,
    id: i64,
    pages_text: &[String],
) -> Result<DocumentMeta, String> {
    let body = clamp_body(pages_text.join(&PAGE_SEP.to_string()));
    let indexed = if body.is_empty() { 0i64 } else { 1i64 };
    sqlx::query("UPDATE documents SET body_text = ?, pages = ?, indexed = ? WHERE id = ?")
        .bind(&body)
        .bind(pages_text.len() as i64)
        .bind(indexed)
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    get_meta(pool, id).await
}

// ─── 高亮批注（PDF 与笔记共用）────────────────────────────────────────────────

/// 从库行拼装批注结构（rects 是 JSON 文本列，手工反序列化）
fn row_to_annotation(r: &sqlx::sqlite::SqliteRow) -> Result<DocAnnotation, String> {
    let rects_json: String = r.try_get("rects").unwrap_or_default();
    let rects: Vec<HlRect> = serde_json::from_str(&rects_json).unwrap_or_default();
    Ok(DocAnnotation {
        id: r.try_get("id").map_err(|e| e.to_string())?,
        doc_id: r.try_get("doc_id").unwrap_or(0),
        note_id: r.try_get("note_id").unwrap_or(0),
        page: r.try_get("page").unwrap_or(0),
        rects,
        prefix: r.try_get("prefix").unwrap_or_default(),
        suffix: r.try_get("suffix").unwrap_or_default(),
        color: r.try_get("color").unwrap_or_else(|_| "yellow".to_string()),
        text: r.try_get("text").unwrap_or_default(),
        note: r.try_get("note").unwrap_or_default(),
        created_at: r.try_get("created_at").unwrap_or_default(),
        updated_at: r.try_get("updated_at").unwrap_or_default(),
    })
}

/// 某份 PDF / 某篇笔记的全部批注（按页码、创建顺序排）
pub async fn annotations_list(
    pool: &SqlitePool,
    target: Target,
) -> Result<Vec<DocAnnotation>, String> {
    let (doc_id, note_id) = target.columns();
    let rows = sqlx::query(
        "SELECT id, doc_id, note_id, page, rects, prefix, suffix, color, text, note, created_at, updated_at \
         FROM doc_annotations WHERE doc_id = ? AND note_id = ? ORDER BY page ASC, id ASC",
    )
    .bind(doc_id)
    .bind(note_id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    rows.iter().map(row_to_annotation).collect()
}

/// 新建一条高亮（可带批注），返回新 id
///
/// `rects` 只有 PDF 用；`prefix` / `suffix` 只有笔记用（引文锚点的前后文）。
/// 两边各传自己那一份，另一份缺省即可。
pub async fn annotation_add(
    pool: &SqlitePool,
    target: Target,
    page: i64,
    rects: Vec<HlRect>,
    prefix: &str,
    suffix: &str,
    color: &str,
    text: &str,
    note: &str,
) -> Result<i64, String> {
    // 摘录限长：与文章高亮同一口径，防止把整页存成一条摘录
    let text: String = text.chars().take(MAX_EXCERPT_CHARS).collect();
    let prefix: String = prefix.chars().take(ANCHOR_CONTEXT_CHARS).collect();
    let suffix: String = suffix.chars().take(ANCHOR_CONTEXT_CHARS).collect();
    let (doc_id, note_id) = target.columns();
    let rects_json = serde_json::to_string(&rects).unwrap_or_else(|_| "[]".to_string());
    let id: i64 = sqlx::query(
        "INSERT INTO doc_annotations \
         (doc_id, note_id, page, rects, prefix, suffix, color, text, note) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(doc_id)
    .bind(note_id)
    .bind(page)
    .bind(rects_json)
    .bind(prefix)
    .bind(suffix)
    .bind(color)
    .bind(&text)
    .bind(note)
    .fetch_one(pool)
    .await
    .map_err(|e| e.to_string())?
    .try_get::<i64, _>("id")
    .map_err(|e| e.to_string())?;
    Ok(id)
}

/// 更新批注文本（空串 = 清空，高亮保留）
pub async fn annotation_update_note(
    pool: &SqlitePool,
    id: i64,
    note: &str,
) -> Result<(), String> {
    sqlx::query(
        "UPDATE doc_annotations SET note = ?, updated_at = CURRENT_TIMESTAMP WHERE id = ?",
    )
    .bind(note)
    .bind(id)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// 删除一条批注
pub async fn annotation_delete(pool: &SqlitePool, id: i64) -> Result<(), String> {
    sqlx::query("DELETE FROM doc_annotations WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// 删除某篇笔记的全部批注（笔记索引行被移除时由 [`crate::notes`] 调用）
/// 把批注从旧笔记行搬到新行
///
/// 文件在应用外被改名 / 移动时，索引会新增一行、删除一行。批注挂在 `note_id` 上，
/// 不搬就等于静默丢失——用户在 Obsidian 里整理一次目录，高亮全没了，而且没有任何
/// 提示。这里按 frontmatter 的 `readflow_id` 认亲（见 `notes::scan`）。
///
/// # 参数
/// * `old_id` - 旧笔记行 id
/// * `new_id` - 新笔记行 id
pub async fn rebind_annotations(
    pool: &SqlitePool,
    old_id: i64,
    new_id: i64,
) -> Result<(), String> {
    sqlx::query("UPDATE doc_annotations SET note_id = ? WHERE note_id = ?")
        .bind(new_id)
        .bind(old_id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub async fn delete_annotations_of_note(pool: &SqlitePool, note_id: i64) -> Result<(), String> {
    sqlx::query("DELETE FROM doc_annotations WHERE note_id = ?")
        .bind(note_id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

// ─── 测试 ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_name_keeps_extension_and_strips_bad_chars() {
        assert_eq!(sanitize_name("研报/v1:终稿.pdf"), "研报 v1 终稿.pdf");
        assert_eq!(sanitize_name("没有扩展名"), "没有扩展名");
        assert_eq!(sanitize_name("   "), "未命名");
        // 80 个字符的词干 + "." + "pdf"
        assert_eq!(sanitize_name(&format!("{}.pdf", "长".repeat(100))).chars().count(), 84);
    }

    #[test]
    fn storage_name_prefix_is_hex_timestamp() {
        let sanitized = sanitize_name("报告.pdf");
        let name = format!("{}_{}", millis_hex(), sanitized);
        assert!(name.ends_with("_报告.pdf"), "副本名要保留净化后的原名，实际：{}", name);
        let stem = name.split('_').next().unwrap();
        assert!(stem.chars().all(|c| c.is_ascii_hexdigit()), "前缀必须是十六进制时间戳");
    }

    #[test]
    fn target_lands_on_exactly_one_owner_column() {
        assert_eq!(Target::Doc(7).columns(), (7, 0));
        assert_eq!(Target::Note(9).columns(), (0, 9));
    }

    #[test]
    fn body_is_clamped_on_char_boundary() {
        let short = "短文".to_string();
        assert_eq!(clamp_body(short.clone()), short);

        let long: String = "字".repeat(MAX_BODY_CHARS + 5);
        let got = clamp_body(long);
        assert_eq!(got.chars().count(), MAX_BODY_CHARS);
        assert!(got.chars().all(|c| c == '字'), "不应在多字节字符中间切断");
    }
}
