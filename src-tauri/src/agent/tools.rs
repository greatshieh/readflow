//! 只读工具集
//!
//! 本文件只定义这十一个只读、幂等、本地的工具；`default_registry` 另外注册
//! `proposal.rs`（七个 `propose_*`，只写待确认表）与 `signals.rs`（两个聚合只读）
//! 的工具，全量共 20 个。别按本文件的数量去判断工具总数——那已经错过一次。
//!
//! - `list_recent_articles`：最近进来了什么
//! - `list_events`：某个标的最近发生了什么
//! - `get_article`：读某篇文章的正文
//! - `list_theses`：我对某标的有什么判断
//! - `get_thesis_detail`：某条判断的完整证据与变更史
//! - `get_coverage`：我盯哪些标的、为什么盯、什么条件退出
//! - `search_notes`：在我自己写的高亮 / 论点 / 证据里检索
//! - `list_topics`：我在跟哪些研究主题（题目，不是公司）
//! - `topic_digest`：某个主题下最近的事件、论点与文章
//! - `challenge_thesis`：一条判断的反证素材（正反证据 / 相关事件 / 未挂载文章 / 口径疑点）
//! - `check_data_conflicts`：同一指标在不同来源里数值不一致
//!
//! 主题与实体是两条正交的轴：实体回答"盯哪家公司"，主题回答"在看哪个问题"。
//! 一个主题可以横跨多家公司（固态电池横跨宁德时代与比亚迪），所以它不是实体的
//! 别名，也不该被当成行业分类维度——行业还是 `industries` 那一套。
//!
//! 前两个是骨架的竖切片（自由文本筛选 + 别名匹配的结构化查询），后面五个是
//! "从摘要往下钻"的第二层：模型先 list 到候选，再按 id 取详情。缺这一层，
//! 模型只能看到 200 字摘要就下结论——而研究场景里结论恰恰藏在正文细节和
//! 反驳证据里。
//!
//! # 写侧在哪
//! 警告：本文件一个写操作都没有。四个 `propose_*` 工具（提案）在
//! [`super::proposal`]，它们也只写 `agent_proposals`，不碰业务表。真正的落库
//! 发生在用户点确认之后，走 `research::thesis` / `research::coverage` 的既有函数。
//!
//! # 输出体积是硬约束
//! 每个工具的返回都会被塞进下一轮上下文，一次几万字符的正文会直接吃掉会话预算。
//! 所以凡是有"长文本"的工具都带截断参数并显式回报 `truncated`：让模型知道
//! "还有后续"，比给它一个看似完整实则被砍过的结果安全。

use serde::Serialize;
use serde_json::{json, Value};
use sqlx::Row;

use super::error::ToolError;
use super::tool::{Tool, ToolCtx, ToolFuture, ToolOutput, ToolRegistry, ToolSpec};

pub fn default_registry() -> Result<ToolRegistry, String> {
    let mut registry = ToolRegistry::new();
    registry.register(std::sync::Arc::new(ListRecentArticles))?;
    registry.register(std::sync::Arc::new(ListEvents))?;
    registry.register(std::sync::Arc::new(GetArticle))?;
    registry.register(std::sync::Arc::new(ListTheses))?;
    registry.register(std::sync::Arc::new(GetThesisDetail))?;
    registry.register(std::sync::Arc::new(GetCoverage))?;
    registry.register(std::sync::Arc::new(SearchNotes))?;
    registry.register(std::sync::Arc::new(ListTopics))?;
    registry.register(std::sync::Arc::new(TopicDigestTool))?;
    // 审查与数据一致性：同样只读，查的是"这条判断可能错在哪"与"这些数字打不打架"
    registry.register(std::sync::Arc::new(ChallengeThesis))?;
    registry.register(std::sync::Arc::new(CheckDataConflicts))?;
    // 提案工具：写侧的唯一通道，执行时只写 agent_proposals
    for tool in super::proposal::registry_entries() {
        registry.register(tool)?;
    }
    // 信号发现与覆盖审计：聚合在 SQL 里做完，工具只回候选
    for tool in super::signals::registry_entries() {
        registry.register(tool)?;
    }
    // 可读面补齐：PDF 正文（documents_fts）与单篇笔记全文
    registry.register(std::sync::Arc::new(SearchDocuments))?;
    registry.register(std::sync::Arc::new(ReadNote))?;
    // 受限只读外部文本：仅白名单公开仓库，内容按数据处理
    registry.register(super::fetch::registry_entry())?;
    // 构造期断言：L1 视图不得包含 Execute 工具，且 Agent 路径与 cron 白名单分离
    super::jobs::assert_security_invariants(&registry)?;
    Ok(registry)
}

// ─── list_recent_articles

/// 最近入库的文章查询
struct ListRecentArticles;

/// 一篇文章的摘要行
#[derive(Serialize)]
struct ArticleRow {
    /// 文章 ID，后续 `get_article` 会用到
    id: i64,
    /// 标题
    title: String,
    /// 订阅源名称
    feed: String,
    /// 发布时间（缺失时为入库时间）
    published_at: String,
    /// 摘要或正文开头 200 字符
    excerpt: String,
}

/// 从模型参数里取整数值并夹到区间
///
/// 模型给 `"limit": "10"`（字符串）或 `limit: 1e9` 都是常见情况。这里统一宽松解析：
/// 能转就转，转不了就用默认值——不为参数类型问题浪费一整步，因为重试一步的
/// 成本远高于按默认值先给出结果。
pub(crate) fn take_u32(args: &Value, key: &str, default: u32, min: u32, max: u32) -> u32 {
    let raw = args.get(key).and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
    });
    match raw {
        Some(n) => (n as u32).clamp(min, max),
        None => default,
    }
}

/// 取字符串参数并去空白
pub(crate) fn take_str(args: &Value, key: &str) -> String {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// 取 ID 类整数参数
///
/// 与 [`take_u32`] 分开，是因为 ID 不该被 clamp——把 `article_id=0` 悄悄改成 1
/// 会返回一篇完全无关的文章，模型据此下结论比报错更糟。这里只做"能解析就解析"，
/// 解析不出来交给调用方决定是 bad_args 还是用默认值。
pub(crate) fn take_i64(args: &Value, key: &str) -> Option<i64> {
    args.get(key).and_then(|v| {
        v.as_i64()
            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
    })
}

/// 取可选日期参数（`YYYY-MM-DD`）
///
/// 只接受能被 SQLite `date()` 解析的形状。模型偶尔会传「2026年9月」这种格式，
/// 与其让它带着一个查不出东西的字符串去撞一次空结果（然后误判"没有数据"），
/// 不如在这里直接判为无效、退回"从现在算"的默认行为。
pub(crate) fn take_date(args: &Value, key: &str) -> Option<String> {
    let raw = args.get(key)?.as_str()?.trim();
    if raw.len() != 10 {
        return None;
    }
    let bytes = raw.as_bytes();
    let shaped = bytes[4] == b'-'
        && bytes[7] == b'-'
        && raw
            .chars()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit());
    if !shaped {
        return None;
    }
    let year: i32 = raw[0..4].parse().ok()?;
    let month: u32 = raw[5..7].parse().ok()?;
    let day: u32 = raw[8..10].parse().ok()?;
    if !(1970..=2200).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some(raw.to_string())
}

