//! 研究信息提取流水线
//!
//! 把信源文章转化为可筛选、可对比的结构化事件库（而非摘要或情绪评分）。
//! 流程：文章 → LLM 结构化提取（[`extract`]）→ 实体归一化入库（[`normalize`]）。
//!
//! 设计要点：
//! - 输出为固定维度的 JSON 事件（canonical 实体 + 事件类型 + 客观事实 + 原文证据），
//!   缺省维度留空，禁止概括性描述；
//! - evidence 强制回填原文片段，作为溯源与反幻觉锚点；
//! - 实体经 canonical/alias 归一后落库，"字节跳动/字节"合并为同一实体。
//!
//! # 模块结构
//! - [`aliases`]：实体命名解析——自动补别名、判定"是不是同一实体"、全库查重
//! - [`extract`]：prompt 组装、JSON 容错解析、单篇/批量提取
//! - [`normalize`]：实体归一化（canonical/别名匹配、未命中自动新建）与事件落库
//! - [`report`]：日报/周报 Markdown 渲染与多通道输出（应用内 / Obsidian / 文件）
//! - [`period`]：周期报告（日/周/月）——按时间汇总全部文章、交模型归纳、正文只入库
//! - [`thesis`]：论点台账——用户自己的判断、证据挂接（支持/反驳）、变更留痕
//! - [`review`]：周复盘——判据、健康度规则、会话与提醒
//! - [`coverage`]：覆盖范围与组装——我盯哪些标的、为什么盯、把判断拼成一页
//! - [`search`]：统一检索自己写的东西，以及一条判断的来水构成（分歧度）
//! - [`palette`]：命令面板的补充检索——流水线产出的事件与周期报告
//! - [`calibration`]：判断校准与漂移——我的判断准不准，有没有在无声退化
//! - [`challenge`]：对抗审查——强制为一条判断找反证（素材聚合 + 一次模型调用）
//! - [`debate`]：三席审查——立论 / 质疑 / 裁决，三次串行且信息不对称
//! - [`conflicts`]：数字冲突——同一指标两个来源说得不一样
//! - [`watch`]：待跟踪备忘录——还没有判断、但到时候要看一眼的事
//! - [`staging`]：抽取审核包——后台批量抽取的产物先进这里，人看过再入库
//!
//! 本模块同时承载自动化任务的统一执行器（[`run_task_once`]）：
//! cron 调度与手动触发共用同一条执行路径，运行结果统一回写任务行。

pub mod aliases;
pub mod calibration;
pub mod challenge;
pub mod conflicts;
pub mod coverage;
pub mod debate;
pub mod extract;
pub mod normalize;
pub mod palette;
pub mod period;
pub mod report;
pub mod review;
pub mod search;
pub mod staging;
pub mod thesis;
pub mod verify;
pub mod watch;

use std::collections::HashSet;
use std::sync::LazyLock;
use tokio::sync::Mutex;

use crate::db::AutomationTask;

/// 正在运行的自动化任务 ID 集合（并发防护，跨 cron 与手动触发共享）
///
/// 同一任务不允许并发执行两次：批量提取重入会造成重复 API 调用与数据竞争，
/// 报告任务重入会写出重复文件。运行前插入、结束后移除；
/// 持有期间再次触发直接跳过（cron 跳过时记日志，手动触发返回错误提示）。
pub static RUNNING_TASKS: LazyLock<Mutex<HashSet<i64>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

/// 一次任务执行的结果（区分"未配置"与"失败"，驱动设置页健康度展示）
///
/// - `Success`：正常完成，回写 success；
/// - `Unconfigured`：缺前置配置（如 AI 提供商未填、Vault 路径为空），
///   回写 unconfigured 并携带"去哪里补配置"的引导信息——这不是故障，
///   单独标记可避免用户把配置问题误判为程序错误；
/// - `Failed`：执行中出错，回写 failed 并携带原因。
#[derive(Debug, Clone)]
pub enum TaskOutcome {
    /// 执行成功，携带结果描述
    Success(String),
    /// 缺前置配置，携带引导信息
    Unconfigured(String),
    /// 执行失败，携带错误原因
    Failed(String),
}

