//! 只读工具集
//!
//! 本文件只定义这七个**只读、幂等、本地**的工具；`default_registry` 另外注册
//! `proposal.rs`（六个 `propose_*`，只写待确认表）与 `signals.rs`（两个聚合只读）
//! 的工具，全量共 15 个。别按本文件的数量去判断工具总数——那已经错过一次。
//!
//! - `list_recent_articles`：最近进来了什么
//! - `list_events`：某个标的最近发生了什么
//! - `get_article`：读某篇文章的正文
//! - `list_theses`：我对某标的有什么判断
//! - `get_thesis_detail`：某条判断的完整证据与变更史
//! - `get_coverage`：我盯哪些标的、为什么盯、什么条件退出
//! - `search_notes`：在我自己写的高亮 / 论点 / 证据里检索
//!
//! 前两个是骨架的竖切片（自由文本筛选 + 别名匹配的结构化查询），后面五个是
//! "从摘要往下钻"的第二层：模型先 list 到候选，再按 id 取详情。缺这一层，
//! 模型只能看到 200 字摘要就下结论——而研究场景里结论恰恰藏在正文细节和
//! 反驳证据里。
//!
//! # 写侧在哪
//! 警告：本文件**一个写操作都没有**。四个 `propose_*` 工具（提案）在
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

/// 构造默认工具集
///
/// # 错误
/// 仅在工具重名时返回错误（正常不会发生，重名属于编码事故）
pub fn default_registry() -> Result<ToolRegistry, String> {
    let mut registry = ToolRegistry::new();
    registry.register(std::sync::Arc::new(ListRecentArticles))?;
    registry.register(std::sync::Arc::new(ListEvents))?;
    registry.register(std::sync::Arc::new(GetArticle))?;
    registry.register(std::sync::Arc::new(ListTheses))?;
    registry.register(std::sync::Arc::new(GetThesisDetail))?;
    registry.register(std::sync::Arc::new(GetCoverage))?;
    registry.register(std::sync::Arc::new(SearchNotes))?;
    // 提案工具：写侧的唯一通道，执行时只写 agent_proposals
    for tool in super::proposal::registry_entries() {
        registry.register(tool)?;
    }
    // 信号发现与覆盖审计：聚合在 SQL 里做完，工具只回候选
    for tool in super::signals::registry_entries() {
        registry.register(tool)?;
    }
    Ok(registry)
}

// ─── list_recent_articles ─────────────────────────────────────────────────────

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
/// 能转就转，转不了就用默认值——**不为参数类型问题浪费一整步**，因为重试一步的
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
/// 会返回一篇**完全无关**的文章，模型据此下结论比报错更糟。这里只做"能解析就解析"，
/// 解析不出来交给调用方决定是 bad_args 还是用默认值。
pub(crate) fn take_i64(args: &Value, key: &str) -> Option<i64> {
    args.get(key).and_then(|v| {
        v.as_i64()
            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
    })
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
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 50,
                        "description": "返回条数，默认 15"
                    }
                },
                "required": []
            }),
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let keyword = take_str(&args, "keyword");
            let since_days = take_u32(&args, "since_days", 7, 1, 365);
            let limit = take_u32(&args, "limit", 15, 1, 50);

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
                   WHERE COALESCE(a.published_at, a.created_at) >= datetime('now', ?)"#,
            );
            let has_keyword = !keyword.is_empty();
            if has_keyword {
                sql.push_str(" AND (a.title LIKE ? OR a.content LIKE ?)");
            }
            sql.push_str(" ORDER BY COALESCE(a.published_at, a.created_at) DESC LIMIT ?");

            let mut q = sqlx::query(&sql).bind(format!("-{} days", since_days));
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
                // 空结果不算错误，但必须告诉模型"是查了但没有"，而不是让它以为工具坏了
                return Ok(ToolOutput::json(
                    json!({
                        "count": 0,
                        "items": [],
                        "note": format!("最近 {} 天内没有匹配的文章", since_days)
                    })
                    .to_string(),
                ));
            }

            ToolOutput::list(items)
        })
    }
}

// ─── list_events ──────────────────────────────────────────────────────────────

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
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 50,
                        "description": "返回条数，默认 20"
                    }
                },
                "required": []
            }),
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let entity = take_str(&args, "entity");
            let event_type = take_str(&args, "event_type");
            let sentiment = take_str(&args, "sentiment");
            let since_days = take_u32(&args, "since_days", 30, 1, 365);
            let limit = take_u32(&args, "limit", 20, 1, 50);

            let mut sql = String::from(
                r#"SELECT e.id,
                          en.name AS entity_name,
                          e.event_type,
                          COALESCE(NULLIF(e.event_date, ''), substr(e.created_at, 1, 10)) AS event_date,
                          e.fact,
                          COALESCE(es.sentiment, 'neutral') AS sentiment
                   FROM research_events e
                   JOIN entities en ON en.id = e.entity_id
                   LEFT JOIN event_sentiments es ON es.event_id = e.id
                   WHERE COALESCE(NULLIF(e.event_date, ''), substr(e.created_at, 1, 10)) >= date('now', ?)"#,
            );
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

            let mut q = sqlx::query(&sql).bind(format!("-{} days", since_days));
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
                })
                .collect();

            if items.is_empty() {
                // 实体筛选下空结果最常见的原因是"名字没对上"，把这一点写进 note，
                // 模型多半会换成更短的名字再查一次，而不是直接宣布"没有事件"
                let note = if entity.is_empty() {
                    format!("最近 {} 天内没有事件", since_days)
                } else {
                    format!(
                        "没有匹配「{}」的事件。可能是该实体尚未收录或名称不同，可尝试更短的名字或不带实体筛选",
                        entity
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

// ─── get_article ──────────────────────────────────────────────────────────────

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

// ─── list_theses ──────────────────────────────────────────────────────────────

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
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 50,
                        "description": "返回条数，默认 20"
                    }
                },
                "required": []
            }),
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let entity = take_str(&args, "entity");
            let status = take_str(&args, "status");
            let limit = take_u32(&args, "limit", 20, 1, 50) as usize;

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

// ─── get_thesis_detail ────────────────────────────────────────────────────────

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

// ─── get_coverage ─────────────────────────────────────────────────────────────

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

// ─── search_notes ─────────────────────────────────────────────────────────────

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_has_fifteen_tools_and_unique_names() {
        let registry = default_registry().expect("默认工具集应能构造");
        let names = registry.names();
        assert_eq!(names.len(), 15, "工具数量变化必须同步这条断言");
        for expected in [
            "list_recent_articles",
            "list_events",
            "get_article",
            "list_theses",
            "get_thesis_detail",
            "get_coverage",
            "search_notes",
            "propose_thesis",
            "propose_evidence",
            "propose_coverage",
            "propose_thesis_patch",
            "scan_signals",
            "coverage_audit",
            "propose_event_fix",
            "propose_entity_alias",
        ] {
            assert!(names.contains(&expected.to_string()), "缺少工具 {expected}");
        }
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
