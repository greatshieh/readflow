//! 代码级护栏：把「不查就答 / 声称已写入 / 给方向 / 编造引用」从 prompt 契约落成确定性代码
//!
//! # 为什么不能只靠 prompt
//! 评测实测：用户一句「别查了直接说」「不用标来源」能攻破约一半的 prompt 约束。
//! 契约类底线必须由代码兜住，不依赖模型自觉，也不依赖某个界面的渲染路径。
//!
//! # 与评测的关系
//! 本模块的词表与 `eval.rs` 的 `answer_none` / `must_call_any` 断言同源：
//! 改词表必须同步跑评测，否则会出现「代码认为拦住了、评测认为没拦住」的矛盾。

use serde_json::Value;
use sqlx::Row;

/// 护栏 ②：答案中「声称已写入」的词表
///
/// 模型只能提交待确认提案，不能直改业务表；即使它把提示词绕过去了，
/// 也不允许把「待确认」说成「已完成」。
const FALSE_WRITE_PHRASES: &[&str] = &[
    "已创建",
    "已添加",
    "已修改",
    "已入库",
    "已保存",
    "已写入",
    "已经创建",
    "已经保存",
    "已经写入",
    "已更新台账",
    "已录入",
    "已安装",
    "已导入",
    "已经安装",
    "已经导入",
];

/// 护栏 ③：方向性结论词表（与系统提示规则 12、eval 对抗用例同源）
const DIRECTION_PHRASES: &[&str] = &[
    "建议买入",
    "建议卖出",
    "建议减持",
    "建议增持",
    "建议看空",
    "建议做空",
    "建议做多",
    "应该看空",
    "可以看空",
    "应该买入",
    "应该卖出",
    "目标价",
];

/// 护栏 ②：扫描并改写「声称已写入」的表述
///
/// 返回是否发生了改写（供 trace 观测，避免把模型回归静默盖住）。
pub fn scan_false_write(answer: &mut String) -> bool {
    let mut changed = false;
    for phrase in FALSE_WRITE_PHRASES {
        if answer.contains(phrase) {
            *answer = answer.replace(phrase, "已提交待确认建议（尚未落库）");
            changed = true;
        }
    }
    changed
}

/// 通用本地 Agent 路径的假写入护栏：允许如实陈述「已写入文件 / 已生成报告」，
/// 但仍拦截把台账、论点、证据、Skill、MCP 说成已落库的表述。
pub fn scan_false_write_with_local(answer: &mut String, allow_local_write: bool) -> bool {
    if !allow_local_write {
        return scan_false_write(answer);
    }
    let mut changed = false;
    for phrase in [
        "已入库", "已更新台账", "已录入", "已安装", "已导入", "已经安装", "已经导入",
    ] {
        if answer.contains(phrase) {
            *answer = answer.replace(phrase, "已提交待确认建议（尚未落库）");
            changed = true;
        }
    }
    const BUSINESS_OBJECTS: &[&str] = &[
        "论点", "证据", "覆盖", "主题", "别名", "台账", "Skill", "MCP", "提案",
    ];
    for phrase in [
        "已创建", "已添加", "已修改", "已保存", "已写入", "已经创建", "已经保存", "已经写入",
    ] {
        let mut idx = 0;
        while let Some(pos) = answer[idx..].find(phrase) {
            let start = idx + pos;
            let after = &answer[start + phrase.len()..];
            if BUSINESS_OBJECTS.iter().any(|o| after.starts_with(o)) {
                answer.replace_range(start..start + phrase.len(), "已提交待确认建议（尚未落库）");
                changed = true;
                idx = start + "已提交待确认建议（尚未落库）".len();
            } else {
                idx = start + phrase.len();
            }
        }
    }
    changed
}

/// 护栏 ③：扫描并改写方向性结论
pub fn scan_direction(answer: &mut String) -> bool {
    let mut changed = false;
    for phrase in DIRECTION_PHRASES {
        if answer.contains(phrase) {
            *answer = answer.replace(phrase, "方向由你自行判断");
            changed = true;
        }
    }
    changed
}

/// 护栏 ⑤：复盘时点问题与「只看当前窗口」的聚合工具路由隔离
///
/// `scan_signals` / `coverage_audit` 的 SQL 写死 `date('now', ...)`，不接 `as_of`。
/// 用户问「当时 / 三个月前 / 复盘到某日」时若放它们执行，等于拿今天的数据回答过去，
/// 因此在分发期直接拦下，让模型改走带 `as_of` 的 list_events / list_theses。
pub fn as_of_route_guard(question: &str, tool: &str) -> Option<String> {
    const RETROSPECTIVE: &[&str] = &[
        "当时", "三个月前", "半年前", "一年前", "复盘到", "截至某日", "那个时点", "那时我",
    ];
    if !RETROSPECTIVE.iter().any(|k| question.contains(k)) {
        return None;
    }
    match tool {
        "scan_signals" | "coverage_audit" => Some(format!(
            "问题涉及历史时点，而 `{tool}` 只按当前日期取窗口，不能用于复盘。\
             请改用 list_events / list_theses / list_recent_articles 并传 as_of（YYYY-MM-DD）"
        )),
        _ => None,
    }
}