/// 从模型输出里容错取出一个 JSON 值
///
/// # 为什么需要
/// 本地/小参数模型常做三件"多余的事"：包一层 ```json 围栏、在 JSON 前后写一句说明、
/// 把外层对象省掉直接给数组。抽取与别名判定都要面对同样的输出，所以这段剥离逻辑
/// 收敛在这里，避免每个调用点各写一份、各漏一种情况。
pub(crate) fn parse_json_loose(raw: &str) -> Option<serde_json::Value> {
    let trimmed = raw.trim();
    // 理想路径：模型严格输出 JSON
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed) {
        return Some(value);
    }
    // 降级：截取首个 `{` 到末个 `}` 之间（覆盖代码围栏与前后说明文字）
    let start = trimmed.find('{')?;
    let end = trimmed.rfind('}')?;
    if end <= start {
        return None;
    }
    serde_json::from_str(&trimmed[start..=end]).ok()
}

/// 单篇文章抽取出的结构化事件（模型原始输出，实体尚未归一化）
///
/// 与 [`crate::db::ResearchEvent`] 的区别：此处的实体只有名称（含别称），
/// 需经 [`normalize::normalize_and_store_events`] 归一化为 `entity_id` 后才能入库。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ExtractedEvent {
    /// 实体规范名（如 "字节跳动"），同一实体多种写法时模型应给出最完整的一个
    pub canonical_name: String,
    /// 文中出现的其他别称（如 ["字节", "ByteDance"]），归一化时并入实体别名
    #[serde(default)]
    pub aliases: Vec<String>,
    /// 实体类型：company / person / product / industry / other
    #[serde(default)]
    pub entity_type: String,
    /// 事件类型（固定枚举，见 [`extract::EVENT_TYPES`]）
    pub event_type: String,
    /// 事件发生日期（ISO 8601 如 "2026-09-20"；未知留空）
    #[serde(default)]
    pub event_date: String,
    /// 客观事实一句话（非概括、非评价）
    pub fact: String,
    /// 原文片段（证据，用于溯源与反幻觉校验）
    #[serde(default)]
    pub evidence: String,
    /// 事件情感倾向：positive / negative / neutral（可选，由模型判断）
    #[serde(default)]
    pub sentiment: Option<String>,
    /// 情感判断置信度（0.0-1.0，可选）
    #[serde(default)]
    pub sentiment_confidence: Option<f64>,
    /// 财务指标列表（可选，如 {"revenue": "100亿", "growth": "+15%"}）
    #[serde(default)]
    pub financial_metrics: Option<Vec<(String, String)>>,
    /// 财务指标所属期间（可选，如 "2026-Q3" / "2026" / "2026H1"）
    ///
    /// 期间挂在事件上而不是每个指标上：一篇文章报的财务数据通常同属一个期间，
    /// 拆到指标级只会让模型重复填同一个值，还容易一填一漏。
    /// 留空表示原文没说清——空值不等于"没有期间"，只是"没抽到"。
    ///
    /// 这一列是 `conflicts`（同指标多来源比对）真正开始工作的前提：
    /// 没有期间就只能比"某个时候的营收"，有了期间才能比"Q3 的营收"。
    #[serde(default)]
    pub financial_period: Option<String>,
    /// 来源文章标题（由抽取链路注入，不来自模型输出；用于通知溯源「来源」）
    #[serde(skip, default)]
    pub article_title: Option<String>,
    /// 来源文章链接（由抽取链路注入；用于通知溯源「来源」）
    #[serde(skip, default)]
    pub article_link: Option<String>,
}

