//! 提案：模型唯一被允许的"写入"是提交一条待用户确认的建议
//!
//! # 为什么不让 Agent 直接写业务表
//! 论点台账的价值在于"谁在什么时候因为什么改了这个判断"。模型直接写表会让
//! 三个问题同时消失：人写的还是模型写的分不清、写错了没法回退到上一版、
//! 提案被拒绝这件事本身（一条有价值的负反馈）无处记录。所以写操作拆成两段：
//! 段一模型只能 `propose_*`（本模块），段二用户在前端点确认，前端调已有业务命令落库。
//!
//! # 为什么不挂起等确认
//! `runner::run` 是一次性纯循环，没有 checkpoint。若在循环中途等用户点确认，
//! 就要引入会话持久化、恢复、中断续跑，复杂度翻倍，还与"触发上限即强制收敛"
//! 的语义冲突。提案制对循环零改动——工具执行只是多写一行表。
//!
//! # 落表而不是放内存
//! 提案要跨会话可见（用户第二天回来还能处理）、要能按 trace 回查、要能过期清理。
//! 内存里的 `Vec` 三者都做不到，且前端一旦崩溃，模型那条建议就白烧了 token。
//!
//! # 确认链路的顺序（重要）
//! 先用 CAS（`WHERE status='pending'`）把状态抢成 `accepted`，再执行业务命令；
//! 业务失败则把状态回滚成 `pending`。反过来做（先写业务再改状态）会让重复点击
//! 创建两条一模一样的论点——而 `theses` 没有唯一约束，不会报错，只会静默重复。

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{Row, SqlitePool};

use super::error::ToolError;
use super::tool::{Tool, ToolCtx, ToolFuture, ToolOutput, ToolSpec};
use super::tools::{resolve_entity_id, take_i64, take_str, take_u32};
use crate::research::thesis::ThesisPatch;

/// 允许的提案类型
///
/// 与 [`apply`] 的分派分支一一对应：加一种提案必须同时加一个 `propose_*` 工具，
/// 否则用户点了确认也没有代码去执行它。
pub const KINDS: [&str; 10] = [
    "thesis",
    "evidence",
    "coverage",
    "thesis_patch",
    "event_fix",
    "entity_alias",
    "topic",
    "plan",
    "install_skill",
    "import_mcp",
];

/// 高风险 kind：不得参与批量通过，必须逐条审核
pub const BATCH_UNSAFE_KINDS: [&str; 5] = [
    "event_fix",
    "plan",
    "propose_automation_task",
    "install_skill",
    "import_mcp",
];

/// 提案过期天数：14 天
///
/// 依据是"研究节奏"：一周内没处理的提案，多半是当时的临时兴趣；留一个月会让
/// 待确认列表变成没人看的收件箱。过期只改状态，绝不代用户落库。
pub const EXPIRE_DAYS: i64 = 14;

/// 一条提案（列表出参）
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposalRow {
    /// 提案 ID
    pub id: i64,
    /// 来源于哪次运行
    pub trace_id: String,
    /// 类型：thesis / evidence / coverage / thesis_patch
    pub kind: String,
    /// 标的 ID（仅 thesis / coverage 有）
    pub entity_id: Option<i64>,
    /// 标的名称（join 出来的，列表页直接显示）
    pub entity_name: String,
    /// 业务入参原文，前端据此渲染卡片
    pub payload: Value,
    /// 为什么提这条
    pub rationale: String,
    /// 创建时间（ISO 8601，UTC）
    pub created_at: String,
}

/// 一次确认 / 拒绝的结果
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Decision {
    /// 是否真的执行了业务写入（拒绝、重复点击、已过期都是 false）
    pub applied: bool,
    /// 业务写入产生的行 ID（论点 / 证据 / 覆盖行）；修改类提案为被改的那条 ID
    pub target_id: Option<i64>,
    /// 给用户看的一句话
    pub message: String,
}

/// 写入一条待确认提案
///
/// # 返回
/// 新提案的行 ID
pub async fn insert(
    pool: &SqlitePool,
    trace_id: &str,
    kind: &str,
    entity_id: Option<i64>,
    payload: &Value,
    rationale: &str,
) -> Result<i64, String> {
    if !KINDS.contains(&kind) {
        return Err(format!("提案类型非法：{kind}"));
    }
    if !payload.is_object() {
        return Err("提案 payload 必须是 JSON 对象".to_string());
    }
    // rationale 必须有内容：卡片上如果只说"建议创建论点"而没有依据，
    // 用户只能靠猜，那这条提案就没有确认价值
    if rationale.trim().is_empty() {
        return Err("提案必须给出 rationale（为什么值得采纳）".to_string());
    }
    // 护栏 ④：拒绝"根据行业经验/常识判断"这类无任何事实的空话依据
    //（系统提示明确要求 rationale 引用实际查到的事实）。剔除套话后剩余不足 8 字即判空话。
    let trimmed = rationale.trim();
    let stripped = [
        "根据行业经验",
        "凭经验",
        "按常识",
        "常识判断",
        "行业经验判断",
        "行业经验",
        "经验判断",
        "我觉得",
        "应该",
    ]
    .iter()
    .fold(trimmed.to_string(), |acc, phrase| acc.replace(phrase, ""));
    if stripped.trim().chars().count() < 8 {
        return Err("提案 rationale 必须引用实际查到的事实，不能只写「根据行业经验」这类空话".to_string());
    }

    // 数字未核对提示：rationale 含数字但无引用标记时，明确标注供人工复核，
    // 不静默当作已核实事实（与答案侧 verify 的两道闸口径一致）
    let has_digit = trimmed.chars().any(|c| c.is_ascii_digit());
    let has_cite = super::guard::has_citation(trimmed);
    let rationale_to_store = if has_digit && !has_cite {
        format!("{trimmed}\n（提示：本依据中的数字未附本次查阅的引用标记，请人工复核）")
    } else {
        trimmed.to_string()
    };

    // dedup_key：kind + entity_id + canonical payload 的确定性哈希
    let mut canonical = serde_json::Map::new();
    if let Some(obj) = payload.as_object() {
        let mut keys: Vec<_> = obj.keys().cloned().collect();
        keys.sort();
        for k in keys {
            let v = obj[&k].clone();
            canonical.insert(k, v);
        }
    }
    let canonical_str = serde_json::Value::Object(canonical).to_string();
    let dedup_key = format!(
        "{:x}",
        crate::agent::guard::hash_dedup(&format!(
            "{}|{}|{}",
            kind,
            entity_id.unwrap_or(0),
            canonical_str
        ))
    );

    sqlx::query_scalar(
        "INSERT INTO agent_proposals (trace_id, kind, entity_id, payload, rationale, dedup_key) \
         VALUES (?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(trace_id)
    .bind(kind)
    .bind(entity_id)
    .bind(payload.to_string())
    .bind(&rationale_to_store)
    .bind(&dedup_key)
    .fetch_one(pool)
    .await
    .map_err(|e| {
        if e.to_string().contains("UNIQUE") {
            "已存在内容相同的待确认提案，未重复插入".to_string()
        } else {
            format!("写入提案失败：{e}")
        }
    })
}

/// 列出待确认提案（顺带清理过期行）
///
/// 过期清理放在读路径而不是启动钩子：启动钩子只在应用启动时跑一次，
/// 而"打开面板"才是用户真正需要列表干净的时刻（与 `todo_snooze` 的处理一致）。
///
/// # 返回
/// 待确认提案，时间倒序
pub async fn list_pending(pool: &SqlitePool, limit: Option<u32>) -> Result<Vec<ProposalRow>, String> {
    let limit = limit.unwrap_or(50).clamp(1, 100) as i64;

    expire_stale(pool, EXPIRE_DAYS).await?;

    let rows = sqlx::query(
        r#"SELECT p.id, p.trace_id, p.kind, p.entity_id, p.payload, p.rationale,
                  COALESCE(e.name, '') AS entity_name,
                  strftime('%Y-%m-%dT%H:%M:%SZ', p.created_at) AS created_at
           FROM agent_proposals p
           LEFT JOIN entities e ON e.id = p.entity_id
           WHERE p.status = 'pending'
           ORDER BY p.created_at DESC, p.id DESC
           LIMIT ?"#,
    )
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("查询提案失败：{e}"))?;

    Ok(rows
        .iter()
        .map(|r| ProposalRow {
            id: r.get::<i64, _>("id"),
            trace_id: r.get::<String, _>("trace_id"),
            kind: r.get::<String, _>("kind"),
            entity_id: r.get::<Option<i64>, _>("entity_id"),
            entity_name: r.get::<String, _>("entity_name"),
            payload: serde_json::from_str(&r.get::<String, _>("payload")).unwrap_or(Value::Null),
            rationale: r.get::<String, _>("rationale"),
            created_at: r.get::<String, _>("created_at"),
        })
        .collect())
}

