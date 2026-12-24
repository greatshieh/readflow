//! 抽取审核包：后台批量抽取的产物先进这里，人看过再入库
//!
//! # 为什么需要
//! 批量抽取（[`super::extract::extract_batch`]）是 cron 在后台跑的，用户不在场。
//! 抽出的事件直接进 `research_events`、新建的实体直接进 `entities`、
//! 别名直接合并进已有实体——之后用户看到的每一个数字、每一条时间线、
//! 每一份报告，都建立在这批没人看过的中间产物上。
//!
//! 与 [`crate::local`] 的预览机制是同一件事的两个入口：那边是用户主动点「预览」，
//! 这边是后台任务自动跑。
//!
//! # 为什么落表而不是内存
//! `local.rs` 的 stash 是 `OnceLock<Mutex<HashMap>>` + 30 分钟 TTL。
//! cron 跑完到用户第二天开机之间隔着一次重启，内存 stash 必然丢——审核包必须
//! 活过一次重启。
//!
//! # 为什么只拦三类（+ 一类指标）
//! 全量拦会让时间线停止更新，用户第一天就会关掉这个功能。拦的是
//! **「错了之后我会基于它做判断」**的事件；其余事件只是让时间线多一条记录。
//!
//! # 状态流转（改错这里会静默出问题）
//! - `pending` → 批准走 [`accept`]（入库 + 置 `ai_extracted_at`）
//! - `pending` → 拒绝走 [`reject`]（业务表零变化，**也置 `ai_extracted_at`**）
//! - `pending` → 超 30 天走 [`expire_stale`]（置 `ai_extracted_at`，**不自动入库**）
//!
//! ⚠️ 三条出口都必须置 `ai_extracted_at`：不置位的话下一轮 cron 会重抽同一篇，
//! 再次命中风险三类，再次进暂存——用户拒绝过的文章每天回来一遍。
//! `ai_extracted_at` 在这里的语义是「自动抽取这条已经处理过了」，
//! 不是「已经抽过并入库了」。要重抽只能手动（`reextract_entity` 不看这个闸门）。
//!
//! ⚠️ 自动入库是**故意不做**的：那等于把关形同虚设。丢弃的代价只是
//! 「这条没进时间线」，而用户随时可以手动重抽。

use serde::Serialize;
use sqlx::{Row, SqlitePool};

use super::ExtractedEvent;

/// 暂存行的有效期（天）
///
/// 30 天：用户不可能记得一个月前抽出了什么，而审核包的价值在于「看到时还认得」。
/// 过期不自动入库——自动入库等于把关形同虚设。
pub const STALE_DAYS: i64 = 30;

/// 风险类别
pub mod risk {
    /// 事件指向一个库里没有的实体：会凭空造出一个标的
    pub const NEW_ENTITY: &str = "new_entity";
    /// 事件指向我在覆盖清单里盯着的实体
    pub const COVERED_ENTITY: &str = "covered_entity";
    /// 强情感事件（会触发预警、影响判断）
    pub const STRONG_SENTIMENT: &str = "strong_sentiment";
    /// 带财务指标但没抽到期间：进了 `conflicts` 比对就是纯噪音
    pub const METRIC_NO_PERIOD: &str = "metric_no_period";

    /// 全部类别（校验用，非法值报错不降级）
    pub const ALL: &[&str] = &[NEW_ENTITY, COVERED_ENTITY, STRONG_SENTIMENT, METRIC_NO_PERIOD];
}

/// 一条待审事件（界面展示用）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StagedItem {
    pub id: i64,
    pub article_id: i64,
    pub article_title: String,
    pub article_link: String,
    pub batch_key: String,
    pub risk_kind: String,
    pub risk_detail: String,
    pub status: String,
    pub model: String,
    pub created_at: String,
    /// 解析后的事件本体（`payload` 反序列化结果）
    pub event: ExtractedEvent,
}

/// 一条事件的风险判定结果（`None` = 低风险，直接入库）
#[derive(Debug, Clone)]
pub struct Risk {
    pub kind: &'static str,
    pub detail: String,
}