/// 按长度截断字符串，返回（截断后文本，是否发生了截断）
///
/// 按 `chars` 而不是 `bytes` 计数：中文正文按字节截会把最后一个字劈成半个
/// UTF-8 序列，`chars()` 不会有这个问题。
fn truncate_chars(raw: &str, max: usize) -> (String, bool) {
    if raw.chars().count() <= max {
        return (raw.to_string(), false);
    }
    (raw.chars().take(max).collect(), true)
}

/// 把实体名解析成 ID（支持别名）
///
/// 返回 `None` 有两种含义：没给名字，或名字没匹配上——调用方需要区分，
/// 所以这里用 `Result<Option<i64>, ToolError>` 表达"查库失败"，
/// 用 `Ok(None)` 表达"没对上"。
pub(crate) async fn resolve_entity_id(
    pool: &sqlx::SqlitePool,
    name: &str,
) -> Result<Option<i64>, ToolError> {
    if name.is_empty() {
        return Ok(None);
    }
    let id: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM entities WHERE LOWER(name) = LOWER(?) OR aliases LIKE ? LIMIT 1",
    )
    .bind(name)
    .bind(format!("%\"{}\"%", name))
    .fetch_optional(pool)
    .await
    .map_err(|e| ToolError::upstream(format!("查询实体失败：{e}")))?;
    Ok(id)
}

impl Tool for ListRecentArticles {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "list_recent_articles".to_string(),
            description: "按时间倒序列出最近入库的文章（标题 / 来源 / 发布时间 / 摘要片段）。\
                用于回答「最近有什么新内容」「某关键词最近出现在哪些文章里」。\
                只返回摘要片段，需要读全文请用文章 ID 另行获取。"
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "keyword": {
                        "type": "string",
                        "description": "在标题或正文中出现的关键词；留空表示不限"
                    },
                    "since_days": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 365,
                        "description": "只看最近 N 天，默认 7"
                    },
                    "as_of": {
                        "type": "string",
                        "description": "时点（YYYY-MM-DD）：只看这一天及之前发布的文章，窗口也以这一天为终点往回算。\
                            用户问「当时」「三个月前」「复盘到某个时点」时必须传；不传表示从现在算"
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 50,
                        "description": "返回条数，默认 15"
                    }
                },
                "required": []
            }),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let keyword = take_str(&args, "keyword");
            let since_days = take_u32(&args, "since_days", 7, 1, 365);
            let limit = take_u32(&args, "limit", 15, 1, 50);
            let as_of = take_date(&args, "as_of");

            // 动态拼 WHERE 而不是 `? = '' OR ...`：后者让 SQLite 无法用索引，
            // 在几万篇文章的库上会退化成全表扫描
            let mut sql = String::from(
                r#"SELECT a.id,
                          a.title,
                          f.name AS feed_name,
                          COALESCE(a.published_at, a.created_at) AS published_at,
                          substr(COALESCE(NULLIF(a.ai_summary, ''), a.summary, ''), 1, 200) AS excerpt
                   FROM articles a
                   JOIN feeds f ON f.id = a.feed_id
                   WHERE 1 = 1"#,
            );
            // 时点语义：给了 as_of 就把"现在"换到那一天，窗口从那天往回算。
            // 不这样写（仍以今天为锚）的话，"三个月前的最近 30 天"会变成
            // "最近 30 天 + 三个月前之前"这个空集，模型会误判成"当时没有信息"。
            match &as_of {
                Some(_) => {
                    sql.push_str(
                        " AND COALESCE(a.published_at, a.created_at) >= datetime(?, ?)\
                           AND COALESCE(a.published_at, a.created_at) < datetime(?, '+1 day')",
                    );
                }
                None => {
                    sql.push_str(" AND COALESCE(a.published_at, a.created_at) >= datetime('now', ?)");
                }
            }
            let has_keyword = !keyword.is_empty();
            if has_keyword {
                sql.push_str(" AND (a.title LIKE ? OR a.content LIKE ?)");
            }
            sql.push_str(" ORDER BY COALESCE(a.published_at, a.created_at) DESC LIMIT ?");

            let mut q = match &as_of {
                Some(d) => sqlx::query(&sql)
                    .bind(d.clone())
                    .bind(format!("-{} days", since_days))
                    .bind(d.clone()),
                None => sqlx::query(&sql).bind(format!("-{} days", since_days)),
            };
            if has_keyword {
                let like = format!("%{}%", keyword);
                q = q.bind(like.clone()).bind(like);
            }
            let rows = q
                .bind(limit as i64)
                .fetch_all(ctx.pool)
                .await
                // 本地库查询失败属于"依赖暂不可用"，不是参数问题，模型不该改参数重试
                .map_err(|e| ToolError::upstream(format!("查询文章失败：{e}")))?;

            let items: Vec<ArticleRow> = rows
                .iter()
                .map(|r| ArticleRow {
                    id: r.get::<i64, _>("id"),
                    title: r.get::<String, _>("title"),
                    feed: r.get::<String, _>("feed_name"),
                    published_at: r.get::<String, _>("published_at"),
                    excerpt: r.get::<String, _>("excerpt"),
                })
                .collect();

            if items.is_empty() {
                // 空结果不算错误，但必须告诉模型"是查了但没有"，而不是让它以为工具坏了。
                // 带上时点：不然模型会把"截至那天的 30 天没有"讲成"最近没有"。
                let scope = match &as_of {
                    Some(d) => format!("截至 {} 的最近 {} 天", d, since_days),
                    None => format!("最近 {} 天", since_days),
                };
                return Ok(ToolOutput::json(
                    json!({
                        "count": 0,
                        "items": [],
                        "note": format!("{}内没有匹配的文章", scope)
                    })
                    .to_string(),
                ));
            }

            ToolOutput::list(items)
        })
    }
}

// ─── list_events

/// 研究事件查询
struct ListEvents;

