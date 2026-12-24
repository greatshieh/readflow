//! L2 异步任务：计划卡入队、受控执行与权限边界
//!
//! # 三项 HIGH 的闭合点
//! 1. **报告 draft-only 分叉**：Agent 发起的 job 绝不调 `period::run_period_task` /
//!    `report::run_report_task` 这些直写 `report_periods` / `report_sources` 的确定性函数；
//!    只允许产出 `propose_report_save` 提案或把草稿写进 `result_json`。
//!    确定性 cron 路径仍走 `research::run_task_once`，与 Agent 路径在代码层分叉。
//! 2. **L2 worker 纳入同一权限链**：worker 复用 `ToolRegistry` 视图 + `Permission` 校验，
//!    只调用 `Read` 与 `Propose` 工具；`Execute` 工具在 L2 视图同样不出现。
//! 3. **cron 豁免边界写死**：见 [`CRON_EXEMPT_TASK_TYPES`]，仅已启用 automation_tasks
//!    且无模型自由文本入参的确定性任务可豁免提案；任何 Agent 发起路径不享豁免。
//!
//! # 旁路观测表白名单
//! 这些表是运行观测，不是业务台账，允许由 job/trace 直写：
//! `thesis_debates` / `agent_traces` / `agent_trace_steps` / `ai_usage` / `audit_log` / `agent_jobs`。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{Row, SqlitePool};

use super::tool::ToolRegistry;

/// cron 豁免白名单：仅确定性任务类型，且必须来自 automation_tasks 表
pub const CRON_EXEMPT_TASK_TYPES: [&str; 5] = [
    "batch_extract",
    "daily_report",
    "weekly_report",
    "period_report",
    "thesis_review",
];

/// 计划卡 payload 中的一步
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanStep {
    pub seq: u32,
    /// 本步允许调用的工具名（受限视图）
    pub kind: String,
    #[serde(default)]
    pub params: Value,
    /// 本步对业务表的写入模式：只允许 "propose"，任何其他值都在 insert 期拒绝
    pub write_mode: String,
    #[serde(default)]
    pub writes: Vec<String>,
    #[serde(default)]
    pub depends_on: Vec<u32>,
}

/// 计划卡 payload
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanPayload {
    pub steps: Vec<PlanStep>,
    pub impact: String,
    pub estimate: String,
    #[serde(default)]
    pub assumptions: Vec<String>,
}

impl PlanPayload {
    /// insert 期校验：steps 非空、seq 连续、依赖无环、writes 非空 ⇒ write_mode == "propose"
    pub fn validate(&self) -> Result<(), String> {
        if self.steps.is_empty() {
            return Err("计划卡至少包含一步".to_string());
        }
        let mut seqs = Vec::new();
        for (i, step) in self.steps.iter().enumerate() {
            if step.seq as usize != i + 1 {
                return Err(format!("计划步骤 seq 必须从 1 连续递增，第 {} 项异常", i + 1));
            }
            if !step.writes.is_empty() && step.write_mode != "propose" {
                return Err(format!(
                    "步骤 {} 声明了业务表写入，write_mode 必须为 propose（禁止直写）",
                    step.seq
                ));
            }
            if step.write_mode != "propose" && step.write_mode != "read" {
                return Err(format!("步骤 {} 的 write_mode 非法：{}", step.seq, step.write_mode));
            }
            seqs.push(step.seq);
        }
        // 依赖只能指向更早的步骤，天然无环
        for step in &self.steps {
            for dep in &step.depends_on {
                if *dep == 0 || *dep >= step.seq {
                    return Err(format!("步骤 {} 的依赖非法：{}", step.seq, dep));
                }
            }
        }
        Ok(())
    }
}

/// 计划卡 accepted 后调用：只入队 agent_jobs，不执行业务写入
pub async fn enqueue_plan(pool: &SqlitePool, payload: Value) -> Result<i64, String> {
    let plan: PlanPayload =
        serde_json::from_value(payload).map_err(|e| format!("计划卡参数不合法：{e}"))?;
    plan.validate()?;
    let plan_id: Option<i64> = sqlx::query_scalar("SELECT MAX(id) FROM agent_proposals")
        .fetch_one(pool)
        .await
        .map_err(|e| format!("查询计划卡失败：{e}"))?;
    let plan_id = plan_id.unwrap_or(0);
    if plan_id <= 0 {
        return Err("找不到刚确认的计划卡".to_string());
    }
    let mut first_job_id = 0i64;
    for (i, step) in plan.steps.iter().enumerate() {
        let job_id = uuid::Uuid::new_v4().to_string();
        let idem = format!("plan:{plan_id}:seq:{}", step.seq);
        let kind = step.kind.clone();
        if !is_allowed_agent_job_kind(&kind) {
            return Err(format!("不允许的 Agent 任务类型：{kind}（draft-only 限制）"));
        }
        sqlx::query(
            "INSERT OR IGNORE INTO agent_jobs \
             (job_id, plan_proposal_id, seq, kind, params_json, status, idempotency_key, trigger_source) \
             VALUES (?, ?, ?, ?, ?, 'queued', ?, 'agent')",
        )
        .bind(&job_id)
        .bind(plan_id)
        .bind((i + 1) as i64)
        .bind(&kind)
        .bind(step.params.to_string())
        .bind(&idem)
        .execute(pool)
        .await
        .map_err(|e| format!("入队任务失败：{e}"))?;
        if i == 0 {
            first_job_id = sqlx::query_scalar("SELECT id FROM agent_jobs WHERE job_id = ?")
                .bind(&job_id)
                .fetch_one(pool)
                .await
                .map_err(|e| format!("查询入队任务失败：{e}"))?;
        }
    }
    Ok(first_job_id)
}