/// 判定一条事件的风险
///
/// `index` 是本批共享的实体索引（判断"这个名字库里有没有"），
/// `covered` 是覆盖清单里的实体 ID 集合。
///
/// # 判定顺序
/// 新建实体 → 覆盖清单 → 强情感 → 缺期间的指标。第一条命中的就是它的类别：
/// 新建实体最严重（会造出一个标的），后面几条都是在已有实体上的判断风险。
pub fn assess(
    event: &ExtractedEvent,
    index: &super::normalize::EntityIndex,
    covered: &std::collections::HashSet<i64>,
) -> Option<Risk> {
    let canonical = event.canonical_name.trim();
    if canonical.is_empty() {
        return None; // 空名字在入库时本来就会被丢弃，不值得进审核包
    }

    // ① 新建实体：索引里没有这个名字 → 这次抽取会新建一行 entities
    if !index.contains(canonical) {
        // 别名也要看一眼：模型可能把规范名给成一个库里没有的写法，
        // 但某个别名其实指向已有实体——那种情况归一化会命中，不算新建
        let alias_hit = event
            .aliases
            .iter()
            .any(|a| !a.trim().is_empty() && index.contains(a));
        if !alias_hit {
            return Some(Risk {
                kind: risk::NEW_ENTITY,
                detail: format!("库里没有「{canonical}」，批准后会新建这个标的"),
            });
        }
    }

    // ② 覆盖清单内的实体：这是我正在盯的标的，它的事件会进时间线和报告
    if let Some(entity) = index.lookup(canonical) {
        if covered.contains(&entity.id) {
            return Some(Risk {
                kind: risk::COVERED_ENTITY,
                detail: format!("「{}」在你的覆盖清单里", entity.name),
            });
        }
    }

    // ③ 强情感：非中性且置信度够高。它会触发预警、影响判断方向。
    //    判定直接复用 `extract::is_significant`——自己再写一遍阈值，
    //    迟早会和信号榜的门槛分叉，出现「信号榜算了它、审核包没拦它」。
    if super::extract::is_significant(event) {
        let s = event.sentiment.as_deref().unwrap_or("").trim();
        let conf = event.sentiment_confidence.unwrap_or(0.0);
        return Some(Risk {
            kind: risk::STRONG_SENTIMENT,
            detail: format!("情感判定为 {s}（置信度 {conf:.2}）"),
        });
    }

    // ④ 带财务指标但没抽到期间：period 为空的行照样参与 conflicts 比对，
    //    进了比对就是纯噪音，会训练用户忽略告警
    if event.financial_period.as_deref().unwrap_or("").trim().is_empty() {
        if let Some(metrics) = &event.financial_metrics {
            if !metrics.is_empty() {
                let names: Vec<&str> = metrics.iter().map(|(k, _)| k.as_str()).take(3).collect();
                return Some(Risk {
                    kind: risk::METRIC_NO_PERIOD,
                    detail: format!("指标 {} 没抽到所属期间", names.join("、")),
                });
            }
        }
    }

    None
}