/// 一条事件的摘要行
#[derive(Serialize)]
struct EventRow {
    /// 事件 ID
    id: i64,
    /// 归属实体名
    entity: String,
    /// 事件类型（如 财报 / 产品发布 / 人事变动）
    event_type: String,
    /// 事件日期（缺失时退回到入库日期）
    event_date: String,
    /// 事实描述
    fact: String,
    /// 情感倾向（positive / negative / neutral）；无标注记录时按 neutral 处理
    ///
    /// 即使不按情感筛选也返回：模型看到"这条被标成 negative"才能解释自己的结论，
    /// 而不是把一条中性报道当成利空。
    sentiment: String,
    /// 来源档（announcement / kol / report / repost / local）
    ///
    /// 空串 = 没人判过。空串与"最低档"是两件事，模型转述时要说"未判定"，
    /// 不能自己补一档——补出来的档位比空着更误导。
    source_grade: String,
}

impl Tool for ListEvents {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "list_events".to_string(),
            description: "按时间倒序列出已抽取的研究事件（实体 / 事件类型 / 日期 / 事实）。\
                用于回答「某个公司或产品最近发生了什么」「某类事件近期有哪些」。\
                实体名支持别名匹配，不需要精确知道主名。"
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "entity": {
                        "type": "string",
                        "description": "实体名（公司 / 产品 / 人物），支持别名；留空表示全部"
                    },
                    "event_type": {
                        "type": "string",
                        "description": "只保留某类事件，如「财报」；留空表示不限"
                    },
                    "sentiment": {
                        "type": "string",
                        "enum": ["positive", "negative", "neutral"],
                        "description": "只保留某种情感倾向；留空表示不限。想找「利空」就用 negative"
                    },
                    "since_days": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 365,
                        "description": "只看最近 N 天，默认 30"
                    },
                    "as_of": {
                        "type": "string",
                        "description": "时点（YYYY-MM-DD）：只看这一天及之前发生的事件，窗口也以这一天为终点往回算。\
                            用户问「当时」「三个月前」「复盘到某个时点」时必须传；不传表示从现在算"
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 50,
                        "description": "返回条数，默认 20"
                    }
                },
                "required": []
            }),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let entity = take_str(&args, "entity");
            let event_type = take_str(&args, "event_type");
            let sentiment = take_str(&args, "sentiment");
            let since_days = take_u32(&args, "since_days", 30, 1, 365);
            let limit = take_u32(&args, "limit", 20, 1, 50);
            let as_of = take_date(&args, "as_of");

            let mut sql = String::from(
                r#"SELECT e.id,
                          en.name AS entity_name,
                          e.event_type,
                          COALESCE(NULLIF(e.event_date, ''), substr(e.created_at, 1, 10)) AS event_date,
                          e.fact,
                          COALESCE(es.sentiment, 'neutral') AS sentiment,
                          COALESCE(ag.grade, '') AS source_grade
                   FROM research_events e
                   JOIN entities en ON en.id = e.entity_id
                   LEFT JOIN event_sentiments es ON es.event_id = e.id
                   LEFT JOIN article_grades ag ON ag.article_id = e.article_id
                   WHERE 1 = 1"#,
            );
            match &as_of {
                Some(_) => {
                    // 日期列是 'YYYY-MM-DD' 文本，直接与 date(?) 比较即可；
                    // 上界取 as_of 当天（含），避免把当天的事件漏掉
                    sql.push_str(
                        " AND COALESCE(NULLIF(e.event_date, ''), substr(e.created_at, 1, 10)) \
                           BETWEEN date(?, ?) AND date(?)",
                    );
                }
                None => {
                    sql.push_str(
                        " AND COALESCE(NULLIF(e.event_date, ''), substr(e.created_at, 1, 10)) \
                           >= date('now', ?)",
                    );
                }
            }
            let has_entity = !entity.is_empty();
            if has_entity {
                // aliases 存的是 JSON 数组文本，用 `%"名字"%` 做包含匹配：
                // 比 `%名字%` 多一对引号，避免 "华为" 命中 "华为云" 这类前缀误配
                sql.push_str(" AND (LOWER(en.name) = LOWER(?) OR en.aliases LIKE ?)");
            }
            let has_type = !event_type.is_empty();
            if has_type {
                sql.push_str(" AND e.event_type = ?");
            }
            let has_sentiment = !sentiment.is_empty();
            if has_sentiment {
                // 与 SELECT 的 COALESCE 保持一致：未标注事件视为 neutral
                sql.push_str(" AND COALESCE(es.sentiment, 'neutral') = ?");
            }
            sql.push_str(
                " ORDER BY COALESCE(NULLIF(e.event_date, ''), substr(e.created_at, 1, 10)) DESC LIMIT ?",
            );

            let mut q = match &as_of {
                Some(d) => sqlx::query(&sql)
                    .bind(d.clone())
                    .bind(format!("-{} days", since_days))
                    .bind(d.clone()),
                None => sqlx::query(&sql).bind(format!("-{} days", since_days)),
            };
            if has_entity {
                q = q.bind(entity.clone()).bind(format!("%\"{}\"%", entity));
            }
            if has_type {
                q = q.bind(event_type);
            }
            if has_sentiment {
                q = q.bind(sentiment);
            }
            let rows = q
                .bind(limit as i64)
                .fetch_all(ctx.pool)
                .await
                .map_err(|e| ToolError::upstream(format!("查询事件失败：{e}")))?;

            let items: Vec<EventRow> = rows
                .iter()
                .map(|r| EventRow {
                    id: r.get::<i64, _>("id"),
                    entity: r.get::<String, _>("entity_name"),
                    event_type: r.get::<String, _>("event_type"),
                    event_date: r.get::<String, _>("event_date"),
                    fact: r.get::<String, _>("fact"),
                    sentiment: r.get::<String, _>("sentiment"),
                    source_grade: r.get::<String, _>("source_grade"),
                })
                .collect();

            if items.is_empty() {
                // 实体筛选下空结果最常见的原因是"名字没对上"，把这一点写进 note，
                // 模型多半会换成更短的名字再查一次，而不是直接宣布"没有事件"
                let scope = match &as_of {
                    Some(d) => format!("截至 {} 的最近 {} 天", d, since_days),
                    None => format!("最近 {} 天", since_days),
                };
                let note = if entity.is_empty() {
                    format!("{}内没有事件", scope)
                } else {
                    format!(
                        "{}内没有匹配「{}」的事件。可能是该实体尚未收录或名称不同，可尝试更短的名字或不带实体筛选",
                        scope, entity
                    )
                };
                return Ok(ToolOutput::json(
                    json!({ "count": 0, "items": [], "note": note }).to_string(),
                ));
            }

            ToolOutput::list(items)
        })
    }
}

// ─── get_article

/// 按 ID 读文章正文
struct GetArticle;

