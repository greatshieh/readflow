//! LLM 结构化信息提取
//!
//! 职责：读取文章 → 组装提取 prompt → 调用云端 chat API → 容错解析 JSON 输出
//! → 产出 [`ExtractedEvent`] 列表。实体的归一化与落库不在此模块（见 [`super::normalize`]）。
//!
//! prompt 设计要点（与方案定稿一致）：
//! 1. 任务定性为"信息抽取员"而非"分析师"——禁止概括、禁止情绪判断、禁止补全原文没有的事实；
//! 2. event_type 必须从固定枚举中选，缺省维度输出空数组，抑制模型硬编；
//! 3. evidence 强制回填原文片段——反幻觉锚点 + 人工抽检依据；
//! 4. JSON-only 要求 + 代码侧围栏剥离双保险（本地/小参数云端模型常加 ```json 围栏）；
//! 5. few-shot 示例提升小参数模型的 schema 遵从度；
//! 6. temperature 0.1：提取任务确定性优先。

use sqlx::SqlitePool;

use crate::ai;
use crate::db::{Article, CustomEventType, Setting};

use super::ExtractedEvent;

/// 预设领域 → 事件类型枚举（与前端 `eventTypeLabels.ts` 的 PRESET_EVENT_TYPES 同源）
///
/// 用户可在设置里启用若干领域（取并集），再叠加自定义类型，
/// 共同构成「生效事件类型枚举」（见 [`effective_event_types`]）。
/// 模型输出不在此枚举内的 event_type 时该条事件直接丢弃（记日志），
/// 宁缺毋滥：脏枚举值会污染时间线筛选。
pub const PRESET_DOMAINS: &[(&str, &[&str])] = &[
    (
        "business",
        &[
            "product",       // 产品动态：发布、更新、下线、定价
            "executive",     // 高管变动：任命、离职、发言表态
            "ma",            // 并购与投资：收购、入股、合资
            "regulatory",    // 监管与合规：处罚、审查、新规影响
            "strategy",      // 战略意图：扩张、收缩、转型、组织调整
            "competition",   // 竞争格局：市场份额、对标、互操作
            "industry_signal", // 行业信号：供需、技术趋势、上下游变化
        ],
    ),
    (
        "academic",
        &[
            "paper",         // 论文：发表、接收、撤稿
            "grant",         // 经费：资助、立项、结题
            "clinical",      // 临床：试验进展、结果
            "conference",    // 会议：举办、投稿、获奖
            "hire",          // 人才：招募、流动
            "collaboration", // 合作：联合研究、共建平台
            "patent",        // 专利：申请、授权
            "dataset",       // 数据集：发布、开源
            "funding",       // 融资：轮次、金额
        ],
    ),
    (
        "policy",
        &[
            "legislation",   // 立法：法律、条例出台
            "enforcement",   // 执法：处罚、审查、整改
            "consultation",  // 征求意见：草案、听证
            "guideline",     // 指南：标准、规范发布
        ],
    ),
    (
        "finance",
        &[
            "earnings",        // 财报：营收、利润
            "profit_warning",  // 业绩预告 / 业绩修正（预增、预减、变脸）
            "rating",          // 评级：上调、下调、首次覆盖
            "ipo",             // 上市：申购、挂牌、过会
            "dividend",        // 分红：派息、送转
            "buyback",         // 回购 / 增持
            "reduce",          // 减持 / 股东抛售
            "restructuring",   // 重组 / 资产注入 / 剥离
            "financing",       // 再融资 / 定增 / 发债 / 可转债
            "unlock",          // 解禁 / 限售股流通
            "violation",       // 违规 / 立案 / 处罚 / 退市风险
            "margin",          // 融资融券 / 质押
            "northbound",      // 北向资金流向
            "dragon_tiger",    // 龙虎榜
        ],
    ),
];

/// settings 表中「启用领域」键名（存 JSON 数组，如 `["business","academic"]`）
pub const ENABLED_DOMAINS_KEY: &str = "enabled_event_domains";

/// 取某预设领域包含的事件类型；领域未知时返回空切片
fn preset_types(domain: &str) -> &'static [&'static str] {
    for (d, types) in PRESET_DOMAINS {
        if *d == domain {
            return types;
        }
    }
    &[]
}

