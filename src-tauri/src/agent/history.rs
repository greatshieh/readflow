//! Agent 运行轨迹的读取侧
//!
//! 写入侧在 [`super::trace`]，这里只负责把落库的轨迹摊开给界面看。
//! 分两层：列表（最近 N 次运行）与详情（一次运行的逐步回放）。
//!
//! # 为什么时间在 SQL 里转成 ISO
//! `CURRENT_TIMESTAMP` 存的是 `YYYY-MM-DD HH:MM:SS` 的 UTC 字符串，没有时区标记。
//! 前端 `new Date('2026-12-05 03:12:26')` 在 Safari/WebKit 里会解析失败（返回
//! Invalid Date），在 Chrome 里又按本地时区解释——同一个字符串两种结果。所以
//! 在查询里直接补成带 `Z` 的 ISO 8601，让前端只需 `new Date(s)` 一次。
//!
//! # 为什么时长在 SQL 里算
//! 前端算要么解析两个字符串（上面那个坑），要么信任 `finished_at - started_at`
//! 的减法——而 `julianday` 差值已经是一行 SQL 的事，没必要把这类算术搬到 UI 层。

use serde::Serialize;
use sqlx::Row;

use sqlx::SqlitePool;

/// 一次运行的概要（列表行）
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TraceSummary {
    /// 运行标识，详情页用它回查
    pub trace_id: String,
    /// running / answered / stopped / failed
    pub status: String,
    /// 用户问题原文（落库时已截断到 2000 字）
    pub question: String,
    /// 实际执行步数
    pub steps: u32,
    /// 累计 token
    pub total_tokens: u64,
    /// 失败原因；正常为空串
    pub error: String,
    /// 开始时间（ISO 8601，UTC）
    pub started_at: String,
    /// 结束时间（ISO 8601，UTC）；仍在跑时为 None
    pub finished_at: Option<String>,
    /// 墙钟毫秒；仍在跑时为 None
    pub duration_ms: Option<i64>,
}

/// 一步工具调用
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TraceStep {
    /// 第几步（从 1 开始）
    pub step: u32,
    /// 工具名；模型编造的也会照实显示
    pub tool: String,
    /// 参数原文（已截断到 500 字）
    pub args: String,
    /// 是否成功
    pub ok: bool,
    /// 失败分类；成功为空串
    pub error_kind: String,
    /// 工具耗时
    pub duration_ms: i64,
    /// 本回合输入 token
    pub prompt_tokens: i64,
    /// 本回合输出 token
    pub completion_tokens: i64,
}

/// 一次运行的完整轨迹
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TraceDetail {
    /// 概要
    pub summary: TraceSummary,
    /// 按 step 升序的调用记录
    pub steps: Vec<TraceStep>,
}

/// 列出最近的运行
///
/// # 参数
/// * `pool` - 连接池
/// * `limit` - 返回条数上限（会被夹到 1..=200）
///
/// # 返回值
/// 按开始时间倒序的概要列表
///
/// # 错误
/// 查询失败时返回错误信息
pub async fn list(pool: &SqlitePool, limit: u32) -> Result<Vec<TraceSummary>, String> {
    // 夹取放在这里而不是命令层：换任何入口调用都享受同一道保护，
    // 避免某个新调用点传了 0 或 10000 而把界面拖垮
    let limit = limit.clamp(1, 200) as i64;

    let rows = sqlx::query(
        r#"SELECT trace_id, status, question, steps, total_tokens, error,
                  strftime('%Y-%m-%dT%H:%M:%SZ', started_at) AS started_iso,
                  CASE WHEN finished_at IS NULL THEN NULL
                       ELSE strftime('%Y-%m-%dT%H:%M:%SZ', finished_at) END AS finished_iso,
                  CASE WHEN finished_at IS NULL THEN NULL
                       ELSE CAST((julianday(finished_at) - julianday(started_at)) * 86400000 AS INTEGER)
                  END AS duration_ms
           FROM agent_traces
           ORDER BY started_at DESC, id DESC
           LIMIT ?"#,
    )
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("查询运行记录失败：{e}"))?;

    Ok(rows
        .into_iter()
        .map(|r| TraceSummary {
            trace_id: r.get("trace_id"),
            status: r.get("status"),
            question: r.get("question"),
            steps: r.get::<i64, _>("steps") as u32,
            total_tokens: r.get::<i64, _>("total_tokens") as u64,
            error: r.try_get("error").unwrap_or_default(),
            started_at: r.get("started_iso"),
            finished_at: r.try_get("finished_iso").ok().flatten(),
            duration_ms: r.try_get("duration_ms").ok().flatten(),
        })
        .collect())
}