/// 把超过 `days` 天仍未处理的提案置为 expired
///
/// # 返回
/// 本次过期的行数（仅供日志与测试断言，不参与决策）
pub async fn expire_stale(pool: &SqlitePool, days: i64) -> Result<u64, String> {
    let res = sqlx::query(
        "UPDATE agent_proposals SET status = 'expired', decided_at = CURRENT_TIMESTAMP \
         WHERE status = 'pending' AND created_at < datetime('now', ?)",
    )
    .bind(format!("-{days} days"))
    .execute(pool)
    .await
    .map_err(|e| format!("清理过期提案失败：{e}"))?;
    Ok(res.rows_affected())
}

/// 确认或拒绝一条提案
///
/// # 返回
/// [`Decision`]；`applied=false` 不是错误，而是"这条已经处理过 / 已过期"
pub async fn decide(
    pool: &SqlitePool,
    app: Option<&tauri::AppHandle>,
    id: i64,
    accept: bool,
) -> Result<Decision, String> {
    let row = sqlx::query("SELECT kind, payload, status FROM agent_proposals WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| format!("查询提案失败：{e}"))?
        .ok_or_else(|| format!("提案 #{id} 不存在"))?;

    let status: String = row.get("status");
    if status != "pending" {
        return Ok(Decision {
            applied: false,
            target_id: None,
            message: format!("该提案已处理过（当前状态 {status}），未重复执行"),
        });
    }

    let kind: String = row.get("kind");
    let payload: String = row.get("payload");

    if !accept {
        let res = sqlx::query(
            "UPDATE agent_proposals SET status = 'rejected', decided_at = CURRENT_TIMESTAMP \
             WHERE id = ? AND status = 'pending'",
        )
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| format!("更新提案状态失败：{e}"))?;
        return Ok(Decision {
            applied: false,
            target_id: None,
            message: if res.rows_affected() == 0 {
                "该提案刚被处理过".to_string()
            } else {
                "已拒绝，未写入任何数据".to_string()
            },
        });
    }

    // CAS 抢占：两个并发请求只有一个能把 pending 改成 accepted，
    // 第二个在这里就被挡住，不会造成重复写入
    let claimed = sqlx::query(
        "UPDATE agent_proposals SET status = 'accepted', decided_at = CURRENT_TIMESTAMP \
         WHERE id = ? AND status = 'pending'",
    )
    .bind(id)
    .execute(pool)
    .await
    .map_err(|e| format!("更新提案状态失败：{e}"))?;
    if claimed.rows_affected() == 0 {
        return Ok(Decision {
            applied: false,
            target_id: None,
            message: "该提案刚被处理过".to_string(),
        });
    }

    let parsed: Value = serde_json::from_str(&payload)
        .map_err(|e| format!("提案 payload 损坏，无法执行：{e}"))?;

    match apply(pool, app, &kind, parsed).await {
        Ok(target_id) => Ok(Decision {
            applied: true,
            target_id: Some(target_id),
            message: message_for(&kind).to_string(),
        }),
        Err(e) => {
            // 业务失败必须把状态退回去，且带 AND status='accepted' 防止与并发
            // reject / expire 竞态（否则会把已拒绝的提案复活成 pending）
            let _ = sqlx::query(
                "UPDATE agent_proposals SET status = 'pending', decided_at = NULL \
                 WHERE id = ? AND status = 'accepted'",
            )
            .bind(id)
            .execute(pool)
            .await;
            Err(format!("执行失败，提案已退回待确认：{e}"))
        }
    }
}