/// 计算当前生效的事件类型枚举
///
/// = 用户启用的预设领域（settings.`enabled_event_domains`）的类型并集
///   + 自定义事件类型表（`custom_event_types`）的全部 value。
/// 两者都为空时返回空向量——此时抽取不会产出任何被认可的事件，
/// 调用方（设置页）应保证至少启用一个领域或添加自定义类型。
///
/// # 参数
/// * `pool` - 数据库连接池
///
/// # 返回值
/// 去重后的生效枚举（字符串值列表）
///
/// # 错误
/// settings / 自定义类型表读取失败时返回错误信息
pub(crate) async fn effective_event_types(pool: &SqlitePool) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    // 1. 启用领域（settings JSON 数组）
    if let Some(raw) = Setting::get(pool, ENABLED_DOMAINS_KEY).await? {
        if let Ok(domains) = serde_json::from_str::<Vec<String>>(&raw) {
            for d in domains {
                for t in preset_types(&d) {
                    out.push((*t).to_string());
                }
            }
        }
    }
    // 2. 自定义类型表
    for ct in CustomEventType::list(pool).await? {
        out.push(ct.value);
    }
    out.sort();
    out.dedup();
    Ok(out)
}

/// 送入模型的最大正文长度（字符数）
///
/// 提取并不需要全文：事件多集中在导语与前几段。截断到 8000 字符
/// 可显著控制 token 成本与延迟，同时覆盖绝大多数文章的全部关键事实。
const MAX_CONTENT_CHARS: usize = 8000;