/// 读取一次运行的详情
///
/// # 参数
/// * `pool` - 连接池
/// * `trace_id` - 运行标识
///
/// # 返回值
/// 概要 + 全部步骤；trace_id 不存在时返回错误（不是空详情——那会让界面
/// 显示一张空表而不是"这条记录没了"）
///
/// # 错误
/// 记录不存在或查询失败时返回错误信息
pub async fn detail(pool: &SqlitePool, trace_id: &str) -> Result<TraceDetail, String> {
    let row = sqlx::query(
        r#"SELECT trace_id, status, question, steps, total_tokens, error,
                  strftime('%Y-%m-%dT%H:%M:%SZ', started_at) AS started_iso,
                  CASE WHEN finished_at IS NULL THEN NULL
                       ELSE strftime('%Y-%m-%dT%H:%M:%SZ', finished_at) END AS finished_iso,
                  CASE WHEN finished_at IS NULL THEN NULL
                       ELSE CAST((julianday(finished_at) - julianday(started_at)) * 86400000 AS INTEGER)
                  END AS duration_ms
           FROM agent_traces WHERE trace_id = ?"#,
    )
    .bind(trace_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("查询运行记录失败：{e}"))?
    .ok_or_else(|| format!("运行记录不存在：{trace_id}"))?;

    let summary = TraceSummary {
        trace_id: row.get("trace_id"),
        status: row.get("status"),
        question: row.get("question"),
        steps: row.get::<i64, _>("steps") as u32,
        total_tokens: row.get::<i64, _>("total_tokens") as u64,
        error: row.try_get("error").unwrap_or_default(),
        started_at: row.get("started_iso"),
        finished_at: row.try_get("finished_iso").ok().flatten(),
        duration_ms: row.try_get("duration_ms").ok().flatten(),
    };

    let step_rows = sqlx::query(
        r#"SELECT step, tool, args, ok, error_kind, duration_ms, prompt_tokens, completion_tokens
           FROM agent_trace_steps WHERE trace_id = ? ORDER BY step ASC, id ASC"#,
    )
    .bind(trace_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("查询运行步骤失败：{e}"))?;

    let steps = step_rows
        .into_iter()
        .map(|r| TraceStep {
            step: r.get::<i64, _>("step") as u32,
            tool: r.get("tool"),
            args: r.get("args"),
            ok: r.get::<i64, _>("ok") != 0,
            error_kind: r.try_get("error_kind").unwrap_or_default(),
            duration_ms: r.get("duration_ms"),
            prompt_tokens: r.get("prompt_tokens"),
            completion_tokens: r.get("completion_tokens"),
        })
        .collect();

    Ok(TraceDetail { summary, steps })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 建一个只有 trace 两张表的内存库
    ///
    /// 复用正式建表函数，schema 改动时夹具自动跟随。
    async fn setup() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:")
            .await
            .expect("建内存库失败");
        crate::db::create_tables(&pool).await.expect("建表失败");
        pool
    }

    #[tokio::test]
    async fn list_returns_newest_first_with_iso_time() {
        let pool = setup().await;
        crate::agent::trace::start(&pool, "t1", "第一个问题")
            .await
            .expect("写入 t1 失败");
        crate::agent::trace::start(&pool, "t2", "第二个问题")
            .await
            .expect("写入 t2 失败");

        let items = list(&pool, 10).await.expect("查询失败");
        assert_eq!(items.len(), 2);
        // 同一秒内插入，靠 id DESC 兜住顺序
        assert_eq!(items[0].trace_id, "t2");
        // ISO 带 Z：前端 new Date() 才能稳定解析
        assert!(items[0].started_at.ends_with('Z'), "应为 ISO 8601 UTC");
        assert_eq!(items[0].status, "running");
        assert!(items[0].finished_at.is_none(), "未结束不应有完成时间");
        assert!(items[0].duration_ms.is_none());
    }

    #[tokio::test]
    async fn list_clamps_limit() {
        let pool = setup().await;
        crate::agent::trace::start(&pool, "t1", "问题")
            .await
            .expect("写入失败");

        // 0 被抬到 1，不应返回空列表
        let items = list(&pool, 0).await.expect("查询失败");
        assert_eq!(items.len(), 1);
    }

    #[tokio::test]
    async fn detail_replays_steps_in_order() {
        let pool = setup().await;
        crate::agent::trace::start(&pool, "t1", "问题")
            .await
            .expect("写入失败");

        let usage = crate::agent::llm::Usage::default();
        for (step, tool, ok) in [(1u32, "list_events", true), (2, "get_article", false)] {
            crate::agent::trace::record_step(
                &pool,
                crate::agent::trace::StepRecord {
                    trace_id: "t1",
                    step,
                    tool,
                    args: "{}",
                    ok,
                    error_kind: if ok { None } else { Some("bad_args") },
                    duration_ms: 12,
                    usage,
                },
            )
            .await
            .expect("写步骤失败");
        }

        let d = detail(&pool, "t1").await.expect("查询失败");
        assert_eq!(d.steps.len(), 2);
        assert_eq!(d.steps[0].tool, "list_events");
        assert!(d.steps[0].ok);
        assert_eq!(d.steps[1].error_kind, "bad_args");
        assert!(!d.steps[1].ok);
    }

    #[tokio::test]
    async fn detail_missing_trace_is_error_not_empty() {
        let pool = setup().await;
        let err = detail(&pool, "不存在").await.expect_err("应报错");
        assert!(err.contains("不存在"));
    }
}