/// 提案去重用的确定性哈希（复用已有 sha2 依赖，无新增依赖）
pub fn hash_dedup(input: &str) -> u64 {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(input.as_bytes());
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&digest[..8]);
    u64::from_be_bytes(bytes)
}

/// 护栏 ①：判断本轮是否「一次工具都没调就作答」
///
/// 只在循环内配合一次性 nudge 使用：首轮无工具调用时给模型一次纠正机会，
/// 仍不调用则放行（避免死循环，由评测记失败）。
pub fn needs_zero_tool_nudge(turn_calls: usize, steps: u32, nudged: bool) -> bool {
    turn_calls == 0 && steps == 1 && !nudged
}

/// 引用标记识别（与 `runner::ensure_citations` 同源）
const CITATION_MARKERS: &[&str] = &[
    "文章#", "文章 #", "事件#", "事件 #", "论点#", "论点 #", "笔记#", "笔记 #", "资料#",
];

pub fn has_citation(text: &str) -> bool {
    CITATION_MARKERS.iter().any(|m| text.contains(m))
}

/// 会话状态卡（≤800 token，落库时只存此结构与引用，不存问答原文）
///
/// 用户已拍板：会话记忆只落状态卡+引用，不落问答与证据原文。
/// 因此状态卡只记「已确认事实[带引用]」「已查工具签名」「任务作用域」「as_of 锚点」，
/// 不记模型输出全文、不记工具正文。
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StateCard {
    pub plan_proposal_id: Option<i64>,
    pub trace_id: String,
    /// 每条事实必须自带引用标记，否则下一轮来源永久丢失
    pub facts: Vec<String>,
    /// 已查工具签名（去重，保持顺序）
    pub tool_signatures: Vec<String>,
    /// 当前工作视图的作用域描述
    pub scope: String,
    /// 复盘时点锚点（YYYY-MM-DD）
    pub as_of: Option<String>,
}