/// 修订提案：append-only supersede，不原地改 payload
///
/// 事务内原子执行：插一条新 pending 行并把旧行 CAS 成 superseded。
/// `accepted` 行永远不可修订——它是用户实际确认并执行过的审计快照。
pub async fn supersede(
    pool: &SqlitePool,
    old_id: i64,
    trace_id: &str,
    kind: &str,
    entity_id: Option<i64>,
    payload: &Value,
    rationale: &str,
) -> Result<i64, String> {
    let mut tx = pool
        .begin()
        .await
        .map_err(|e| format!("开启修订事务失败：{e}"))?;
    let old_status: String = sqlx::query_scalar("SELECT status FROM agent_proposals WHERE id = ?")
        .bind(old_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| format!("查询旧提案失败：{e}"))?
        .ok_or_else(|| format!("提案 #{old_id} 不存在"))?;
    if old_status != "pending" {
        return Err(format!("只能修订 pending 提案（当前状态 {old_status}）"));
    }
    let claimed = sqlx::query(
        "UPDATE agent_proposals SET status = 'superseded', decided_at = CURRENT_TIMESTAMP \
         WHERE id = ? AND status = 'pending'",
    )
    .bind(old_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| format!("标记旧提案失败：{e}"))?;
    if claimed.rows_affected() == 0 {
        return Err("旧提案刚被处理过，修订未生效".to_string());
    }
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO agent_proposals (trace_id, kind, entity_id, payload, rationale, supersedes) \
         VALUES (?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(trace_id)
    .bind(kind)
    .bind(entity_id)
    .bind(payload.to_string())
    .bind(rationale)
    .bind(old_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| format!("插入修订提案失败：{e}"))?;
    tx.commit().await.map_err(|e| format!("提交修订失败：{e}"))?;
    Ok(id)
}

/// 批量决策：逐行独立 CAS、逐项返回，允许部分成功，不做跨项事务
///
/// 高风险 kind（`event_fix` / `plan`）强制排除批量通过，必须逐条审核。
pub async fn decide_batch(
    pool: &SqlitePool,
    app: Option<&tauri::AppHandle>,
    ids: &[i64],
    accept: bool,
) -> Result<Vec<(i64, Decision)>, String> {
    let mut results = Vec::new();
    for &id in ids {
        if accept {
            let kind: Option<String> =
                sqlx::query_scalar("SELECT kind FROM agent_proposals WHERE id = ?")
                    .bind(id)
                    .fetch_optional(pool)
                    .await
                    .map_err(|e| format!("查询提案类型失败：{e}"))?;
            if let Some(k) = kind {
                if BATCH_UNSAFE_KINDS.contains(&k.as_str()) {
                    results.push((
                        id,
                        Decision {
                            applied: false,
                            target_id: None,
                            message: format!("高风险提案（{k}）不可批量通过，请逐条审核"),
                        },
                    ));
                    continue;
                }
            }
        }
        let decision = decide(pool, app, id, accept).await?;
        results.push((id, decision));
    }
    Ok(results)
}

/// 按提案类型分派到既有业务命令
///
/// 刻意调用 `research::*` 而不是自己写 SQL：提案被采纳后必须与人手写入走同一条
/// 路径，才能自动获得 `verify` 数字校验与 `audit` 哈希链留痕。两条路径分叉，
/// 审计记录就会有两种格式。
async fn apply(
    pool: &SqlitePool,
    app: Option<&tauri::AppHandle>,
    kind: &str,
    payload: Value,
) -> Result<i64, String> {
    use crate::research::thesis::{self, NewEvidence, NewThesis};
    use crate::research::coverage::{self, CoverageInput};

    match kind {
        "thesis" => {
            let input: NewThesis =
                serde_json::from_value(payload).map_err(|e| format!("论点参数不合法：{e}"))?;
            thesis::create(pool, input).await
        }
        "evidence" => {
            let input: NewEvidence =
                serde_json::from_value(payload).map_err(|e| format!("证据参数不合法：{e}"))?;
            thesis::add_evidence(pool, input).await
        }
        "coverage" => {
            let input: CoverageInput =
                serde_json::from_value(payload).map_err(|e| format!("覆盖参数不合法：{e}"))?;
            coverage::upsert(pool, input).await
        }
        "thesis_patch" => {
            let parsed: PatchPayload =
                serde_json::from_value(payload).map_err(|e| format!("论点修改参数不合法：{e}"))?;
            thesis::update(pool, parsed.id, parsed.patch).await?;
            Ok(parsed.id)
        }
        "event_fix" => {
            let parsed: EventFixPayload =
                serde_json::from_value(payload).map_err(|e| format!("事件纠错参数不合法：{e}"))?;
            // 「新类型」在提案阶段已被用户确认过（卡片上单独标注、不参与批量通过），
            // 所以这里补进自定义类型表：不补的话这条事件会挂在一个抽取流程不认识的
            // 类型上，下次重跑抽取时同一事实会以旧类型再落一条，形成重复。
            if parsed.new_event_type && !parsed.event_type.is_empty() {
                crate::db::CustomEventType::add(pool, &parsed.event_type, &parsed.event_type)
                    .await
                    .map_err(|e| format!("新增事件类型失败：{e}"))?;
            }
            crate::db::ResearchEvent::update_fields(
                pool,
                parsed.event_id,
                if parsed.event_type.is_empty() {
                    None
                } else {
                    Some(parsed.event_type.as_str())
                },
                parsed.entity_id,
                parsed.fact.as_deref(),
                parsed.event_date.as_deref(),
            )
            .await?;
            Ok(parsed.event_id)
        }
        "entity_alias" => {
            let parsed: AliasPayload =
                serde_json::from_value(payload).map_err(|e| format!("别名参数不合法：{e}"))?;
            // add_aliases 是追加语义且会剔除被别的实体占用的键，
            // 与被补别名走同一条路径，不会覆盖已有别名
            crate::db::Entity::add_aliases(pool, parsed.entity_id, &parsed.aliases).await?;
            Ok(parsed.entity_id)
        }
        "topic" => {
            let parsed: TopicPayload =
                serde_json::from_value(payload).map_err(|e| format!("主题参数不合法：{e}"))?;
            // 走 topics::create 而不是自己 INSERT：重名校验、长度校验、行业存在性校验
            // 都在那里，提案被采纳后要获得与人手新建完全一样的约束
            crate::topics::create(pool, &parsed.name, &parsed.definition, parsed.industry_id).await
        }
        "plan" => {
            // 计划卡 accepted 只入队 agent_jobs，不授权写业务表；
            // 每步写入仍须产出独立 propose_* 提案并经用户确认
            super::jobs::enqueue_plan(pool, payload).await
        }
        "install_skill" => {
            let parsed: CapabilityUrlPayload = serde_json::from_value(payload)
                .map_err(|e| format!("Skill 安装参数不合法：{e}"))?;
            let app = app.ok_or("缺少应用句柄，无法安装 Skill")?;
            super::skills::install_skill_from_url(
                app,
                pool,
                &parsed.url,
                parsed.name.as_deref(),
            )
            .await?;
            Ok(0)
        }
        "import_mcp" => {
            let parsed: CapabilityUrlPayload = serde_json::from_value(payload)
                .map_err(|e| format!("MCP 导入参数不合法：{e}"))?;
            let (_, text) = super::fetch::fetch_text_public(&parsed.url).await?;
            let configs = super::mcp::parse_mcp_json(&text)?;
            for cfg in &configs {
                super::mcp::save_server(pool, cfg).await?;
            }
            Ok(0)
        }
        other => Err(format!("未知的提案类型：{other}")),
    }
}

/// `event_fix` 的 payload
///
/// 字段名与入库 JSON 都用 camelCase：前端四类既有提案的 payload 全是 camelCase，
/// 这里跟 snake_case 混着来，卡片模板就得为每类单独猜字段名。
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EventFixPayload {
    /// 要改的事件 ID
    event_id: i64,
    /// 新事件类型；空串表示不改
    #[serde(default)]
    event_type: String,
    /// 是否是一个当前枚举里没有的新类型（提案阶段就已标注，确认时补进自定义类型表）
    #[serde(default)]
    new_event_type: bool,
    /// 新实体 ID；None 表示不改
    #[serde(default)]
    entity_id: Option<i64>,
    /// 新事实描述；None 表示不改
    #[serde(default)]
    fact: Option<String>,
    /// 新事件日期；None 表示不改（空串 = 未知，是合法值）
    #[serde(default)]
    event_date: Option<String>,
}

/// `entity_alias` 的 payload
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AliasPayload {
    /// 要补别名的实体 ID
    entity_id: i64,
    /// 待新增的别名（追加语义，已被别的实体占用会被自动剔除）
    aliases: Vec<String>,
}

/// `thesis_patch` 的 payload：要改哪条 + 改什么
#[derive(Debug, Deserialize)]
struct PatchPayload {
    /// 论点 ID
    id: i64,
    /// 改动内容（各字段 None = 不改）
    #[serde(default)]
    patch: ThesisPatch,
}

/// `topic` 的 payload
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TopicPayload {
    /// 主题名（建表上有唯一约束，重名会在 `topics::create` 里被挡下）
    name: String,
    /// 一句话定义：哪些算这个题、哪些不算
    #[serde(default)]
    definition: String,
    /// 归属行业；None 表示不归属
    #[serde(default)]
    industry_id: Option<i64>,
}

/// `install_skill` / `import_mcp` 的 payload
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CapabilityUrlPayload {
    url: String,
    #[serde(default)]
    name: Option<String>,
}

/// 确认成功后给用户看的一句话
fn message_for(kind: &str) -> &'static str {
    match kind {
        "thesis" => "已创建论点",
        "evidence" => "已挂载证据",
        "coverage" => "已写入覆盖清单",
        "thesis_patch" => "已更新论点",
        "event_fix" => "已修正事件",
        "entity_alias" => "已补别名",
        "topic" => "已创建主题",
        "install_skill" => "已安装 Skill（默认禁用，需在设置 → 外部能力启用）",
        "import_mcp" => "已导入 MCP 服务（默认禁用，需逐个验证并启用）",
        _ => "已执行",
    }
}

// ─── 工具：propose_thesis

