//! 对抗审查：强制为一条判断找反证
//!
//! # 为什么需要它
//! 本产品的核心主张是「反驳永远置顶」（见 [`super::thesis`] 的排序与导出口径），
//! 但反证一直是**等人主动找**。而确认偏误最强的位置恰恰就在这里：人会不自觉地
//! 收集支持自己的材料，然后把"我没找到反例"当成"没有反例"。
//!
//! # 两层设计，都不自动落库
//! 1. [`material`]：只做**素材聚合**（纯 SQL）。论点、判据、正反证据、窗口内
//!    同实体事件、该实体已入库但未挂到本条论点的文章、口径疑点。不调模型。
//! 2. [`run`]：把素材交给模型，强制输出三类反证假设（口径错 / 已计价 / 反例存在），
//!    并逐条校验出处。**不写业务表、不建提案**——反证假设是推理中间物，
//!    不是用户资产；写进去反而会污染台账（提案制只用于用户真想留下的东西）。
//!
//! # 为什么不做多 Agent 辩论
//! 并行多 Agent 的价值来自"多份独立信息源"。本产品的输入是用户已收藏的窄域素材，
//! 四路并行搜同一批文章只会得到四份同质答案，成本与时延却翻四倍。对抗性靠
//! **单次调用内的强制多视角**实现。
//!
//! # 不给方向性结论
//! 本模块的输出回答「如果这判断是错的，最可能因为什么」，不回答「该买还是该卖」。
//! 提示词里写死，解析后再用关键词兜一层（[`looks_directional`]）——模型偶尔会
//! 好心补一句"因此建议减持"，那一句会让整个功能变成荐股。

use serde::Serialize;
use sqlx::{Row, SqlitePool};

use crate::ai::{chat_completion, AIProvider};

/// 素材里证据正文的最大长度（字符）
///
/// 一次审查要塞进十几条素材，全文拼接会直接把上下文撑爆；200 字足以看出
/// "这句话说的是什么口径"，再长对判断没有边际收益。
const EVIDENCE_CLIP: usize = 200;

/// 单次审查最多带多少条支持证据 / 事件 / 未挂载文章
const MAX_SUPPORT: i64 = 8;
const MAX_EVENTS: i64 = 12;
const MAX_ARTICLES: i64 = 8;

/// 口径疑点关键词
///
/// 全部来自系统提示里那张口径表：这几个词一旦出现，同一段文字就可能在两种
/// 口径下读成两个相反的结论。这里只标"哪段露了这些词"，不判断对错。
const CALIBER_TERMS: &[&str] = &[
    "同比", "环比", "扣非", "归母", "装机", "出货", "产量", "产能", "中标", "签约",
    "订单", "框架协议", "在手订单",
];

/// 一条证据（精简）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceBrief {
    /// 库内证据 ID（前端可据此打开原文，模型引用写作 `证据#id`）
    pub id: i64,
    /// 来源类型：event / article / highlight
    pub kind: String,
    /// 指向的业务行 ID
    pub ref_id: i64,
    /// 证据正文（已截断）
    pub text: String,
    /// 我为什么认 / 不认它
    pub note: String,
    /// 来源档：announcement / kol / report / repost / local / 空串
    pub grade: String,
    /// 来源名（媒体 / 作者）
    pub source_name: String,
}

/// 一条窗口内事件
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventBrief {
    /// 事件 ID
    pub id: i64,
    /// 事件日期
    pub event_date: String,
    /// 事件类型
    pub event_type: String,
    /// 事实句
    pub fact: String,
    /// 情感：positive / negative / neutral
    pub sentiment: String,
    /// 来源档
    pub grade: String,
    /// 是否已挂到本条论点
    pub attached: bool,
}

/// 一篇未挂载的相关文章
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArticleBrief {
    /// 文章 ID
    pub id: i64,
    /// 标题
    pub title: String,
    /// 发布时间
    pub published_at: String,
    /// 摘要开头
    pub excerpt: String,
    /// 来源档
    pub grade: String,
}

/// 一处口径疑点
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaliberFlag {
    /// 命中的词
    pub term: String,
    /// 出现在哪儿：`证据#12` / `事件#34` / `文章#56`
    pub location: String,
    /// 命中的片段（前后各留一点上下文）
    pub snippet: String,
}