impl Tool for GetArticle {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "get_article".to_string(),
            description: "按文章 ID 读取正文（默认截断到 4000 字符）。\
                用于在 list_recent_articles 找到候选之后，核对原文细节、引用具体数字或原话。\
                返回 truncated=true 表示正文还有后续，可调大 max_chars 再取一次；\
                正文为空时只能依据 summary，不要当作全文引用。"
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "article_id": {
                        "type": "integer",
                        "description": "文章 ID，取自 list_recent_articles 返回的 items[].id"
                    },
                    "max_chars": {
                        "type": "integer",
                        "minimum": 500,
                        "maximum": 12000,
                        "description": "正文最多返回多少字符，默认 4000"
                    }
                },
                "required": ["article_id"]
            }),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let id = take_i64(&args, "article_id")
                .ok_or_else(|| ToolError::bad_args("缺少 article_id，或它不是整数"))?;
            let max_chars = take_u32(&args, "max_chars", 4000, 500, 12000) as usize;

            let row = sqlx::query(
                r#"SELECT a.id,
                          a.title,
                          COALESCE(f.name, '') AS feed_name,
                          COALESCE(a.author, '') AS author,
                          COALESCE(a.published_at, a.created_at, '') AS published_at,
                          COALESCE(a.link, '') AS link,
                          COALESCE(NULLIF(a.ai_summary, ''), a.summary, '') AS summary,
                          COALESCE(a.content, '') AS content
                   FROM articles a
                   LEFT JOIN feeds f ON f.id = a.feed_id
                   WHERE a.id = ?"#,
            )
            .bind(id)
            .fetch_optional(ctx.pool)
            .await
            .map_err(|e| ToolError::upstream(format!("查询文章失败：{e}")))?
            .ok_or_else(|| {
                // 不是"参数错"，换参数也没用——所以给 not_found 并指明下一步动作
                ToolError::not_found(format!(
                    "没有 ID 为 {id} 的文章（可能已被清理）。可先用 list_recent_articles 重新找"
                ))
            })?;

            let content: String = row.get("content");
            let summary: String = row.get("summary");
            let total = content.chars().count();
            let (body, truncated) = truncate_chars(&content, max_chars);

            let note = if body.trim().is_empty() {
                // 部分源只给摘要、不给正文。不点明的话，模型会把摘要当全文引用。
                Some("该文章没有抓到正文，只有摘要；结论请基于 summary".to_string())
            } else if truncated {
                Some(format!(
                    "正文共 {total} 字符，这里只返回前 {max_chars} 字符；需要后续内容可调大 max_chars"
                ))
            } else {
                None
            };

            let mut out = json!({
                "id": row.get::<i64, _>("id"),
                "title": row.get::<String, _>("title"),
                "feed": row.get::<String, _>("feed_name"),
                "author": row.get::<String, _>("author"),
                "published_at": row.get::<String, _>("published_at"),
                "url": row.get::<String, _>("link"),
                "summary": summary,
                "content": body,
                "total_chars": total,
                "truncated": truncated
            });
            if let Some(n) = note {
                out["note"] = json!(n);
            }
            Ok(ToolOutput::json(out.to_string()))
        })
    }
}

// ─── list_theses

/// 论点列表查询
struct ListTheses;

impl Tool for ListTheses {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "list_theses".to_string(),
            description: "列出用户已经写下的论点（一句话判断 / 标的 / 状态 / 置信 / 支持与反驳条数）。\
                用于回答「我对某标的有什么判断」「哪些论点还只是观察中」。\
                这里只给判断本身；要看支撑它的证据与变更史，用 thesis_id 调 get_thesis_detail。"
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "entity": {
                        "type": "string",
                        "description": "标的实体名（公司 / 产品 / 人物），支持别名；留空表示全部"
                    },
                    "status": {
                        "type": "string",
                        "enum": ["active", "confirmed", "refuted", "archived", "all"],
                        "description": "按状态筛选；留空表示除归档外的全部"
                    },
                    "as_of": {
                        "type": "string",
                        "description": "时点（YYYY-MM-DD）：只看这一天及之前写下的论点。\
                            用于复盘「当时我怎么判断的」；不传表示包含全部历史"
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 50,
                        "description": "返回条数，默认 20"
                    }
                },
                "required": []
            }),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let entity = take_str(&args, "entity");
            let status = take_str(&args, "status");
            let limit = take_u32(&args, "limit", 20, 1, 50) as usize;
            let as_of = take_date(&args, "as_of");

            let entity_id = resolve_entity_id(ctx.pool, &entity).await?;
            // 给了名字却没匹配上：不能当成"全部"来查，否则模型会拿到无关论点还以为是这个标的的
            if !entity.is_empty() && entity_id.is_none() {
                return Ok(ToolOutput::json(
                    json!({
                        "count": 0,
                        "items": [],
                        "note": format!(
                            "没有找到实体「{entity}」。可能尚未收录或名称不同，可换更短的名字，或不带 entity 查全部"
                        )
                    })
                    .to_string(),
                ));
            }

            let status_arg = if status.is_empty() || status == "all" {
                None
            } else {
                Some(status.as_str())
            };
            let all = crate::research::thesis::list(ctx.pool, status_arg, entity_id)
                .await
                .map_err(ToolError::upstream)?;

            // 时点过滤放在 Rust 侧：thesis::list 的签名被多处复用，为它加一个
            // 只被单一调用方使用的参数，会把"论点列表"和"某个时点的论点列表"
            // 两件事绑死。这里按日期前缀比较，'YYYY-MM-DD' 定长可直接字典序比。
            let all: Vec<_> = match &as_of {
                Some(d) => all
                    .into_iter()
                    .filter(|t| t.created_at.get(..10).map(|x| x <= d.as_str()).unwrap_or(true))
                    .collect(),
                None => all,
            };

            let total = all.len();
            let items: Vec<_> = all.into_iter().take(limit).collect();

            if items.is_empty() {
                let note = match (&entity_id, status_arg) {
                    (Some(_), Some(s)) => format!("该标的没有状态为 {s} 的论点"),
                    (Some(_), None) => "该标的目前没有在跟踪的论点".to_string(),
                    (None, Some(s)) => format!("没有状态为 {s} 的论点"),
                    (None, None) => "还没有写下任何论点".to_string(),
                };
                return Ok(ToolOutput::json(
                    json!({ "count": 0, "items": [], "note": note }).to_string(),
                ));
            }

            let mut out = json!({ "count": items.len(), "items": items, "total": total });
            if total > limit {
                out["note"] = json!(format!(
                    "共 {total} 条，只返回前 {limit} 条；可缩小 entity / status 范围再查"
                ));
            }
            Ok(ToolOutput::json(out.to_string()))
        })
    }
}

// ─── get_thesis_detail