/// 把一批事件写进暂存表
///
/// 返回写入条数。`payload` 存 `ExtractedEvent` 的 JSON 原文——批准那一刻
/// 反序列化一次就够，拆列要维护 schema 又要写双向转换。
pub async fn stage(
    pool: &SqlitePool,
    article_id: i64,
    batch_key: &str,
    events: &[ExtractedEvent],
    risks: &[Risk],
    model: &str,
) -> Result<u64, String> {
    if events.len() != risks.len() {
        return Err("事件与风险判定条数不一致，拒绝写入暂存".into());
    }
    let mut n = 0u64;
    for (event, r) in events.iter().zip(risks.iter()) {
        // 非法类别直接报错不降级：`risk_kind` 会被前端用来决定图标与文案，
        // 存进一个未知值只会让这条在界面上显示成空白
        if !risk::ALL.contains(&r.kind) {
            return Err(format!("未知的风险类别「{}」，拒绝写入暂存", r.kind));
        }
        let payload =
            serde_json::to_string(event).map_err(|e| format!("序列化待审事件失败：{e}"))?;
        sqlx::query(
            "INSERT INTO extract_staging
               (article_id, batch_key, payload, risk_kind, risk_detail, model)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(article_id)
        .bind(batch_key)
        .bind(&payload)
        .bind(r.kind)
        .bind(&r.detail)
        .bind(model)
        .execute(pool)
        .await
        .map_err(|e| format!("写入审核包失败：{e}"))?;
        n += 1;
    }
    Ok(n)
}

/// 列出待审事件（默认只列 `pending`）
///
/// 一次最多 200 条：审核包的价值在于「看到时还认得」，一次给几百条只会让人放弃。
pub async fn list(
    pool: &SqlitePool,
    status: Option<&str>,
    limit: Option<u32>,
) -> Result<Vec<StagedItem>, String> {
    let limit = limit.unwrap_or(200).clamp(1, 500) as i64;
    let status = status.unwrap_or("pending");
    let rows = sqlx::query(
        "SELECT s.id, s.article_id, s.batch_key, s.payload, s.risk_kind, s.risk_detail,
                s.status, s.model, s.created_at,
                COALESCE(a.title, '') AS article_title, COALESCE(a.link, '') AS article_link
         FROM extract_staging s
         LEFT JOIN articles a ON a.id = s.article_id
         WHERE s.status = ?
         ORDER BY s.created_at DESC, s.id DESC LIMIT ?",
    )
    .bind(status)
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("读取审核包失败：{e}"))?;

    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let payload: String = r.get("payload");
        let event: ExtractedEvent = serde_json::from_str(&payload)
            .map_err(|e| format!("解析待审事件失败（行 {}）：{e}", r.get::<i64, _>("id")))?;
        out.push(StagedItem {
            id: r.get("id"),
            article_id: r.get("article_id"),
            article_title: r.get("article_title"),
            article_link: r.get("article_link"),
            batch_key: r.get("batch_key"),
            risk_kind: r.get("risk_kind"),
            risk_detail: r.get("risk_detail"),
            status: r.get("status"),
            model: r.get("model"),
            created_at: r.get("created_at"),
            event,
        });
    }
    Ok(out)
}

/// 待审条数（工作台角标用）
pub async fn pending_count(pool: &SqlitePool) -> Result<i64, String> {
    sqlx::query_scalar("SELECT COUNT(*) FROM extract_staging WHERE status = 'pending'")
        .fetch_one(pool)
        .await
        .map_err(|e| format!("统计待审事件失败：{e}"))
}

/// 批准若干条待审事件：走与批量抽取**同一条**归一化路径入库
///
/// 不新写一套入库逻辑：两条路径一旦分叉，同一条事件在两边会得到不同的
/// 实体归一化结果与不同的别名合并结果。
///
/// 批准后置 `ai_extracted_at`（防下一轮 cron 重抽付费）。
/// 已是 `accepted` 的行直接跳过（连点两次只入库一次）。
pub async fn accept(
    pool: &SqlitePool,
    ids: &[i64],
    provider: Option<&crate::ai::AIProvider>,
) -> Result<u64, String> {
    if ids.is_empty() {
        return Ok(0);
    }
    // 文章 ID 必须在改状态**之前**收集：处置完就没有 pending 行了，
    // 事后再查会得到空集，文章永远不会被标记——下一轮 cron 重抽付费。
    let article_ids = pending_article_ids(pool, ids).await?;
    let mut inserted = 0u64;
    for &id in ids {
        let row = sqlx::query(
            "SELECT article_id, payload, model, status FROM extract_staging WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| format!("读取待审事件失败：{e}"))?;
        let Some(row) = row else { continue };
        // 已处置过的跳过：界面连点两次、或与过期清理撞车，都不该入库两次
        if row.get::<String, _>("status") != "pending" {
            continue;
        }
        let article_id: i64 = row.get("article_id");
        let model: String = row.get("model");
        let event: ExtractedEvent = serde_json::from_str(&row.get::<String, _>("payload"))
            .map_err(|e| format!("解析待审事件失败：{e}"))?;

        // 与批量抽取同一条路径（归一化、别名合并、情感与财务附属数据）
        let n = super::normalize::normalize_and_store_events(
            pool,
            article_id,
            std::slice::from_ref(&event),
            &model,
            provider,
        )
        .await?;

        sqlx::query(
            "UPDATE extract_staging SET status = 'accepted', decided_at = CURRENT_TIMESTAMP
             WHERE id = ?",
        )
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| format!("更新待审状态失败：{e}"))?;
        inserted += n;
    }
    // 置位放在入库之后：中途失败时不会出现「标记为已提取但事件没进库」。
    for aid in article_ids {
        let _ = super::extract::mark_extracted(pool, aid).await;
    }
    Ok(inserted)
}