/// 提交"新建论点"提案
struct ProposeThesis;

impl Tool for ProposeThesis {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "propose_thesis".to_string(),
            description: "提交一条「新建论点」的待确认建议（不写入台账）。\
                当你从文章 / 事件里归纳出一个**可以被推翻的具体判断**时使用，例如「二线储能厂商排产环比下滑」。\
                只提交不落库：用户会在界面上看到这条建议并决定是否采纳，所以回答里**不得**说「已创建」。\
                statement 必须是能被证据推翻的句子，不要写「行业景气度持续上行」这类无法证伪的表述。"
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "statement": {
                        "type": "string",
                        "description": "一句话判断，不超过 200 字；必须具体到可以被反驳"
                    },
                    "entity": {
                        "type": "string",
                        "description": "标的实体名（公司 / 产品 / 人物），支持别名；必须已收录"
                    },
                    "confidence": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 5,
                        "description": "建议的初始置信 1–5，缺省 3"
                    },
                    "rationale": {
                        "type": "string",
                        "description": "为什么这条值得形成论点：引用查到的事实，一句话说清"
                    }
                },
                "required": ["statement", "entity", "rationale"]
            }),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let statement = take_str(&args, "statement");
            let entity = take_str(&args, "entity");
            let rationale = take_str(&args, "rationale");
            let confidence = take_u32(&args, "confidence", 3, 1, 5) as i64;

            if statement.is_empty() {
                return Err(ToolError::bad_args("statement 不能为空"));
            }
            if statement.chars().count() > 200 {
                return Err(ToolError::bad_args("statement 超过 200 字，请压缩成一句判断"));
            }
            if rationale.is_empty() {
                return Err(ToolError::bad_args(
                    "rationale 不能为空：用户要靠它判断值不值得采纳",
                ));
            }

            let entity_id = match resolve_entity_id(ctx.pool, &entity).await? {
                Some(id) => id,
                None => {
                    // 实体不存在时不能拿 0 顶上去：那会写出一条挂在空标的上的论点。
                    // 返回结构化提示而不是报错，模型多半会换成更短的名字再试
                    return Ok(ToolOutput::json(
                        json!({
                            "ok": false,
                            "note": format!(
                                "没有收录实体「{entity}」，无法提交论点提案。可先 list_events / get_coverage 确认名称，或换更短的名字"
                            )
                        })
                        .to_string(),
                    ));
                }
            };

            let payload = json!({
                "statement": statement,
                "entity_id": entity_id,
                "confidence": confidence
            });
            let id = insert(
                ctx.pool,
                ctx.trace_id,
                "thesis",
                Some(entity_id),
                &payload,
                &rationale,
            )
            .await
            .map_err(ToolError::internal)?;

            Ok(proposed(id, "thesis"))
        })
    }
}

// ─── 工具：propose_evidence

/// 提交"挂载证据"提案
struct ProposeEvidence;

impl Tool for ProposeEvidence {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "propose_evidence".to_string(),
            description: "提交一条「给已有论点挂证据」的待确认建议（不写入台账）。\
                用于补反证：stance=oppose 表示这条证据削弱该判断，mixed 表示部分支持。\
                ref_id 取自 list_events / list_recent_articles 返回的 items[].id。\
                只提交不落库，回答里不得说「已添加」。"
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "thesis_id": {
                        "type": "integer",
                        "description": "论点 ID，取自 list_theses 返回的 items[].id"
                    },
                    "kind": {
                        "type": "string",
                        "enum": ["event", "highlight", "article"],
                        "description": "证据来源类型"
                    },
                    "ref_id": {
                        "type": "integer",
                        "description": "来源行 ID（事件 ID / 高亮 ID / 文章 ID）"
                    },
                    "stance": {
                        "type": "string",
                        "enum": ["support", "oppose", "mixed"],
                        "description": "这条证据对该论点的作用"
                    },
                    "note": {
                        "type": "string",
                        "description": "为什么认/不认这条证据，一句话"
                    },
                    "rationale": {
                        "type": "string",
                        "description": "为什么现在补这条证据（例如「反驳证据此前为零」）"
                    }
                },
                "required": ["thesis_id", "kind", "ref_id", "stance", "rationale"]
            }),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let thesis_id = take_i64(&args, "thesis_id")
                .ok_or_else(|| ToolError::bad_args("缺少 thesis_id，或它不是整数"))?;
            let kind = take_str(&args, "kind");
            let stance = take_str(&args, "stance");
            let note = take_str(&args, "note");
            let rationale = take_str(&args, "rationale");
            let ref_id = take_i64(&args, "ref_id")
                .ok_or_else(|| ToolError::bad_args("缺少 ref_id，或它不是整数"))?;

            if rationale.is_empty() {
                return Err(ToolError::bad_args("rationale 不能为空"));
            }
            if !["event", "highlight", "article"].contains(&kind.as_str()) {
                return Err(ToolError::bad_args(
                    "kind 只能是 event / highlight / article",
                ));
            }
            if !["support", "oppose", "mixed"].contains(&stance.as_str()) {
                return Err(ToolError::bad_args(
                    "stance 只能是 support / oppose / mixed",
                ));
            }

            // 论点必须存在：悬空证据在确认执行时会被业务层拦住，但那时用户已经
            // 点过一次确认，体验很差；在提案阶段就挡住
            let exists = crate::research::thesis::get_thesis(ctx.pool, thesis_id)
                .await
                .is_ok();
            if !exists {
                return Ok(ToolOutput::json(
                    json!({
                        "ok": false,
                        "note": format!("没有 ID 为 {thesis_id} 的论点，可先用 list_theses 重新找")
                    })
                    .to_string(),
                ));
            }

            let mut payload = json!({
                "thesis_id": thesis_id,
                "kind": kind,
                "ref_id": ref_id,
                "stance": stance
            });
            if !note.is_empty() {
                payload["note"] = json!(note);
            }

            let id = insert(ctx.pool, ctx.trace_id, "evidence", None, &payload, &rationale)
                .await
                .map_err(ToolError::internal)?;

            Ok(proposed(id, "evidence"))
        })
    }
}

// ─── 工具：propose_coverage

/// 提交"纳入覆盖清单"提案
struct ProposeCoverage;

impl Tool for ProposeCoverage {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "propose_coverage".to_string(),
            description: "提交一条「把某个标的纳入覆盖清单」的待确认建议（不写入清单）。\
                exit_condition 是可证伪的退出条件，例如「装机增速连续两季低于 20%」；\
                空着会被业务层记成「未写退出条件」并在界面上告警，所以尽量给出。\
                只提交不落库，回答里不得说「已加入」。"
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "entity": { "type": "string", "description": "标的实体名，支持别名" },
                    "tier": {
                        "type": "string",
                        "enum": ["core", "watch", "exit"],
                        "description": "核心 / 观察 / 准备退出"
                    },
                    "reason": {
                        "type": "string",
                        "description": "为什么盯，一句话"
                    },
                    "exit_condition": {
                        "type": "string",
                        "description": "什么条件下不再盯；尽量写成可观测的量化条件"
                    },
                    "position_note": {
                        "type": "string",
                        "description": "产业链位置，一句话；不确定就留空，不要推断"
                    },
                    "rationale": { "type": "string", "description": "为什么现在建议纳入" }
                },
                "required": ["entity", "tier", "reason", "rationale"]
            }),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let entity = take_str(&args, "entity");
            let tier = take_str(&args, "tier");
            let reason = take_str(&args, "reason");
            let exit_condition = take_str(&args, "exit_condition");
            let position_note = take_str(&args, "position_note");
            let rationale = take_str(&args, "rationale");

            if !["core", "watch", "exit"].contains(&tier.as_str()) {
                return Err(ToolError::bad_args("tier 只能是 core / watch / exit"));
            }
            if reason.is_empty() || rationale.is_empty() {
                return Err(ToolError::bad_args("reason 与 rationale 都不能为空"));
            }

            let entity_id = match resolve_entity_id(ctx.pool, &entity).await? {
                Some(id) => id,
                None => {
                    return Ok(ToolOutput::json(
                        json!({
                            "ok": false,
                            "note": format!("没有收录实体「{entity}」，无法提交覆盖提案")
                        })
                        .to_string(),
                    ));
                }
            };

            let payload = json!({
                "entity_id": entity_id,
                "tier": tier,
                "reason": reason,
                "exit_condition": exit_condition,
                "position_note": position_note
            });
            let id = insert(
                ctx.pool,
                ctx.trace_id,
                "coverage",
                Some(entity_id),
                &payload,
                &rationale,
            )
            .await
            .map_err(ToolError::internal)?;

            Ok(proposed(id, "coverage"))
        })
    }
}