/// 执行一次自动化任务（cron 与手动触发的公共执行器）
///
/// 按 task_type 分发到对应实现；执行结果（无论成败）统一回写任务的
/// last_run_at / last_status / last_message，驱动设置页的任务健康度展示。
/// "未配置"状态由各执行器通过 [`TaskOutcome::Unconfigured`] 上报。
pub async fn run_task_once(
    pool: &sqlx::SqlitePool,
    task: &AutomationTask,
) -> Result<String, String> {
    let outcome = match task.task_type.as_str() {
        "batch_extract" => run_batch_task(pool, task).await,
        // 报告执行器只需要 config：任务行与运行状态回写由本函数统一处理
        "daily_report" => report::run_report_task(pool, &task.config, report::ReportKind::Daily).await,
        "weekly_report" => {
            report::run_report_task(pool, &task.config, report::ReportKind::Weekly).await
        }
        // 周期报告任务：按自然周期汇总全部文章（不区分研究实体），
        // 与上面两个事件驱动的旧任务完全独立
        "period_report" => period::run_period_task(pool, &task.config).await,
        // 论点复盘：不发报表、不调模型，只判断"这一周有没有值得提醒的判断"。
        // 它自己决定发不发通知，因此下面那条通用「任务完成」回执对它关闭。
        "thesis_review" => review::remind::run_review_task(pool).await,
        other => TaskOutcome::Failed(format!("未知任务类型: {}", other)),
    };

    // 统一回写运行结果；回写失败不影响主流程（状态展示是尽力而为）
    let (status, message) = match &outcome {
        TaskOutcome::Success(m) => ("success", m.clone()),
        TaskOutcome::Unconfigured(m) => ("unconfigured", m.clone()),
        TaskOutcome::Failed(m) => ("failed", m.clone()),
    };
    let _ = AutomationTask::mark_run_result(pool, task.id, status, &message).await;

    // 后台回执：cron 触发的任务没人盯着窗口，任务结束无论成败都值得提醒一句。
    // 「未配置」刻意不发——配置缺失会在每个 cron 周期重复刷屏，
    // 这类引导信息留在任务健康度面板里看即可。
    // 通知内部自带三重门（窗口聚焦 / 开关关闭都会静默跳过），这里无需判断。
    //
    // ⚠ `thesis_review` 必须排除在这条通用回执之外：它自己决定发不发通知
    // （安静态时一条都不发）。若放它进来，每 7 天会先弹一条"任务完成：每周论点复盘"，
    // 再（或不）弹复盘提醒——安静态设计当场作废，而且这条噪音受系统通知总开关管，
    // 不受复盘子开关管，用户关不掉。这一处漏了不会报错，只会表现为"说好的安静呢"。
    if task.task_type != "thesis_review" {
        match &outcome {
            TaskOutcome::Success(m) => crate::notify::task_result(pool, &task.name, true, m).await,
            TaskOutcome::Failed(m) => crate::notify::task_result(pool, &task.name, false, m).await,
            TaskOutcome::Unconfigured(_) => {}
        }
    }

    match outcome {
        TaskOutcome::Success(m) => Ok(m),
        TaskOutcome::Unconfigured(m) | TaskOutcome::Failed(m) => Err(m),
    }
}

/// 执行批量提取任务
///
/// 从任务 config 解析 provider / min_score / batch_limit（缺项回退默认值）；
/// 提供商配置缺失归为 Unconfigured（引导用户先配置），提取报错归为 Failed。
async fn run_batch_task(pool: &sqlx::SqlitePool, task: &AutomationTask) -> TaskOutcome {
    let parsed: serde_json::Value =
        serde_json::from_str(&task.config).unwrap_or(serde_json::json!({}));
    let provider_id = parsed
        .get("provider")
        .and_then(|v| v.as_str())
        .unwrap_or("agnes");
    let min_score = parsed.get("min_score").and_then(|v| v.as_i64()).unwrap_or(40);
    let batch_limit = parsed
        .get("batch_limit")
        .and_then(|v| v.as_i64())
        .unwrap_or(50);

    // 提供商配置缺失属于"未配置"而非"失败"：引导信息直接告诉用户去哪里补配置
    let provider = match crate::ai::load_provider(pool, provider_id).await {
        Ok(p) => p,
        Err(_) => {
            return TaskOutcome::Unconfigured(format!(
                "需要配置 AI 提供商（{}）的 URL / Key / 模型，请在「设置 → AI」中完善",
                provider_id
            ));
        }
    };

    // 顺带清理超期未处置的待审事件：批量任务是唯一的定时入口，
    // 挂在这里过期才有人管。清理只标记不入库，失败只记日志不挡本轮抽取。
    if let Err(e) = staging::expire_stale(pool).await {
        eprintln!("[research] 清理超期待审事件失败: {e}");
    }

    match extract::extract_batch(pool, &provider, min_score, batch_limit).await {
        Ok((processed, events, staged, all_events)) => {
            // 事件预警（P0-D 强情感 + P1-F 实体规则）：把本批命中的事件推系统通知。
            // 两条预警共用三重门 + 子开关 + 进程内限频，内部各自按门槛筛选，
            // 直接调用即可，无需在此判断。进审核包的事件不在 `all_events` 里，
            // 所以不会为没审过的材料推预警。
            crate::notify::send_event_alert(pool, &all_events).await;
            crate::notify::send_rule_alerts(pool, &all_events).await;
            let staged_note = if staged > 0 {
                format!("，另有 {staged} 条进审核包待审")
            } else {
                String::new()
            };
            TaskOutcome::Success(format!(
                "处理 {} 篇文章，新增 {} 条事件{staged_note}（阈值 {}，模型 {}）",
                processed, events, min_score, provider.model
            ))
        }
        Err(e) => TaskOutcome::Failed(e),
    }
}
