//! 本机资料（笔记 / 导入的 PDF）作为文章进入研究流水线
//!
//! # 为什么物化成文章，而不是给事件表加多态来源
//!
//! `research_events.article_id` 是 `NOT NULL` + 外键 + 唯一去重索引。抽取、报告、
//! 主题归属、论点证据、Agent 检索**全部**按 `articles.id` 走。把来源改成多态
//! （article / note / document 三选一）要动十余处查询与那条去重索引；而把源文件
//! 物化成一条普通文章行，整条管线一行都不用改。
//!
//! 代价是内容存两份（影子文章是快照）。这个代价是**必须付的**：事件本来就该
//! 锚在"抽取那一刻的文本"上，和 `evidence` 存原文片段是同一条理由。
//!
//! # 物化 ≠ 同步
//!
//! 源文件后来改了，事件不会自动更新。重抽要花一次模型调用，静默重抽会在用户
//! 改十遍笔记的那个晚上烧掉十次配额。所以这里只记 `synced_hash`，由界面提示
//! 「源已变更」，重抽交给用户按。
//!
//! # 不默认全量纳入
//!
//! 纳入是**逐篇**的显式动作。默认把整个笔记库扫进时间线，等于让几百篇日记
//! 稀释事件流的信噪比——那种功能上线第一天就会被关掉，且顺带毁掉时间线的口碑。

use chrono::{DateTime, NaiveDateTime, Utc};
use serde::Serialize;
use sqlx::{FromRow, SqlitePool};

use crate::db::{self, Feed};

/// 笔记类本机资料
pub const KIND_NOTE: &str = "note";
/// 导入的 PDF 文档
pub const KIND_DOC: &str = "document";

/// 影子文章在时间线来源列里显示的来源名
pub const NOTE_SOURCE: &str = "笔记";
/// 同上，PDF
pub const DOC_SOURCE: &str = "资料";

/// 一条本机资料与它的影子文章的绑定状态
#[derive(Debug, Clone, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct LocalStatus {
    /// 影子文章 ID（等于 `local_articles.article_id`）
    pub article_id: i64,
    /// 'note' | 'document'
    pub kind: String,
    /// 源文件标识（笔记是 note_uid 或 rel_path，文档是 id 字符串）
    pub ref_key: String,
    /// 物化时间
    pub synced_at: String,
    /// 源文件当前内容与 `synced_hash` 不一致 → 影子文章已过期
    ///
    /// 仅 [`status`] 会真的去读源文件比对；[`list`] 一律返回 `false`
    /// （列表要显示几十上百项，逐项读文件的代价没有对应的收益）。
    pub stale: bool,
    /// 这篇影子文章下已入库的事件数
    pub event_count: i64,
}

/// 只读一份映射行（不含 stale 判定与事件数）
#[derive(Debug, Clone, FromRow)]
struct MappingRow {
    article_id: i64,
    ref_key: String,
    synced_hash: String,
    synced_at: String,
}

/// 物化用的正文包
struct IngestInput {
    title: String,
    /// 纯文本正文（段落用空行分隔）
    plain: String,
    source_name: String,
    published_at: DateTime<Utc>,
}

/// 内容哈希
///
/// 用途只有一个：判断"源文件改过没有"。用 `DefaultHasher` 而非加密哈希——
/// 这里没有对抗性需求，跨进程稳定也不是目标（同一库内比对即可）。
fn hash_of(text: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    format!("{:016x}", h.finish())
}

/// 计算笔记的源文件标识
///
/// 优先用 frontmatter 里的 `readflow_id`（`note_uid`）：笔记在应用外被改名或移动时
/// 路径会变而 uid 不变，用路径做键会让「改个名」变成「重新纳入一份新东西」，
/// 旧影子文章留在库里、事件也跟着重复一份。
///
/// 没有 uid 的（从别处导入的旧文件）退回路径——这类文件本来也没有稳定的身份。
async fn note_ref_key(pool: &SqlitePool, rel: &str) -> Result<String, String> {
    let uid: String = sqlx::query_scalar(
        "SELECT COALESCE(note_uid, '') FROM notes WHERE rel_path = ? LIMIT 1",
    )
    .bind(rel)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?
    .unwrap_or_default();
    let uid = uid.trim();
    if uid.is_empty() {
        Ok(rel.to_string())
    } else {
        Ok(uid.to_string())
    }
}

/// 把一篇笔记纳入研究时间线
///
/// 幂等：已纳入时更新影子文章的正文（内容可能已改），保留原 `article_id`，
/// 因此已抽出的事件不会因为"再点一次纳入"而重复。
pub async fn ingest_note(pool: &SqlitePool, rel: &str) -> Result<LocalStatus, String> {
    let file = crate::notes::read(pool, rel).await?;
    let (_, body) = crate::notes::split_frontmatter(&file.content);
    let plain = crate::notes::plain_body(body);
    if plain.trim().is_empty() {
        return Err("这篇笔记没有正文，纳入了也抽不出事件".to_string());
    }
    let published = DateTime::<Utc>::from_timestamp(file.mtime, 0).unwrap_or_else(Utc::now);
    let ref_key = note_ref_key(pool, rel).await?;
    let status = ingest(
        pool,
        KIND_NOTE,
        &ref_key,
        &file.title,
        IngestInput {
            title: file.title.clone(),
            plain,
            source_name: NOTE_SOURCE.to_string(),
            published_at: published,
        },
    )
    .await?;
    // 来源档固定为「本机资料」：它不是外部证据，是用户自己的记录。
    // AI 没法判、也没有必要判——一篇笔记既不是公告也不是转述。
    set_grade(
        pool,
        status.article_id,
        crate::grade::GRADE_LOCAL,
        crate::grade::BY_SYSTEM,
        "本机资料（用户自己的笔记）",
        "",
    )
    .await?;
    Ok(status)
}