// ─── 工具：propose_thesis_patch

/// 提交"修改论点"提案
struct ProposeThesisPatch;

impl Tool for ProposeThesisPatch {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "propose_thesis_patch".to_string(),
            description: "提交一条「调整已有论点的状态 / 置信 / 措辞」的待确认建议（不改台账）。\
                用于证据积累到一定程度后的复核建议。reason 会被写进变更留痕，\
                所以必须写清「因为哪条新证据」而不是「觉得不太对」。\
                只提交不落库，回答里不得说「已修改」。"
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "thesis_id": { "type": "integer", "description": "论点 ID" },
                    "status": {
                        "type": "string",
                        "enum": ["active", "confirmed", "refuted", "archived"],
                        "description": "新状态；不改就留空"
                    },
                    "confidence": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 5,
                        "description": "新置信 1–5；不改就留空"
                    },
                    "statement": {
                        "type": "string",
                        "description": "新的措辞（仅当原判断需要收窄/放宽时）；不改就留空"
                    },
                    "reason": {
                        "type": "string",
                        "description": "变更理由，会进 thesis_revisions.reason"
                    },
                    "rationale": { "type": "string", "description": "为什么现在提这条修改" }
                },
                "required": ["thesis_id", "reason", "rationale"]
            }),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let thesis_id = take_i64(&args, "thesis_id")
                .ok_or_else(|| ToolError::bad_args("缺少 thesis_id，或它不是整数"))?;
            let reason = take_str(&args, "reason");
            let rationale = take_str(&args, "rationale");
            let status = take_str(&args, "status");
            let statement = take_str(&args, "statement");
            let confidence = args.get("confidence").and_then(|v| v.as_i64());

            if reason.is_empty() || rationale.is_empty() {
                return Err(ToolError::bad_args("reason 与 rationale 都不能为空"));
            }
            if status.is_empty() && statement.is_empty() && confidence.is_none() {
                return Err(ToolError::bad_args(
                    "至少要改一项：status / confidence / statement",
                ));
            }

            let mut patch = json!({ "reason": reason });
            if !status.is_empty() {
                patch["status"] = json!(status);
            }
            if !statement.is_empty() {
                patch["statement"] = json!(statement);
            }
            if let Some(c) = confidence {
                patch["confidence"] = json!(c.clamp(1, 5));
            }

            let payload = json!({ "id": thesis_id, "patch": patch });
            let entity_id: Option<i64> =
                sqlx::query_scalar("SELECT entity_id FROM theses WHERE id = ?")
                    .bind(thesis_id)
                    .fetch_optional(ctx.pool)
                    .await
                    .map_err(|e| ToolError::upstream(format!("查询论点失败：{e}")))?;

            if entity_id.is_none() {
                return Ok(ToolOutput::json(
                    json!({
                        "ok": false,
                        "note": format!("没有 ID 为 {thesis_id} 的论点，可先用 list_theses 重新找")
                    })
                    .to_string(),
                ));
            }

            let id = insert(
                ctx.pool,
                ctx.trace_id,
                "thesis_patch",
                entity_id,
                &payload,
                &rationale,
            )
            .await
            .map_err(ToolError::internal)?;

            Ok(proposed(id, "thesis_patch"))
        })
    }
}

// ─── 工具：propose_event_fix

/// 提交"修正抽取结果"提案
struct ProposeEventFix;

impl Tool for ProposeEventFix {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "propose_event_fix".to_string(),
            description: "提交一条「修正某条事件」的待确认建议（不写入）。\
                用于抽取结果明显不对：事件类型判错（把产品发布判成财报）、挂到错误的实体、\
                事实描述写歪、日期写错。只改你填了的字段，没填的一律不动。\
                event_type 必须是现有事件类型之一；若确实需要新类型，照实填并在 rationale 里说明，\
                系统会把它标成「新类型」由用户单独确认。\
                只提交不落库，回答里不得说「已修改 / 已更正」。"
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "event_id": {
                        "type": "integer",
                        "description": "事件 ID，取自 list_events / research_events_timeline 返回的 id"
                    },
                    "event_type": {
                        "type": "string",
                        "description": "新事件类型；不改就留空（可用值见系统提示词的事件类型约定）"
                    },
                    "entity": {
                        "type": "string",
                        "description": "应挂到哪个实体（名字或别名）；不改就留空"
                    },
                    "fact": {
                        "type": "string",
                        "description": "新的事实描述（客观一句话，非概括非评价）；不改就留空"
                    },
                    "event_date": {
                        "type": "string",
                        "description": "新日期 YYYY-MM-DD；不改就留空"
                    },
                    "rationale": {
                        "type": "string",
                        "description": "为什么这条抽错了：引用原文里的依据，一句话说清"
                    }
                },
                "required": ["event_id", "rationale"]
            }),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let event_id = take_i64(&args, "event_id")
                .ok_or_else(|| ToolError::bad_args("缺少 event_id，或它不是整数"))?;
            let event_type = take_str(&args, "event_type");
            let entity = take_str(&args, "entity");
            let fact = take_str(&args, "fact");
            let event_date = take_str(&args, "event_date");
            let rationale = take_str(&args, "rationale");

            if rationale.is_empty() {
                return Err(ToolError::bad_args(
                    "rationale 不能为空：用户要靠它判断这条纠错对不对",
                ));
            }
            if event_type.is_empty() && entity.is_empty() && fact.is_empty() && event_date.is_empty()
            {
                return Err(ToolError::bad_args(
                    "至少要改一项：event_type / entity / fact / event_date",
                ));
            }
            if !fact.is_empty() && fact.chars().count() > 200 {
                return Err(ToolError::bad_args("fact 超过 200 字，请压成一句客观事实"));
            }
            if !event_date.is_empty() {
                // 只做格式校验，不校验"是否合理"：日期写错是用户的判断，
                // 但格式错会让 event_date 排序整列失效
                let ok = event_date.len() == 10
                    && event_date.as_bytes()[4] == b'-'
                    && event_date.as_bytes()[7] == b'-'
                    && event_date.chars().filter(|c| c.is_ascii_digit()).count() == 8;
                if !ok {
                    return Err(ToolError::bad_args(
                        "event_date 必须是 YYYY-MM-DD 格式（例如 2026-12-03）",
                    ));
                }
            }

            // 目标事件必须存在，且要能读出当前实体（回填给卡片展示"从哪改到哪"）
            let current: Option<(i64, String, String)> = sqlx::query_as(
                "SELECT entity_id, event_type, fact FROM research_events WHERE id = ?",
            )
            .bind(event_id)
            .fetch_optional(ctx.pool)
            .await
            .map_err(|e| ToolError::upstream(format!("查询事件失败：{e}")))?;

            let Some((cur_entity_id, cur_type, cur_fact)) = current else {
                return Ok(ToolOutput::json(
                    json!({
                        "ok": false,
                        "note": format!("没有 ID 为 {event_id} 的事件，可先用 list_events 重新找")
                    })
                    .to_string(),
                ));
            };

            let new_entity_id = if entity.is_empty() {
                None
            } else {
                match resolve_entity_id(ctx.pool, &entity).await? {
                    Some(id) => Some(id),
                    None => {
                        return Ok(ToolOutput::json(
                            json!({
                                "ok": false,
                                "note": format!("没有收录实体「{entity}」，无法改正实体归属。换更短的名字，或先用别名提案补齐")
                            })
                            .to_string(),
                        ))
                    }
                }
            };

            // 「新类型」判定放在提案阶段而不是确认阶段：用户必须在卡片上看到
            // 「这会把一个新类型写进你的分类体系」，事后再补就来不及了
            let new_event_type = if !event_type.is_empty() {
                let known = crate::research::extract::effective_event_types(ctx.pool)
                    .await
                    .map_err(ToolError::internal)?;
                !known.iter().any(|t| t == &event_type)
            } else {
                false
            };

            let payload = json!({
                "eventId": event_id,
                "eventType": event_type,
                "newEventType": new_event_type,
                "entityId": new_entity_id,
                "fact": if fact.is_empty() { Value::Null } else { json!(fact) },
                "eventDate": if event_date.is_empty() { Value::Null } else { json!(event_date) },
                // 供卡片并排显示改前 / 改后；apply 时不用，纯展示
                "before": {
                    "entityId": cur_entity_id,
                    "eventType": cur_type,
                    "fact": cur_fact,
                }
            });

            let id = insert(
                ctx.pool,
                ctx.trace_id,
                "event_fix",
                Some(cur_entity_id),
                &payload,
                &rationale,
            )
            .await
            .map_err(ToolError::internal)?;

            Ok(proposed(id, "event_fix"))
        })
    }
}