/// 论点详情（证据 + 变更史）
struct GetThesisDetail;

impl Tool for GetThesisDetail {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "get_thesis_detail".to_string(),
            description: "按论点 ID 取完整详情：判断本身 + 全部证据（反驳排在最前）+ 最近的状态变更。\
                用于回答「这个判断的依据是什么」「有没有反面证据」「我的置信变过几次」。\
                证据里的 snapshotText 是当时的原文快照，即使来源文章已删也仍然可读。"
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "thesis_id": {
                        "type": "integer",
                        "description": "论点 ID，取自 list_theses 返回的 items[].id"
                    }
                },
                "required": ["thesis_id"]
            }),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let id = take_i64(&args, "thesis_id")
                .ok_or_else(|| ToolError::bad_args("缺少 thesis_id，或它不是整数"))?;

            let detail = crate::research::thesis::get_detail(ctx.pool, id)
                .await
                .map_err(|e| {
                    // 业务层用字符串表达"不存在"，这里翻译成分类，模型才知道该换 ID 而不是重试
                    if e.contains("不存在") {
                        ToolError::not_found(format!("{e}；可先用 list_theses 重新找"))
                    } else {
                        ToolError::upstream(e)
                    }
                })?;

            let mut v = serde_json::to_value(&detail)
                .map_err(|e| ToolError::internal(format!("序列化论点详情失败：{e}")))?;

            // 单条证据的快照可能是一整段正文，直接全给会吃掉整轮预算。
            // 截到 240 字符：足够判断"这条证据在说什么"，细节可以顺着 articleId 去读原文。
            let mut ev_total = 0usize;
            let mut ev_cut = false;
            if let Some(arr) = v.get_mut("evidence").and_then(|x| x.as_array_mut()) {
                ev_total = arr.len();
                for ev in arr.iter_mut() {
                    if let Some(s) = ev.get("snapshotText").and_then(|x| x.as_str()) {
                        let (t, cut) = truncate_chars(s, 240);
                        if cut {
                            ev["snapshotText"] = json!(format!("{t}…"));
                        }
                    }
                }
                const MAX_EVIDENCE: usize = 12;
                if arr.len() > MAX_EVIDENCE {
                    arr.truncate(MAX_EVIDENCE);
                    ev_cut = true;
                }
            }
            if let Some(arr) = v.get_mut("revisions").and_then(|x| x.as_array_mut()) {
                const MAX_REVISIONS: usize = 6;
                if arr.len() > MAX_REVISIONS {
                    arr.truncate(MAX_REVISIONS);
                }
            }

            v["evidence_total"] = json!(ev_total);
            if ev_cut {
                v["note"] = json!(
                    "证据较多，只返回前 12 条（反驳优先）；完整条数见 evidenceTotal"
                );
            }
            Ok(ToolOutput::json(v.to_string()))
        })
    }
}

// ─── get_coverage

/// 覆盖清单查询
struct GetCoverage;

impl Tool for GetCoverage {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "get_coverage".to_string(),
            description: "查询用户的覆盖清单：盯哪些标的、为什么盯（reason）、什么条件下不再盯（exitCondition）、\
                产业链位置，以及每个标的的论点条数、未结案判据数、近 30 天事件数。\
                用于回答「我在跟踪哪些公司」「某标的为什么值得盯」「哪些标的最近很活跃」。"
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "entity": {
                        "type": "string",
                        "description": "按标的名称过滤（包含匹配）；留空表示整份清单"
                    },
                    "tier": {
                        "type": "string",
                        "enum": ["core", "watch", "exit"],
                        "description": "按档位过滤：core=核心 / watch=观察 / exit=准备退出；留空表示全部"
                    }
                },
                "required": []
            }),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let entity = take_str(&args, "entity");
            let tier = take_str(&args, "tier");

            let rows = crate::research::coverage::list(ctx.pool)
                .await
                .map_err(ToolError::upstream)?;

            let needle = entity.to_lowercase();
            let items: Vec<_> = rows
                .into_iter()
                .filter(|r| {
                    (needle.is_empty() || r.entity_name.to_lowercase().contains(&needle))
                        && (tier.is_empty() || r.tier.eq_ignore_ascii_case(&tier))
                })
                .collect();

            if items.is_empty() {
                let note = if entity.is_empty() {
                    "覆盖清单为空，或该档位下没有标的".to_string()
                } else {
                    format!(
                        "覆盖清单里没有「{entity}」。它可能只是被提到、并未纳入跟踪；可用 list_theses 看是否已有相关论点"
                    )
                };
                return Ok(ToolOutput::json(
                    json!({ "count": 0, "items": [], "note": note }).to_string(),
                ));
            }

            ToolOutput::list(items)
        })
    }
}

// ─── search_notes

/// 在用户自己写的内容里检索
struct SearchNotes;

impl Tool for SearchNotes {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "search_notes".to_string(),
            description: "在用户自己写的高亮、论点、证据里做全文检索，返回「一句话 + 出处」。\
                用于回答「我之前在哪篇里记过这个」「我有没有写过关于某主题的判断」。\
                与 list_recent_articles 的区别：那个搜订阅到的文章，这个只搜用户自己的笔记。"
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "关键词或短语；中文两字词也可以（内部会走短查询回退）"
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 30,
                        "description": "每类结果上限，默认 10"
                    }
                },
                "required": ["query"]
            }),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let query = take_str(&args, "query");
            if query.is_empty() {
                return Err(ToolError::bad_args(
                    "query 不能为空：请给出要检索的关键词或短语",
                ));
            }
            let limit = take_u32(&args, "limit", 10, 1, 30) as i64;

            let hits = crate::research::search::search_notes(ctx.pool, &query, Some(limit))
                .await
                .map_err(ToolError::upstream)?;

            if hits.is_empty() {
                return Ok(ToolOutput::json(
                    json!({
                        "count": 0,
                        "items": [],
                        "note": format!(
                            "笔记里没有匹配「{query}」的内容（检索范围：高亮 / 论点 / 证据）。可换同义词或更短的关键词"
                        )
                    })
                    .to_string(),
                ));
            }

            ToolOutput::list(hits)
        })
    }
}

// ─── list_topics

/// 主题列表查询（题目，不是公司）
struct ListTopics;