/// 拒绝若干条：业务表零变化
///
/// 但**要置 `ai_extracted_at`**：不置位的话下一轮 cron 会重抽同一篇、
/// 再次命中风险三类、再次进暂存——用户拒绝过的文章每天回来一遍。
pub async fn reject(pool: &SqlitePool, ids: &[i64]) -> Result<u64, String> {
    if ids.is_empty() {
        return Ok(0);
    }
    let article_ids = pending_article_ids(pool, ids).await?;
    let mut n = 0u64;
    for &id in ids {
        let res = sqlx::query(
            "UPDATE extract_staging SET status = 'rejected', decided_at = CURRENT_TIMESTAMP
             WHERE id = ? AND status = 'pending'",
        )
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| format!("拒绝待审事件失败：{e}"))?;
        n += res.rows_affected();
    }
    for aid in article_ids {
        let _ = super::extract::mark_extracted(pool, aid).await;
    }
    Ok(n)
}

/// 过期清理：超过 [`STALE_DAYS`] 天仍未处置的置 `expired`
///
/// **不自动入库**——自动入库等于把关形同虚设。
/// 但要置 `ai_extracted_at`，否则同一篇文章会每轮 cron 重新进一次暂存。
pub async fn expire_stale(pool: &SqlitePool) -> Result<u64, String> {
    let rows = sqlx::query(
        "SELECT id, article_id FROM extract_staging
         WHERE status = 'pending'
           AND created_at < datetime('now', ?)",
    )
    .bind(format!("-{STALE_DAYS} days"))
    .fetch_all(pool)
    .await
    .map_err(|e| format!("查询过期待审事件失败：{e}"))?;
    if rows.is_empty() {
        return Ok(0);
    }
    let mut n = 0u64;
    for r in &rows {
        let res = sqlx::query(
            "UPDATE extract_staging SET status = 'expired', decided_at = CURRENT_TIMESTAMP
             WHERE id = ? AND status = 'pending'",
        )
        .bind(r.get::<i64, _>("id"))
        .execute(pool)
        .await
        .map_err(|e| format!("标记过期失败：{e}"))?;
        n += res.rows_affected();
    }
    for r in &rows {
        let _ = super::extract::mark_extracted(pool, r.get::<i64, _>("article_id")).await;
    }
    Ok(n)
}

