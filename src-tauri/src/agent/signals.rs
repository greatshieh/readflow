//! 信号发现与覆盖审计（模块 15.2）
//!
//! 两个只读工具，回答同一类问题的两端：
//! - [`ScanSignals`]：海量文章里"哪些标的值得形成判断"——按负向密度排序的候选
//! - [`CoverageAudit`]：我的覆盖清单哪里在空转——冷启动建议、零事件、缺退出条件
//!
//! # 为什么聚合放在 SQL，不交给模型
//! 本机库 311 条事件 / 76 个实体，全量事件摘要约 6 万 token；让模型"读一遍找找"
//! 每问一次都要重烧一遍，而且召回是随机的。一次 `GROUP BY` 能把这步压到毫秒级，
//! 模型只负责在 top N 上做归纳与提案。这也是 [`super::proposal`] 提案制的前置：
//! 候选越准，提案越少，人工复核越省力。
//!
//! # 三条口径固定，否则"利空榜"不可解释
//! 1. **分母是该实体窗口内的总事件数**，不是绝对条数。不除分母，事件多的大公司
//!    永远排第一——它只是事件多，不代表方向变差。
//! 2. **显著性沿用 `extract::is_significant` 的 `confidence >= 0.7`**。两套阈值会让
//!    "事件入库了但不算显著"这种状态无法解释；`negative_ratio` 与 `negative_sig_ratio`
//!    都返回，排序用后者，前者供模型解释样本构成。
//! 3. **`min_events` 默认 5，可降到 3**。实测库内每实体平均 4.1 条事件，门槛 5 时
//!    只剩 12 个候选；门槛 3 时 24 个，但 `3/3=1.00` 这种小样本会登顶。默认保守，
//!    放宽交给用户在提问里明确要求。
//!
//! # 已知实体排后但不隐藏
//! 已在覆盖清单或有 active 论点的实体排在候选末尾，字段里标 `known`。不隐藏是
//! 有意的：**"你已有判断，但它正在恶化"恰恰是最该看的一类信号**，直接排除会把
//! 它藏起来。排序键 `(covered + thesis_count) ASC` 是确定性的，可复现。
//!
//! # 文章层只给提及，不给占比
//! `articles` 没有实体外键、没有情感标注，只有 `entity_score` 相关性分，所以文章层
//! 无法算"某标的的负向占比"。它只能回答"未抽取的那批文章里，标题/摘要含负面措辞
//! 的有哪些"。实测 `entity_score >= 40` 且未抽取的文章有 1338 篇（占相关文章 81%），
//! 这块不能装作不存在，但也绝不能与事件层混算——两个 section 分开返回，并各自
//! 带 `note` 说明能怎么用。

use serde_json::{json, Value};
use sqlx::Row;

use super::error::ToolError;
use super::tool::{Tool, ToolCtx, ToolFuture, ToolOutput, ToolSpec};
use super::tools::{take_str, take_u32};

/// 事件层默认门槛：少于这个事件数的实体不进候选
///
/// 5 是实测值：本机 76 个有事件的实体里只有 12 个 ≥5 条，候选量对研究够用；
/// 降到 3 会让"三条全负"登顶，那是噪音而不是信号。
const DEFAULT_MIN_EVENTS: u32 = 5;

/// 显著性阈值，与 `research::extract::is_significant` 保持一致
///
/// 这个数字**不允许**在别处写第二遍：两套阈值会让用户看到"事件进了库，
/// 但榜单不认它"这种无法解释的状态。
const SIGNIFICANT_CONFIDENCE: f64 = 0.7;

/// 文章层负向词表
///
/// 只收**方向明确**的词，不收"压力""挑战""承压"这类中性偏负的修辞：
/// 后者在行业报道里出现频率过高，命中率上去的同时精度会崩，最后变成
/// "每篇都是利空"。词表命中只用于召回候选，不参与任何排序。
const NEGATIVE_TERMS: &[&str] = &[
    "减持",
    "下修",
    "下调",
    "召回",
    "诉讼",
    "起诉",
    "停产",
    "减产",
    "降价",
    "亏损",
    "裁员",
    "延期",
    "违约",
    "退市",
    "处罚",
    "罚款",
    "禁售",
    "制裁",
    "出口限制",
    "终止",
    "取消",
    "不及预期",
    "低于预期",
    "下滑",
    "暴跌",
    "立案",
    "监管调查",
    "商誉减值",
];

/// 每个候选实体附带几条样本事件
const SAMPLES_PER_ENTITY: usize = 3;
/// 样本事实截断长度（字符）
const SAMPLE_FACT_CHARS: usize = 120;
/// 文章层最多返回几条
const ARTICLE_HITS: u32 = 12;
/// 覆盖审计里每个实体附带几条近期事件
const COVERAGE_EVENTS_PER_ENTITY: usize = 4;

// ─── 工具：scan_signals ───────────────────────────────────────────────────────