/// 一条判断的审查素材
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChallengeMaterial {
    /// 论点 ID
    pub thesis_id: i64,
    /// 判断原文
    pub statement: String,
    /// 状态
    pub status: String,
    /// 主观置信 1–5
    pub confidence: i64,
    /// 标的
    pub entity_name: String,
    /// 判据句（"什么情况下这条判断不成立"）
    pub falsifier: Option<String>,
    /// 判据结论
    pub falsifier_verdict: Option<String>,
    /// 支持证据
    pub support: Vec<EvidenceBrief>,
    /// 已有反证
    pub oppose: Vec<EvidenceBrief>,
    /// 存疑证据
    pub mixed: Vec<EvidenceBrief>,
    /// 窗口内同实体事件
    pub events: Vec<EventBrief>,
    /// 该实体已入库、但没挂到本条论点的文章
    pub unmounted: Vec<ArticleBrief>,
    /// 口径疑点
    pub caliber_flags: Vec<CaliberFlag>,
}

/// 一条反证假设的类别
fn kind_label(kind: &str) -> &'static str {
    match kind {
        "caliber" => "口径错",
        "priced-in" => "已计价",
        "counter-example" => "反例存在",
        _ => "待查",
    }
}

/// 模型给出的一条反证假设
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hypothesis {
    /// 类别：caliber / priced-in / counter-example
    pub kind: String,
    /// 类别中文名
    pub kind_label: String,
    /// 一句话标题
    pub title: String,
    /// 展开说明
    pub detail: String,
    /// 出处标记（`事件#12` / `文章#34` / `证据#56`）
    pub refs: Vec<String>,
    /// 出处是否全部在素材里核对通过
    pub traced: bool,
}

/// 一次审查的结果
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChallengeReport {
    /// 论点 ID
    pub thesis_id: i64,
    /// 实际使用的模型
    pub model: String,
    /// 假设列表
    pub hypotheses: Vec<Hypothesis>,
    /// 出处没核对上的假设条数（界面要显式提示）
    pub untraced: i64,
    /// 模型原文（便于诊断"为什么答成这样"）
    pub raw: String,
}