/// 把一份导入的 PDF 纳入研究时间线
///
/// 前置条件是 `body_text` 非空——那要前端用 pdf.js 打开过一次才会回传。
/// 没正文时给的是可执行的提示，而不是"抽取失败"这种查不下去的话。
pub async fn ingest_document(pool: &SqlitePool, doc_id: i64) -> Result<LocalStatus, String> {
    let meta = crate::documents::get_meta(pool, doc_id).await?;
    let pages = crate::documents::pages(pool, doc_id).await?;
    if pages.is_empty() {
        return Err("这份 PDF 还没有正文：在资料库里打开一次即可提取，然后再纳入".to_string());
    }
    // 页之间保留换页符，影子文章的正文因此也是分页的（可读性 + 后续按页定位）
    let plain = pages.join("\u{0C}");
    let created: String = sqlx::query_scalar("SELECT created_at FROM documents WHERE id = ?")
        .bind(doc_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    let published = parse_dt(&created).unwrap_or_else(Utc::now);
    let status = ingest(
        pool,
        KIND_DOC,
        &doc_id.to_string(),
        &meta.title,
        IngestInput {
            title: meta.title.clone(),
            plain,
            source_name: DOC_SOURCE.to_string(),
            published_at: published,
        },
    )
    .await?;
    // 文档多是公告、招股书、研报原文：一手材料，排在新闻报道之上。
    // 与笔记同档是因为二者的共同点是"用户自己拿进来的一手材料"，
    // 区别（外部公告 / 私人笔记）在这一层没有区分价值。
    set_grade(
        pool,
        status.article_id,
        crate::grade::GRADE_LOCAL,
        crate::grade::BY_SYSTEM,
        "本机资料（导入的文件）",
        "",
    )
    .await?;
    Ok(status)
}

/// `documents.created_at` 是 SQLite 的 `YYYY-MM-DD HH:MM:SS`（UTC）
fn parse_dt(raw: &str) -> Option<DateTime<Utc>> {
    NaiveDateTime::parse_from_str(raw.trim(), "%Y-%m-%d %H:%M:%S")
        .ok()
        .map(|d| d.and_utc())
}

/// 物化本体：创建或更新影子文章，写映射，返回状态
async fn ingest(
    pool: &SqlitePool,
    kind: &str,
    ref_key: &str,
    title: &str,
    input: IngestInput,
) -> Result<LocalStatus, String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("标题为空，无法作为文章纳入".to_string());
    }
    let content = db::plain_text_to_html(&input.plain);
    let summary = db::summarize_plain(&input.plain, 180);
    let hash = hash_of(&input.plain);
    let feed_id = Feed::ensure_local(pool).await?;

    let existing: Option<MappingRow> = sqlx::query_as(
        "SELECT article_id, ref_key, synced_hash, synced_at FROM local_articles \
         WHERE kind = ? AND ref_key = ? LIMIT 1",
    )
    .bind(kind)
    .bind(ref_key)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;

    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    let article_id = if let Some(row) = &existing {
        // 已纳入：只刷内容，不动 id。事件留在原文章下，重抽由用户显式触发
        sqlx::query(
            "UPDATE articles SET title = ?, summary = ?, content = ?, source_name = ?, \
             published_at = ?, updated_at = CURRENT_TIMESTAMP WHERE id = ?",
        )
        .bind(title)
        .bind(&summary)
        .bind(&content)
        .bind(&input.source_name)
        .bind(input.published_at)
        .bind(row.article_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("更新影子文章失败：{e}"))?;
        sqlx::query(
            "UPDATE local_articles SET synced_hash = ?, synced_at = CURRENT_TIMESTAMP \
             WHERE article_id = ?",
        )
        .bind(&hash)
        .bind(row.article_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
        row.article_id
    } else {
        // guid 用 ref_key 的哈希而不是原文：ref_key 可能是中文路径，直接塞进
        // guid 会让 `UNIQUE(feed_id, guid)` 里出现一列长路径，且路径改名后失效。
        let guid = format!("{}-{}", kind, hash_of(ref_key));
        // 直接置位 `ai_extracted_at`：批量抽取的候选条件是"评分达标且未抽取"，
        // 影子文章若落进那个池子，批次只会读前 8000 字就产出一份"半截"事件，
        // 之后用户再分段抽取就多出一倍重复。本机资料只走显式的分段抽取这一条路。
        let res = sqlx::query(
            "INSERT OR IGNORE INTO articles \
             (feed_id, guid, link, title, summary, content, author, source_name, published_at, \
              ai_extracted_at) \
             VALUES (?, ?, '', ?, ?, ?, '', ?, ?, CURRENT_TIMESTAMP)",
        )
        .bind(feed_id)
        .bind(&guid)
        .bind(title)
        .bind(&summary)
        .bind(&content)
        .bind(&input.source_name)
        .bind(input.published_at)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("写入影子文章失败：{e}"))?;
        let id = if res.rows_affected() == 0 {
            // 映射行丢了但文章还在（用户手工清过表）：按 guid 认回同一条
            sqlx::query_scalar::<_, i64>(
                "SELECT id FROM articles WHERE feed_id = ? AND guid = ? LIMIT 1",
            )
            .bind(feed_id)
            .bind(&guid)
            .fetch_one(&mut *tx)
            .await
            .map_err(|e| format!("找回影子文章失败：{e}"))?
        } else {
            res.last_insert_rowid()
        };
        sqlx::query(
            "INSERT INTO local_articles (article_id, kind, ref_key, synced_hash) \
             VALUES (?, ?, ?, ?)",
        )
        .bind(id)
        .bind(kind)
        .bind(ref_key)
        .bind(&hash)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("写入本机资料映射失败：{e}"))?;
        id
    };
    tx.commit().await.map_err(|e| e.to_string())?;

    // 评分失败不算纳入失败：文章已经在了，分数是后台可重算的派生数据
    if let Err(e) = db::batch_score_entities(pool, vec![article_id]).await {
        eprintln!("[local] 影子文章 {} 评分失败（可稍后重算）: {}", article_id, e);
    }
    status_of(pool, article_id).await
}