/// 按负向密度发现值得关注的标的
struct ScanSignals;

impl Tool for ScanSignals {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "scan_signals".to_string(),
            description: "找出**负向事件密度异常**的标的，用于回答「海量文章里哪些值得形成判断」。\
                事件层按实体聚合：分母是该实体窗口内总事件数，排序用置信≥0.7 的负向占比；\
                文章层只给「未抽取文章里标题/摘要含负面措辞」的条目，**没有情感标注、不能算占比**，\
                两个 section 不可混算。\
                返回的是**候选与理由，不是看空结论**：负向事件多可能是行业性、可能已计价，\
                方向由用户判断。已在覆盖或有论点的标的标 known 并排在末尾，不要重复推荐。"
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "since_days": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 365,
                        "description": "时间窗（按事件发生日，缺失退到入库日），默认 30"
                    },
                    "min_events": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 50,
                        "description": "进榜门槛：该实体窗口内至少多少条事件。默认 5；用户明确要求放宽时可降到 3"
                    },
                    "entity_type": {
                        "type": "string",
                        "enum": ["company", "product", "industry", "person", "other"],
                        "description": "只统计某类实体；留空表示不限"
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 20,
                        "description": "返回几个候选实体，默认 10"
                    },
                    "include_articles": {
                        "type": "boolean",
                        "description": "是否附带文章层召回（默认 true）。关掉可省 context"
                    }
                },
                "required": []
            }),
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let since_days = take_u32(&args, "since_days", 30, 1, 365);
            let min_events = take_u32(&args, "min_events", DEFAULT_MIN_EVENTS, 1, 50);
            let limit = take_u32(&args, "limit", 10, 1, 20);
            let entity_type = take_str(&args, "entity_type");
            let include_articles = args
                .get("include_articles")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);

            // 窗口表达式在两处（聚合与样本）必须一致，抽成常量避免改一处漏一处。
            // 用 event_date 优先、入库日兜底，与 list_events 同一口径——
            // 两处对"最近 30 天"的定义不同会直接把候选对不上号。
            let window = format!("-{since_days} days");

            let mut sql = String::from(
                r#"WITH ev AS (
                       SELECT r.entity_id AS eid,
                              COALESCE(es.sentiment, 'neutral') AS s,
                              COALESCE(es.confidence, 0.0) AS c
                       FROM research_events r
                       LEFT JOIN event_sentiments es ON es.event_id = r.id
                       WHERE COALESCE(NULLIF(r.event_date, ''), substr(r.created_at, 1, 10)) >= date('now', ?)
                   )
                   SELECT en.id AS entity_id,
                          en.name AS entity_name,
                          en.entity_type,
                          COUNT(*) AS total,
                          SUM(CASE WHEN ev.s = 'negative' THEN 1 ELSE 0 END) AS neg,
                          SUM(CASE WHEN ev.s = 'negative' AND ev.c >= ? THEN 1 ELSE 0 END) AS neg_sig,
                          SUM(CASE WHEN ev.s = 'positive' THEN 1 ELSE 0 END) AS pos,
                          AVG(CASE WHEN ev.s = 'negative' THEN ev.c END) AS neg_conf,
                          (SELECT COUNT(*) FROM coverage cov WHERE cov.entity_id = en.id) AS covered,
                          (SELECT COUNT(*) FROM theses t
                             WHERE t.entity_id = en.id AND t.status IN ('active', 'confirmed')) AS thesis_count
                   FROM ev JOIN entities en ON en.id = ev.eid
                   WHERE 1 = 1"#,
            );
            if !entity_type.is_empty() {
                sql.push_str(" AND en.entity_type = ?");
            }
            // HAVING 用别名（SQLite 支持）：total 是分母，neg 至少 1 才值得进榜——
            // 只有正向事件的实体进来只是浪费 context
            sql.push_str(" GROUP BY en.id HAVING total >= ? AND neg >= 1");
            // 已知实体排后：排序键确定性，可复现，也不藏掉"已有判断但正在恶化"
            sql.push_str(
                " ORDER BY (covered + thesis_count) ASC, \
                  (neg_sig * 1.0 / total) DESC, neg_sig DESC, total DESC LIMIT ?",
            );

            let mut q = sqlx::query(&sql)
                .bind(window.clone())
                .bind(SIGNIFICANT_CONFIDENCE);
            if !entity_type.is_empty() {
                q = q.bind(entity_type.clone());
            }
            let rows = q
                .bind(min_events as i64)
                .bind(limit as i64)
                .fetch_all(ctx.pool)
                .await
                .map_err(|e| ToolError::upstream(format!("聚合负向信号失败：{e}")))?;

            let scanned: i64 = sqlx::query_scalar(
                r#"SELECT COUNT(*) FROM research_events r
                   WHERE COALESCE(NULLIF(r.event_date, ''), substr(r.created_at, 1, 10)) >= date('now', ?)"#,
            )
            .bind(window.clone())
            .fetch_one(ctx.pool)
            .await
            .map_err(|e| ToolError::upstream(format!("统计事件数失败：{e}")))?;

            let mut candidates: Vec<Value> = Vec::with_capacity(rows.len());
            let ids: Vec<i64> = rows.iter().map(|r| r.get::<i64, _>("entity_id")).collect();

            // 样本事件一次取回再内存分桶：按实体逐个查是指数级的 N+1
            let samples = if ids.is_empty() {
                Vec::new()
            } else {
                load_samples(ctx.pool, &ids, &window).await?
            };

            for r in &rows {
                let entity_id: i64 = r.get("entity_id");
                let total: i64 = r.get("total");
                let neg: i64 = r.get("neg");
                let neg_sig: i64 = r.get("neg_sig");
                let pos: i64 = r.get("pos");
                let covered: i64 = r.get("covered");
                let thesis_count: i64 = r.get("thesis_count");
                // 分母恒 > 0：HAVING total >= min_events 且 min_events >= 1
                let ratio = neg as f64 / total as f64;
                let sig_ratio = neg_sig as f64 / total as f64;

                let own: Vec<Value> = samples
                    .iter()
                    .filter(|s| s.entity_id == entity_id)
                    .take(SAMPLES_PER_ENTITY)
                    .map(|s| {
                        json!({
                            "event_id": s.event_id,
                            "date": s.date,
                            "type": s.event_type,
                            "fact": s.fact,
                        })
                    })
                    .collect();

                candidates.push(json!({
                    "entity": r.get::<String, _>("entity_name"),
                    "entity_id": entity_id,
                    "entity_type": r.get::<String, _>("entity_type"),
                    "events": total,
                    "negative": neg,
                    "negative_significant": neg_sig,
                    "positive": pos,
                    "negative_ratio": round2(ratio),
                    "negative_sig_ratio": round2(sig_ratio),
                    "avg_negative_confidence": round2(r.get::<Option<f64>, _>("neg_conf").unwrap_or(0.0)),
                    "known": {
                        "covered": covered > 0,
                        "theses": thesis_count,
                    },
                    "samples": own,
                }));
            }

            let article_layer = if include_articles {
                scan_articles(ctx.pool, &window, &candidates).await?
            } else {
                json!({ "skipped": true, "note": "本次未召回文章层（include_articles=false）" })
            };

            let unscanned: i64 = sqlx::query_scalar(
                r#"SELECT COUNT(*) FROM articles a
                   WHERE COALESCE(a.entity_score, 0) >= 40
                     AND COALESCE(date(a.published_at, 'localtime'),
                                  date(a.created_at, 'localtime'), '') >= date('now', ?)
                     AND NOT EXISTS (SELECT 1 FROM research_events r WHERE r.article_id = a.id)"#,
            )
            .bind(window.clone())
            .fetch_one(ctx.pool)
            .await
            .map_err(|e| ToolError::upstream(format!("统计未抽取文章失败：{e}")))?;

            let body = json!({
                "window_days": since_days,
                "min_events": min_events,
                "event_layer": {
                    "scanned_events": scanned,
                    "candidates": candidates,
                    "note": if candidates_is_empty(&rows) {
                        format!(
                            "窗口内没有实体同时满足「事件数 >= {min_events} 且有过负向」。可把 min_events 降到 3、或把 since_days 放宽后重试"
                        )
                    } else {
                        "按「置信>=0.7 的负向占比」降序；分母是该实体窗口内总事件数。候选是线索，不是看空结论".to_string()
                    }
                },
                "article_layer": article_layer,
                "blind_spots": {
                    "unscanned_articles": unscanned,
                    "note": "这些文章有相关性但还没抽取，完全不在事件层统计里。数字越大，上面的占比越不能代表全库"
                }
            });

            Ok(ToolOutput::json(body.to_string()))
        })
    }
}