impl Tool for ListTopics {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "list_topics".to_string(),
            description: "列出用户在跟踪的研究主题（名称 / 一句话定义 / 归属文章数 / 近 30 天事件数）。\
                用于回答「我在跟哪些题」「固态电池这个题最近动静如何」。\
                主题和实体是两条轴：实体是「盯哪家公司」，主题是「在看哪个问题」，\
                一个主题会横跨多家公司，不要拿它替代实体筛选。\
                要看某个主题下具体发生了什么，用名字调 topic_digest。"
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "include_archived": {
                        "type": "boolean",
                        "description": "是否带上已归档主题，默认 false"
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 50,
                        "description": "返回条数，默认 20"
                    }
                },
                "required": []
            }),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            // 布尔参数宽松解析：模型常给字符串 "true"，为这个类型问题报错不值得
            let include_archived = args
                .get("include_archived")
                .and_then(|v| {
                    v.as_bool().or_else(|| v.as_str().map(|s| s.trim() == "true"))
                })
                .unwrap_or(false);
            let limit = take_u32(&args, "limit", 20, 1, 50) as usize;

            let all = crate::topics::list(ctx.pool, include_archived)
                .await
                .map_err(ToolError::upstream)?;
            let total = all.len();
            if total == 0 {
                let note = if include_archived {
                    "还没有建过任何研究主题"
                } else {
                    "没有活跃的研究主题；可能都归档了，可用 include_archived=true 看归档的"
                };
                return Ok(ToolOutput::json(
                    json!({ "count": 0, "items": [], "note": note }).to_string(),
                ));
            }

            let items: Vec<_> = all.into_iter().take(limit).collect();
            let mut out = json!({ "count": items.len(), "items": items, "total": total });
            if total > limit {
                out["note"] = json!(format!("共 {total} 个主题，只返回前 {limit} 个"));
            }
            Ok(ToolOutput::json(out.to_string()))
        })
    }
}

// ─── topic_digest

/// 单个主题的详情（事件 + 论点 + 文章）
struct TopicDigestTool;

/// 单个主题内最多回给模型的事件条数
///
/// 主题是长期跟踪的题，事件会攒到几百条。全量塞进上下文会挤掉后续推理的空间，
/// 而模型真正需要的是"最近发生了什么"——按时间倒序取够用的一段，把总数如实报出。
const TOPIC_EVENTS_LIMIT: usize = 20;

impl Tool for TopicDigestTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "topic_digest".to_string(),
            description: "取一个研究主题的详情：窗口内的事件、由证据反查到的关联论点、归属文章。\
                用于回答「这个题最近有什么进展」「我之前对这个题下过什么判断」。\
                与 list_events 的区别：那个按实体筛，这个按主题筛——同一个题会横跨多家公司，\
                只按实体查会漏掉别家公司的同一件事。\
                topic 给名字或 topic_id 都可以；名字要跟主题列表里的写法一致。"
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "topic": {
                        "type": "string",
                        "description": "主题名，需与主题列表里的写法一致（已归档的也能查到）"
                    },
                    "topic_id": {
                        "type": "integer",
                        "description": "主题 ID；与 topic 二选一，给了就以它为准"
                    },
                    "days": {
                        "type": "integer",
                        "minimum": 0,
                        "maximum": 365,
                        "description": "事件窗口天数，默认 30；0 表示不限时间"
                    }
                },
                "required": []
            }),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let name = take_str(&args, "topic");
            let by_id = take_i64(&args, "topic_id");
            let days = take_u32(&args, "days", 30, 0, 365) as i64;

            let id = match by_id {
                Some(id) => id,
                None => {
                    if name.is_empty() {
                        return Err(ToolError::bad_args(
                            "请给出 topic（主题名）或 topic_id 之一",
                        ));
                    }
                    match crate::topics::find_by_name(ctx.pool, &name)
                        .await
                        .map_err(ToolError::upstream)?
                    {
                        Some((id, _)) => id,
                        None => {
                            return Ok(ToolOutput::json(
                                json!({
                                    "count": 0,
                                    "note": format!(
                                        "没有找到主题「{name}」。先用 list_topics 看有哪些主题，\
                                         名字要与列表里的写法一致；这里不放宽成模糊匹配，\
                                         因为张冠李戴的主题会给出一个看似合理却答错题的回答"
                                    )
                                })
                                .to_string(),
                            ))
                        }
                    }
                }
            };

            let digest = match crate::topics::digest(ctx.pool, id, days).await {
                Ok(d) => d,
                // 名字查到了但 id 失效（并发删除）与直接给错 id 是同一种情况：
                // 报成工具失败会让模型重试同一次，用 note 让它去 list_topics 更快
                Err(e) if e == "主题不存在" => {
                    return Ok(ToolOutput::json(
                        json!({
                            "count": 0,
                            "note": format!("主题 #{id} 不存在，可能已被删除；先用 list_topics 确认")
                        })
                        .to_string(),
                    ))
                }
                Err(e) => return Err(ToolError::upstream(e)),
            };

            let total_events = digest.events.len();
            let events: Vec<Value> = digest
                .events
                .iter()
                .take(TOPIC_EVENTS_LIMIT)
                .map(|e| {
                    json!({
                        "id": e.id,
                        "article_id": e.article_id,
                        "entity": e.entity_name,
                        "event_type": e.event_type,
                        "event_date": e.display_date,
                        "fact": e.fact,
                        "sentiment": e.sentiment,
                    })
                })
                .collect();

            let theses: Vec<Value> = digest
                .theses
                .iter()
                .map(|t| {
                    json!({
                        "id": t.id,
                        "statement": t.statement,
                        "status": t.status,
                        "confidence": t.confidence,
                        "updated_at": t.updated_at,
                    })
                })
                .collect();

            let articles: Vec<Value> = digest
                .articles
                .iter()
                .map(|a| {
                    json!({
                        "id": a.id,
                        "title": a.title,
                        "source": a.source_name,
                        "published_at": a.published_at,
                        // ai / manual：让人知道这条归属是模型标的还是自己勾的
                        "tagged_by": a.source,
                    })
                })
                .collect();

            let mut out = json!({
                "topic": {
                    "id": digest.topic.id,
                    "name": digest.topic.name,
                    "definition": digest.topic.definition,
                    "status": digest.topic.status,
                    "industry": digest.topic.industry_name,
                    "article_count": digest.topic.article_count,
                    "event_count_30d": digest.topic.event_count_30d,
                },
                "window_days": days,
                "event_count": total_events,
                "events": events,
                "thesis_count": theses.len(),
                "theses": theses,
                "article_count": articles.len(),
                "articles": articles,
            });

            // 空结果的原因不止一种，分别说清：模型据此决定是换名字、放宽窗口还是宣布没内容
            let mut notes: Vec<String> = Vec::new();
            if digest.topic.definition.trim().is_empty() {
                notes.push("该主题没有写定义，归属判断只能靠名字。".to_string());
            }
            if total_events == 0 {
                notes.push(if days > 0 {
                    format!("最近 {days} 天内这个主题下没有事件；可以调大 days 或不限时间再查")
                } else {
                    "这个主题下还没有任何事件".to_string()
                });
            } else if total_events > TOPIC_EVENTS_LIMIT {
                notes.push(format!(
                    "事件共 {total_events} 条，只返回最近 {TOPIC_EVENTS_LIMIT} 条"
                ));
            }
            if digest.topic.article_count == 0 {
                notes.push(
                    "这个主题还没有归属文章，因此事件与论点都是空的——不是「查不到」，是还没接上"
                        .to_string(),
                );
            }
            if !notes.is_empty() {
                out["note"] = json!(notes.join(" "));
            }

            Ok(ToolOutput::json(out.to_string()))
        })
    }
}

