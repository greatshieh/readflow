//! Agent 运行轨迹落库
//!
//! # 为什么落库而不是打日志
//! 桌面应用的 stderr 用户看不到，出问题时也没有"把日志发给我"这条通路。落库之后，
//! 一次失败的问答可以直接在界面上摊开：模型第几步调了什么工具、参数是什么、报的
//! 哪类错、花了多少 token。没有这张表，Agent 的问题只能靠"再问一遍看看"，那是
//! 玄学排查。
//!
//! # 为什么所有写库函数都只返回 Result 而调用方刻意忽略
//! 观测是**尽力而为**的：trace 写失败不该让用户拿不到答案。这与项目里通知链路的
//! 既有口径一致（见 `notify`）。

use sqlx::SqlitePool;

use super::llm::Usage;

/// trace 的终态
///
/// 与 [`crate::agent::runner::StopReason`] 不是一一映射：`answered` 对应正常收尾，
/// 其余四种限制出口都记 `stopped`，真正异常才记 `failed`。这样按 status 聚合时
/// "被预算截断"不会和"服务挂了"混成一个数字。
pub fn status_from_stop(stop: &str) -> &'static str {
    match stop {
        "answered" => "answered",
        "max_steps" | "budget" | "wall_clock" | "no_progress" => "stopped",
        _ => "failed",
    }
}

/// 开始一次 trace
///
/// # 参数
/// * `pool` - 连接池
/// * `trace_id` - 本次运行的唯一标识（UUID）
/// * `question` - 用户问题原文
pub async fn start(pool: &SqlitePool, trace_id: &str, question: &str) -> Result<(), String> {
    sqlx::query(
        "INSERT INTO agent_traces (trace_id, status, question) VALUES (?, 'running', ?)",
    )
    .bind(trace_id)
    // 问题原文可能很长，截断到 2000 字符够复盘用；不截断会让单行膨胀到几十 KB
    .bind(truncate_chars(question, 2000))
    .execute(pool)
    .await
    .map_err(|e| format!("写入 trace 失败：{e}"))?;
    Ok(())
}

/// 一条工具调用的记录
pub struct StepRecord<'a> {
    /// 所属 trace
    pub trace_id: &'a str,
    /// 第几步（从 1 开始）
    pub step: u32,
    /// 工具名；模型编造的名字也照实记，用于统计幻觉率
    pub tool: &'a str,
    /// 参数原文（会被截断）
    pub args: &'a str,
    /// 是否成功
    pub ok: bool,
    /// 失败时的错误分类（[`crate::agent::error::ToolErrorKind::as_str`]）
    pub error_kind: Option<&'a str>,
    /// 工具执行耗时
    pub duration_ms: u64,
    /// 本回合模型用量（记在触发这批调用的那一回合上）
    pub usage: Usage,
}

/// 记录一次工具调用
pub async fn record_step(pool: &SqlitePool, rec: StepRecord<'_>) -> Result<(), String> {
    sqlx::query(
        r#"INSERT INTO agent_trace_steps
           (trace_id, step, tool, args, ok, error_kind, duration_ms, prompt_tokens, completion_tokens)
           VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)"#,
    )
    .bind(rec.trace_id)
    .bind(rec.step)
    .bind(rec.tool)
    .bind(truncate_chars(rec.args, 500))
    .bind(if rec.ok { 1 } else { 0 })
    .bind(rec.error_kind)
    .bind(rec.duration_ms as i64)
    .bind(rec.usage.prompt_tokens as i64)
    .bind(rec.usage.completion_tokens as i64)
    .execute(pool)
    .await
    .map_err(|e| format!("写入 trace step 失败：{e}"))?;
    Ok(())
}

/// 结束一次 trace，写入终态与总量
///
/// # 参数
/// * `trace_id` - 本次运行标识
/// * `status` - 终态字符串（由 [`status_from_stop`] 归一）
/// * `steps` - 循环实际执行步数
/// * `usage` - 累计用量
/// * `error` - 失败原因；成功时为 `None`
pub async fn finish(
    pool: &SqlitePool,
    trace_id: &str,
    status: &str,
    steps: u32,
    usage: Usage,
    error: Option<&str>,
) -> Result<(), String> {
    sqlx::query(
        r#"UPDATE agent_traces
           SET status = ?, finished_at = CURRENT_TIMESTAMP, steps = ?,
               prompt_tokens = ?, completion_tokens = ?, total_tokens = ?, error = ?
           WHERE trace_id = ?"#,
    )
    .bind(status)
    .bind(steps as i64)
    .bind(usage.prompt_tokens as i64)
    .bind(usage.completion_tokens as i64)
    .bind(usage.total_tokens as i64)
    .bind(error.unwrap_or(""))
    .bind(trace_id)
    .execute(pool)
    .await
    .map_err(|e| format!("更新 trace 失败：{e}"))?;
    Ok(())
}

/// 按字符截断（避免在 UTF-8 中间截断导致 SQLite 收到半个字符）
fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_keeps_chars_intact() {
        let long = "中文内容".repeat(100);
        let cut = truncate_chars(&long, 10);
        assert_eq!(cut.chars().count(), 11, "10 个字符 + 省略号");
        assert!(cut.ends_with('…'));
    }

    #[test]
    fn stop_reason_maps_to_status() {
        assert_eq!(status_from_stop("answered"), "answered");
        assert_eq!(status_from_stop("budget"), "stopped");
        assert_eq!(status_from_stop("wall_clock"), "stopped");
        assert_eq!(status_from_stop("provider_error"), "failed");
    }
}