/// 一条样本事件（聚合后才查，故单独建结构）
struct SampleEvent {
    entity_id: i64,
    event_id: i64,
    date: String,
    event_type: String,
    fact: String,
}

/// 候选实体是否为空（只为组装 note，避免在闭包里再算一遍）
fn candidates_is_empty(rows: &[sqlx::sqlite::SqliteRow]) -> bool {
    rows.is_empty()
}

/// 取候选实体的负向样本事件
///
/// 只取 `sentiment = 'negative'`：支持证据不需要引导模型去找，而"凭什么说它利空"
/// 恰恰是候选卡片上最该被看见的一行。
async fn load_samples(
    pool: &sqlx::SqlitePool,
    ids: &[i64],
    window: &str,
) -> Result<Vec<SampleEvent>, ToolError> {
    let placeholders = vec!["?"; ids.len()].join(",");
    let sql = format!(
        r#"SELECT r.entity_id AS entity_id,
                  r.id AS event_id,
                  COALESCE(NULLIF(r.event_date, ''), substr(r.created_at, 1, 10)) AS d,
                  r.event_type,
                  r.fact
           FROM research_events r
           JOIN event_sentiments es ON es.event_id = r.id
           WHERE es.sentiment = 'negative'
             AND r.entity_id IN ({placeholders})
             AND COALESCE(NULLIF(r.event_date, ''), substr(r.created_at, 1, 10)) >= date('now', ?)
           ORDER BY d DESC, r.id DESC"#
    );
    let mut q = sqlx::query(&sql);
    for id in ids {
        q = q.bind(*id);
    }
    let rows = q
        .bind(window)
        .fetch_all(pool)
        .await
        .map_err(|e| ToolError::upstream(format!("查询样本事件失败：{e}")))?;

    Ok(rows
        .iter()
        .map(|r| SampleEvent {
            entity_id: r.get("entity_id"),
            event_id: r.get("event_id"),
            date: r.get("d"),
            event_type: r.get("event_type"),
            fact: truncate_chars(&r.get::<String, _>("fact"), SAMPLE_FACT_CHARS),
        })
        .collect())
}