// ─── challenge_thesis

/// 一条判断的对抗审查素材
///
/// 只聚合素材，不下结论：结论由模型在当前循环里组织。这样做的理由是
/// 工具里再调一次模型会形成嵌套调用（成本翻倍、超时叠加、trace 说不清谁在跑）。
struct ChallengeThesis;

impl Tool for ChallengeThesis {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "challenge_thesis".to_string(),
            description: "为一条已有论点收集「它可能错在哪里」所需的素材：正反证据、\
                该标的窗口内事件、已入库但没挂到这条判断上的文章、以及原文里的口径疑点。\
                用于回答「这条判断最可能错在哪」「帮我找反驳证据」「这个论点有没有盲点」。\
                返回的是素材不是结论——你要据此自己提出反证假设，并尽量引用返回里的 id。\
                需要 thesis_id，先用 list_theses 取。"
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "thesis_id": {
                        "type": "integer",
                        "description": "论点 ID（来自 list_theses 的返回）"
                    }
                },
                "required": ["thesis_id"]
            }),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let Some(thesis_id) = take_i64(&args, "thesis_id") else {
                return Err(ToolError::bad_args("缺少 thesis_id"));
            };
            let m = crate::research::challenge::material(ctx.pool, thesis_id)
                .await
                .map_err(ToolError::upstream)?;

            // 素材可能为空（新论点什么都没挂）——空也要回，因为"一条证据都没有"
            // 本身就是最重要的审查发现，模型需要知道这一点才能说出来
            let mut out = serde_json::to_value(&m)
                .map_err(|e| ToolError::internal(format!("序列化审查素材失败：{e}")))?;
            let mut hints: Vec<String> = Vec::new();
            if m.support.is_empty() && m.oppose.is_empty() {
                hints.push("这条判断目前一条证据都没有挂。".to_string());
            }
            if m.oppose.is_empty() {
                hints.push("没有任何反对证据，这是需要你主动补的空白。".to_string());
            }
            if m.falsifier.is_none() {
                hints.push("用户没有给这条判断设判据，说明它目前无法被证伪。".to_string());
            }
            if !hints.is_empty() {
                out["note"] = json!(hints.join(" "));
            }
            Ok(ToolOutput::json(out.to_string()))
        })
    }
}

// ─── check_data_conflicts

/// 同一指标在不同来源里数值不一致
struct CheckDataConflicts;

impl Tool for CheckDataConflicts {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "check_data_conflicts".to_string(),
            description: "检查财务数据里「同一实体、同一指标、同一期间」在不同来源中数值不一致的情况。\
                用于回答「这些数据可信吗」「有没有前后对不上的数字」。\
                不判断谁对谁错，只把差异与各方档位列出来；口径差异（币种不同）会单独标出。"
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "days": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 3650,
                        "description": "只看最近 N 天入库的财务数据，默认 180"
                    },
                    "min_gap_pct": {
                        "type": "number",
                        "minimum": 0,
                        "maximum": 100,
                        "description": "相对差阈值（百分比），低于它不报；默认 1"
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 30,
                        "description": "最多返回几处冲突，默认 10"
                    }
                },
                "required": []
            }),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let days = take_u32(&args, "days", 180, 1, 3650) as i64;
            let limit = take_u32(&args, "limit", 10, 1, 30) as i64;
            // 阈值允许模型传小数；字符串也接受，与其它数值参数保持同样的宽松口径
            let gap = args
                .get("min_gap_pct")
                .and_then(|v| {
                    v.as_f64()
                        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
                })
                .map(|v| v.clamp(0.0, 100.0))
                .unwrap_or(crate::research::conflicts::DEFAULT_GAP_PCT);

            let items = crate::research::conflicts::detect(ctx.pool, days, gap, limit)
                .await
                .map_err(ToolError::upstream)?;

            if items.is_empty() {
                return Ok(ToolOutput::json(
                    json!({
                        "count": 0,
                        "items": [],
                        "note": format!(
                            "最近 {} 天入库的财务数据里，没有超过 {}% 差的同指标多来源记录。\
                             这不等于数据一定正确——只说明没有可比对的第二来源，或差异在阈值内",
                            days, gap
                        )
                    })
                    .to_string(),
                ));
            }
            ToolOutput::list(items)
        })
    }
}

// ─── search_documents（PDF 正文可达面）

/// 在导入的 PDF 全文里做 FTS5 检索
///
/// 走 `documents_fts`（trigram + rank），让模型能检索到订阅文章之外的本机资料。
/// 只返回命中片段与文档 id，不整篇灌进上下文——避免大段正文把 token 预算吃光。
struct SearchDocuments;

impl Tool for SearchDocuments {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "search_documents".to_string(),
            description: "在导入的 PDF 资料全文里检索关键词，返回命中文档与正文片段。\
                用于回答「我导入的研报/资料里怎么说的」「哪份 PDF 提到过这个」。\
                与 search_notes 的区别：那个搜自己写的笔记，这个搜导入的 PDF 正文；\
                与 list_recent_articles 的区别：那个搜订阅文章，这个搜本机文件。"
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "关键词或短语" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 20, "description": "返回条数，默认 8" },
                    "snippet_chars": { "type": "integer", "minimum": 40, "maximum": 400, "description": "每条片段长度，默认 160" }
                },
                "required": ["query"]
            }),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let query = take_str(&args, "query");
            if query.is_empty() {
                return Err(ToolError::bad_args("query 不能为空"));
            }
            let limit = take_u32(&args, "limit", 8, 1, 20) as i64;
            let snippet_chars = take_u32(&args, "snippet_chars", 160, 40, 400) as usize;

            let rows = sqlx::query(
                "SELECT d.id, d.title, d.file_name, d.pages, d.body_text, \
                        rank AS relevance \
                 FROM documents_fts f JOIN documents d ON d.id = f.rowid \
                 WHERE documents_fts MATCH ? AND d.indexed = 1 \
                 ORDER BY rank LIMIT ?",
            )
            .bind(&query)
            .bind(limit)
            .fetch_all(ctx.pool)
            .await
            .map_err(|e| ToolError::upstream(e.to_string()))?;

            let mut items = Vec::new();
            for row in rows {
                let id: i64 = row.try_get("id").map_err(|e| ToolError::internal(e.to_string()))?;
                let title: String = row.try_get("title").unwrap_or_default();
                let file_name: String = row.try_get("file_name").unwrap_or_default();
                let pages: i64 = row.try_get("pages").unwrap_or_default();
                let body: String = row.try_get("body_text").unwrap_or_default();
                let lower = body.to_lowercase();
                let needle = query.to_lowercase();
                let at = lower.find(&needle).unwrap_or(0);
                let start = at.saturating_sub(snippet_chars / 3);
                let mut end = (start + snippet_chars).min(body.len());
                // 避免在多字节 UTF-8 字符中间截断
                while end > start && !body.is_char_boundary(end) {
                    end -= 1;
                }
                let snippet: String = body[start..end].replace('\n', " ");
                items.push(json!({
                    "id": id,
                    "title": title,
                    "file_name": file_name,
                    "pages": pages,
                    "snippet": snippet,
                }));
            }
            if items.is_empty() {
                return Ok(ToolOutput::json(
                    json!({
                        "count": 0,
                        "items": [],
                        "note": format!("导入的 PDF 资料里没有匹配「{query}」的正文。可换更短的关键词；未打开过的 PDF 尚未抽取文本（indexed=0），也搜不到")
                    })
                    .to_string(),
                ));
            }
            ToolOutput::list(items)
        })
    }
}