/// Agent 发起路径允许的任务类型（白名单）
///
/// 刻意排除 `period_report` / `daily_report` / `weekly_report` 等直写业务表的确定性类型：
/// 这些只能通过 cron/GUI 触发，Agent 路径一律 draft-only。
pub fn is_allowed_agent_job_kind(kind: &str) -> bool {
    matches!(
        kind,
        "draft_report" | "draft_extract" | "draft_debate" | "read_only_scan"
    )
}

/// cron 豁免判定：仅「已启用 automation_tasks + 无模型自由文本入参 + 用户显式配置」
#[cfg_attr(not(test), allow(dead_code))]
pub fn is_cron_exempt(task_type: &str, from_automation_task: bool, has_free_text_param: bool) -> bool {
    from_automation_task
        && !has_free_text_param
        && CRON_EXEMPT_TASK_TYPES.contains(&task_type)
}

/// job 列表出参
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobRow {
    pub id: i64,
    pub job_id: String,
    pub plan_proposal_id: i64,
    pub seq: i64,
    pub kind: String,
    pub status: String,
    pub progress: i64,
    pub result_json: String,
    pub trigger_source: String,
    pub error_kind: Option<String>,
    pub created_at: String,
}

/// 按 job_id 查询
pub async fn get_job(pool: &SqlitePool, job_id: &str) -> Result<Option<JobRow>, String> {
    let row = sqlx::query(
        "SELECT id, job_id, plan_proposal_id, seq, kind, status, progress, \
                result_json, trigger_source, error_kind, created_at \
         FROM agent_jobs WHERE job_id = ?",
    )
    .bind(job_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("查询任务失败：{e}"))?;
    row.map(|r| row_to_job(&r)).transpose()
}

/// 列出最近任务
pub async fn list_jobs(pool: &SqlitePool, limit: Option<u32>) -> Result<Vec<JobRow>, String> {
    let limit = limit.unwrap_or(30).clamp(1, 100) as i64;
    let rows = sqlx::query(
        "SELECT id, job_id, plan_proposal_id, seq, kind, status, progress, \
                result_json, trigger_source, error_kind, created_at \
         FROM agent_jobs ORDER BY created_at DESC LIMIT ?",
    )
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("查询任务列表失败：{e}"))?;
    rows.iter().map(|r| row_to_job(r)).collect()
}

fn row_to_job(row: &sqlx::sqlite::SqliteRow) -> Result<JobRow, String> {
    Ok(JobRow {
        id: row.try_get("id").map_err(|e| e.to_string())?,
        job_id: row.try_get("job_id").map_err(|e| e.to_string())?,
        plan_proposal_id: row.try_get("plan_proposal_id").map_err(|e| e.to_string())?,
        seq: row.try_get("seq").map_err(|e| e.to_string())?,
        kind: row.try_get("kind").map_err(|e| e.to_string())?,
        status: row.try_get("status").map_err(|e| e.to_string())?,
        progress: row.try_get("progress").map_err(|e| e.to_string())?,
        result_json: row.try_get("result_json").map_err(|e| e.to_string())?,
        trigger_source: row.try_get("trigger_source").map_err(|e| e.to_string())?,
        error_kind: row.try_get("error_kind").ok(),
        created_at: row.try_get("created_at").map_err(|e| e.to_string())?,
    })
}

/// 启动期断言：默认注册表收敛后不含 Execute 工具，且 Agent 路径与 cron 白名单分离
pub fn assert_security_invariants(registry: &ToolRegistry) -> Result<(), String> {
    registry.assert_no_execute()?;
    for kind in CRON_EXEMPT_TASK_TYPES {
        assert!(
            !is_allowed_agent_job_kind(kind),
            "cron 豁免类型 {kind} 不得出现在 Agent 任务白名单",
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn plan_rejects_direct_business_write() {
        let plan = json!({
            "steps": [{"seq": 1, "kind": "draft_report", "writes": ["report_periods"], "write_mode": "direct"}],
            "impact": "x", "estimate": "y"
        });
        let payload: PlanPayload = serde_json::from_value(plan).unwrap();
        assert!(payload.validate().is_err(), "writes 非空必须要求 propose");
    }

    #[test]
    fn cron_exempt_requires_automation_task_and_no_free_text() {
        assert!(is_cron_exempt("period_report", true, false));
        assert!(!is_cron_exempt("period_report", false, false));
        assert!(!is_cron_exempt("period_report", true, true));
        assert!(!is_cron_exempt("draft_report", true, false));
    }

    #[test]
    fn agent_job_whitelist_excludes_direct_write_reports() {
        assert!(is_allowed_agent_job_kind("draft_report"));
        assert!(!is_allowed_agent_job_kind("period_report"));
        assert!(!is_allowed_agent_job_kind("daily_report"));
    }
}