/// 文章层召回：未抽取文章里含负面措辞的条目
///
/// 实体名匹配只在**内存里**对已返回的 12 条标题做（候选实体名 ≤ 20 个，
/// 12 × 20 次字符串包含可忽略）。不在 SQL 里 JOIN entities 是因为那会变成
/// `articles × entities` 的笛卡尔式匹配，1300 篇 × 125 个实体会慢到不可用，
/// 而且"标题里出现公司名"本来就是模糊判断，交给模型看原文更稳。
async fn scan_articles(
    pool: &sqlx::SqlitePool,
    window: &str,
    candidates: &[Value],
) -> Result<Value, ToolError> {
    // 词表命中条件：每个词对 title / summary 各一个占位符
    let cond = vec!["a.title LIKE ? OR a.summary LIKE ?"; NEGATIVE_TERMS.len()].join(" OR ");
    let base = format!(
        r#"FROM articles a
           WHERE COALESCE(a.entity_score, 0) >= 40
             AND COALESCE(date(a.published_at, 'localtime'),
                          date(a.created_at, 'localtime'), '') >= date('now', ?)
             AND ({cond})"#
    );

    // 计数 SQL 与列表 SQL 共用同一段 WHERE，拼一次再各自加 SELECT / ORDER。
    // 必须落到变量：`query_scalar(&format!(...))` 的临时串活不过绑定链。
    let count_sql = format!("SELECT COUNT(*) {base}");
    let mut cq = sqlx::query_scalar::<_, i64>(&count_sql).bind(window);
    for term in NEGATIVE_TERMS {
        let like = format!("%{term}%");
        cq = cq.bind(like.clone()).bind(like);
    }
    let hits: i64 = cq
        .fetch_one(pool)
        .await
        .map_err(|e| ToolError::upstream(format!("统计文章召回失败：{e}")))?;

    if hits == 0 {
        return Ok(json!({
            "scanned": "entity_score>=40 且未抽取的文章",
            "hits": 0,
            "items": [],
            "note": "窗口内没有命中负面措辞的未抽取文章"
        }));
    }

    let sql = format!(
        r#"SELECT a.id AS id,
                  a.title AS title,
                  COALESCE(date(a.published_at, 'localtime'),
                           date(a.created_at, 'localtime'), '') AS d,
                  a.entity_score AS score
           {base}
           ORDER BY d DESC, a.id DESC LIMIT ?"#
    );
    let mut q = sqlx::query(&sql).bind(window);
    for term in NEGATIVE_TERMS {
        let like = format!("%{term}%");
        q = q.bind(like.clone()).bind(like);
    }
    let rows = q
        .bind(ARTICLE_HITS as i64)
        .fetch_all(pool)
        .await
        .map_err(|e| ToolError::upstream(format!("查询文章召回失败：{e}")))?;

    let names: Vec<(String, String)> = candidates
        .iter()
        .filter_map(|c| {
            Some((
                c.get("entity")?.as_str()?.to_string(),
                c.get("entity")?.as_str()?.to_string(),
            ))
        })
        .collect();

    let items: Vec<Value> = rows
        .iter()
        .map(|r| {
            let title: String = r.get("title");
            let matched: Vec<String> = names
                .iter()
                .filter(|(_, name)| !name.is_empty() && title.contains(name))
                .map(|(key, _)| key.clone())
                .collect();
            json!({
                "article_id": r.get::<i64, _>("id"),
                "title": truncate_chars(&title, 80),
                "date": r.get::<String, _>("d"),
                "entity_score": r.get::<Option<i64>, _>("score").unwrap_or(0),
                "title_mentions": matched,
            })
        })
        .collect();

    Ok(json!({
        "scanned": "entity_score>=40 且未抽取的文章",
        "hits": hits,
        "items": items,
        "note": "只表示标题/摘要含负面措辞，**没有情感标注**；不能与事件层占比相加或比较。title_mentions 是标题里出现的候选实体名，仅供关联线索"
    }))
}