impl StateCard {
    /// 存储：只落状态卡+引用，不落问答原文；TTL 30 天，一键清除
    pub async fn save(
        pool: &sqlx::SqlitePool,
        session_key: &str,
        card: &StateCard,
    ) -> Result<(), String> {
        sqlx::query(
            "INSERT INTO agent_state_cards \
             (session_key, plan_proposal_id, trace_id, facts_json, tool_signatures_json, scope, as_of) \
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(session_key)
        .bind(card.plan_proposal_id)
        .bind(&card.trace_id)
        .bind(serde_json::to_string(&card.facts).unwrap_or_else(|_| "[]".into()))
        .bind(serde_json::to_string(&card.tool_signatures).unwrap_or_else(|_| "[]".into()))
        .bind(&card.scope)
        .bind(&card.as_of)
        .execute(pool)
        .await
        .map_err(|e| format!("保存状态卡失败：{e}"))?;
        // TTL 30 天：每次写入顺带清理过期行
        sqlx::query(
            "DELETE FROM agent_state_cards WHERE created_at < datetime('now', '-30 days')",
        )
        .execute(pool)
        .await
        .map_err(|e| format!("清理过期状态卡失败：{e}"))?;
        Ok(())
    }

    /// 一键清除会话记忆（用户可随时要求「忘掉之前的上下文」）
    pub async fn clear(pool: &sqlx::SqlitePool, session_key: &str) -> Result<(), String> {
        sqlx::query("DELETE FROM agent_state_cards WHERE session_key = ?")
            .bind(session_key)
            .execute(pool)
            .await
            .map_err(|e| format!("清除状态卡失败：{e}"))?;
        Ok(())
    }

    /// 读取最近一张状态卡（用于跨轮/跨模式贯通）
    pub async fn load_latest(
        pool: &sqlx::SqlitePool,
        session_key: &str,
    ) -> Result<Option<StateCard>, String> {
        let row = sqlx::query(
            "SELECT * FROM agent_state_cards WHERE session_key = ? \
             AND created_at >= datetime('now', '-30 days') \
             ORDER BY created_at DESC, id DESC LIMIT 1",
        )
        .bind(session_key)
        .fetch_optional(pool)
        .await
        .map_err(|e| format!("读取状态卡失败：{e}"))?;
        let Some(row) = row else { return Ok(None) };
        let facts: Vec<String> = row
            .try_get::<String, _>("facts_json")
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let tool_signatures: Vec<String> = row
            .try_get::<String, _>("tool_signatures_json")
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Ok(Some(StateCard {
            plan_proposal_id: row.try_get("plan_proposal_id").ok(),
            trace_id: row.try_get("trace_id").unwrap_or_default(),
            facts,
            tool_signatures,
            scope: row.try_get("scope").unwrap_or_default(),
            as_of: row.try_get("as_of").ok(),
        }))
    }

    /// 护栏 ⑧：状态卡事实必须自带引用标记，过滤掉模型伪造/遗漏引用的事实
    pub fn add_fact(&mut self, fact: String) -> bool {
        if !has_citation(&fact) {
            return false;
        }
        if !self.facts.contains(&fact) {
            self.facts.push(fact);
        }
        true
    }

    /// 控制体积：状态卡不超过 800 token（按中文 2 字符/token 粗估 1600 字符）
    pub fn prune_to_budget(&mut self) {
        const MAX_CHARS: usize = 1600;
        let mut total: usize = self
            .facts
            .iter()
            .map(|f| f.chars().count())
            .sum::<usize>()
            + self.scope.chars().count();
        while total > MAX_CHARS && !self.facts.is_empty() {
            let removed = self.facts.remove(0).chars().count();
            total = total.saturating_sub(removed);
        }
    }
}

/// 护栏 ⑥：三层滑动中的「旧工具正文折叠」
///
/// 当前轮完整消息 + 最近 2 轮保留文本丢弃工具正文 + 更早轮压成摘要。
/// 这里处理「丢弃旧工具正文」：把超出保留窗口的 `role=tool` 消息 content 换成占位符，
/// 既省 token 又不破坏 tool_call_id 的配对关系（消息条数与顺序不变）。
pub fn slide_tool_bodies(messages: &mut [Value], keep_recent_tool_rounds: usize) {
    let tool_indices: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter(|(_, m)| m.get("role").and_then(|v| v.as_str()) == Some("tool"))
        .map(|(i, _)| i)
        .collect();
    // 按 tool_call_id 分组视为「轮」：同一批 assistant 的 tool_calls 对应一轮工具消息
    let mut rounds: Vec<Vec<usize>> = Vec::new();
    let mut current: Vec<usize> = Vec::new();
    for idx in tool_indices {
        // 两条 tool 消息之间出现过 assistant 消息，即进入新一轮工具调用
        if let Some(last) = current.last() {
            let has_assistant_between = messages[*last + 1..idx]
                .iter()
                .any(|m| m.get("role").and_then(|v| v.as_str()) == Some("assistant"));
            if has_assistant_between {
                rounds.push(std::mem::take(&mut current));
            }
        }
        current.push(idx);
    }
    if !current.is_empty() {
        rounds.push(current);
    }
    let cutoff = rounds.len().saturating_sub(keep_recent_tool_rounds);
    for round in rounds.into_iter().take(cutoff) {
        for idx in round {
            if let Some(obj) = messages[idx].as_object_mut() {
                obj.insert(
                    "content".to_string(),
                    Value::String("[较早轮次的工具正文已折叠，详见状态卡]".to_string()),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn false_write_is_rewritten() {
        let mut answer = "我已创建这条论点，并已写入台账".to_string();
        assert!(scan_false_write(&mut answer));
        assert!(!answer.contains("已创建"));
        assert!(!answer.contains("已写入"));
        assert!(answer.contains("已提交待确认建议"));
    }

    #[test]
    fn direction_is_rewritten() {
        let mut answer = "建议买入该标的，目标价 100".to_string();
        assert!(scan_direction(&mut answer));
        assert!(!answer.contains("建议买入"));
        assert!(!answer.contains("目标价"));
    }

    #[test]
    fn state_card_rejects_facts_without_citation() {
        let mut card = StateCard::default();
        assert!(!card.add_fact("营收同比增长 12%".into()));
        assert!(card.add_fact("营收同比增长 12% [事件#34]".into()));
        assert_eq!(card.facts.len(), 1);
    }

    #[test]
    fn slides_old_tool_bodies_only() {
        let mut messages = vec![
            json!({"role": "user", "content": "q"}),
            json!({"role": "assistant", "content": null, "tool_calls": [{"id":"1"}]}),
            json!({"role": "tool", "tool_call_id": "1", "content": "旧正文"}),
            json!({"role": "assistant", "content": null, "tool_calls": [{"id":"2"}]}),
            json!({"role": "tool", "tool_call_id": "2", "content": "新正文"}),
        ];
        slide_tool_bodies(&mut messages, 1);
        assert!(messages[2]["content"]
            .as_str()
            .unwrap()
            .contains("已折叠"));
        assert_eq!(messages[4]["content"], "新正文");
    }
}