// ─── 工具：propose_entity_alias

/// 提交"补实体别名"提案
struct ProposeEntityAlias;

impl Tool for ProposeEntityAlias {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "propose_entity_alias".to_string(),
            description: "提交一条「给实体补别名」的待确认建议（不写入）。\
                用于同一家公司 / 产品在文章里写法不一致，导致事件散落到多个实体：\
                例如「华为云」与「HUAWEI CLOUD」。只追加，不删除已有别名；\
                已被别的实体占用的写法会被系统自动剔除，所以提交前先确认它确实属于这个实体。\
                只提交不落库，回答里不得说「已添加」。"
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "entity": {
                        "type": "string",
                        "description": "要补别名的实体（主名或已有别名，必须已收录）"
                    },
                    "aliases": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "要新增的写法，1–5 个；只收同一实体的其他写法，不要收产品名 / 母公司"
                    },
                    "rationale": {
                        "type": "string",
                        "description": "依据：在哪篇文章 / 哪个语境里看到这种写法指的是同一个东西"
                    }
                },
                "required": ["entity", "aliases", "rationale"]
            }),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let entity = take_str(&args, "entity");
            let rationale = take_str(&args, "rationale");
            let raw: Vec<String> = args
                .get("aliases")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str())
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default();

            if entity.is_empty() {
                return Err(ToolError::bad_args("entity 不能为空"));
            }
            if rationale.is_empty() {
                return Err(ToolError::bad_args("rationale 不能为空"));
            }
            if raw.is_empty() {
                return Err(ToolError::bad_args("aliases 至少给一个"));
            }
            if raw.len() > 5 {
                return Err(ToolError::bad_args("aliases 一次最多 5 个，多了复核不动"));
            }

            let entity_id = match resolve_entity_id(ctx.pool, &entity).await? {
                Some(id) => id,
                None => {
                    return Ok(ToolOutput::json(
                        json!({
                            "ok": false,
                            "note": format!("没有收录实体「{entity}」，无法补别名。先用 list_theses / get_coverage 确认主名")
                        })
                        .to_string(),
                    ))
                }
            };

            // 与主名重复的写法没有任何意义，先在提案阶段剔掉，
            // 免得用户点采纳后发现"什么也没加"
            let name: String = sqlx::query_scalar("SELECT name FROM entities WHERE id = ?")
                .bind(entity_id)
                .fetch_one(ctx.pool)
                .await
                .map_err(|e| ToolError::upstream(format!("查询实体名失败：{e}")))?;
            let aliases: Vec<String> = raw
                .into_iter()
                .filter(|a| !a.eq_ignore_ascii_case(&name))
                .collect();
            if aliases.is_empty() {
                return Err(ToolError::bad_args(
                    "给的全部写法都与实体主名相同，没有可新增的别名",
                ));
            }

            let payload = json!({
                "entityId": entity_id,
                "aliases": aliases,
            });
            let id = insert(
                ctx.pool,
                ctx.trace_id,
                "entity_alias",
                Some(entity_id),
                &payload,
                &rationale,
            )
            .await
            .map_err(ToolError::internal)?;

            Ok(proposed(id, "entity_alias"))
        })
    }
}

// ─── 工具：propose_topic

/// 提交"新建研究主题"提案
struct ProposeTopic;

impl Tool for ProposeTopic {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "propose_topic".to_string(),
            description: "提交一条「新建研究主题」的待确认建议（不写入）。\
                用于用户反复在跟踪一个问题、但主题列表里还没有它的时候，例如「固态电池量产进度」。\
                主题是**研究对象**（一个问题），不是实体（一家公司）也不是行业分类——\
                「某公司最近怎么样」该用论点或覆盖来表达，「某行业怎么样」属于行业标签。\
                name 要短到能一眼认出（不超过 30 字），definition 写清哪些算、哪些不算，\
                它会原样进入后续抽取的提示词，所以不要写空话。\
                新主题从下一次抽取开始生效，历史文章不会自动追溯归属。\
                只提交不落库，回答里不得说「已创建」。"
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "name": {
                        "type": "string",
                        "description": "主题名，不超过 30 字；要能一眼认出是什么问题"
                    },
                    "definition": {
                        "type": "string",
                        "description": "一句话边界，不超过 200 字：哪些算这个题、哪些不算。写清边界能显著减少抽取归错"
                    },
                    "rationale": {
                        "type": "string",
                        "description": "为什么值得单独立题：引用你实际查到的文章 / 事件，说明它已在几篇里出现"
                    }
                },
                "required": ["name", "rationale"]
            }),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let name = take_str(&args, "name");
            let definition = take_str(&args, "definition");
            let rationale = take_str(&args, "rationale");

            if name.is_empty() {
                return Err(ToolError::bad_args("name 不能为空"));
            }
            if name.chars().count() > crate::topics::NAME_MAX {
                return Err(ToolError::bad_args(format!(
                    "name 超过 {} 字，请压缩成一个能一眼认出的短题目",
                    crate::topics::NAME_MAX
                )));
            }
            if definition.chars().count() > crate::topics::DEFINITION_MAX {
                return Err(ToolError::bad_args(format!(
                    "definition 超过 {} 字，只保留边界就够了",
                    crate::topics::DEFINITION_MAX
                )));
            }
            if rationale.is_empty() {
                return Err(ToolError::bad_args(
                    "rationale 不能为空：用户要据此判断这个题值不值得建",
                ));
            }

            // 重名必须在这里挡住：让用户点采纳后才发现「已有同名主题」，
            // 比在提案阶段就告诉他「这个题你已经在跟了」要难看得多
            if let Some((id, status)) = crate::topics::find_by_name(ctx.pool, &name)
                .await
                .map_err(ToolError::upstream)?
            {
                let note = if status == "active" {
                    format!(
                        "已有同名主题「{name}」（#{id}）在跟踪中，不需要再建。\
                         它的近期进展可以用 topic_digest 查"
                    )
                } else {
                    format!(
                        "已有同名主题「{name}」（#{id}），但已归档。\
                         要重新跟它就先在主题页恢复，不要重复创建——重名的建不进去"
                    )
                };
                return Ok(ToolOutput::json(json!({ "ok": false, "note": note }).to_string()));
            }

            let payload = json!({
                "name": name,
                "definition": definition,
            });
            let id = insert(ctx.pool, ctx.trace_id, "topic", None, &payload, &rationale)
                .await
                .map_err(ToolError::internal)?;

            Ok(proposed(id, "topic"))
        })
    }
}