// ─── 工具：coverage_audit ─────────────────────────────────────────────────────

/// 覆盖清单体检
struct CoverageAudit;

impl Tool for CoverageAudit {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "coverage_audit".to_string(),
            description: "体检覆盖清单：找出①有论点但没进覆盖 ②事件多但没进覆盖 ③进了覆盖但窗口内零事件 \
                ④进了覆盖但没写退出条件，并附每个覆盖标的的近期事件摘要，供判断退出条件是否已满足。\
                用于「周复盘该调整什么」「一开始该盯哪些标的」。\
                只给检查结果与材料，**调整建议要用 propose_coverage 提交为待确认提案**。"
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "since_days": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 365,
                        "description": "判断「零事件 / 事件密度」的时间窗，默认 30"
                    },
                    "hot_limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 20,
                        "description": "「事件多但没进覆盖」返回几条，默认 8"
                    }
                },
                "required": []
            }),
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let since_days = take_u32(&args, "since_days", 30, 1, 365);
            let hot_limit = take_u32(&args, "hot_limit", 8, 1, 20);
            let window = format!("-{since_days} days");

            // 有论点但不在覆盖：论点是用户已经付出的判断成本，最该进清单
            let gaps = sqlx::query(
                r#"SELECT en.id AS entity_id, en.name AS entity_name,
                          COUNT(*) AS theses,
                          GROUP_CONCAT(t.statement, ' | ') AS statements
                   FROM theses t
                   JOIN entities en ON en.id = t.entity_id
                   WHERE t.status IN ('active', 'confirmed')
                     AND NOT EXISTS (SELECT 1 FROM coverage c WHERE c.entity_id = t.entity_id)
                   GROUP BY en.id
                   ORDER BY theses DESC, en.name"#,
            )
            .fetch_all(ctx.pool)
            .await
            .map_err(|e| ToolError::upstream(format!("查询有论点未覆盖失败：{e}")))?;

            // 事件密集但不在覆盖：冷启动的主要线索来源
            let hot = sqlx::query(
                r#"SELECT en.id AS entity_id, en.name AS entity_name, en.entity_type,
                          COUNT(*) AS events
                   FROM research_events r
                   JOIN entities en ON en.id = r.entity_id
                   WHERE COALESCE(NULLIF(r.event_date, ''), substr(r.created_at, 1, 10)) >= date('now', ?)
                     AND NOT EXISTS (SELECT 1 FROM coverage c WHERE c.entity_id = r.entity_id)
                   GROUP BY en.id
                   ORDER BY events DESC, en.name
                   LIMIT ?"#,
            )
            .bind(window.clone())
            .bind(hot_limit as i64)
            .fetch_all(ctx.pool)
            .await
            .map_err(|e| ToolError::upstream(format!("查询事件密集未覆盖失败：{e}")))?;

            // 覆盖清单本体 + 窗口内事件数 + 论点
            let covered = sqlx::query(
                r#"SELECT c.entity_id, en.name AS entity_name, c.tier, c.reason,
                          c.exit_condition, c.position_note,
                          (SELECT COUNT(*) FROM research_events r
                             WHERE r.entity_id = c.entity_id
                               AND COALESCE(NULLIF(r.event_date, ''), substr(r.created_at, 1, 10)) >= date('now', ?)) AS events,
                          (SELECT COUNT(*) FROM theses t
                             WHERE t.entity_id = c.entity_id AND t.status IN ('active', 'confirmed')) AS theses
                   FROM coverage c
                   JOIN entities en ON en.id = c.entity_id
                   ORDER BY CASE c.tier WHEN 'core' THEN 0 WHEN 'watch' THEN 1 ELSE 2 END, en.name"#,
            )
            .bind(window.clone())
            .fetch_all(ctx.pool)
            .await
            .map_err(|e| ToolError::upstream(format!("查询覆盖清单失败：{e}")))?;

            let covered_ids: Vec<i64> = covered.iter().map(|r| r.get::<i64, _>("entity_id")).collect();
            let recent = if covered_ids.is_empty() {
                Vec::new()
            } else {
                load_coverage_events(ctx.pool, &covered_ids, &window).await?
            };

            let mut stale: Vec<Value> = Vec::new();
            let mut no_exit: Vec<Value> = Vec::new();
            let mut strip: Vec<Value> = Vec::new();

            for r in &covered {
                let entity_id: i64 = r.get("entity_id");
                let name: String = r.get("entity_name");
                let events: i64 = r.get("events");
                let exit_condition: String = r.get("exit_condition");
                let tier: String = r.get("tier");

                // 零事件：可能是覆盖写对了但没新闻，也可能是标的已经不值得盯。
                // 两种结论相反，所以只报事实，不下判断
                if events == 0 {
                    stale.push(json!({
                        "entity": name,
                        "entity_id": entity_id,
                        "tier": tier,
                        "note": format!("{since_days} 天内零事件")
                    }));
                }
                // 空退出条件：覆盖清单的价值一半在退出；没写就等于永远不会离开
                if exit_condition.trim().is_empty() {
                    no_exit.push(json!({
                        "entity": name,
                        "entity_id": entity_id,
                        "tier": tier,
                        "reason": r.get::<String, _>("reason")
                    }));
                }

                let own: Vec<Value> = recent
                    .iter()
                    .filter(|e| e.entity_id == entity_id)
                    .take(COVERAGE_EVENTS_PER_ENTITY)
                    .map(|e| {
                        json!({
                            "event_id": e.event_id,
                            "date": e.date,
                            "type": e.event_type,
                            "fact": e.fact,
                        })
                    })
                    .collect();

                strip.push(json!({
                    "entity": name,
                    "entity_id": entity_id,
                    "tier": tier,
                    "reason": r.get::<String, _>("reason"),
                    "exit_condition": exit_condition,
                    "position_note": r.get::<String, _>("position_note"),
                    "events_in_window": events,
                    "theses": r.get::<i64, _>("theses"),
                    "recent_events": own,
                }));
            }

            let body = json!({
                "window_days": since_days,
                "summary": {
                    "covered": covered.len(),
                    "theses_gap": gaps.len(),
                    "stale": stale.len(),
                    "no_exit_condition": no_exit.len(),
                },
                "theses_gap": gaps.iter().map(|r| json!({
                    "entity": r.get::<String, _>("entity_name"),
                    "entity_id": r.get::<i64, _>("entity_id"),
                    "theses": r.get::<i64, _>("theses"),
                    "statements": r.get::<Option<String>, _>("statements").unwrap_or_default(),
                })).collect::<Vec<_>>(),
                "hot_uncovered": hot.iter().map(|r| json!({
                    "entity": r.get::<String, _>("entity_name"),
                    "entity_id": r.get::<i64, _>("entity_id"),
                    "entity_type": r.get::<String, _>("entity_type"),
                    "events": r.get::<i64, _>("events"),
                })).collect::<Vec<_>>(),
                "stale": stale,
                "no_exit_condition": no_exit,
                "coverage": strip,
                "note": "coverage.recent_events 是判断退出条件的材料，**不要**据此自行推定「条件已满足」——退出与否由用户定，需要调整就 propose_coverage"
            });

            Ok(ToolOutput::json(body.to_string()))
        })
    }
}