/// 组装结构化提取 prompt
///
/// 结构：任务定性 → 固定枚举说明 → 输出 schema → **已知实体清单** → few-shot 示例 → 正文。
/// 正文放在最后，让模型先带着明确的输出契约再读内容。
///
/// # 参数
/// * `title` - 文章标题
/// * `published` - 文章发布日（`YYYY-MM-DD`，空串表示未知）——相对时间折算的基准
/// * `content` - 纯文本正文（调用方已做 HTML 剥离与截断）
/// * `event_types` - 生效的事件类型枚举（预设领域并集 + 自定义类型）
/// * `known` - 已知实体清单段落（见 `research::aliases::render_known`），空串表示跳过
///
/// # 返回值
/// 完整提示词
fn build_extract_prompt(
    title: &str,
    published: &str,
    content: &str,
    event_types: &[String],
    known: &str,
) -> String {
    // 枚举清单：用顿号连接，作为"只能从以下枚举选择"的候选
    let enum_list = if event_types.is_empty() {
        String::new()
    } else {
        event_types.join("、")
    };
    // few-shot 用枚举里的真实取值，避免示例类型不在枚举内被模型照搬后丢弃
    let (ex_a, ex_b) = match event_types.len() {
        0 => ("product".to_string(), "executive".to_string()),
        1 => (event_types[0].clone(), event_types[0].clone()),
        _ => (event_types[0].clone(), event_types[1].clone()),
    };
    // 已知实体段：只有库里已有实体时才出现。
    // 这段是"自动不分裂"的主路径——模型看到清单就会照抄规范名，
    // 归一化随即命中已有实体，`aliases` 自动累积（见 research::aliases 模块头）。
    let known_section = render_known_section(known);
    // 发布日期是相对时间折算的基准：「昨日」「上周五」「三天前」这类写法要靠它
    // 才落得成绝对日期。空串时整行不出现——没有基准就别摆一个空的参照物，
    // 模型只会更倾向于自己编一个日期。
    let published_line = if published.trim().is_empty() {
        String::new()
    } else {
        format!("\n发布日期：{}", published.trim())
    };
    format!(
        "你是一名严格的信息抽取员，负责从行业与公司研究类文章中抽取结构化事件。\
你不是分析师：禁止概括、禁止情绪判断、禁止推测，只抽取原文明确陈述的事实。\
每条事件必须同时满足以下要求：

1. event_type 只能从以下枚举中选择：
   {enum_list}
2. fact 是一句客观事实（50字以内），不得改写为评价或概括
3. evidence 必须是原文中连续的片段（原样复制，不得超过60字），用于溯源
4. event_date 为事件发生日期（YYYY-MM-DD）。文中写「昨日」「今日」「本周一」「三天前」\
「上季度」这类相对时间时，**按文末给出的文章发布日期折算成绝对日期**；\
只有全文完全没有时间线索时才留空字符串
5. canonical_name 为实体规范名（用最通用的完整名称）；\
aliases 列出文中出现的其他写法；entity_type 从 company/person/product/industry/other 中选择。\
**aliases 只收同一实体的其他写法**（音译、缩写、全称、旧名）；\
不要把人物、产品、母公司、子公司或相关方列为别名——那会把两家不同的东西并成一个
5.1 canonical_name 必须**恰好是一个实体**。一句话涉及多家公司（如“英特尔、高通、AMD 同时涨价”）时\
拆成多条事件，每家一条，不得把几个名字拼成一个 canonical_name
6. sentiment 判断事件对市场的影响倾向（positive/negative/neutral），置信度 0-1
7. 若文章涉及财务数据（营收、利润、增长率等），提取 financial_metrics 列表，\
每项为 [指标, 数值]。指标**优先从以下枚举中选择**（左边是唯一允许的写法，右边是含义）：\
revenue 营收、revenue_growth 营收增速、net_profit 净利润、net_profit_growth 净利润增速、\
gross_margin 毛利率、operating_margin 营业利润率、eps 每股收益、market_cap 总市值、\
pe 市盈率、pb 市净率、capex 资本开支、free_cash_flow 自由现金流、\
operating_cash_flow 经营现金流、debt_ratio 资产负债率、roe 净资产收益率、\
price_change 股价涨跌幅、guidance 业绩指引、acquisition_price 收购金额。\
枚举内必须**原样使用上面的英文键**，不要自造新键——不要写 capex_2026、q3_revenue、\
revenue_yoy 这类带时间或修饰前缀的形式（时间口径写进数值或忽略，同一篇文章里同一指标只抽一条）；\
确不属于以上枚举的指标（如用户数、出货量、数据中心营收），**直接用中文写指标名**，\
不要译成英文。数值保留原文写法（含单位），不要换算、不要补单位
8. 文章中没有可抽取的事件时输出 {{\"events\": []}}；某个维度没有事实就不要编造
{known_section}
输出格式（只输出 JSON，不要任何其他文字或代码围栏）：
{{\"events\": [{{\"canonical_name\": \"...\", \"aliases\": [\"...\"], \
\"entity_type\": \"company\", \"event_type\": \"product\", \
\"event_date\": \"2026-09-20\", \"fact\": \"...\", \"evidence\": \"...\", \
\"sentiment\": \"positive\", \"sentiment_confidence\": 0.85, \
\"financial_metrics\": [[\"metric_key\", \"metric_value\"]}}]}}

示例：
文章（发布于 2025-04-10）：OpenAI 宣布以 30 亿美元收购 io Devices，CEO 奥特曼称将进军硬件领域。
输出：{{\"events\": [{{\"canonical_name\": \"OpenAI\", \"aliases\": [], \
\"entity_type\": \"company\", \"event_type\": \"{ex_a}\", \"event_date\": \"2025-04-10\", \
\"fact\": \"OpenAI 以30亿美元收购io Devices\", \
\"evidence\": \"OpenAI 宣布以 30 亿美元收购 io Devices\", \
\"sentiment\": \"positive\", \"sentiment_confidence\": 0.9, \
\"financial_metrics\": [[\"acquisition_price\", \"30亿美元\"]}}, \
{{\"canonical_name\": \"OpenAI\", \"aliases\": [], \"entity_type\": \"company\", \
\"event_type\": \"{ex_b}\", \"event_date\": \"2025-04-10\", \
\"fact\": \"OpenAI 将进军硬件领域\", \"evidence\": \"奥特曼称将进军硬件领域\", \
\"sentiment\": \"neutral\", \"sentiment_confidence\": 0.7, \
\"financial_metrics\": []}}]}}

现在处理以下文章。

标题：{title}{published_line}

正文：
{content}"
    )
}

/// 从模型输出中容错地解析出事件列表
///
/// 剥离代码围栏、截取 JSON 片段这套降级逻辑在 [`super::parse_json_loose`]，
/// 本函数只负责"取出 events 字段并按 [`ExtractedEvent`] 反序列化"。
/// 全部失败时返回空列表而不是错误——批量提取场景下单篇解析失败
/// 不应中断整批任务，调用方以"0 条事件"记录该篇即可。
///
/// # 参数
/// * `raw` - 模型原始输出文本
///
/// # 返回值
/// 解析出的事件列表（可能为空）
fn parse_events_loose(raw: &str) -> Vec<ExtractedEvent> {
    let Some(value) = super::parse_json_loose(raw) else {
        return Vec::new();
    };
    // 模型偶尔省略外层对象，直接给数组：此时 value 本身就是事件数组
    let events_value = value.get("events").cloned().unwrap_or(value);
    serde_json::from_value::<Vec<ExtractedEvent>>(events_value).unwrap_or_default()
}

/// 过滤非法事件：枚举校验 + 空事实剔除
///
/// 证据允许为空（部分模型偶发漏填，事实本身仍有价值），
/// 但 fact 与 event_type 是事件库的底线，不合规直接丢弃。
/// `valid_types` 为生效事件类型枚举（预设领域并集 + 自定义类型），
/// 由调用方在抽取前算好并透传（见 [`effective_event_types`]）。
///
/// # 参数
/// * `events` - 模型输出的事件列表
/// * `valid_types` - 生效事件类型枚举
///
/// # 返回值
/// 校验通过的事件列表
fn validate_events(events: Vec<ExtractedEvent>, valid_types: &[String]) -> Vec<ExtractedEvent> {
    events
        .into_iter()
        .filter(|e| {
            // fact 为空说明模型没抽出有效事实，丢弃
            if e.fact.trim().is_empty() {
                return false;
            }
            // event_type 不在枚举内说明模型幻觉或 schema 遵从失败，丢弃并记日志
            if !valid_types.contains(&e.event_type) {
                eprintln!(
                    "[research] 丢弃非法 event_type 的事件: {} (fact: {})",
                    e.event_type,
                    e.fact.chars().take(30).collect::<String>()
                );
                return false;
            }
            true
        })
        .collect()
}

/// 渲染提示词里的「已收录实体」段落
///
/// 单独抽出来是因为它要用在**两处**：默认提示词里（[`build_extract_prompt`]）
/// 和用户自定义提示词的后面。自定义提示词描述"抽什么"，而这份清单约束的是
/// "抽出来的名字怎么叫"——那是归一化的前提，属于系统约束，不该因为用户换了
/// 提示词就失效。两处各写一份的话，改一处的措辞就会让两条路径的命名口径分叉。
///
/// # 参数
/// * `known` - 实体清单正文（空串表示库中无实体，返回空串）
///
/// # 返回值
/// 可直接拼进提示词的段落，以换行开头
fn render_known_section(known: &str) -> String {
    if known.trim().is_empty() {
        return String::new();
    }
    format!(
        "\n已收录的实体（若正文提到的是同一个实体，canonical_name 必须**原样照抄**下面的名字，\
不得翻译、不得改写、不得另起新名；文中出现的其它写法请放进 aliases）：\n{}\n",
        known.trim_end()
    )
}

/// 对单篇文章执行结构化提取（只提取，不落库）
///
/// # 参数
/// * `pool` - 数据库连接池
/// * `article_id` - 文章 ID
/// * `provider` - AI 提供商配置
/// * `custom_extract_prompt` - 可选的自定义提取 prompt；若为空则使用默认 prompt
/// * `effective` - 生效的事件类型枚举
/// * `known` - 已知实体清单段落；批量调用时由调用方读一次、整批复用
///
/// # 返回值
/// 校验通过的事件列表；文章无内容或模型无可抽取事件时为空列表
///
/// # 错误
/// 文章不存在、网络请求失败时返回错误信息（JSON 解析失败不视为错误）
pub async fn extract_article(
    pool: &SqlitePool,
    article_id: i64,
    provider: &ai::AIProvider,
    custom_extract_prompt: Option<&str>,
    effective: &[String],
    known: &str,
) -> Result<Vec<ExtractedEvent>, String> {
    let article = sqlx::query_as::<_, Article>("SELECT * FROM articles WHERE id = ? LIMIT 1")
        .bind(article_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("文章不存在: {}", article_id))?;

    // 与摘要链路一致：入库的 content 是 HTML，先剥成纯文本再送模型，
    // 避免 token 浪费与标签干扰；按字符截断控制成本
    let raw = format!("{}\n\n{}", article.summary, article.content);
    let text = ai::html_to_text(&raw);
    let truncated: String = if text.chars().count() > MAX_CONTENT_CHARS {
        text.chars().take(MAX_CONTENT_CHARS).collect()
    } else {
        text
    };

    // 相对时间折算的基准：用本地日期（与界面显示一致）。按 UTC 取会在晚上发布的
    // 文章上整体差一天，而「昨日」正是最容易差在这一天上。
    let published = article
        .published_at
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%Y-%m-%d")
                .to_string()
        })
        .unwrap_or_default();

    let prompt = if let Some(custom) = custom_extract_prompt {
        // 自定义提示词里通常没写「发布日期」这一行，但模型仍可用它折算相对时间；
        // 用户自己写的要求与这一行并存，不冲突。
        let published_line = if published.is_empty() {
            String::new()
        } else {
            format!("\n发布日期：{}", published)
        };
        format!(
            "{}{}\n\n现在处理以下文章。\n\n标题：{}{}\n\n正文：\n{}",
            custom,
            render_known_section(known),
            article.title,
            published_line,
            truncated
        )
    } else {
        build_extract_prompt(&article.title, &published, &truncated, effective, known)
    };
    let raw_output = ai::chat_completion(provider, &prompt, Some(0.1), "指标提取").await?;

    let mut events = validate_events(parse_events_loose(&raw_output), effective);
    if events.is_empty() {
        eprintln!("[research] 文章 {} 未抽出事件（或解析失败）", article_id);
    } else {
        // 注入来源：事件本身不含文章信息，但通知需要「来源」标注；
        // article_title/link 为 serde skip 字段，由抽取链路在此统一填充
        for e in &mut events {
            e.article_title = Some(article.title.clone());
            e.article_link = Some(article.link.clone());
        }
    }
    Ok(events)
}

/// 标记文章已完成提取尝试
///
/// 记录的是"尝试过"而不是"抽到了事件"：模型明确回答"没有可抽取的事实"（输出空数组）
/// 也是一次有效结论，不该每轮重新付费问一遍。因此**成功拿到回答就置位**，
/// 只有网络/HTTP 层失败（`extract_article` 返回 `Err`）才留空，让下一轮重试。
///
/// # 参数
/// * `pool` - 数据库连接池
/// * `article_id` - 文章 ID
///
/// # 错误
/// 数据库写入失败时返回错误信息
pub async fn mark_extracted(pool: &SqlitePool, article_id: i64) -> Result<(), String> {
    sqlx::query("UPDATE articles SET ai_extracted_at = CURRENT_TIMESTAMP WHERE id = ?")
        .bind(article_id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// 批量提取：对命中粗筛阈值且尚未尝试提取的文章逐篇处理
///
/// 粗筛闸门有两条：`entity_score >= min_score`（命中关注实体）与
/// `ai_extracted_at IS NULL`（未尝试过）。后者必须写在 SQL 里而不是取完再在内存里过滤：
/// 若"先按时间取最新 N 篇、再把已提取的剔掉"，最新 N 篇提完之后本任务就会永远
/// 处理 0 篇——更早的未提取文章再也挤不进候选窗口。写进 WHERE 后 LIMIT 才真正
/// 落在"待处理的最新 N 篇"上。
///
/// 单篇失败（网络抖动 / 文章异常 / 归一化入库失败）只记日志继续下一篇，不中断整批。
///
/// # 参数
/// * `pool` - 数据库连接池
/// * `provider` - AI 提供商配置
/// * `min_score` - 粗筛阈值（entity_score 下限）
/// * `limit` - 本批次最多处理的文章数
///
/// 判断事件是否达到"值得弹预警"的显著度（强情感）
///
/// 事件预警（P0-D）的筛选门槛：只有情感倾向明确（positive / negative）
/// 且模型对情感判断有足够把握（置信度 >= 0.7）的事件才推送，
/// 避免把中性或模型拿不准的事件当成"重大事件"打扰用户。
/// 文章级 entity_score 粗筛已在调用方完成（只处理命中关注实体的文章），
/// 这里只补情感维度的二道筛。被 [`crate::notify::send_event_alert`] 复用，
/// 因此暴露为 `pub(crate)`。
///
/// # 参数
/// * `e` - 抽取出的原始事件
///
/// # 返回值
/// 值得推送给 P0-D 预警时返回 `true`
pub(crate) fn is_significant(e: &ExtractedEvent) -> bool {
    matches!(
        e.sentiment.as_deref(),
        Some("positive") | Some("negative")
    ) && e.sentiment_confidence.unwrap_or(0.0) >= 0.7
}

/// # 返回值
/// `(处理的文章数, 新增事件数, 本批抽取出的全部事件列表)`
///
/// # 错误
/// 候选筛选查询失败时返回错误信息；单篇提取/入库失败不计为整体错误
pub async fn extract_batch(
    pool: &SqlitePool,
    provider: &ai::AIProvider,
    min_score: i64,
    limit: i64,
) -> Result<(usize, u64, Vec<ExtractedEvent>), String> {
    // 只取 id：后续 extract_article 会按 id 自行取回整行，这里没必要把正文一并拉进内存
    let candidates = sqlx::query_scalar::<_, i64>(
        "SELECT id FROM articles \
         WHERE entity_score >= ? AND ai_extracted_at IS NULL \
         ORDER BY published_at DESC LIMIT ?",
    )
    .bind(min_score)
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;

    // 整批抽取共用同一套生效枚举：预设领域并集 + 自定义类型，
    // 只算一次避免每篇重复读库；空枚举会让所有事件被 validate 丢弃（无类型可归类）。
    let effective = effective_event_types(pool).await?;
    // 已知实体清单同理：整批读一次。它在抽取期间不会变（本批新建的实体会被
    // 归一化的内存索引接住），所以不必每篇重读。
    let known = super::aliases::known_block(pool).await?;

    let mut processed = 0usize;
    let mut total_events: u64 = 0;
    // 收集本批抽取出的全部事件：P0-D 强情感预警与 P1-F 实体规则预警都在
    // notify 侧按各自门槛二次筛选，这里只负责原样回传，避免重复往返查库
    let mut all_events: Vec<ExtractedEvent> = Vec::new();
    for article_id in candidates {
        match extract_article(pool, article_id, provider, None, &effective, &known).await {
            Ok(events) => {
                // 入库失败只影响本篇：标记留在未置位状态，下一轮会重试
                match super::normalize::normalize_and_store_events(
                    pool,
                    article_id,
                    &events,
                    &provider.model,
                    Some(provider),
                )
                .await
                {
                    Ok(inserted) => {
                        // 标记放在最后：先落事件再置位，中途失败时不会出现
                        // "标记为已提取但事件一条没进库"的静默丢失
                        if let Err(e) = mark_extracted(pool, article_id).await {
                            eprintln!("[research] 文章 {} 标记提取时间失败: {}", article_id, e);
                        }
                        processed += 1;
                        total_events += inserted;
                        // 原样收集本篇全部事件，预警的二道筛（强情感 / 实体规则）
                        // 统一下沉到 notify 侧，这里不内置任何门槛
                        for e in &events {
                            all_events.push(e.clone());
                        }
                    }
                    Err(e) => {
                        eprintln!("[research] 文章 {} 事件入库失败，跳过: {}", article_id, e)
                    }
                }
            }
            // 单篇失败不中断整批：批量任务的价值在推进整体进度
            Err(e) => eprintln!("[research] 文章 {} 提取失败，跳过: {}", article_id, e),
        }
    }
    Ok((processed, total_events, all_events))
}

/// 实体名称 + 别名（供文本匹配文章时取关键词）
#[derive(Debug, Clone, sqlx::FromRow)]
struct EntityNameAlias {
    name: String,
    aliases: String,
}

/// 为单个实体重抽历史事件：对库内标题/摘要文本命中该实体名称的文章逐篇跑 AI 抽取，
/// 把既往未识别的事件补进 `research_events`，让用户「研究方向变更后」也能看到历史汇总。
///
/// 与批量提取的区别：不依赖 `ai_extracted_at` 闸门，按文本匹配主动补抽；抽完仍标记
/// `ai_extracted_at` 与批量同一口径，避免后续批量任务重复付费。无 AI 事件命中的普通
/// 相关文章已由 `list_articles_by_entity` 的 name 匹配零成本展示，本函数只负责补齐事件。
///
/// # 参数
/// * `pool` - 数据库连接池
/// * `entity_id` - 实体 ID
///
/// # 返回值
/// 人类可读的结果描述（重抽篇数 + 新增事件数）
///
/// # 错误
/// 提供商未配置或查询失败时返回错误信息
pub async fn reextract_entity(pool: &SqlitePool, entity_id: i64) -> Result<String, String> {
    // 取实体名 + 别名，用于文本命中文章
    let ent = sqlx::query_as::<_, EntityNameAlias>("SELECT name, aliases FROM entities WHERE id = ?")
        .bind(entity_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("实体不存在: {}", entity_id))?;
    let name = ent.name.clone();
    let aliases_str = ent.aliases.clone();

    // 关键词：实体名 + 别名（JSON 数组优先，非法回退逗号分隔），过滤空串与过短词
    let mut keywords: Vec<String> = Vec::new();
    let mut add_kw = |k: &str| {
        let t = k.trim();
        if !t.is_empty() && t.chars().count() >= 2 {
            keywords.push(t.to_string());
        }
    };
    add_kw(&name);
    if let Ok(arr) = serde_json::from_str::<Vec<String>>(&aliases_str) {
        for a in arr {
            add_kw(&a);
        }
    } else {
        for a in aliases_str.split(',') {
            add_kw(a);
        }
    }
    if keywords.is_empty() {
        return Ok("该实体无名称/别名，无法匹配文章".to_string());
    }

    // 构造参数化 LIKE 查询，取命中文章 id（转义 % / _ 通配符，避免关键词含特殊字符时语义错位）
    let mut conds: Vec<String> = Vec::new();
    let mut binds: Vec<String> = Vec::new();
    for kw in &keywords {
        let esc = kw.replace('%', "\\%").replace('_', "\\_");
        conds.push("(title LIKE ? ESCAPE '\\' OR summary LIKE ? ESCAPE '\\')".to_string());
        binds.push(format!("%{}%", esc));
        binds.push(format!("%{}%", esc));
    }
    let where_sql = conds.join(" OR ");
    let sql = format!("SELECT id FROM articles WHERE {}", where_sql);
    let mut q = sqlx::query_scalar::<_, i64>(&sql);
    for b in &binds {
        q = q.bind(b);
    }
    let article_ids = q.fetch_all(pool).await.map_err(|e| e.to_string())?;

    if article_ids.is_empty() {
        return Ok("未找到标题/摘要命中该实体的文章".to_string());
    }

    // 装配 AI 提供商（默认 agnes，与手动单篇提取同一默认）与生效事件类型枚举
    let provider = match ai::load_provider(pool, "agnes").await {
        Ok(p) => p,
        Err(e) => return Err(format!("AI 提供商未配置：{}", e)),
    };
    let effective = effective_event_types(pool).await?;
    // 重抽是"补历史"，同样要带上已知实体清单，否则补进来的名字又是一批新实体
    let known = super::aliases::known_block(pool).await?;

    let mut processed = 0usize;
    let mut total_events: u64 = 0;
    for article_id in article_ids {
        match extract_article(pool, article_id, &provider, None, &effective, &known).await {
            Ok(events) => {
                if events.is_empty() {
                    continue;
                }
                match super::normalize::normalize_and_store_events(
                    pool,
                    article_id,
                    &events,
                    &provider.model,
                    Some(&provider),
                )
                .await
                {
                    Ok(inserted) => {
                        if let Err(e) = mark_extracted(pool, article_id).await {
                            eprintln!("[research] 文章 {} 标记提取时间失败: {}", article_id, e);
                        }
                        processed += 1;
                        total_events += inserted;
                    }
                    Err(e) => eprintln!("[research] 文章 {} 事件入库失败，跳过: {}", article_id, e),
                }
            }
            Err(e) => eprintln!("[research] 文章 {} 提取失败，跳过: {}", article_id, e),
        }
    }

    Ok(format!(
        "重抽 {} 篇文章，新增 {} 条历史事件（实体：{}）",
        processed, total_events, name
    ))
}

#[cfg(test)]
mod tests {
    //! `is_significant` 的纯函数验证
    //!
    //! 只测情感门槛逻辑（强情感且置信度 >= 0.7 才推送）；
    //! 文章级实体粗筛不在此模块，由调用方的 entity_score WHERE 条件负责。

    use super::*;

    /// 财务指标键必须收口到固定枚举
    ///
    /// 这条锁的是"界面不再出现英文键"的上游保证：键由模型自由生成时会繁殖出
    /// `capex_2026` / `q3_revenue` 这种一次性变体，前端只能靠词根拼装猜中文。
    /// 提示词里的三件事缺一不可——枚举清单、禁止自造、枚举外用中文。
    #[test]
    fn prompt_pins_financial_metric_keys() {
        let prompt = build_extract_prompt("标题", "2026-12-04", "正文", &[], "");
        assert!(prompt.contains("revenue_growth"), "应列出标准键");
        assert!(prompt.contains("market_cap"));
        assert!(prompt.contains("不要自造新键"));
        assert!(prompt.contains("直接用中文写指标名"), "枚举外应保留为中文");
    }

    /// 相对时间必须有折算基准
    ///
    /// 抽取层六成事件拿不到 `event_date`：快讯几乎全用「昨日」「本周一」这类
    /// 相对写法，而旧提示词只说"未明确提到就留空"，示例里两条事件也把
    /// `event_date` 写成空串——等于在教模型留空。发布日期是唯一能把相对时间
    /// 落成绝对日期的基准，示例必须示范一个真实日期。
    #[test]
    fn prompt_anchors_relative_dates() {
        let prompt = build_extract_prompt("标题", "2026-12-04", "正文", &[], "");
        assert!(prompt.contains("发布日期：2026-12-04"), "应传入折算基准");
        assert!(prompt.contains("折算成绝对日期"));
        assert!(
            !prompt.contains("\"event_date\": \"\""),
            "示例不应示范空日期"
        );

        // 没有发布日时整行不出现，不摆一个空的参照物
        let bare = build_extract_prompt("标题", "", "正文", &[], "");
        assert!(!bare.contains("发布日期："));
    }

    /// 构造一条测试事件（仅填充 `is_significant` 关心的字段）
    fn make(sentiment: Option<&str>, conf: Option<f64>) -> ExtractedEvent {
        ExtractedEvent {
            canonical_name: "测试实体".to_string(),
            aliases: vec![],
            entity_type: "company".to_string(),
            event_type: "product".to_string(),
            event_date: String::new(),
            fact: "发生了一件事".to_string(),
            evidence: String::new(),
            sentiment: sentiment.map(|s| s.to_string()),
            sentiment_confidence: conf,
            financial_metrics: None,
            article_title: None,
            article_link: None,
        }
    }

    #[test]
    fn is_significant_accepts_strong_sentiment() {
        assert!(is_significant(&make(Some("positive"), Some(0.9))));
        assert!(is_significant(&make(Some("negative"), Some(0.85))));
    }

    #[test]
    fn is_significant_rejects_weak_or_neutral() {
        // 置信度不足
        assert!(!is_significant(&make(Some("positive"), Some(0.5))));
        // 中性情感不推送
        assert!(!is_significant(&make(Some("neutral"), Some(0.95))));
        // 缺失情感
        assert!(!is_significant(&make(None, Some(0.9))));
        // 缺失置信度
        assert!(!is_significant(&make(Some("positive"), None)));
    }

    /// 构造一条指定事件类型的测试事件（用于 validate_events 校验）
    fn make_with_type(event_type: &str) -> ExtractedEvent {
        let mut e = make(Some("positive"), Some(0.9));
        e.event_type = event_type.to_string();
        e
    }

    #[test]
    fn validate_events_accepts_effective_enum() {
        // 多域并集 + 自定义：paper（学术）/ clinical（学术）/ 临床试验（自定义）都应通过
        let valid = vec![
            "paper".to_string(),
            "clinical".to_string(),
            "临床试验".to_string(),
        ];
        let events = vec![
            make_with_type("paper"),
            make_with_type("clinical"),
            make_with_type("临床试验"),
        ];
        assert_eq!(validate_events(events, &valid).len(), 3);
    }

    #[test]
    fn validate_events_rejects_out_of_enum() {
        // 生效枚举只有学术类，商业类的 product 应被丢弃
        let valid = vec!["paper".to_string(), "clinical".to_string()];
        let events = vec![
            make_with_type("paper"),
            make_with_type("product"), // 不在生效枚举内
            make_with_type(""),        // 空类型
        ];
        let kept = validate_events(events, &valid);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].event_type, "paper");
    }

    #[test]
    fn validate_events_drops_empty_fact() {
        let valid = vec!["product".to_string()];
        let mut e = make_with_type("product");
        e.fact = String::new(); // 事实为空，底线不合规
        assert_eq!(validate_events(vec![e], &valid).len(), 0);
    }

    /// 容错解析：围栏、前后夹带说明文字、裸数组、纯文本
    ///
    /// 这四条路径来自真实模型的四种输出习惯。解析失败的表现是"0 条事件"，
    /// 与"文章确实没事件"无法区分——不测就只能等用户发现漏抽。
    #[test]
    fn parse_events_loose_handles_wrapped_output() {
        let body = r#"{"events":[{"canonical_name":"OpenAI","event_type":"product","fact":"发布 GPT-5"}]}"#;
        for raw in [
            body.to_string(),
            format!("```json\n{}\n```", body),
            format!("结果如下：\n{}\n以上。", body),
        ] {
            let events = parse_events_loose(&raw);
            assert_eq!(events.len(), 1, "应能解析出事件: {}", raw);
            assert_eq!(events[0].canonical_name, "OpenAI");
        }
        // 裸数组：模型偶尔省略外层 {"events": ...}
        let bare = r#"[{"canonical_name":"Anthropic","event_type":"ma","fact":"完成融资"}]"#;
        assert_eq!(parse_events_loose(bare).len(), 1);
        // 完全不是 JSON：返回空而不是 panic（单篇失败不能中断整批）
        assert!(parse_events_loose("抱歉，我无法处理这段内容").is_empty());
    }
}