/// 解除纳入关系：删映射 + 删影子文章（事件与主题归属随外键级联清掉）
///
/// 不保留"孤儿文章"。留着一条没有源文件的文章，点开「来源」是死链，而且
/// 再点一次纳入会新建第二条，事件于是重复一份——两个问题都比"事件没了"更难解释。
pub async fn detach(pool: &SqlitePool, kind: &str, ref_key: &str) -> Result<(), String> {
    let article_id: Option<i64> = sqlx::query_scalar(
        "SELECT article_id FROM local_articles WHERE kind = ? AND ref_key = ? LIMIT 1",
    )
    .bind(kind)
    .bind(ref_key)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    let Some(article_id) = article_id else {
        // 没纳入过：删除路径上这是常态（大部分文档/笔记从来不进时间线），不是错误
        return Ok(());
    };
    sqlx::query("DELETE FROM local_articles WHERE article_id = ?")
        .bind(article_id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    // 只删本机资料源下的文章：article_id 已确认来自映射表，不会误伤 RSS 文章
    sqlx::query("DELETE FROM articles WHERE id = ?")
        .bind(article_id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// 按 rel_path 解除笔记的纳入关系（删除笔记时调用）
pub async fn detach_note(pool: &SqlitePool, rel: &str) -> Result<(), String> {
    let ref_key = note_ref_key(pool, rel).await?;
    detach(pool, KIND_NOTE, &ref_key).await
}

/// 查一条映射并算 stale / 事件数（详情用）
pub async fn status(
    pool: &SqlitePool,
    kind: &str,
    ref_key: &str,
) -> Result<Option<LocalStatus>, String> {
    let row: Option<MappingRow> = sqlx::query_as(
        "SELECT article_id, ref_key, synced_hash, synced_at FROM local_articles \
         WHERE kind = ? AND ref_key = ? LIMIT 1",
    )
    .bind(kind)
    .bind(ref_key)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    let Some(row) = row else {
        return Ok(None);
    };
    let mut status = status_of(pool, row.article_id).await?;
    status.stale = row.synced_hash != current_hash(pool, kind, ref_key).await?;
    Ok(Some(status))
}

/// 按 rel_path 查笔记的纳入状态（前端只有路径，没有 uid）
pub async fn note_status(pool: &SqlitePool, rel: &str) -> Result<Option<LocalStatus>, String> {
    let ref_key = note_ref_key(pool, rel).await?;
    status(pool, KIND_NOTE, &ref_key).await
}

/// 按文档 id 查纳入状态
pub async fn document_status(pool: &SqlitePool, doc_id: i64) -> Result<Option<LocalStatus>, String> {
    status(pool, KIND_DOC, &doc_id.to_string()).await
}

/// 列出全部已纳入的本机资料（列表页用，不读源文件所以 `stale` 恒为 false）
pub async fn list(pool: &SqlitePool) -> Result<Vec<LocalStatus>, String> {
    let rows: Vec<MappingRow> = sqlx::query_as(
        "SELECT article_id, ref_key, synced_hash, synced_at FROM local_articles \
         ORDER BY synced_at DESC",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let mut s = status_of(pool, row.article_id).await?;
        s.stale = false;
        out.push(s);
    }
    Ok(out)
}

/// 组装一条状态（不判 stale）
async fn status_of(pool: &SqlitePool, article_id: i64) -> Result<LocalStatus, String> {
    let (kind, ref_key, synced_at): (String, String, String) = sqlx::query_as(
        "SELECT kind, ref_key, COALESCE(synced_at, '') FROM local_articles WHERE article_id = ?",
    )
    .bind(article_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?
    .ok_or_else(|| format!("影子文章 {} 没有对应的本机资料映射", article_id))?;
    let event_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM research_events WHERE article_id = ?")
            .bind(article_id)
            .fetch_one(pool)
            .await
            .map_err(|e| e.to_string())?;
    Ok(LocalStatus {
        article_id,
        kind,
        ref_key,
        synced_at,
        stale: false,
        event_count,
    })
}

/// 源文件当前正文的哈希（判 stale 用）
async fn current_hash(pool: &SqlitePool, kind: &str, ref_key: &str) -> Result<String, String> {
    if kind == KIND_DOC {
        let id: i64 = ref_key.parse().map_err(|_| "文档标识不合法".to_string())?;
        let pages = crate::documents::pages(pool, id).await?;
        if pages.is_empty() {
            return Ok(String::new());
        }
        return Ok(hash_of(&pages.join("\u{0C}")));
    }
    // 笔记：按 uid 反查路径再读文件（路径改名后仍能找回来）
    let rel: Option<String> = sqlx::query_scalar(
        "SELECT rel_path FROM notes WHERE note_uid = ? OR rel_path = ? LIMIT 1",
    )
    .bind(ref_key)
    .bind(ref_key)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    let Some(rel) = rel else {
        // 文件没了：算"变更"，界面会提示源已缺失，用户据此决定解除纳入
        return Ok(String::new());
    };
    let file = crate::notes::read(pool, &rel).await?;
    let (_, body) = crate::notes::split_frontmatter(&file.content);
    Ok(hash_of(&crate::notes::plain_body(body)))
}

/// 查这篇文章是不是影子文章（来源档与展示用）
///
/// 返回 `Ok(None)` 表示"不是影子文章"（正常情况，绝大多数文章都是 RSS 来的）；
/// `Err` 只留给数据库故障，别把后者也说成"不是"。
pub async fn kind_of_article(
    pool: &SqlitePool,
    article_id: i64,
) -> Result<Option<String>, String> {
    sqlx::query_scalar("SELECT kind FROM local_articles WHERE article_id = ? LIMIT 1")
        .bind(article_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())
}

// ─── 长文档分段 ──────────────────────────────────────────────────────────────

/// 一段送给模型的窗口（页码从 1 开始；无页边界时恒为 0）
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Segment {
    pub start_page: usize,
    pub end_page: usize,
    pub chars: usize,
    pub text: String,
}

/// 切段结果（连同"被筛掉了多少"一起返回，好让界面说实话）
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SegmentedDoc {
    pub segments: Vec<Segment>,
    /// 文档总页数（无页边界时为 1）
    pub total_pages: usize,
    /// 关键词命中的页数（含 ±1 扩边）
    pub matched_pages: usize,
    /// 因 40 段上限被丢弃的段数
    pub dropped: usize,
    /// 是否保留了页边界（旧版数据没有，只能按字数硬切）
    pub page_bounded: bool,
}

/// 单段送入模型的字符上限，与 `research::extract::MAX_CONTENT_CHARS` 对齐：
/// 抽取层本来就会截到 8000 字，切得更大等于白送 token 给截断逻辑丢掉。
pub const SEGMENT_CHARS: usize = 8_000;

/// 一份文档最多抽多少段
///
/// 40 段 ≈ 32 万字覆盖，也 ≈ 40 次模型调用。超过就按关键词密度取前 40 段：
/// 不设上限的话，一份 700 页的招股书一次点击能排进去 100 次调用，
/// 用户看到账单才知道发生了什么。
pub const MAX_SEGMENTS: usize = 40;

/// 一页至少要命中几个不同关键词才算"值得抽"
///
/// 设成 2 而不是 1：招股书这类文件几乎每页都出现"收入""同比"，
/// 阈值定成 1 等于没有筛。实测（真实库两份招股书）阈值 2 能筛掉封面、
/// 目录、释义、附录索引这类页，保留业务与财务章节。
const MIN_KEYWORD_HITS: usize = 2;

/// 无页边界时滑窗的重叠字数
///
/// 必须留重叠：一句话被切断在两段之间，模型只能看到半句，
/// 抽出来的 fact 要么不完整，要么直接不抽。
const WINDOW_OVERLAP: usize = 200;

/// 关键词表
///
/// 按事件类型组织，不是按词频。刻意避开单字与过于泛化的词（"公司""产品"），
/// 它们会把每一页都点亮；也刻意不收录"公告"这种在所有披露文件里都有的词。
///
/// # 为什么同时收简繁两套
///
/// 港交所与台企的披露文件是繁体（"營業收入""淨利潤""處罰"）。只收简体的话，
/// 一份 504 页的繁体招股书命中率会掉到 6%——实测过，等于这个筛选器根本没工作。
const SEGMENT_KEYWORDS: &[&str] = &[
    // 财务与业绩
    "营业收入",
    "營業收入",
    "营收",
    "營收",
    "净利润",
    "淨利潤",
    "毛利率",
    "毛利",
    "归母",
    "歸母",
    "每股收益",
    "现金流",
    "現金流",
    "资产负债率",
    "資產負債率",
    "净资产",
    "淨資產",
    "同比",
    "环比",
    "環比",
    "商誉",
    "商譽",
    "减值",
    "減值",
    // 资本动作
    "募集资金",
    "募集資金",
    "募资",
    "募資",
    "发行价",
    "發行價",
    "招股",
    "回购",
    "回購",
    "增持",
    "减持",
    "減持",
    "质押",
    "質押",
    "解禁",
    "分红",
    "分紅",
    "并购",
    "併購",
    "收购",
    "收購",
    "增资",
    "增資",
    "定增",
    "配股",
    "中标",
    "中標",
    // 监管与风险
    "处罚",
    "處罰",
    "罚款",
    "罰款",
    "立案",
    "问询",
    "問詢",
    "警示函",
    "整改",
    "违规",
    "違規",
    "诉讼",
    "訴訟",
    "仲裁",
    "退市",
    // 经营与人员
    "董事长",
    "董事長",
    "总经理",
    "總經理",
    "辞任",
    "辭任",
    "辞职",
    "辭職",
    "聘任",
    "量产",
    "量產",
    "投产",
    "投產",
    "扩产",
    "擴產",
    "产能",
    "產能",
    "订单",
    "訂單",
    "供应商",
    "供應商",
    "研发投入",
    "研發投入",
];

/// 去掉全部空白后再匹配
///
/// pdf.js 抽出来的文本会在字与字之间插空格（"根 據 弗 若 斯 特"、"截 至2025年"），
/// 表格页尤其严重。不归一化的话，任何两字以上的关键词都几乎匹配不到——
/// 这不是极端情况，是中文 PDF 的常态。
fn squeeze(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// 一页命中了多少个不同关键词
///
/// 输入必须是已 [`squeeze`] 过的文本。
fn keyword_hits(squeezed: &str) -> usize {
    SEGMENT_KEYWORDS
        .iter()
        .filter(|kw| squeezed.contains(**kw))
        .count()
}

/// 把文档切成可送给模型的窗口
///
/// # 两种模式
///
/// - **有页边界**（新数据）：先按关键词挑页、±1 页扩边，再把连续命中的页
///   装进 8000 字的窗口。没命中的页不送——这是唯一能压住长文档成本的办法。
/// - **无页边界**（旧数据，整篇一页）：按 8000 字滑窗硬切，重叠 200 字。
///   这时不做关键词筛选：没有页边界就无法"跳过某几页"，只能全切。
///
/// # 上限
///
/// 段数超过 [`MAX_SEGMENTS`] 时按关键词密度保留前面最"值钱"的段，其余丢弃
/// （`dropped` 回报数量）。按密度而不是按页码，是因为招股书最值钱的章节
/// 往往在中后段（财务资料、募资用途），按页码截断会正好把它们全砍掉。
pub fn split_windows(pages: &[String], max_chars: usize, cap: usize) -> SegmentedDoc {
    let cap = cap.max(1);
    let max_chars = max_chars.max(1_000);

    if pages.is_empty() {
        return SegmentedDoc {
            segments: Vec::new(),
            total_pages: 0,
            matched_pages: 0,
            dropped: 0,
            page_bounded: false,
        };
    }

    // 单页即整篇：旧数据没有换页符，`pages()` 返回的就是一整段
    let page_bounded = pages.len() > 1;
    if !page_bounded {
        return hard_windows(&pages[0], max_chars, cap);
    }

    let n = pages.len();
    // 每页只做一次去空白：这是整个筛选里唯一有 CPU 代价的一步，
    // 重复做会在一本 700 页的文档上变成几十万次字符串复制
    let squeezed: Vec<String> = pages.iter().map(|p| squeeze(p)).collect();
    let scores: Vec<usize> = squeezed.iter().map(|p| keyword_hits(p)).collect();

    // 命中页 ±1 扩边：一个事实的表述常常跨页（表格在上一页、注释在下一页）
    let mut flagged = vec![false; n];
    for (i, s) in scores.iter().enumerate() {
        if *s >= MIN_KEYWORD_HITS {
            let from = i.saturating_sub(1);
            let to = (i + 1).min(n - 1);
            for f in flagged.iter_mut().take(to + 1).skip(from) {
                *f = true;
            }
        }
    }
    let matched_pages = flagged.iter().filter(|f| **f).count();
    if matched_pages == 0 {
        // 一个关键词都没命中：这份文档多半是纯表格扫描件或语言不匹配。
        // 退回全文硬切，别把"筛不出来"变成"抽不出来"。
        return hard_windows(&pages.join("\u{0C}"), max_chars, cap);
    }

    // 连续命中页 → 窗口
    let mut raw: Vec<(usize, usize, usize, String)> = Vec::new(); // (start, end, hits, text)
    let mut cur_start: Option<usize> = None;
    let mut cur_len = 0usize;
    let mut cur_hits = 0usize;
    let mut cur_text = String::new();
    for i in 0..n {
        if !flagged[i] {
            if let Some(s) = cur_start {
                raw.push((s, i - 1, cur_hits, std::mem::take(&mut cur_text)));
                cur_start = None;
                cur_len = 0;
                cur_hits = 0;
            }
            continue;
        }
        let page_chars = pages[i].chars().count();
        // 超长页（密排小字）单独成段：硬塞进窗口会把同组的其他页挤出去
        if page_chars >= max_chars {
            if let Some(s) = cur_start {
                raw.push((s, i - 1, cur_hits, std::mem::take(&mut cur_text)));
                cur_start = None;
                cur_len = 0;
                cur_hits = 0;
            }
            raw.push((i, i, scores[i], pages[i].chars().take(max_chars).collect()));
            continue;
        }
        if cur_start.is_some() && cur_len + page_chars > max_chars {
            let s = cur_start.take().unwrap();
            raw.push((s, i - 1, cur_hits, std::mem::take(&mut cur_text)));
            cur_len = 0;
            cur_hits = 0;
        }
        cur_start.get_or_insert(i);
        cur_text.push_str(&pages[i]);
        cur_text.push('\u{0C}');
        cur_len += page_chars;
        cur_hits += scores[i];
    }
    if let Some(s) = cur_start {
        raw.push((s, n - 1, cur_hits, cur_text));
    }

    // 超上限：按关键词密度挑，再按页码排回去（送模型时保持原文顺序，
    // 相邻窗口共享上下文，日期与指代才不会各自为政）
    let mut dropped = 0usize;
    if raw.len() > cap {
        dropped = raw.len() - cap;
        raw.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));
        raw.truncate(cap);
        raw.sort_by_key(|w| w.0);
    }

    let segments = raw
        .into_iter()
        .map(|(start, end, _, text)| Segment {
            start_page: start + 1,
            end_page: end + 1,
            chars: text.chars().count(),
            text: text.replace('\u{0C}', "\n\n"),
        })
        .collect();

    SegmentedDoc {
        segments,
        total_pages: n,
        matched_pages,
        dropped,
        page_bounded: true,
    }
}

/// 无页边界时的滑窗切分
fn hard_windows(text: &str, max_chars: usize, cap: usize) -> SegmentedDoc {
    let chars: Vec<char> = text.replace('\u{0C}', "\n\n").chars().collect();
    let total_chars = chars.len();
    if total_chars == 0 {
        return SegmentedDoc {
            segments: Vec::new(),
            total_pages: 1,
            matched_pages: 0,
            dropped: 0,
            page_bounded: false,
        };
    }

    // 先算总共需要多少窗（只推进游标，不建字符串），再决定要不要截
    let mut total_windows = 0usize;
    let mut cursor = 0usize;
    while cursor < total_chars {
        total_windows += 1;
        let end = (cursor + max_chars).min(total_chars);
        if end >= total_chars {
            break;
        }
        // 必须保证前进：max_chars <= WINDOW_OVERLAP 时 `end - overlap` 会原地踏步
        cursor = end.saturating_sub(WINDOW_OVERLAP).max(cursor + 1);
    }

    let mut segments = Vec::new();
    let mut start = 0usize;
    while start < total_chars && segments.len() < cap {
        let end = (start + max_chars).min(total_chars);
        let piece: String = chars[start..end].iter().collect();
        segments.push(Segment {
            start_page: 0,
            end_page: 0,
            chars: end - start,
            text: piece,
        });
        if end >= total_chars {
            break;
        }
        start = end.saturating_sub(WINDOW_OVERLAP).max(start + 1);
    }
    let dropped = total_windows.saturating_sub(segments.len());
    SegmentedDoc {
        segments,
        total_pages: 1,
        matched_pages: 1,
        dropped,
        page_bounded: false,
    }
}

/// 给影子文章写来源档（本机资料固定档，与 grade 模块共用同一张表）
///
/// 已被人手改过的档位不覆盖：重新纳入同一份资料不该顺手抹掉用户对
/// 「这其实是转载公告」的判断。与 `grade::set_ai` 守的是同一条规矩。
async fn set_grade(
    pool: &SqlitePool,
    article_id: i64,
    grade: &str,
    by: &str,
    reason: &str,
    model: &str,
) -> Result<(), String> {
    if let Some(existing) = crate::grade::get(pool, article_id).await? {
        if existing.decided_by == crate::grade::BY_MANUAL {
            return Ok(());
        }
    }
    crate::grade::set(pool, article_id, grade, by, reason, model).await
}

// ─── 分段抽取与预览 ──────────────────────────────────────────────────────────

/// 预览里的一条事件（送前端展示；真正入库的是藏在 [`STASH`] 里的原对象）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewEvent {
    /// 从 1 起，与 `commit` 的 `keep` 下标（从 0 起）差一，界面照它显示序号
    pub index: usize,
    pub canonical_name: String,
    pub aliases: Vec<String>,
    pub event_type: String,
    pub event_date: String,
    pub fact: String,
    pub evidence: String,
    pub sentiment: String,
    /// 页码标签（「第 12–15 页」或「第 3/8 段」）
    pub pages: String,
    /// 这一条合并掉了几条重复（0 表示没有重复）
    pub merged: usize,
}

/// 一次分段抽取的结果总览
///
/// 刻意把"跑了多少段、丢了多少段、失败几段、抽到多少条、合并掉多少条"全部列出：
/// 用户在这里做的是"要不要把这些写进时间线"的决定，任何一个数字被藏起来，
/// 这个决定就是在信息不全的情况下做出的。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    /// 提交入库时要带回来的凭据
    pub token: String,
    pub article_id: i64,
    pub title: String,
    pub total_pages: usize,
    pub matched_pages: usize,
    pub page_bounded: bool,
    /// 实际跑了几段
    pub windows: usize,
    /// 因段数上限被丢掉、**没有抽**的段数
    pub dropped_segments: usize,
    /// 模型报错的段数（其余段的结果仍然有效）
    pub failed_windows: usize,
    /// 去重前抽到的条数
    pub raw_events: usize,
    /// 跨段重复被合并掉的条数
    pub merged_duplicates: usize,
    pub events: Vec<PreviewEvent>,
    /// 一段都没抽到内容的页码标签，用来解释"为什么只抽到这么点"
    pub empty_windows: Vec<String>,
}

/// 一次预览的完整内容，等用户点确认
struct Stash {
    article_id: i64,
    model: String,
    /// 与 [`Preview::events`] 同序、同长度：`keep` 的下标同时索引两边
    events: Vec<crate::research::ExtractedEvent>,
    created: std::time::Instant,
}

/// 预览缓存：进程内，重启即失效
///
/// 不落表：预览是一次性决策的中间态，为它建表意味着要处理"用户没确认就关了应用"
/// 留下的脏行。丢了就重跑一次，代价比维护一张临时表低。
fn stash() -> &'static std::sync::Mutex<std::collections::HashMap<String, Stash>> {
    static STASH: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, Stash>>,
    > = std::sync::OnceLock::new();
    STASH.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// 预览有效期：超过就没法再提交（内存与"用户早就忘了这一屏"两头都该清）
const PREVIEW_TTL: std::time::Duration = std::time::Duration::from_secs(30 * 60);

fn new_token() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{:x}-{:x}", nanos, SEQ.fetch_add(1, Ordering::Relaxed))
}