/// 覆盖标的的近期事件（不分情感：退出条件要看全部动向，不只是负向）
async fn load_coverage_events(
    pool: &sqlx::SqlitePool,
    ids: &[i64],
    window: &str,
) -> Result<Vec<SampleEvent>, ToolError> {
    let placeholders = vec!["?"; ids.len()].join(",");
    let sql = format!(
        r#"SELECT r.entity_id AS entity_id,
                  r.id AS event_id,
                  COALESCE(NULLIF(r.event_date, ''), substr(r.created_at, 1, 10)) AS d,
                  r.event_type,
                  r.fact
           FROM research_events r
           WHERE r.entity_id IN ({placeholders})
             AND COALESCE(NULLIF(r.event_date, ''), substr(r.created_at, 1, 10)) >= date('now', ?)
           ORDER BY d DESC, r.id DESC"#
    );
    let mut q = sqlx::query(&sql);
    for id in ids {
        q = q.bind(*id);
    }
    let rows = q
        .bind(window)
        .fetch_all(pool)
        .await
        .map_err(|e| ToolError::upstream(format!("查询覆盖事件失败：{e}")))?;

    Ok(rows
        .iter()
        .map(|r| SampleEvent {
            entity_id: r.get("entity_id"),
            event_id: r.get("event_id"),
            date: r.get("d"),
            event_type: r.get("event_type"),
            fact: truncate_chars(&r.get::<String, _>("fact"), SAMPLE_FACT_CHARS),
        })
        .collect())
}

/// 构造信号工具集（供 `tools::default_registry` 合并）
pub fn registry_entries() -> Vec<std::sync::Arc<dyn Tool>> {
    vec![
        std::sync::Arc::new(ScanSignals),
        std::sync::Arc::new(CoverageAudit),
    ]
}

/// 按字符（不是字节）截断，避免切坏中文
///
/// 与 `tools::truncate` 同义，但那边是 `pub(crate)` 的 `(String, bool)` 形态，
/// 这里只要单值，重复二十行不值得抽公共层。
fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max).collect();
    out.push('…');
    out
}