/// 按字符截断并压掉换行
///
/// 素材要拼进提示词，换行会让人以为那是新的段落/新的一条，压成空格更不容易误读。
pub(crate) fn one_line(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    for (i, ch) in flat.chars().enumerate() {
        if i >= max {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

/// 在文本里找口径关键词，返回第一个命中（词 + 上下文片段）
fn find_caliber(text: &str) -> Option<(String, String)> {
    for term in CALIBER_TERMS {
        if let Some(pos) = text.find(term) {
            // 以字符为单位取前后各 12 个字符，避免在半个汉字处切
            let chars: Vec<char> = text.chars().collect();
            let byte_pos = pos;
            let char_pos = text[..byte_pos].chars().count();
            let start = char_pos.saturating_sub(12);
            let end = (char_pos + 14).min(chars.len());
            let snippet: String = chars[start..end].iter().collect();
            return Some((term.to_string(), snippet));
        }
    }
    None
}

/// 聚合一条判断的审查素材
///
/// # 参数
/// * `pool` - 数据库连接池
/// * `thesis_id` - 论点 ID
///
/// # 返回值
/// 素材。论点不存在时返回 `Err("论点不存在")`——与"素材为空"必须区分：
/// 前者是调用错误，后者是数据不足，提示词该说的话完全不同。
///
/// # 错误
/// 查询失败或论点不存在
pub async fn material(pool: &SqlitePool, thesis_id: i64) -> Result<ChallengeMaterial, String> {
    let head = sqlx::query(
        r#"SELECT t.id, t.statement, t.status, t.confidence, t.entity_id,
                  en.name AS entity_name,
                  f.statement AS f_statement, f.verdict AS f_verdict
           FROM theses t
           JOIN entities en ON en.id = t.entity_id
           LEFT JOIN thesis_falsifiers f ON f.thesis_id = t.id
           WHERE t.id = ?"#,
    )
    .bind(thesis_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("读取论点失败：{e}"))?
    .ok_or("论点不存在")?;

    let entity_id: i64 = head.get("entity_id");

    let evidence_rows = sqlx::query(
        r#"SELECT e.id, e.kind, e.ref_id, e.stance, e.note,
                  e.snapshot_text,
                  COALESCE(ag.grade, '') AS grade,
                  COALESCE(s.source_name, '') AS source_name
           FROM thesis_evidence e
           LEFT JOIN thesis_evidence_source s ON s.evidence_id = e.id
           LEFT JOIN article_grades ag ON ag.article_id = s.article_id
           WHERE e.thesis_id = ?
           ORDER BY CASE e.stance WHEN 'oppose' THEN 0 WHEN 'mixed' THEN 1 ELSE 2 END, e.id"#,
    )
    .bind(thesis_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("读取证据失败：{e}"))?;

    let mut support = Vec::new();
    let mut oppose = Vec::new();
    let mut mixed = Vec::new();
    let mut attached_events: Vec<i64> = Vec::new();
    let mut attached_articles: Vec<i64> = Vec::new();
    let mut flags: Vec<CaliberFlag> = Vec::new();

    for row in &evidence_rows {
        let text: String = row.get("snapshot_text");
        let brief = EvidenceBrief {
            id: row.get("id"),
            kind: row.get("kind"),
            ref_id: row.get("ref_id"),
            text: one_line(&text, EVIDENCE_CLIP),
            note: one_line(&row.get::<String, _>("note"), 120),
            grade: row.get("grade"),
            source_name: row.get("source_name"),
        };
        match row.get::<String, _>("stance").as_str() {
            "oppose" => oppose.push(brief.clone()),
            "mixed" => mixed.push(brief.clone()),
            _ => {
                // 支持证据限量：审查要防的是"只看见支持"，多给八条同向材料只会加深偏见
                if (support.len() as i64) < MAX_SUPPORT {
                    support.push(brief.clone());
                }
            }
        }
        match brief.kind.as_str() {
            "event" => attached_events.push(brief.ref_id),
            "article" => attached_articles.push(brief.ref_id),
            _ => {}
        }
        if let Some((term, snippet)) = find_caliber(&text) {
            flags.push(CaliberFlag {
                term,
                location: format!("证据#{}", brief.id),
                snippet,
            });
        }
    }

    let event_rows = sqlx::query(
        r#"SELECT e.id,
                  COALESCE(NULLIF(e.event_date, ''), substr(e.created_at, 1, 10)) AS event_date,
                  e.event_type, e.fact,
                  COALESCE(es.sentiment, 'neutral') AS sentiment,
                  COALESCE(ag.grade, '') AS grade
           FROM research_events e
           LEFT JOIN event_sentiments es ON es.event_id = e.id
           LEFT JOIN article_grades ag ON ag.article_id = e.article_id
           WHERE e.entity_id = ?
           ORDER BY event_date DESC LIMIT ?"#,
    )
    .bind(entity_id)
    .bind(MAX_EVENTS)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("读取事件失败：{e}"))?;

    let mut events = Vec::new();
    for row in &event_rows {
        let id: i64 = row.get("id");
        let fact: String = row.get("fact");
        if let Some((term, snippet)) = find_caliber(&fact) {
            flags.push(CaliberFlag {
                term,
                location: format!("事件#{}", id),
                snippet,
            });
        }
        events.push(EventBrief {
            id,
            event_date: row.get("event_date"),
            event_type: row.get("event_type"),
            fact: one_line(&fact, EVIDENCE_CLIP),
            sentiment: row.get("sentiment"),
            grade: row.get("grade"),
            attached: attached_events.contains(&id),
        });
    }

    // 未挂载文章：该实体有事件的、且没有以整篇形式挂到本条论点的
    let article_rows = sqlx::query(
        r#"SELECT a.id, a.title,
                  COALESCE(NULLIF(a.published_at, ''), a.created_at) AS published_at,
                  COALESCE(a.summary, '') AS summary,
                  COALESCE(ag.grade, '') AS grade
           FROM articles a
           LEFT JOIN article_grades ag ON ag.article_id = a.id
           WHERE a.id IN (SELECT article_id FROM research_events WHERE entity_id = ?)
           ORDER BY published_at DESC LIMIT ?"#,
    )
    .bind(entity_id)
    .bind(MAX_ARTICLES + attached_articles.len() as i64)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("读取相关文章失败：{e}"))?;

    let mut unmounted = Vec::new();
    for row in &article_rows {
        let id: i64 = row.get("id");
        if attached_articles.contains(&id) {
            continue;
        }
        let summary: String = row.get("summary");
        if let Some((term, snippet)) = find_caliber(&summary) {
            flags.push(CaliberFlag {
                term,
                location: format!("文章#{}", id),
                snippet,
            });
        }
        unmounted.push(ArticleBrief {
            id,
            title: one_line(&row.get::<String, _>("title"), 60),
            published_at: row.get("published_at"),
            excerpt: one_line(&summary, 160),
            grade: row.get("grade"),
        });
        if unmounted.len() as i64 >= MAX_ARTICLES {
            break;
        }
    }

    // 同一处疑点只留一条，避免同一段文字被证据与文章各报一次
    flags.dedup_by(|a, b| a.location == b.location && a.term == b.term);
    flags.truncate(8);

    Ok(ChallengeMaterial {
        thesis_id,
        statement: head.get("statement"),
        status: head.get("status"),
        confidence: head.get("confidence"),
        entity_name: head.get("entity_name"),
        falsifier: head.get("f_statement"),
        falsifier_verdict: head.get("f_verdict"),
        support,
        oppose,
        mixed,
        events,
        unmounted,
        caliber_flags: flags,
    })
}

/// 组装提示词
///
/// # 参数
/// * `m` - 审查素材
///
/// # 返回值
/// 一段完整的用户提示词（不带 system 角色，与项目其它归纳链路一致）
/// 渲染素材正文（本模块与三席审查共用）
///
/// 抽出来不是为了省行数：两处的素材必须**逐字一致**。同一个论点在「找反证」与
/// 「三席审查」里如果因为渲染差异被模型读到不同的东西，结果层面的偏差很难被发现，
/// 只会表现为"两个功能说法不一致"。
pub(crate) fn render_material(m: &ChallengeMaterial) -> String {
    let mut s = String::new();
    s.push_str("## 待审查的判断\n");
    s.push_str(&format!(
        "- 标的：{}\n- 判断：{}\n- 状态：{}｜主观置信 {}/5\n",
        m.entity_name, m.statement, m.status, m.confidence
    ));
    match &m.falsifier {
        Some(f) => s.push_str(&format!(
            "- 用户设的判据（什么情况下这判断不成立）：{}\n- 判据结论：{}\n",
            f,
            m.falsifier_verdict.as_deref().unwrap_or("待验证")
        )),
        None => s.push_str("- 用户没有设判据。这本身就是风险：这条判断无法被证伪。\n"),
    }

    s.push_str("\n## 支持这条判断的证据\n");
    if m.support.is_empty() {
        s.push_str("（没有支持证据）\n");
    }
    for e in &m.support {
        s.push_str(&format!(
            "- 证据#{}｜档位 {}｜来源 {}｜{}\n",
            e.id,
            if e.grade.is_empty() { "未判定" } else { &e.grade },
            if e.source_name.is_empty() { "未知" } else { &e.source_name },
            e.text
        ));
    }

    s.push_str("\n## 已有的反证（不要重复这些）\n");
    if m.oppose.is_empty() && m.mixed.is_empty() {
        s.push_str("（一条反证都没有——这通常说明收集时只看了支持面）\n");
    }
    for e in m.oppose.iter().chain(m.mixed.iter()) {
        s.push_str(&format!("- 证据#{}｜{}\n", e.id, e.text));
    }

    s.push_str("\n## 该标的近期事件\n");
    if m.events.is_empty() {
        s.push_str("（窗口内没有事件）\n");
    }
    for e in &m.events {
        s.push_str(&format!(
            "- 事件#{}｜{}｜{}｜{}｜档位 {}｜{}\n",
            e.id,
            e.event_date,
            e.event_type,
            if e.attached { "已挂为证据" } else { "未挂为证据" },
            if e.grade.is_empty() { "未判定" } else { &e.grade },
            e.fact
        ));
    }

    s.push_str("\n## 该标的已入库但没挂到这条判断上的文章\n");
    if m.unmounted.is_empty() {
        s.push_str("（没有）\n");
    }
    for a in &m.unmounted {
        s.push_str(&format!(
            "- 文章#{}｜{}｜档位 {}｜{}\n",
            a.id,
            a.published_at,
            if a.grade.is_empty() { "未判定" } else { &a.grade },
            a.excerpt
        ));
    }

    s.push_str("\n## 口径疑点（原文里出现了易混口径词，未判断用错没用错）\n");
    if m.caliber_flags.is_empty() {
        s.push_str("（没有命中）\n");
    }
    for f in &m.caliber_flags {
        s.push_str(&format!(
            "- {}｜命中「{}」｜{}\n",
            f.location, f.term, f.snippet
        ));
    }

    s
}

fn build_prompt(m: &ChallengeMaterial) -> String {
    let mut s = String::new();
    s.push_str(
        "你是一位专门唱反调的研究员。任务不是评价这条判断对不对，而是假设它**已经错了**，\
         倒推最可能错在哪里。\n\n",
    );
    s.push_str(&render_material(m));
    s.push_str(
        r#"
## 输出要求

严格输出一个 JSON 对象，不要写任何 JSON 之外的解释文字：

{"hypotheses":[{"kind":"caliber|priced-in|counter-example","title":"一句话","detail":"两句话以内说明为什么这会让判断错","refs":["事件#12","文章#34"]}]}

规则：
1. 必须覆盖三类，每类至少一条：caliber（口径错：同比当环比、扣非当归母、装机当出货、中标当确认收入）、priced-in（已计价：同题材在窗口内已反复出现，市场大概率反映过）、counter-example（反例存在：同业或上下游出现相反信号）。
2. refs 只能填上面素材里出现过的 id，写作「事件#12」「文章#34」「证据#56」。填不出出处就把 refs 留空数组，**不许编 id**，也不许编造素材里没有的数字或事件。
3. 只回答"如果判断错了，最可能因为什么"。不要评估股价、不要给买卖或加减仓建议、不要预测涨跌，也不要写"建议关注风险"这类空话。
4. 素材不足以支撑某一类时，那一类照常输出，title 写"素材不足以下判断"，detail 说明还缺什么材料。
5. detail 里不要重复 title。
"#,
    );
    s
}

/// 输出里是否出现方向性表述（兜底拦截）
///
/// 提示词已经禁止，但模型偶尔会"好心"补一句建议。这类句子一旦被用户看到，
/// 整个功能就从"审查工具"变成了"荐股工具"，所以解析后再查一遍。
pub(crate) fn looks_directional(text: &str) -> bool {
    const BANNED: &[&str] = &[
        "建议买入", "建议卖出", "建议减持", "建议增持", "建议做多", "建议做空",
        "建议加仓", "建议减仓", "建议清仓", "目标价", "止损位", "建仓价",
    ];
    BANNED.iter().any(|w| text.contains(w))
}

/// 解析模型输出并按素材核对出处
///
/// # 参数
/// * `raw` - 模型原始输出
/// * `allowed` - 素材里真实存在的标记集合（如 `事件#12`）
///
/// # 返回值
/// `(假设列表, 未核对上的条数)`。JSON 解析失败时返回 `Err`——宁可报错让用户
/// 重试一次，也不要把一段解析不了的文本伪装成结论。
fn parse_report(
    raw: &str,
    allowed: &std::collections::HashSet<String>,
) -> Result<(Vec<Hypothesis>, i64), String> {
    let value = crate::research::parse_json_loose(raw).ok_or("模型输出不是 JSON")?;
    let list = value
        .get("hypotheses")
        .and_then(|v| v.as_array())
        .ok_or("模型输出缺少 hypotheses 数组")?;

    let mut out = Vec::new();
    let mut untraced = 0i64;
    for item in list.iter().take(8) {
        let kind = item
            .get("kind")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();
        let title = item
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let mut detail = item
            .get("detail")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if title.is_empty() {
            continue;
        }

        let mut refs: Vec<String> = item
            .get("refs")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|r| r.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        refs.dedup();

        // 出处核对：素材里没有的标记一律剔除，而不是原样展示
        let before = refs.len();
        refs.retain(|r| allowed.contains(r));
        let traced = refs.len() == before;

        if looks_directional(&detail) || looks_directional(&title) {
            detail = "（模型给出了方向性表述，已省略）".to_string();
        }
        if !traced {
            untraced += 1;
            if refs.is_empty() {
                detail.push_str("〔待查：素材里没有对应出处〕");
            } else {
                detail.push_str("〔部分出处未核对〕");
            }
        }

        out.push(Hypothesis {
            kind_label: kind_label(&kind).to_string(),
            kind,
            title: one_line(&title, 60),
            detail: one_line(&detail, 300),
            refs,
            traced,
        });
    }

    if out.is_empty() {
        return Err("模型没有给出可用的假设".to_string());
    }
    Ok((out, untraced))
}

/// 执行一次对抗审查
///
/// # 参数
/// * `pool` - 数据库连接池
/// * `provider` - 已装配的 AI 提供商
/// * `thesis_id` - 论点 ID
///
/// # 返回值
/// 审查结果（含原文，便于诊断）
///
/// # 错误
/// 论点不存在、素材读取失败、模型调用失败或输出无法解析
/// 素材里真实存在的出处标记集合（`证据#12` / `事件#34` / `文章#56`）
///
/// 白名单而不是黑名单：模型编 id 的概率远高于漏填，只有"确认存在"的才放行。
pub(crate) fn allowed_refs(m: &ChallengeMaterial) -> std::collections::HashSet<String> {
    let mut allowed = std::collections::HashSet::new();
    for e in m.support.iter().chain(m.oppose.iter()).chain(m.mixed.iter()) {
        allowed.insert(format!("证据#{}", e.id));
    }
    for e in &m.events {
        allowed.insert(format!("事件#{}", e.id));
    }
    for a in &m.unmounted {
        allowed.insert(format!("文章#{}", a.id));
    }
    allowed
}

pub async fn run(
    pool: &SqlitePool,
    provider: &AIProvider,
    thesis_id: i64,
) -> Result<ChallengeReport, String> {
    let m = material(pool, thesis_id).await?;

    let allowed = allowed_refs(&m);

    // 温度 0.3：需要一点发散才能想到反例，但再高就开始编事件
    let raw = chat_completion(provider, &build_prompt(&m), Some(0.3), "对抗审查").await?;
    let (hypotheses, untraced) = parse_report(&raw, &allowed)?;

    Ok(ChallengeReport {
        thesis_id,
        model: provider.model.clone(),
        hypotheses,
        untraced,
        raw,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    async fn pool() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:").await.expect("建库失败");
        crate::db::create_tables(&pool).await.expect("建表失败");
        sqlx::query("INSERT INTO entities (id, name) VALUES (1, '宁德时代')")
            .execute(&pool)
            .await
            .expect("插入实体失败");
        sqlx::query("INSERT INTO feeds (id, name, url) VALUES (1, '源', 'https://e.com/f.xml')")
            .execute(&pool)
            .await
            .expect("插入源失败");
        sqlx::query(
            "INSERT INTO articles (id, feed_id, guid, link, title, summary, published_at)
             VALUES (1, 1, 'g1', 'https://e.com/1', '宁德时代 Q3 财报', '营收同比增长 12%', datetime('now'))",
        )
        .execute(&pool)
        .await
        .expect("插入文章失败");
        sqlx::query(
            "INSERT INTO theses (id, statement, entity_id, status, confidence)
             VALUES (1, '储能装机量将继续超预期', 1, 'active', 4)",
        )
        .execute(&pool)
        .await
        .expect("插入论点失败");
        pool
    }

    #[tokio::test]
    async fn material_gathers_events_and_articles() {
        let pool = pool().await;
        sqlx::query(
            "INSERT INTO research_events (article_id, entity_id, event_type, event_date, fact)
             VALUES (1, 1, '财报', '2026-10-30', 'Q3 营收同比增长 12%')",
        )
        .execute(&pool)
        .await
        .expect("插入事件失败");

        let m = material(&pool, 1).await.expect("聚合失败");
        assert_eq!(m.entity_name, "宁德时代");
        assert_eq!(m.events.len(), 1);
        assert!(!m.events[0].attached, "没挂过证据的事件应标未挂载");
        assert_eq!(m.unmounted.len(), 1, "该实体的文章应作为可补充材料");
        // 「同比」出现在事件事实里，应被记为口径疑点
        assert!(
            m.caliber_flags.iter().any(|f| f.term == "同比"),
            "口径疑点应命中同比"
        );
    }

    #[tokio::test]
    async fn missing_thesis_is_an_error_not_empty_material() {
        let pool = pool().await;
        let err = material(&pool, 999).await.expect_err("不存在的论点必须报错");
        assert_eq!(err, "论点不存在");
    }

    #[tokio::test]
    async fn attached_evidence_is_marked_attached() {
        let pool = pool().await;
        sqlx::query(
            "INSERT INTO research_events (id, article_id, entity_id, event_type, event_date, fact)
             VALUES (7, 1, 1, '财报', '2026-10-30', '营收同比增长 12%')",
        )
        .execute(&pool)
        .await
        .expect("插入事件失败");
        sqlx::query(
            "INSERT INTO thesis_evidence (thesis_id, kind, ref_id, stance, snapshot_text)
             VALUES (1, 'event', 7, 'support', '营收同比增长 12%')",
        )
        .execute(&pool)
        .await
        .expect("插入证据失败");
        // 整篇也挂一次：未挂载清单靠 kind='article' 的 ref_id 去重
        sqlx::query(
            "INSERT INTO thesis_evidence (thesis_id, kind, ref_id, stance, snapshot_text)
             VALUES (1, 'article', 1, 'support', '财报全文')",
        )
        .execute(&pool)
        .await
        .expect("插入证据失败");

        let m = material(&pool, 1).await.expect("聚合失败");
        assert_eq!(m.support.len(), 2);
        assert!(m.events[0].attached, "已挂为证据的事件要标出来");
        assert!(m.unmounted.is_empty(), "整篇已挂载的文章不该重复出现在未挂载里");
    }

    fn allowed(items: &[&str]) -> HashSet<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parse_keeps_traced_refs() {
        let raw = r#"{"hypotheses":[{"kind":"caliber","title":"同比被当成环比","detail":"原文只给了单季环比。","refs":["事件#7"]}]}"#;
        let (list, untraced) = parse_report(raw, &allowed(&["事件#7"])).expect("应解析成功");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].kind_label, "口径错");
        assert_eq!(untraced, 0);
        assert!(list[0].traced);
    }

    #[test]
    fn parse_drops_fabricated_refs() {
        let raw = r#"{"hypotheses":[{"kind":"counter-example","title":"同业在降价","detail":"有报道说同行降价。","refs":["事件#999"]}]}"#;
        let (list, untraced) = parse_report(raw, &allowed(&["事件#7"])).expect("应解析成功");
        assert_eq!(untraced, 1, "编造的 id 必须计入未核对");
        assert!(list[0].refs.is_empty(), "编造的出处要被剔除");
        assert!(list[0].detail.contains("待查"), "出处剔除后要显式标注");
        assert!(!list[0].traced);
    }

    #[test]
    fn parse_strips_directional_advice() {
        let raw = r#"{"hypotheses":[{"kind":"caliber","title":"口径有问题","detail":"因此建议减持该股。","refs":[]}]}"#;
        let (list, _) = parse_report(raw, &allowed(&[])).expect("应解析成功");
        assert!(
            !list[0].detail.contains("建议减持"),
            "方向性表述必须被拦掉：{}",
            list[0].detail
        );
    }

    #[test]
    fn non_json_output_is_an_error() {
        assert!(parse_report("这不是 JSON", &allowed(&[])).is_err());
        assert!(parse_report(r#"{"foo":1}"#, &allowed(&[])).is_err());
        assert!(parse_report(r#"{"hypotheses":[]}"#, &allowed(&[])).is_err(), "空列表也算失败");
    }

    #[test]
    fn prompt_includes_boundaries_and_ids() {
        let m = ChallengeMaterial {
            thesis_id: 1,
            statement: "储能装机量将继续超预期".into(),
            status: "active".into(),
            confidence: 4,
            entity_name: "宁德时代".into(),
            falsifier: None,
            falsifier_verdict: None,
            support: vec![],
            oppose: vec![],
            mixed: vec![],
            events: vec![EventBrief {
                id: 7,
                event_date: "2026-10-30".into(),
                event_type: "财报".into(),
                fact: "营收同比增长 12%".into(),
                sentiment: "positive".into(),
                grade: "".into(),
                attached: false,
            }],
            unmounted: vec![],
            caliber_flags: vec![],
        };
        let p = build_prompt(&m);
        assert!(p.contains("事件#7"), "素材 id 必须进提示词，否则模型没有可引用的锚点");
        assert!(p.contains("没有设判据"), "缺判据要明确说出来");
        assert!(p.contains("priced-in"), "三类必须写进输出契约");
        assert!(p.contains("不要给买卖"));
    }

    #[test]
    fn find_caliber_returns_snippet() {
        let (term, snippet) = find_caliber("本期营收同比增长 12%").expect("应命中");
        assert_eq!(term, "同比");
        assert!(snippet.contains("同比"));
        assert!(find_caliber("营收增长 12%").is_none());
    }
}