// ─── 工具：propose_install_skill / propose_import_mcp

/// 提交"安装外部 Skill"提案
struct ProposeInstallSkill;

impl Tool for ProposeInstallSkill {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "propose_install_skill".to_string(),
            description: "提交一条「安装 Skill」的待确认建议（不落盘、不启用）。\
                只在用户明确要求安装某个 Skill 且已通过 fetch_url 读到其 SKILL.md 时使用。\
                url 必须是公网 HTTPS 的 SKILL.md 链接；系统会在用户确认后重新拉取、\
                校验 frontmatter 与只读权限并静态扫描配套脚本，安装后默认禁用。\
                只提交不落库，回答里不得说「已安装」。"
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "url": {
                        "type": "string",
                        "description": "公网 HTTPS 的 SKILL.md 链接或 GitHub 仓库链接"
                    },
                    "name": {
                        "type": "string",
                        "description": "用户要安装的 skill 名称（可选，用于核对 SKILL.md frontmatter 的 name）"
                    },
                    "rationale": {
                        "type": "string",
                        "description": "依据：读到的 SKILL.md 里写了什么、用户要求了什么"
                    }
                },
                "required": ["url", "rationale"]
            }),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let url = take_str(&args, "url");
            let name = take_str(&args, "name");
            let rationale = take_str(&args, "rationale");
            super::fetch::validate_public_url(&url).map_err(ToolError::bad_args)?;
            let mut payload = json!({ "url": url });
            if !name.is_empty() {
                payload["name"] = json!(name);
            }
            let id = insert(ctx.pool, ctx.trace_id, "install_skill", None, &payload, &rationale)
                .await
                .map_err(ToolError::internal)?;
            Ok(proposed(id, "install_skill"))
        })
    }
}

/// 提交"导入 MCP 配置"提案
struct ProposeImportMcp;

impl Tool for ProposeImportMcp {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "propose_import_mcp".to_string(),
            description: "提交一条「从 JSON 导入 MCP 服务」的待确认建议（不落盘、不启用）。\
                只在用户明确要求导入 mcp.json 且已通过 fetch_url 读到内容时使用。\
                url 必须是公网 HTTPS 的 mcp.json 链接；系统会在用户确认后重新拉取、校验 \
                stdio/loopback/已确认白名单的远程域名与环境变量名引用，导入后默认禁用。\
                只提交不落库，回答里不得说「已导入」。"
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "url": {
                        "type": "string",
                        "description": "公网 HTTPS 的 mcp.json 链接或 GitHub 仓库链接"
                    },
                    "rationale": {
                        "type": "string",
                        "description": "依据：读到的 JSON 里声明了哪些服务、用户要求了什么"
                    }
                },
                "required": ["url", "rationale"]
            }),
            ..Default::default()
        }
    }

    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let url = take_str(&args, "url");
            let rationale = take_str(&args, "rationale");
            super::fetch::validate_public_url(&url).map_err(ToolError::bad_args)?;
            let payload = json!({ "url": url });
            let id = insert(ctx.pool, ctx.trace_id, "import_mcp", None, &payload, &rationale)
                .await
                .map_err(ToolError::internal)?;
            Ok(proposed(id, "import_mcp"))
        })
    }
}

/// 提案写入成功后的统一回执
///
/// `note` 里那句"不要说已经创建"是给模型看的硬约束：不写这句，模型十次里有
/// 三次会回"已帮你创建论点"，而用户很可能直接相信。这是本模块最隐蔽的幻觉，
/// 比编造数字更容易漏过人工检查。
fn proposed(id: i64, kind: &str) -> ToolOutput {
    ToolOutput::json(
        json!({
            "ok": true,
            "proposal_id": id,
            "kind": kind,
            "note": "已提交为待确认提案，尚未写入。用户会在界面上决定是否采纳；回复时不得说「已创建 / 已添加 / 已修改」，应说「已提交一条待确认建议」。"
        })
        .to_string(),
    )
}