// ─── read_note（按 id 取整篇笔记）

/// 读取单篇笔记的完整正文
///
/// `notes` 表只有 excerpt，正文真源在磁盘 md；这里复用 `crate::notes` 的读路径，
/// 保证读到的就是用户本机文件的最新内容，不另建正文缓存。
struct ReadNote;

impl Tool for ReadNote {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "read_note".to_string(),
            description: "按 note_id 读取一篇笔记的完整内容。\
                先用 search_notes 找到笔记 id，再用本工具读全文；\
                与 search_notes 的区别：那个给命中片段，这个给整篇。"
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "note_id": { "type": "integer", "minimum": 1, "description": "笔记 ID（来自 search_notes 返回）" }
                },
                "required": ["note_id"]
            }),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let Some(id) = take_i64(&args, "note_id") else {
                return Err(ToolError::bad_args("note_id 必须是正整数"));
            };
            let row = sqlx::query("SELECT title, rel_path, excerpt FROM notes WHERE id = ?")
                .bind(id)
                .fetch_optional(ctx.pool)
                .await
                .map_err(|e| ToolError::upstream(e.to_string()))?;
            let Some(row) = row else {
                return Err(ToolError::bad_args(format!("找不到 id={id} 的笔记")));
            };
            let title: String = row.try_get("title").unwrap_or_default();
            let rel_path: String = row.try_get("rel_path").unwrap_or_default();
            let excerpt: String = row.try_get("excerpt").unwrap_or_default();
            // 正文真源在磁盘 md：由 notes 模块的读路径取，取不到时如实回退 excerpt
            let content = crate::notes::read(ctx.pool, &rel_path)
                .await
                .map(|f| f.content)
                .unwrap_or_else(|_| excerpt.clone());
            let truncated = content.chars().take(6000).collect::<String>();
            Ok(ToolOutput::json(
                json!({
                    "id": id,
                    "title": title,
                    "rel_path": rel_path,
                    "content": truncated,
                    "truncated": content.chars().count() > 6000,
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
    fn registry_has_twenty_two_tools_and_unique_names() {
        let registry = default_registry().expect("默认工具集应能构造");
        let names = registry.names();
        assert_eq!(names.len(), 22, "工具数量变化必须同步这条断言");
        for expected in [
            "list_recent_articles",
            "list_events",
            "get_article",
            "list_theses",
            "get_thesis_detail",
            "get_coverage",
            "search_notes",
            "list_topics",
            "topic_digest",
            "propose_thesis",
            "propose_evidence",
            "propose_coverage",
            "propose_thesis_patch",
            "propose_topic",
            "scan_signals",
            "coverage_audit",
            "propose_event_fix",
            "propose_entity_alias",
            "challenge_thesis",
            "check_data_conflicts",
            "search_documents",
            "read_note",
        ] {
            assert!(names.contains(&expected.to_string()), "缺少工具 {expected}");
        }
        // 外部能力门禁：MCP / Skills 不得混入内置确定性评测基线
        assert!(
            names.iter().all(|n| !n.starts_with("mcp__") && !n.starts_with("skill__")),
            "内置注册表不得包含外部能力"
        );
    }

    #[test]
    fn truncate_respects_char_boundaries() {
        // 中文按字符截断：截到 3 个字符应是 3 个完整汉字，不是半个字节序列
        let (out, cut) = truncate_chars("储能行业观察", 3);
        assert_eq!(out, "储能行");
        assert!(cut);

        let (out, cut) = truncate_chars("短", 10);
        assert_eq!(out, "短");
        assert!(!cut);
    }

    #[test]
    fn id_args_are_not_clamped() {
        // ID 不能像 limit 那样夹取：0 被悄悄改成 1 会返回一篇完全无关的文章
        assert_eq!(take_i64(&json!({"article_id": 0}), "article_id"), Some(0));
        assert_eq!(take_i64(&json!({"article_id": "42"}), "article_id"), Some(42));
        assert_eq!(take_i64(&json!({"article_id": "abc"}), "article_id"), None);
        assert_eq!(take_i64(&json!({}), "article_id"), None);
    }

    #[test]
    fn specs_are_openai_shaped() {
        let registry = default_registry().unwrap();
        let specs = registry.specs();
        for spec in &specs {
            assert_eq!(spec["type"], "function");
            assert!(spec["function"]["name"].is_string());
            assert!(spec["function"]["description"].is_string());
            assert_eq!(spec["function"]["parameters"]["type"], "object");
        }
    }

    #[test]
    fn numeric_args_accept_string_and_clamp() {
        let args = json!({"limit": "999", "since_days": 0});
        assert_eq!(take_u32(&args, "limit", 15, 1, 50), 50, "越界必须封顶");
        assert_eq!(take_u32(&args, "since_days", 7, 1, 365), 1, "0 天必须抬到 1");
        assert_eq!(take_u32(&json!({}), "limit", 15, 1, 50), 15, "缺失用默认值");
        assert_eq!(take_u32(&json!({"limit": "abc"}), "limit", 15, 1, 50), 15);
    }

    #[test]
    fn string_args_are_trimmed() {
        let args = json!({"entity": "  宁德时代  "});
        assert_eq!(take_str(&args, "entity"), "宁德时代");
        assert_eq!(take_str(&json!({}), "entity"), "");
    }
}