/// 取出这些暂存行涉及的文章 ID（用于处置后置 `ai_extracted_at`）
///
/// 只取**仍处于 pending** 的：已经处置过的行不该因为连带而把文章标记掉。
async fn pending_article_ids(pool: &SqlitePool, ids: &[i64]) -> Result<Vec<i64>, String> {
    let mut out = Vec::new();
    for &id in ids {
        let aid: Option<i64> = sqlx::query_scalar(
            "SELECT article_id FROM extract_staging WHERE id = ? AND status = 'pending'",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| format!("读取待审事件所属文章失败：{e}"))?;
        if let Some(a) = aid {
            if !out.contains(&a) {
                out.push(a);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Entity;

    async fn pool() -> SqlitePool {
        let p = SqlitePool::connect("sqlite::memory:").await.expect("建库失败");
        crate::db::create_tables(&p).await.expect("建表应成功");
        p
    }

    fn event(name: &str) -> ExtractedEvent {
        ExtractedEvent {
            canonical_name: name.into(),
            aliases: vec![],
            entity_type: "company".into(),
            event_type: "product".into(),
            event_date: "2026-12-01".into(),
            fact: "发布了新产品".into(),
            evidence: "原文片段".into(),
            sentiment: None,
            sentiment_confidence: None,
            financial_metrics: None,
            financial_period: None,
            article_title: None,
            article_link: None,
        }
    }

    async fn seed_article(pool: &SqlitePool) -> i64 {
        sqlx::query("INSERT INTO feeds (name, url, folder_id) VALUES ('f','http://x',0)")
            .execute(pool)
            .await
            .unwrap();
        sqlx::query_scalar(
            "INSERT INTO articles (feed_id, guid, link, title) VALUES (1,'g','http://a','标题')
             RETURNING id",
        )
        .fetch_one(pool)
        .await
        .unwrap()
    }

    async fn seed_entity(pool: &SqlitePool, name: &str) -> i64 {
        Entity::create(pool, name, "company").await.unwrap()
    }

    #[tokio::test]
    async fn new_entity_is_flagged() {
        let pool = pool().await;
        let index = super::super::normalize::EntityIndex::load(&pool).await.unwrap();
        let covered = std::collections::HashSet::new();
        let r = assess(&event("某新公司"), &index, &covered).expect("新实体必须被拦");
        assert_eq!(r.kind, risk::NEW_ENTITY);
        assert!(r.detail.contains("某新公司"));
    }

    #[tokio::test]
    async fn known_entity_without_risk_passes() {
        let pool = pool().await;
        seed_entity(&pool, "已知公司").await;
        let index = super::super::normalize::EntityIndex::load(&pool).await.unwrap();
        let covered = std::collections::HashSet::new();
        assert!(
            assess(&event("已知公司"), &index, &covered).is_none(),
            "已知实体、无强情感、无指标：应直接入库"
        );
    }

    /// 别名命中不算新建：模型给的名字库里没有，但它给的别名指向已有实体
    #[tokio::test]
    async fn alias_hit_is_not_new_entity() {
        let pool = pool().await;
        seed_entity(&pool, "字节跳动").await;
        let index = super::super::normalize::EntityIndex::load(&pool).await.unwrap();
        let covered = std::collections::HashSet::new();
        let mut e = event("ByteDance");
        e.aliases = vec!["字节跳动".into()];
        assert!(
            assess(&e, &index, &covered).is_none(),
            "别名命中已有实体：不算新建，不该拦"
        );
    }

    #[tokio::test]
    async fn covered_entity_is_flagged() {
        let pool = pool().await;
        let id = seed_entity(&pool, "在盯的公司").await;
        let index = super::super::normalize::EntityIndex::load(&pool).await.unwrap();
        let covered: std::collections::HashSet<i64> = [id].into_iter().collect();
        let r = assess(&event("在盯的公司"), &index, &covered).expect("覆盖内实体必须被拦");
        assert_eq!(r.kind, risk::COVERED_ENTITY);
    }

    #[tokio::test]
    async fn strong_sentiment_is_flagged() {
        let pool = pool().await;
        seed_entity(&pool, "已知公司").await;
        let index = super::super::normalize::EntityIndex::load(&pool).await.unwrap();
        let covered = std::collections::HashSet::new();
        let mut e = event("已知公司");
        e.sentiment = Some("negative".into());
        e.sentiment_confidence = Some(0.85);
        let r = assess(&e, &index, &covered).expect("强情感必须被拦");
        assert_eq!(r.kind, risk::STRONG_SENTIMENT);

        // 中性不算：neutral 不触发预警
        e.sentiment = Some("neutral".into());
        assert!(assess(&e, &index, &covered).is_none());
        // 置信度不够也不算：0.7 是阈值
        e.sentiment = Some("negative".into());
        e.sentiment_confidence = Some(0.5);
        assert!(assess(&e, &index, &covered).is_none());
    }

    #[tokio::test]
    async fn metric_without_period_is_flagged() {
        let pool = pool().await;
        seed_entity(&pool, "已知公司").await;
        let index = super::super::normalize::EntityIndex::load(&pool).await.unwrap();
        let covered = std::collections::HashSet::new();
        let mut e = event("已知公司");
        e.financial_metrics = Some(vec![("revenue".into(), "5.2亿".into())]);
        let r = assess(&e, &index, &covered).expect("缺期间的指标必须被拦");
        assert_eq!(r.kind, risk::METRIC_NO_PERIOD);

        // 有期间就不拦
        e.financial_period = Some("2026Q3".into());
        assert!(assess(&e, &index, &covered).is_none());
    }

    #[tokio::test]
    async fn accept_writes_events_and_marks_article() {
        let pool = pool().await;
        let aid = seed_article(&pool).await;
        let e = event("新公司");
        let risk = Risk {
            kind: risk::NEW_ENTITY,
            detail: "d".into(),
        };
        stage(&pool, aid, "b1", &[e], &[risk], "m").await.unwrap();

        let items = list(&pool, None, None).await.unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].event.canonical_name, "新公司");

        let n = accept(&pool, &[items[0].id], None).await.unwrap();
        assert_eq!(n, 1, "应入库一条事件");

        let events: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM research_events")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(events, 1);
        let entities: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM entities")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(entities, 1, "批准后才新建实体");

        // 关键：批准后文章要被标记，否则下一轮 cron 重抽付费
        let marked: Option<String> =
            sqlx::query_scalar("SELECT ai_extracted_at FROM articles WHERE id = ?")
                .bind(aid)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(marked.is_some(), "批准后必须置 ai_extracted_at");
    }

    /// 连点两次只入库一次
    #[tokio::test]
    async fn accept_twice_inserts_once() {
        let pool = pool().await;
        let aid = seed_article(&pool).await;
        let risk = Risk {
            kind: risk::NEW_ENTITY,
            detail: "d".into(),
        };
        stage(&pool, aid, "b1", &[event("新公司")], &[risk], "m")
            .await
            .unwrap();
        let id = list(&pool, None, None).await.unwrap()[0].id;

        accept(&pool, &[id], None).await.unwrap();
        let second = accept(&pool, &[id], None).await.unwrap();
        assert_eq!(second, 0, "已处置的行不该再入库");
        let events: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM research_events")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(events, 1);
    }

    #[tokio::test]
    async fn reject_touches_no_business_table_but_marks_article() {
        let pool = pool().await;
        let aid = seed_article(&pool).await;
        let risk = Risk {
            kind: risk::NEW_ENTITY,
            detail: "d".into(),
        };
        stage(&pool, aid, "b1", &[event("新公司")], &[risk], "m")
            .await
            .unwrap();
        let id = list(&pool, None, None).await.unwrap()[0].id;

        reject(&pool, &[id]).await.unwrap();
        let events: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM research_events")
            .fetch_one(&pool)
            .await
            .unwrap();
        let entities: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM entities")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!((events, entities), (0, 0), "拒绝后业务表必须零变化");

        // 但文章要标记：否则下一轮 cron 重抽，用户拒绝过的每天回来一遍
        let marked: Option<String> =
            sqlx::query_scalar("SELECT ai_extracted_at FROM articles WHERE id = ?")
                .bind(aid)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(marked.is_some(), "拒绝后也必须置 ai_extracted_at");
    }

    /// 过期不自动入库，但同样要标记文章
    #[tokio::test]
    async fn expire_does_not_insert_but_marks() {
        let pool = pool().await;
        let aid = seed_article(&pool).await;
        let risk = Risk {
            kind: risk::NEW_ENTITY,
            detail: "d".into(),
        };
        stage(&pool, aid, "b1", &[event("新公司")], &[risk], "m")
            .await
            .unwrap();
        // 把创建时间推到 31 天前
        sqlx::query("UPDATE extract_staging SET created_at = datetime('now','-31 days')")
            .execute(&pool)
            .await
            .unwrap();

        let n = expire_stale(&pool).await.unwrap();
        assert_eq!(n, 1);
        let events: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM research_events")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(events, 0, "过期绝不自动入库");
        let marked: Option<String> =
            sqlx::query_scalar("SELECT ai_extracted_at FROM articles WHERE id = ?")
                .bind(aid)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(marked.is_some(), "过期也要置位，否则每轮 cron 重新进暂存");
    }

    #[tokio::test]
    async fn fresh_staging_is_not_expired() {
        let pool = pool().await;
        let aid = seed_article(&pool).await;
        let risk = Risk {
            kind: risk::NEW_ENTITY,
            detail: "d".into(),
        };
        stage(&pool, aid, "b1", &[event("新公司")], &[risk], "m")
            .await
            .unwrap();
        assert_eq!(expire_stale(&pool).await.unwrap(), 0);
        assert_eq!(pending_count(&pool).await.unwrap(), 1);
    }
}
