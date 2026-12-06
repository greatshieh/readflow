//! 命令面板的补充检索：研究事件与周期报告
//!
//! # 为什么单独一个模块
//! [`super::search`] 检索的是"用户自己写的东西"（高亮 / 论点 / 证据），走 FTS5 镜像表；
//! 这里检索的是**流水线产出**（事件）与**报告正文**，两张表都没有 FTS 镜像。
//! 硬塞进 `search_notes` 会让那条函数的语义从"我的笔记"变成"库里所有文本"，
//! 而它的边界注释明确写着不承诺事件检索。
//!
//! # 为什么用 LIKE 而不是 FTS
//! - `research_events` 只有几千到几万行，且**会随文章保留期消失**（级联删除），
//!   为它建一张 trigram 镜像表的维护成本高于收益；
//! - `report_periods` 一天最多几份，全表扫一遍是微秒级。
//! 数据量到了需要 FTS 的量级时再建，不提前优化。
//!
//! # 已知边界（与 `search.rs` 一致）
//! 事件随文章一起被清理，搜不到旧事件是保留策略的结果，不是检索的缺陷。

use serde::Serialize;
use sqlx::{Row, SqlitePool};

/// 一条事件命中
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventHit {
    /// `research_events.id`
    pub id: i64,
    /// 事件正文（客观事实陈述）
    pub fact: String,
    /// 实体名（归一后的 canonical 名）
    pub entity: String,
    /// 事件日期（`YYYY-MM-DD`，可能为空）
    pub event_date: String,
    /// 事件类型 slug（前端翻中文）
    pub event_type: String,
    /// 来源文章 ID：点击跳回原文
    pub article_id: i64,
}

/// 一份报告命中
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportHit {
    /// `report_periods.id`
    pub id: i64,
    /// 报告标题（模型没给标题时是周期标签）
    pub title: String,
    /// `daily` / `weekly` / `monthly`
    pub kind: String,
    /// 窗口起点（`YYYY-MM-DD HH:MM:SS`）
    pub period_start: String,
    /// 一句话结论，作为副标题
    pub lead: String,
}

/// 一次补充检索的全部结果
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaletteHits {
    /// 事件命中
    pub events: Vec<EventHit>,
    /// 报告命中
    pub reports: Vec<ReportHit>,
}

/// 把用户输入转成 LIKE 模式串（转义 `%` `_` `\`）
///
/// 不转义的话，输入一个 `%` 就会匹配到全部记录——看起来像"搜索坏了"。
fn like_pattern(raw: &str) -> String {
    let escaped = raw
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{}%", escaped)
}

/// 检索事件与报告
///
/// # 参数
/// * `pool` - 连接池
/// * `query` - 用户输入（原样传入，内部转义）
/// * `limit` - 每类上限
///
/// # 返回值
/// 事件按日期倒序、报告按窗口倒序
///
/// # 错误
/// 查询失败（两张表任一失败即整体失败：面板会把这类失败降级为"没有结果"）
pub async fn search(
    pool: &SqlitePool,
    query: &str,
    limit: i64,
) -> Result<PaletteHits, String> {
    let raw = query.trim();
    if raw.is_empty() {
        return Ok(PaletteHits {
            events: Vec::new(),
            reports: Vec::new(),
        });
    }
    let limit = limit.clamp(1, 20);
    let pattern = like_pattern(raw);

    let events = sqlx::query(
        r#"
        SELECT e.id, e.fact, e.event_date, e.event_type, e.article_id,
               COALESCE(en.name, '') AS entity
          FROM research_events e
          LEFT JOIN entities en ON en.id = e.entity_id
         WHERE e.fact LIKE ?1 ESCAPE '\'
            OR e.evidence LIKE ?1 ESCAPE '\'
         ORDER BY e.event_date DESC, e.id DESC
         LIMIT ?2
        "#,
    )
    .bind(&pattern)
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("检索事件失败：{e}"))?;

    let reports = sqlx::query(
        r#"
        SELECT id, title, kind, period_start, COALESCE(lead, '') AS lead
          FROM report_periods
         WHERE title LIKE ?1 ESCAPE '\'
            OR markdown LIKE ?1 ESCAPE '\'
         ORDER BY period_start DESC, id DESC
         LIMIT ?2
        "#,
    )
    .bind(&pattern)
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("检索报告失败：{e}"))?;

    Ok(PaletteHits {
        events: events
            .iter()
            .map(|r| EventHit {
                id: r.get("id"),
                fact: r.get("fact"),
                entity: r.get("entity"),
                event_date: r.get("event_date"),
                event_type: r.get("event_type"),
                article_id: r.get("article_id"),
            })
            .collect(),
        reports: reports
            .iter()
            .map(|r| ReportHit {
                id: r.get("id"),
                title: r.get("title"),
                kind: r.get("kind"),
                period_start: r.get("period_start"),
                lead: r.get("lead"),
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn like_pattern_escapes_wildcards() {
        assert_eq!(like_pattern("100%"), "%100\\%%");
        assert_eq!(like_pattern("a_b"), "%a\\_b%");
        assert_eq!(like_pattern("c\\d"), "%c\\\\d%");
    }

    #[tokio::test]
    async fn empty_query_returns_nothing() {
        let pool = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        let hits = search(&pool, "   ", 5).await.unwrap();
        assert!(hits.events.is_empty() && hits.reports.is_empty());
    }
}