/// 归一化事实文本，用于判重
///
/// 去掉空白与标点：模型在"同一句话"上最容易改动的就是这两类字符
/// （「OpenAI 以30亿美元收购io Devices」vs「OpenAI以 30 亿美元收购 io Devices」）。
fn fact_key(fact: &str) -> String {
    fact.chars()
        .filter(|c| !c.is_whitespace() && !c.is_ascii_punctuation())
        .filter(|c| !matches!(c, '，' | '。' | '、' | '；' | '：' | '（' | '）' | '“' | '”' | '「' | '」' | '《' | '》' | '—' | '…' | '·'))
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn bigrams(s: &str) -> std::collections::HashSet<String> {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() < 2 {
        return chars.iter().map(|c| c.to_string()).collect();
    }
    chars
        .windows(2)
        .map(|w| w.iter().collect::<String>())
        .collect()
}

/// 两条事实是不是"同一件事说了两遍"
///
/// 判据按强弱三层，任何一层成立即算重复：
/// 1. 归一化后完全相同；
/// 2. 一条包含另一条且较短的那条不少于 8 字（「宣布以 30 亿美元收购」包含于更长的说法）；
/// 3. 二字组 Jaccard ≥ 0.8（措辞换了几个词，但说的还是同一件事）。
///
/// 只在 `(实体, 事件类型, 日期)` 相同的候选之间比，所以第 3 层不会把
/// "同一天同一家公司的两笔不同收购"合并掉——那两笔的实体与类型相同，
/// 但事实文本的二字组重合度通常低于阈值。
fn is_same_fact(a: &str, b: &str) -> bool {
    let (ka, kb) = (fact_key(a), fact_key(b));
    if ka.is_empty() || kb.is_empty() {
        return false;
    }
    if ka == kb {
        return true;
    }
    let (short, long) = if ka.chars().count() <= kb.chars().count() {
        (&ka, &kb)
    } else {
        (&kb, &ka)
    };
    if short.chars().count() >= 8 && long.contains(short.as_str()) {
        return true;
    }
    let (sa, sb) = (bigrams(&ka), bigrams(&kb));
    let inter = sa.intersection(&sb).count();
    let union = sa.union(&sb).count();
    union > 0 && (inter as f32 / union as f32) >= 0.8
}

/// 跨段合并重复事件
///
/// 招股书这类文件的同一个数字会在「概要」和「财务资料」各讲一遍，两次抽取
/// 的 fact 只差一个词。不合并的话，一份文档就能让时间线上多出一倍的重复事实。
///
/// # 返回值
/// `(保留的事件, 每条保留下来的合并计数)`——两个 `Vec` 同序同长
fn merge_duplicates(
    items: Vec<(crate::research::ExtractedEvent, String)>,
) -> (Vec<(crate::research::ExtractedEvent, String)>, Vec<usize>) {
    let mut kept: Vec<(crate::research::ExtractedEvent, String)> = Vec::new();
    let mut merged: Vec<usize> = Vec::new();
    for (ev, pages) in items {
        let dup = kept.iter().position(|(k, _)| {
            k.canonical_name.eq_ignore_ascii_case(&ev.canonical_name)
                && k.event_type == ev.event_type
                && k.event_date == ev.event_date
                && is_same_fact(&k.fact, &ev.fact)
        });
        match dup {
            Some(pos) => merged[pos] += 1,
            None => {
                kept.push((ev, pages));
                merged.push(0);
            }
        }
    }
    (kept, merged)
}

/// 对一份已纳入的本机资料做分段抽取，返回**预览**（不落库）
///
/// 笔记与文档共用这一条路径：两者的差别只在"正文怎么取"——文档按页取
/// （保留页边界，能关键词筛页），笔记是一整块文本（只能按字数硬切）。
/// 其余提示词、去重、上限、预览形态完全一致，写两份必然漂移。
///
/// 串行跑：并发会把同一进程里的请求数与账单同时放大，而这里本来就是
/// 用户点一次等一会儿的场景，并行省下的时间抵不上"中途一个失败就乱序"的代价。
///
/// # 参数
/// * `pool` - 连接池
/// * `kind` - [`KIND_NOTE`] / [`KIND_DOC`]
/// * `ref_key` - 源文件标识（笔记是路径，文档是 id 字符串）
/// * `provider` - AI 配置
///
/// # 返回值
/// 预览（含凭据 `token`，提交时带回）
///
/// # 错误
/// 资料未纳入、没有正文、模型全部失败时返回错误信息。**部分段失败不算错误**：
/// 其余段的结果仍然有效，失败段数在 `failed_windows` 里如实报出
pub async fn preview_local(
    pool: &SqlitePool,
    kind: &str,
    ref_key: &str,
    provider: &crate::ai::AIProvider,
) -> Result<Preview, String> {
    let article = sqlx::query_as::<_, (i64, String, Option<chrono::DateTime<Utc>>, String)>(
        "SELECT a.id, a.title, a.published_at, a.content FROM local_articles l \
         JOIN articles a ON a.id = l.article_id \
         WHERE l.kind = ? AND l.ref_key = ? LIMIT 1",
    )
    .bind(kind)
    .bind(ref_key)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?
    .ok_or_else(|| "这份资料还没纳入研究时间线，先打开「纳入研究时间线」".to_string())?;
    let (article_id, title, published_at, content_html) = article;

    // 文档按页取（有页边界才筛得动），笔记取影子文章正文当整块文本
    let pages: Vec<String> = if kind == KIND_DOC {
        crate::documents::pages(pool, ref_key.parse::<i64>().unwrap_or(0)).await?
    } else {
        vec![crate::ai::html_to_text(&content_html)]
    };
    if pages.iter().all(|p| p.trim().is_empty()) {
        return Err("这份资料还没有正文，无法抽取".to_string());
    }
    let split = split_windows(&pages, SEGMENT_CHARS, MAX_SEGMENTS);
    if split.segments.is_empty() {
        return Err("这份资料没有可抽取的段落".to_string());
    }

    let published = published_at
        .map(|t| t.with_timezone(&chrono::Local).format("%Y-%m-%d").to_string())
        .unwrap_or_default();
    let effective = crate::research::extract::effective_event_types(pool).await?;
    let known = crate::research::aliases::known_block(pool).await?;
    let topic_block =
        crate::topics::render_prompt_block(&crate::topics::prompt_refs(pool).await?);

    let total = split.segments.len();
    let mut items: Vec<(crate::research::ExtractedEvent, String)> = Vec::new();
    let mut empty_windows: Vec<String> = Vec::new();
    let mut failed_windows = 0usize;
    let mut first_error: Option<String> = None;

    for (i, seg) in split.segments.iter().enumerate() {
        let label = if split.page_bounded && seg.start_page > 0 {
            if seg.start_page == seg.end_page {
                format!("第 {} 页", seg.start_page)
            } else {
                format!("第 {}–{} 页", seg.start_page, seg.end_page)
            }
        } else {
            format!("第 {}/{} 段", i + 1, total)
        };
        // 标题里带上页码范围：模型据此知道这是节选，不会把"本节未提及"当成"文中没有"
        let seg_title = format!("{}（{}）", title, label);
        match crate::research::extract::extract_from_text(
            provider,
            &seg_title,
            &published,
            &seg.text,
            None,
            &effective,
            &known,
            &topic_block,
        )
        .await
        {
            Ok(outcome) => {
                if outcome.events.is_empty() {
                    empty_windows.push(label.clone());
                }
                for ev in outcome.events {
                    items.push((ev, label.clone()));
                }
            }
            Err(e) => {
                failed_windows += 1;
                if first_error.is_none() {
                    first_error = Some(e);
                }
            }
        }
    }

    if items.is_empty() && failed_windows == total {
        return Err(first_error.unwrap_or_else(|| "全部段落抽取失败".to_string()));
    }

    let raw_events = items.len();
    let (kept, merged) = merge_duplicates(items);
    let merged_duplicates = raw_events - kept.len();

    let token = new_token();
    {
        let mut map = stash().lock().map_err(|_| "预览缓存被污染".to_string())?;
        // 顺手清掉过期的：不清的话，用户每点一次预览就多留一份几百条事件的副本
        let now = std::time::Instant::now();
        map.retain(|_, s| now.duration_since(s.created) < PREVIEW_TTL);
        map.insert(
            token.clone(),
            Stash {
                article_id,
                model: provider.model.clone(),
                events: kept.iter().map(|(e, _)| e.clone()).collect(),
                created: now,
            },
        );
    }

    let events = kept
        .iter()
        .enumerate()
        .map(|(i, (e, pages))| PreviewEvent {
            index: i + 1,
            canonical_name: e.canonical_name.clone(),
            aliases: e.aliases.clone(),
            event_type: e.event_type.clone(),
            event_date: e.event_date.clone(),
            fact: e.fact.clone(),
            evidence: e.evidence.clone(),
            sentiment: e.sentiment.clone().unwrap_or_default(),
            pages: pages.clone(),
            merged: merged[i],
        })
        .collect();

    Ok(Preview {
        token,
        article_id,
        title,
        total_pages: split.total_pages,
        matched_pages: split.matched_pages,
        page_bounded: split.page_bounded,
        windows: total,
        dropped_segments: split.dropped,
        failed_windows,
        raw_events,
        merged_duplicates,
        events,
        empty_windows,
    })
}

/// 提交预览：把用户勾选的事件写进时间线
///
/// # 参数
/// * `pool` - 连接池
/// * `token` - 预览凭据
/// * `keep` - 保留的事件下标（从 0 起，对应 [`Preview::events`] 的 `index-1`）；
///   `None` 表示全保留
/// * `provider` - 用于回填别名时的兜底解析，可空
///
/// # 返回值
/// 实际写入的事件条数（去重索引挡掉的重复不计）
///
/// # 错误
/// 凭据不存在或已过期、下标越界、入库失败
pub async fn commit_preview(
    pool: &SqlitePool,
    token: &str,
    keep: Option<Vec<usize>>,
    provider: Option<&crate::ai::AIProvider>,
) -> Result<u64, String> {
    let stash = {
        let mut map = stash().lock().map_err(|_| "预览缓存被污染".to_string())?;
        map.remove(token)
            .ok_or_else(|| "这份预览已过期或已被提交，请重新生成".to_string())?
    };
    if stash.created.elapsed() >= PREVIEW_TTL {
        return Err("这份预览已过期，请重新生成".to_string());
    }

    let events: Vec<crate::research::ExtractedEvent> = match keep {
        None => stash.events,
        Some(idx) => {
            let mut picked = Vec::with_capacity(idx.len());
            for i in idx {
                let ev = stash
                    .events
                    .get(i)
                    .ok_or_else(|| format!("事件下标越界: {}", i))?;
                picked.push(ev.clone());
            }
            picked
        }
    };
    if events.is_empty() {
        return Ok(0);
    }

    let inserted = crate::research::normalize::normalize_and_store_events(
        pool,
        stash.article_id,
        &events,
        &stash.model,
        provider,
    )
    .await?;
    // 主题归属：与批量抽取同一口径，取这段文档最常出现的主题名？
    // 不做——分段抽取的 topics 是"这一段属于哪个主题"，把 40 段的名字并起来
    // 等于给整篇文档贴满标签。归属留给用户在主题页手动标。
    Ok(inserted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::SqlitePool;

    async fn mem() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:").await.expect("内存库");
        db::create_tables(&pool).await.expect("建表");
        pool
    }

    #[test]
    fn hash_is_stable_for_same_text() {
        let a = hash_of("公告原文\n\n第二段");
        let b = hash_of("公告原文\n\n第二段");
        assert_eq!(a, b, "同一文本的哈希必须稳定，否则 stale 会一直误报");
        assert_ne!(a, hash_of("公告原文\n\n第二段。"));
    }

    #[tokio::test]
    async fn ingest_document_is_idempotent_and_counts_events() {
        let pool = mem().await;
        sqlx::query(
            "INSERT INTO documents (id, title, file_name, rel_path, size, pages, indexed, body_text) \
             VALUES (1, '招股书', 'a.pdf', 'a.pdf', 10, 2, 1, ?)",
        )
        .bind(format!("第一页正文{}第二页正文", '\u{0C}'))
        .execute(&pool)
        .await
        .expect("插入文档");

        let first = ingest_document(&pool, 1).await.expect("首次纳入");
        let again = ingest_document(&pool, 1).await.expect("再次纳入");
        assert_eq!(first.article_id, again.article_id, "重复纳入必须复用同一条影子文章");

        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM local_articles")
            .fetch_one(&pool)
            .await
            .expect("计数");
        assert_eq!(count, 1, "映射表不能出现第二行");

        // 正文保留换页符：影子文章也分页，读起来和源文件一致
        let content: String = sqlx::query_scalar("SELECT content FROM articles WHERE id = ?")
            .bind(first.article_id)
            .fetch_one(&pool)
            .await
            .expect("读正文");
        assert!(content.contains("<p>"), "正文应转成段落 HTML");
        assert_eq!(content.matches("<p>").count(), 2, "两页应落在两个段落里");

        // 本机资料固定档：既不是公告也不是转述，AI 不该改它
        let grade: String = sqlx::query_scalar("SELECT grade FROM article_grades WHERE article_id = ?")
            .bind(first.article_id)
            .fetch_one(&pool)
            .await
            .expect("读档位");
        assert_eq!(grade, crate::grade::GRADE_LOCAL);
    }

    #[tokio::test]
    async fn ingest_document_without_text_is_refused_with_actionable_message() {
        let pool = mem().await;
        sqlx::query(
            "INSERT INTO documents (id, title, file_name, rel_path, size, pages, indexed, body_text) \
             VALUES (2, '空文档', 'b.pdf', 'b.pdf', 10, 0, 0, '')",
        )
        .execute(&pool)
        .await
        .expect("插入文档");
        let err = ingest_document(&pool, 2).await.expect_err("没正文应拒绝");
        assert!(err.contains("打开一次"), "错误信息要给可执行动作：{err}");
    }

    #[tokio::test]
    async fn detach_removes_shadow_article_and_events() {
        let pool = mem().await;
        sqlx::query(
            "INSERT INTO documents (id, title, file_name, rel_path, size, pages, indexed, body_text) \
             VALUES (3, '公告', 'c.pdf', 'c.pdf', 10, 1, 1, '正文')",
        )
        .execute(&pool)
        .await
        .expect("插入文档");
        let s = ingest_document(&pool, 3).await.expect("纳入");

        // 造一条事件，确认解绑会一并清掉（外键级联）
        let eid: i64 = sqlx::query_scalar(
            "INSERT INTO entities (name, entity_type) VALUES ('测试实体', 'company') RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .expect("插入实体");
        sqlx::query(
            "INSERT INTO research_events (article_id, entity_id, event_type, fact) \
             VALUES (?, ?, 'product', '测试事实')",
        )
        .bind(s.article_id)
        .bind(eid)
        .execute(&pool)
        .await
        .expect("插入事件");

        detach(&pool, KIND_DOC, "3").await.expect("解绑");
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM research_events WHERE article_id = ?")
            .bind(s.article_id)
            .fetch_one(&pool)
            .await
            .expect("计数");
        assert_eq!(left, 0, "解绑后事件必须跟着消失，否则会留下无来源的黑记录");
        let arts: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM articles WHERE id = ?")
            .bind(s.article_id)
            .fetch_one(&pool)
            .await
            .expect("计数");
        assert_eq!(arts, 0, "影子文章必须删除，否则重新纳入会撞 guid 产生第二份事件");
    }

    #[tokio::test]
    async fn detach_on_untracked_source_is_not_an_error() {
        let pool = mem().await;
        detach(&pool, KIND_DOC, "999").await.expect("没纳入过不是错误");
    }

    // ─── 切段 ────────────────────────────────────────────────────────────────

    /// 造一页：命中若干关键词 + 填充到指定长度
    fn page(words: &[&str], pad: usize) -> String {
        let mut s = String::new();
        for w in words {
            s.push_str(w);
            s.push_str(" 目 录 ");
        }
        s.push_str(&"填".repeat(pad));
        s
    }

    #[test]
    fn keyword_match_survives_spacing_and_traditional_chinese() {
        // 港交所披露文件的真实形态：繁体 + 字间空格。
        // 不归一化的话这份文档的命中率会掉到个位数，筛选器等于没开。
        let raw = "營 業 收 入 增 長 ；淨 利 潤 為 …";
        assert!(
            keyword_hits(&squeeze(raw)) >= MIN_KEYWORD_HITS,
            "繁体与字间空格都必须被归一化掉"
        );
    }

    #[test]
    fn windows_skip_unrelated_pages() {
        // 首页命中、末页命中，中间三页无关 → 两段，中间页不送模型
        let mut pages = vec![page(&["营业收入", "毛利率"], 100)];
        for _ in 0..3 {
            pages.push("这一页只讲公司历史沿革与办公地址。".to_string());
        }
        pages.push(page(&["收购", "处罚"], 100));
        let doc = split_windows(&pages, SEGMENT_CHARS, MAX_SEGMENTS);
        assert_eq!(doc.segments.len(), 2, "两个不相邻的命中区应各成一段");
        assert_eq!(doc.total_pages, 5);
        assert!(doc.page_bounded);
        // 扩边会把相邻页带进来，所以命中页数不等于精确的 2
        assert!(doc.matched_pages >= 2);
    }

    #[test]
    fn adjacent_matching_pages_merge_into_one_window() {
        let pages = vec![
            page(&["营业收入", "净利润"], 100),
            page(&["现金流", "毛利率"], 100),
            page(&["收购", "处罚"], 100),
        ];
        let doc = split_windows(&pages, SEGMENT_CHARS, MAX_SEGMENTS);
        assert_eq!(doc.segments.len(), 1, "三个连续命中页应装进同一个窗口");
        assert_eq!(doc.segments[0].start_page, 1);
        assert_eq!(doc.segments[0].end_page, 3);
    }

    #[test]
    fn oversize_page_becomes_its_own_truncated_segment() {
        // 不管前后页是否命中，超长页都不能和别人同组——同组会把它挤出窗口
        let pages = vec![
            page(&["营业收入", "毛利率"], 0),
            page(&["净利润", "现金流"], SEGMENT_CHARS + 500),
            page(&["收购", "处罚"], 0),
        ];
        let doc = split_windows(&pages, SEGMENT_CHARS, MAX_SEGMENTS);
        assert_eq!(doc.segments.len(), 3, "超长页应独立成段");
        assert_eq!(doc.segments[1].start_page, 2);
        assert_eq!(doc.segments[1].end_page, 2);
        assert!(doc.segments[1].chars <= SEGMENT_CHARS, "单段不得超过上限");
    }

    #[test]
    fn cap_keeps_the_densest_segments() {
        // 三组分开的命中页，关键词密度递减；cap=2 必须砍掉最稀疏的那组。
        // 组间留三页空白：±1 扩边只会吃掉相邻一页，三页才真正断开。
        let mut pages = Vec::new();
        for _ in 0..2 {
            pages.push(page(
                &["营业收入", "净利润", "毛利率", "现金流", "收购", "处罚"],
                100,
            ));
        }
        for _ in 0..3 {
            pages.push("无关内容".to_string());
        }
        for _ in 0..2 {
            pages.push(page(&["量产", "订单", "产能"], 100));
        }
        for _ in 0..3 {
            pages.push("无关内容".to_string());
        }
        for _ in 0..2 {
            pages.push(page(&["质押", "分红"], 100));
        }
        let doc = split_windows(&pages, SEGMENT_CHARS, 2);
        assert_eq!(doc.segments.len(), 2);
        assert_eq!(doc.dropped, 1, "应如实报告被丢弃的段数");
        // 留下的两段里，最密集的那组从第 1 页开始
        assert_eq!(doc.segments[0].start_page, 1);
        // 最稀疏的一组（第 11 页起）应被砍掉；留下的是第 5 页起那组
        assert_eq!(doc.segments[1].start_page, 5);
    }

    #[test]
    fn single_page_falls_back_to_hard_windows_with_overlap() {
        // 旧数据没有换页符：只能按字数硬切，但必须有重叠，
        // 否则跨窗口的事实会被切断在中间
        let text: String = "字".repeat(2_000);
        let doc = split_windows(&[text], 1_000, MAX_SEGMENTS);
        assert!(!doc.page_bounded, "单元素输入应判为无页边界");
        assert_eq!(doc.segments.len(), 3, "1000/2000/200 重叠应切出 3 段");
        assert_eq!(doc.segments[1].chars, 1_000);
    }

    #[test]
    fn hard_windows_report_dropped_when_capped() {
        let text: String = "字".repeat(5_000);
        let doc = split_windows(&[text], 1_000, 2);
        assert_eq!(doc.segments.len(), 2);
        assert!(doc.dropped >= 3, "被截掉的窗口数要如实报出：{}", doc.dropped);
    }

    #[test]
    fn empty_document_yields_no_segments() {
        let doc = split_windows(&[], SEGMENT_CHARS, MAX_SEGMENTS);
        assert!(doc.segments.is_empty());
        assert_eq!(doc.total_pages, 0);
    }

    // ─── 跨段判重 ────────────────────────────────────────────────────────────

    #[test]
    fn same_fact_ignores_spacing_and_punctuation() {
        // 模型在"同一句话"上最常改的就是空白与标点
        assert!(is_same_fact(
            "OpenAI 以 30 亿美元收购 io Devices",
            "OpenAI以30亿美元收购ioDevices。"
        ));
    }

    #[test]
    fn same_fact_matches_containment_on_long_enough_text() {
        assert!(is_same_fact(
            "公司2025年营业收入为12.4亿元",
            "公司2025年营业收入为12.4亿元，同比增长31%"
        ));
    }

    #[test]
    fn different_facts_about_same_entity_are_not_merged() {
        // 同一天同一家公司的两笔不同动作，不能因为实体和类型相同就并掉
        assert!(!is_same_fact(
            "宁德时代与中创新航签署供货协议",
            "宁德时代公布第三季度毛利率为21.3%"
        ));
        // 短文本不走包含判定：否则"净利润增长"会吃掉"净利润增长超预期"
        assert!(!is_same_fact("净利润增长", "净利润增长超预期"));
    }

    #[test]
    fn merge_duplicates_keeps_first_and_counts_the_rest() {
        use crate::research::ExtractedEvent;
        let mk = |fact: &str| ExtractedEvent {
            canonical_name: "智谱".to_string(),
            aliases: vec![],
            entity_type: "company".to_string(),
            event_type: "financial".to_string(),
            event_date: "2025-06-01".to_string(),
            fact: fact.to_string(),
            evidence: String::new(),
            sentiment: None,
            sentiment_confidence: None,
            financial_metrics: None,
            article_title: None,
            article_link: None,
        };
        let items = vec![
            (mk("2024年营业收入为3.2亿元"), "第 12 页".to_string()),
            (mk("2024 年营业收入为 3.2 亿元。"), "第 88 页".to_string()),
            (mk("2024年净亏损为7.1亿元"), "第 90 页".to_string()),
        ];
        let (kept, merged) = merge_duplicates(items);
        assert_eq!(kept.len(), 2, "两处讲同一个数字应合成一条");
        assert_eq!(merged, vec![1, 0], "合并计数要挂在保留的那条上");
        assert_eq!(kept[0].1, "第 12 页", "保留先出现的那条，页码指向首处");
    }
}