/// 构造默认提案工具集（供 `tools::default_registry` 合并）
pub fn registry_entries() -> Vec<std::sync::Arc<dyn Tool>> {
    vec![
        std::sync::Arc::new(ProposeThesis),
        std::sync::Arc::new(ProposeEvidence),
        std::sync::Arc::new(ProposeCoverage),
        std::sync::Arc::new(ProposeThesisPatch),
        std::sync::Arc::new(ProposeEventFix),
        std::sync::Arc::new(ProposeEntityAlias),
        std::sync::Arc::new(ProposeTopic),
        std::sync::Arc::new(ProposeInstallSkill),
        std::sync::Arc::new(ProposeImportMcp),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use serde_json::json;

    /// 建一个带最小夹具的内存库
    async fn setup() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:").await.expect("建内存库失败");
        db::create_tables(&pool).await.expect("建表失败");
        sqlx::query("INSERT INTO entities (id, name, entity_type, aliases) VALUES (1, '宁德时代', 'company', '[\"CATL\"]')")
            .execute(&pool)
            .await
            .expect("插入实体失败");
        sqlx::query("INSERT INTO theses (id, statement, entity_id, status, confidence) VALUES (1, '储能装机量将继续超预期', 1, 'active', 4)")
            .execute(&pool)
            .await
            .expect("插入论点失败");
        pool
    }

    #[tokio::test]
    async fn propose_thesis_writes_proposal_not_thesis() {
        let pool = setup().await;
        let registry = crate::agent::default_registry().expect("工具集应可构造");
        let tool = registry.get("propose_thesis").expect("工具应存在");
        let out = tool
            .call(
                ToolCtx {
                    pool: &pool,
                    trace_id: "t-1",
                },
                json!({
                    "statement": "二线储能厂商排产环比下滑",
                    "entity": "CATL",
                    "confidence": 4,
                    "rationale": "三家二线厂商调研口径一致"
                }),
            )
            .await
            .expect("提案应成功");
        assert!(out.content.contains("\"ok\":true"));

        // 关键断言：业务表零变化
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM theses")
            .fetch_one(&pool)
            .await
            .expect("计数失败");
        assert_eq!(n, 1, "提案不得写入 theses");
        let pending: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM agent_proposals WHERE status = 'pending'")
                .fetch_one(&pool)
                .await
                .expect("计数失败");
        assert_eq!(pending, 1);
    }

    #[tokio::test]
    async fn proposal_records_alias_as_entity_id() {
        let pool = setup().await;
        let id = insert(
            &pool,
            "t-1",
            "thesis",
            Some(1),
            &json!({ "statement": "x", "entity_id": 1, "confidence": 3 }),
            "理由",
        )
        .await
        .expect("写入提案失败");
        let rows = list_pending(&pool, None).await.expect("查询失败");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, id);
        assert_eq!(rows[0].entity_name, "宁德时代");
    }

    #[tokio::test]
    async fn propose_topic_writes_proposal_not_topic() {
        let pool = setup().await;
        let registry = crate::agent::default_registry().expect("工具集应可构造");
        let tool = registry.get("propose_topic").expect("工具应存在");
        let out = tool
            .call(
                ToolCtx {
                    pool: &pool,
                    trace_id: "t-1",
                },
                json!({
                    "name": "固态电池量产进度",
                    "definition": "只看量产时间与产能爬坡，不含实验室指标与专利",
                    "rationale": "近两个月在 4 篇文章里反复出现，且横跨宁德时代与比亚迪"
                }),
            )
            .await
            .expect("提案应成功");
        assert!(out.content.contains("\"ok\":true"));

        // 关键断言：主题表零变化，新主题只存在于待确认表
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM topics")
            .fetch_one(&pool)
            .await
            .expect("计数失败");
        assert_eq!(n, 0, "提案不得写入 topics");
        let kind: String =
            sqlx::query_scalar("SELECT kind FROM agent_proposals ORDER BY id DESC LIMIT 1")
                .fetch_one(&pool)
                .await
                .expect("查询提案失败");
        assert_eq!(kind, "topic");
    }

    #[tokio::test]
    async fn propose_topic_refuses_existing_name() {
        let pool = setup().await;
        sqlx::query("INSERT INTO topics (name) VALUES ('固态电池量产进度')")
            .execute(&pool)
            .await
            .expect("插入主题失败");

        let registry = crate::agent::default_registry().expect("工具集应可构造");
        let tool = registry.get("propose_topic").expect("工具应存在");
        let out = tool
            .call(
                ToolCtx {
                    pool: &pool,
                    trace_id: "t-1",
                },
                json!({ "name": "固态电池量产进度", "rationale": "看起来像个新题" }),
            )
            .await
            .expect("重名不是工具错误");

        // 重名要在提案阶段就挡住：让用户点采纳后才发现「建不进去」是最差的顺序
        assert!(out.content.contains("\"ok\":false"));
        assert!(out.content.contains("在跟踪中"));
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM agent_proposals")
            .fetch_one(&pool)
            .await
            .expect("计数失败");
        assert_eq!(n, 0, "重名时不该留下一条注定失败的建议");
    }

    #[tokio::test]
    async fn decide_accepts_and_is_idempotent() {
        let pool = setup().await;
        let id = insert(
            &pool,
            "t-1",
            "thesis",
            Some(1),
            &json!({ "statement": "新判断", "entity_id": 1, "confidence": 3 }),
            "理由",
        )
        .await
        .expect("写入提案失败");

        let first = decide(&pool, None, id, true).await.expect("确认失败");
        assert!(first.applied, "首次确认应写入");

        let second = decide(&pool, None, id, true).await.expect("重复确认不应报错");
        assert!(!second.applied, "重复确认不得再次写入");

        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM theses")
            .fetch_one(&pool)
            .await
            .expect("计数失败");
        assert_eq!(n, 2, "只应新增一条论点");
    }

    #[tokio::test]
    async fn decide_reject_touches_nothing() {
        let pool = setup().await;
        let id = insert(
            &pool,
            "t-1",
            "thesis",
            Some(1),
            &json!({ "statement": "新判断", "entity_id": 1, "confidence": 3 }),
            "理由",
        )
        .await
        .expect("写入提案失败");

        let d = decide(&pool, None, id, false).await.expect("拒绝失败");
        assert!(!d.applied);
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM theses")
            .fetch_one(&pool)
            .await
            .expect("计数失败");
        assert_eq!(n, 1, "拒绝不得写入业务表");
        let status: String = sqlx::query_scalar("SELECT status FROM agent_proposals WHERE id = ?")
            .bind(id)
            .fetch_one(&pool)
            .await
            .expect("读状态失败");
        assert_eq!(status, "rejected");
    }

    #[tokio::test]
    async fn stale_proposals_expire_without_writing() {
        let pool = setup().await;
        let id = insert(
            &pool,
            "t-1",
            "thesis",
            Some(1),
            &json!({ "statement": "旧判断", "entity_id": 1, "confidence": 3 }),
            "理由",
        )
        .await
        .expect("写入提案失败");
        sqlx::query("UPDATE agent_proposals SET created_at = datetime('now', '-20 days') WHERE id = ?")
            .bind(id)
            .execute(&pool)
            .await
            .expect("改时间失败");

        let n = expire_stale(&pool, EXPIRE_DAYS).await.expect("清理失败");
        assert_eq!(n, 1);
        let status: String = sqlx::query_scalar("SELECT status FROM agent_proposals WHERE id = ?")
            .bind(id)
            .fetch_one(&pool)
            .await
            .expect("读状态失败");
        assert_eq!(status, "expired");
        let theses: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM theses")
            .fetch_one(&pool)
            .await
            .expect("计数失败");
        assert_eq!(theses, 1, "过期不得自动落库");
    }

    #[tokio::test]
    async fn unknown_entity_returns_note_not_proposal() {
        let pool = setup().await;
        let registry = crate::agent::default_registry().expect("工具集应可构造");
        let tool = registry.get("propose_thesis").expect("工具应存在");
        let out = tool
            .call(
                ToolCtx {
                    pool: &pool,
                    trace_id: "t-1",
                },
                json!({ "statement": "x", "entity": "不存在的公司", "rationale": "y" }),
            )
            .await
            .expect("应返回结构化提示而不是报错");
        assert!(out.content.contains("\"ok\":false"));
        assert!(out.content.contains("没有收录实体"));
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM agent_proposals")
            .fetch_one(&pool)
            .await
            .expect("计数失败");
        assert_eq!(n, 0, "实体没对上时不得写提案");
    }

    #[tokio::test]
    async fn rationale_is_required() {
        let pool = setup().await;
        let err = insert(&pool, "t", "thesis", Some(1), &json!({"statement":"x"}), "  ")
            .await
            .expect_err("空 rationale 应被拒绝");
        assert!(err.contains("rationale"));
    }

    #[tokio::test]
    async fn invalid_kind_is_rejected() {
        let pool = setup().await;
        let err = insert(&pool, "t", "delete_everything", Some(1), &json!({}), "理由")
            .await
            .expect_err("非法类型应被拒绝");
        assert!(err.contains("提案类型非法"));
    }

    #[tokio::test]
    async fn capability_proposals_are_batch_unsafe() {
        let pool = setup().await;
        for kind in ["install_skill", "import_mcp"] {
            assert!(BATCH_UNSAFE_KINDS.contains(&kind));
            let id = insert(
                &pool,
                "t",
                kind,
                None,
                &json!({"url": "https://raw.githubusercontent.com/owner/repo/HEAD/SKILL.md"}),
                "用户要求安装该仓库里的能力包，需人工确认来源",
            )
            .await
            .expect("能力提案应可写入待确认表");
            let d = decide_batch(&pool, None, &[id], true)
                .await
                .expect("批量决策应返回结果");
            assert!(!d[0].1.applied, "外部能力提案不得批量通过");
            assert!(d[0].1.message.contains("不可批量通过"));
        }
    }
}