/// 保留两位小数：比值写 `0.3333333333` 会白占 context
fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use crate::agent::default_registry;

    /// 夹具：两个实体，一个有 6 条事件（4 负 2 正），一个只有 2 条负向
    ///
    /// 第二个刻意低于默认门槛 5，用来验证"小样本不许进榜"。
    async fn setup() -> sqlx::SqlitePool {
        let pool = sqlx::SqlitePool::connect("sqlite::memory:")
            .await
            .expect("建内存库失败");
        db::create_tables(&pool).await.expect("建表失败");

        // research_events 对 articles 有外键，articles 对 feeds 有外键：
        // 夹层两张父表各造一行，否则插入事件直接被 FK 挡住（787）
        sqlx::query("INSERT INTO feeds (id, name, url) VALUES (1, '测试源', 'https://example.com/f')")
            .execute(&pool)
            .await
            .expect("插入订阅源失败");
        sqlx::query(
            "INSERT INTO articles (id, feed_id, guid, link, title, entity_score) \
             VALUES (1, 1, 'g1', 'https://example.com/a1', '测试文章', 50)",
        )
        .execute(&pool)
        .await
        .expect("插入文章失败");

        sqlx::query("INSERT INTO entities (id, name, entity_type) VALUES (1, '三星', 'company')")
            .execute(&pool)
            .await
            .expect("插入实体失败");
        sqlx::query("INSERT INTO entities (id, name, entity_type) VALUES (2, '台积电', 'company')")
            .execute(&pool)
            .await
            .expect("插入实体失败");

        // 实体 1：6 条，其中 4 条负向（3 条置信 0.9、1 条 0.5）
        for (i, (sentiment, conf)) in [
            ("negative", 0.9),
            ("negative", 0.9),
            ("negative", 0.9),
            ("negative", 0.5),
            ("positive", 0.8),
            ("neutral", 0.8),
        ]
        .iter()
        .enumerate()
        {
            insert_event(&pool, i as i64 + 1, 1, "财报", "三星事件", sentiment, *conf).await;
        }
        // 实体 2：只有 2 条负向，低于门槛
        insert_event(&pool, 20, 2, "监管", "台积电事件", "negative", 0.9).await;
        insert_event(&pool, 21, 2, "监管", "台积电事件", "negative", 0.9).await;
        pool
    }

    async fn insert_event(
        pool: &sqlx::SqlitePool,
        id: i64,
        entity_id: i64,
        event_type: &str,
        fact: &str,
        sentiment: &str,
        conf: f64,
    ) {
        sqlx::query(
            "INSERT INTO research_events (id, article_id, entity_id, event_type, fact) \
             VALUES (?, 1, ?, ?, ?)",
        )
        .bind(id)
        .bind(entity_id)
        .bind(event_type)
        // fact 拼上 id：research_events 有唯一索引 (article_id, entity_id, event_type, fact)，
        // 同实体同类事件共用同一句 fact 会直接撞唯一约束（2067）
        .bind(format!("{fact}#{id}"))
        .execute(pool)
        .await
        .expect("插入事件失败");
        sqlx::query("INSERT INTO event_sentiments (event_id, sentiment, confidence) VALUES (?, ?, ?)")
            .bind(id)
            .bind(sentiment)
            .bind(conf)
            .execute(pool)
            .await
            .expect("插入情感失败");
    }

    #[tokio::test]
    async fn registry_has_thirteen_tools() {
        let registry = default_registry().expect("工具集应可构造");
        let names = registry.names();
        assert_eq!(names.len(), 13, "工具数量变化必须同步这条断言");
        for expected in ["scan_signals", "coverage_audit"] {
            assert!(names.contains(&expected.to_string()), "缺少工具 {expected}");
        }
    }

    #[tokio::test]
    async fn scan_signals_ranks_by_ratio_and_keeps_denominator() {
        let pool = setup().await;
        let registry = default_registry().expect("工具集应可构造");
        let tool = registry.get("scan_signals").expect("工具应存在");
        let out = tool
            .call(
                ToolCtx {
                    pool: &pool,
                    trace_id: "t-1",
                },
                json!({ "min_events": 5, "include_articles": false }),
            )
            .await
            .expect("聚合应成功");

        let v: Value = serde_json::from_str(&out.content).expect("应为 JSON");
        let candidates = v["event_layer"]["candidates"]
            .as_array()
            .expect("应有候选数组");
        assert_eq!(candidates.len(), 1, "台积电只有 2 条事件，不该进榜");
        let c = &candidates[0];
        assert_eq!(c["entity"], "三星");
        assert_eq!(c["events"], 6, "分母必须是总事件数");
        assert_eq!(c["negative"], 4);
        assert_eq!(c["negative_significant"], 3, "置信 0.5 那条不算显著");
        assert_eq!(c["negative_ratio"], 0.67);
        assert_eq!(c["negative_sig_ratio"], 0.5);
    }

    #[tokio::test]
    async fn scan_signals_puts_known_entities_last() {
        let pool = setup().await;
        // 给实体 1（三星）加覆盖，它应排到候选末尾
        sqlx::query("INSERT INTO coverage (entity_id, tier, reason) VALUES (1, 'watch', '已有覆盖')")
            .execute(&pool)
            .await
            .expect("插入覆盖失败");
        // 再造一个高负向实体，事件数刚过门槛
        sqlx::query("INSERT INTO entities (id, name, entity_type) VALUES (3, '英伟达', 'company')")
            .execute(&pool)
            .await
            .expect("插入实体失败");
        for i in 0..5 {
            insert_event(&pool, 30 + i, 3, "财报", "英伟达事件", "negative", 0.9).await;
        }

        let registry = default_registry().expect("工具集应可构造");
        let tool = registry.get("scan_signals").expect("工具应存在");
        let out = tool
            .call(
                ToolCtx {
                    pool: &pool,
                    trace_id: "t-1",
                },
                json!({ "min_events": 5, "include_articles": false }),
            )
            .await
            .expect("聚合应成功");

        let v: Value = serde_json::from_str(&out.content).expect("应为 JSON");
        let candidates = v["event_layer"]["candidates"].as_array().unwrap();
        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates[0]["entity"], "英伟达", "未覆盖的必须排在前");
        assert_eq!(candidates[1]["entity"], "三星");
        assert_eq!(candidates[1]["known"]["covered"], true);
    }

    #[tokio::test]
    async fn scan_signals_is_deterministic() {
        let pool = setup().await;
        let registry = default_registry().expect("工具集应可构造");
        let tool = registry.get("scan_signals").expect("工具应存在");
        let args = json!({ "min_events": 5, "include_articles": false });

        let a = tool
            .call(ToolCtx { pool: &pool, trace_id: "t" }, args.clone())
            .await
            .expect("第一次");
        let b = tool
            .call(ToolCtx { pool: &pool, trace_id: "t" }, args)
            .await
            .expect("第二次");
        assert_eq!(a.content, b.content, "同一参数两次结果必须完全一致");
    }

    #[tokio::test]
    async fn scan_signals_reports_blind_spot() {
        let pool = setup().await;
        // 新插一篇"高相关、零抽取"的文章：setup 里的 article 1 已被 8 条事件引用，
        // 属于已抽取，不能用来验盲区。feeds 只有 name 列，没有 title。
        sqlx::query(
            "INSERT INTO articles (id, feed_id, guid, link, title, summary, entity_score) \
             VALUES (2, 1, 'g2', 'https://example.com/a2', '某公司宣布减产', '减产幅度超预期', 80)",
        )
        .execute(&pool)
        .await
        .expect("插入文章失败");

        let registry = default_registry().expect("工具集应可构造");
        let tool = registry.get("scan_signals").expect("工具应存在");
        let out = tool
            .call(
                ToolCtx {
                    pool: &pool,
                    trace_id: "t",
                },
                json!({ "min_events": 5 }),
            )
            .await
            .expect("聚合应成功");

        let v: Value = serde_json::from_str(&out.content).expect("应为 JSON");
        assert_eq!(v["blind_spots"]["unscanned_articles"], 1);
        // 文章层命中"减产"，且 title 含候选实体名时给出关联线索
        assert_eq!(v["article_layer"]["hits"], 1);
        assert_eq!(v["article_layer"]["items"][0]["article_id"], 2);
    }

    #[tokio::test]
    async fn coverage_audit_flags_empty_exit_and_orphan_theses() {
        let pool = setup().await;
        // 实体 1 进覆盖但不写退出条件，且窗口内事件数为 6（不 stale）
        sqlx::query("INSERT INTO coverage (entity_id, tier, reason, exit_condition) VALUES (1, 'core', '主线', '')")
            .execute(&pool)
            .await
            .expect("插入覆盖失败");
        // 实体 2 有论点但不在覆盖
        sqlx::query(
            "INSERT INTO theses (statement, entity_id, status, confidence) VALUES ('监管趋紧', 2, 'active', 3)",
        )
        .execute(&pool)
        .await
        .expect("插入论点失败");

        let registry = default_registry().expect("工具集应可构造");
        let tool = registry.get("coverage_audit").expect("工具应存在");
        let out = tool
            .call(ToolCtx { pool: &pool, trace_id: "t" }, json!({}))
            .await
            .expect("体检应成功");

        let v: Value = serde_json::from_str(&out.content).expect("应为 JSON");
        assert_eq!(v["summary"]["covered"], 1);
        assert_eq!(v["no_exit_condition"][0]["entity"], "三星");
        assert_eq!(v["theses_gap"][0]["entity"], "台积电");
        // 覆盖那边的近期事件是退出条件判定材料
        assert_eq!(v["coverage"][0]["events_in_window"], 6);
        assert!(v["coverage"][0]["recent_events"].as_array().unwrap().len() <= 4);
        // 覆盖内的实体不该出现在"事件多但没覆盖"里
        let hot = v["hot_uncovered"].as_array().unwrap();
        assert!(hot.iter().all(|h| h["entity"] != "三星"));
    }
}
