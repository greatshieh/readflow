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
/// 用户启用的预设领域（settings.`enabled_event_domains`）的类型并集，
/// 再加上自定义事件类型表（`custom_event_types`）的全部 value。
///
/// 两者都为空时返回空向量——此时抽取不会产出任何被认可的事件，
/// 调用方（设置页）应保证至少启用一个领域或添加自定义类型。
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

/// 单篇文章最多归属的主题数
///
/// 提示词里说"0–2 个"，但模型偶尔给 3–4 个。截断而不是丢弃：清单顺序即相关度，
/// 多出来的那几个通常正是"沾边但不算"的。上限存在的意义是防一个主题包打天下——
/// 一篇文章挂 6 个主题，等于这 6 个主题都失去区分度。
pub const MAX_TOPICS_PER_ARTICLE: usize = 2;

/// 组装结构化提取 prompt
///
/// 结构：任务定性 → 固定枚举说明 → 输出 schema → 已知实体清单 → 主题归属 → few-shot 示例 → 正文。
/// 正文放在最后，让模型先带着明确的输出契约再读内容。
fn build_extract_prompt(
    title: &str,
    published: &str,
    content: &str,
    event_types: &[String],
    known: &str,
    topic_block: &str,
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
    // 主题段：只在「库里已经有主题」时出现。空清单时整段不出现——
    // 摆一个空清单等于邀请模型自己编主题名，那和"实体别名分裂"是同一类问题。
    let topic_section = render_topic_section(topic_block);
    // 没有主题清单时，连输出契约里都不出现 `topics` 字段：
    // schema 里摆一个带示例值的字段，等于请模型照着编名字。宁可少一个字段，
    // 也不要每篇文章都产出几个必然被丢弃的假主题。
    let (topics_field, topics_empty_field, topics_note) = if topic_section.is_empty() {
        (String::new(), String::new(), String::new())
    } else {
        (
            "\"topics\": [\"固态电池\"], ".to_string(),
            "\"topics\": [], ".to_string(),
            "\n`topics` 是**文章级**的：整篇文章在讲哪几个主题，不是每条事件各属什么主题。\n".to_string(),
        )
    };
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
不要译成英文。数值保留原文写法（含单位），不要换算、不要补单位。\
另在**事件级**输出 `financial_period`：这批财务数据所属期间，只写三种形式之一——\
2026-Q3（单季）、2026H1（半年）、2026（全年 / 只说到年）。原文没说清就留空字符串，\
**不要猜**：留空表示没抽到，猜一个错的期间会让「同一指标的跨来源比对」比错对象
8. 文章中没有可抽取的事件时输出 {{{topics_empty_field}\"events\": []}}；某个维度没有事实就不要编造
9. 另在**顶层**输出 `source_grade`，标明这篇文章的来源一手性，只能取以下四值之一：\
announcement（公司自己发布的公告 / 招股书 / 定期报告）、kol（个人观点、专栏、访谈中的主观判断）、\
report（媒体或机构撰写的新闻报道）、repost（明确标注转载、援引、转述他家的稿件）。\
按**这篇文章本身是怎么来的**判，不要按事件内容的性质判：一篇转述别人公告的新闻稿是 repost，\
不是 announcement。判不出来就把该字段留空字符串，不要猜——留空表示「未判定」，\
比标错一档的代价小。可选再给一个 `grade_reason`（20 字内，说明依据）
{known_section}{topic_section}
输出格式（只输出 JSON，不要任何其他文字或代码围栏）：
{{{topics_field}\"source_grade\": \"report\", \"grade_reason\": \"\", \"events\": [{{\"canonical_name\": \"...\", \"aliases\": [\"...\"], \
\"entity_type\": \"company\", \"event_type\": \"product\", \
\"event_date\": \"2026-09-20\", \"fact\": \"...\", \"evidence\": \"...\", \
\"sentiment\": \"positive\", \"sentiment_confidence\": 0.85, \
\"financial_metrics\": [[\"metric_key\", \"metric_value\"]], \"financial_period\": \"2026-Q3\"}}]}}

{topics_note}
示例：
文章（发布于 2025-04-10）：OpenAI 宣布以 30 亿美元收购 io Devices，CEO 奥特曼称将进军硬件领域。
输出：{{{topics_empty_field}\"events\": [{{\"canonical_name\": \"OpenAI\", \"aliases\": [], \
\"entity_type\": \"company\", \"event_type\": \"{ex_a}\", \"event_date\": \"2025-04-10\", \
\"fact\": \"OpenAI 以30亿美元收购io Devices\", \
\"evidence\": \"OpenAI 宣布以 30 亿美元收购 io Devices\", \
\"sentiment\": \"positive\", \"sentiment_confidence\": 0.9, \
\"financial_metrics\": [[\"acquisition_price\", \"30亿美元\"]], \"financial_period\": \"2025\"}}, \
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

/// 一次抽取的产物：事件 + 文章级主题归属
///
/// 主题不挂到每条事件上：同一篇文章里的事件基本同属一个主题，逐条重复只会
/// 放大 token 与"模型给同文不同事件标了不同主题"这种自相矛盾。
#[derive(Debug, Clone, Default)]
pub struct ExtractOutcome {
    /// 校验通过的事件
    pub events: Vec<ExtractedEvent>,
    /// 命中的主题名（已去空、去重、截断到 [`MAX_TOPICS_PER_ARTICLE`]；尚未映射为 id）
    pub topics: Vec<String>,
    /// 模型判定的来源档（`None` 表示未判定或模型给了非法值——两者都按未判定处理）
    pub grade: Option<String>,
    /// 模型的判定理由（可空）
    pub grade_reason: String,
}

/// 从模型输出中容错地解析出事件与主题
///
/// 剥离代码围栏、截取 JSON 片段这套降级逻辑在 [`super::parse_json_loose`]，
/// 本函数只负责"取出 events / topics 字段并反序列化"。
/// 全部失败时返回空值而不是错误——批量提取场景下单篇解析失败
/// 不应中断整批任务，调用方以"0 条事件"记录该篇即可。
///
/// topics 只做形状清理（非字符串元素忽略、空串丢弃、去重、截断），
/// 不校验名字是否在清单内——那是 `topics::resolve_names` 的职责：
/// 清单可能在本批抽取期间被用户改过，校验只能贴着写入那一刻做。
fn parse_extract_output(raw: &str) -> ExtractOutcome {
    let Some(value) = super::parse_json_loose(raw) else {
        return ExtractOutcome::default();
    };
    // 模型偶尔省略外层对象，直接给数组：此时 value 本身就是事件数组，没有 topics 可读。
    // 先判形状再取值，避免 `cloned().unwrap_or(value)` 把 value 整体移走。
    let events: Vec<ExtractedEvent> = if value.is_array() {
        serde_json::from_value(value.clone()).unwrap_or_default()
    } else {
        value
            .get("events")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default()
    };

    let mut topics: Vec<String> = Vec::new();
    if let Some(arr) = value.get("topics").and_then(|v| v.as_array()) {
        for item in arr {
            // 模型偶尔写成 {"name": "..."}：能救就救，救不了就跳过。
            // 不值得为它再加一条宽松解析路径——主题漏标的代价远小于误标。
            let name = match item.as_str() {
                Some(s) => s.to_string(),
                None => match item.get("name").and_then(|v| v.as_str()) {
                    Some(n) => n.to_string(),
                    None => continue,
                },
            };
            let name = name.trim();
            if name.is_empty() || topics.iter().any(|t| t == name) {
                continue;
            }
            topics.push(name.to_string());
        }
    }
    topics.truncate(MAX_TOPICS_PER_ARTICLE);

    // 来源档：只认四值 + 本机档，别的一律当未判定。模型偶尔会写
    // "official"/"news"/"转载" 这类同义词，猜它想说的是哪一档，正是
    // "把不知道标成报道"的另一条路径。
    let grade = value
        .get("source_grade")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| crate::grade::is_valid(s));
    let grade_reason = value
        .get("grade_reason")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().chars().take(40).collect::<String>())
        .unwrap_or_default();

    ExtractOutcome {
        events,
        topics,
        grade,
        grade_reason,
    }
}

/// 过滤非法事件：枚举校验 + 空事实剔除
///
/// 证据允许为空（部分模型偶发漏填，事实本身仍有价值），
/// 但 fact 与 event_type 是事件库的底线，不合规直接丢弃。
/// `valid_types` 为生效事件类型枚举（预设领域并集 + 自定义类型），
/// 由调用方在抽取前算好并透传（见 [`effective_event_types`]）。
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
/// 单独抽出来是因为它要用在两处：默认提示词里（[`build_extract_prompt`]）
/// 和用户自定义提示词的后面。自定义提示词描述"抽什么"，而这份清单约束的是
/// "抽出来的名字怎么叫"——那是归一化的前提，属于系统约束，不该因为用户换了
/// 提示词就失效。两处各写一份的话，改一处的措辞就会让两条路径的命名口径分叉。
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

/// 渲染提示词里的「已有主题」段落
///
/// 与 `topics::render_prompt_block` 的关系：那边负责列清单（名字 + 边界），
/// 这里负责说怎么用这份清单（输出到哪个字段、最多几个、不许新建）。
/// 拆开是因为清单由 topics 模块拥有，而"怎么答"是抽取契约的一部分——
/// 放在 topics 模块里会让那个模块承担它不该知道的输出格式。
fn render_topic_section(topic_block: &str) -> String {
    if topic_block.trim().is_empty() {
        return String::new();
    }
    format!(
        "\n{}主题归属：从上面的清单里选 0–2 个最贴合**整篇文章**的主题，写进顶层 topics 数组\
（不是每条事件各写一个）；只能原样照抄清单里的名字，不得新建、不得改写；\
不属于任何主题就输出空数组——宁可空着，也不要硬套一个沾边的。\n",
        topic_block.trim_start_matches('\n')
    )
}

/// 对单篇文章执行结构化提取（只提取，不落库）
pub async fn extract_article(
    pool: &SqlitePool,
    article_id: i64,
    provider: &ai::AIProvider,
    custom_extract_prompt: Option<&str>,
    effective: &[String],
    known: &str,
    topic_block: &str,
) -> Result<ExtractOutcome, String> {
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

    let mut outcome = extract_from_text(
        provider,
        &article.title,
        &published,
        &text,
        custom_extract_prompt,
        effective,
        known,
        topic_block,
    )
    .await?;

    if outcome.events.is_empty() {
        eprintln!("[research] 文章 {} 未抽出事件（或解析失败）", article_id);
    } else {
        // 注入来源：事件本身不含文章信息，但通知需要「来源」标注；
        // article_title/link 为 serde skip 字段，由抽取链路在此统一填充
        for e in &mut outcome.events {
            e.article_title = Some(article.title.clone());
            e.article_link = Some(article.link.clone());
        }
    }

    // 来源档：文章级判一次，失败只记日志。它是事件的索引属性，
    // 写不进去不该连带把这次抽出来的事件丢掉。
    let body_head: String = ai::html_to_text(&article.content).chars().take(600).collect();
    if let Err(e) = crate::grade::judge_after_extract(
        pool,
        article_id,
        &article.link,
        &article.title,
        &article.source_name,
        &body_head,
        outcome.grade.as_deref(),
        &outcome.grade_reason,
        &provider.model,
    )
    .await
    {
        eprintln!("[research] 文章 {} 来源档判定失败: {}", article_id, e);
    }

    Ok(outcome)
}

/// 对一段现成的文本执行抽取（不读库、不落库）
///
/// 抽出来是为了让长文档的分段抽取能复用同一条提示词与解析路径：
/// 分段时每段只有"标题 + 页码 + 正文"，没有文章行可读。若另写一份提示词，
/// 分段与整篇的抽取口径会立刻分叉，同一份文档的两条事件来源会互相矛盾。
pub async fn extract_from_text(
    provider: &ai::AIProvider,
    title: &str,
    published: &str,
    text: &str,
    custom_extract_prompt: Option<&str>,
    effective: &[String],
    known: &str,
    topic_block: &str,
) -> Result<ExtractOutcome, String> {
    let truncated: String = if text.chars().count() > MAX_CONTENT_CHARS {
        text.chars().take(MAX_CONTENT_CHARS).collect()
    } else {
        text.to_string()
    };

    let prompt = if let Some(custom) = custom_extract_prompt {
        // 自定义提示词里通常没写「发布日期」这一行，但模型仍可用它折算相对时间；
        // 用户自己写的要求与这一行并存，不冲突。
        let published_line = if published.trim().is_empty() {
            String::new()
        } else {
            format!("\n发布日期：{}", published.trim())
        };
        // 主题段与实体清单同属"系统约束"：用户换提示词不该让归属失效，
        // 否则自定义提示词的源会成为主题层的盲区。清单为空时这段自然为空。
        format!(
            "{}{}{}\n\n现在处理以下文章。\n\n标题：{}{}\n\n正文：\n{}",
            custom,
            render_known_section(known),
            render_topic_section(topic_block),
            title,
            published_line,
            truncated
        )
    } else {
        build_extract_prompt(title, published, &truncated, effective, known, topic_block)
    };
    let raw_output = ai::chat_completion(provider, &prompt, Some(0.1), "指标提取").await?;

    let outcome = parse_extract_output(&raw_output);
    let events = validate_events(outcome.events, effective);
    Ok(ExtractOutcome {
        events,
        topics: outcome.topics,
        grade: outcome.grade,
        grade_reason: outcome.grade_reason,
    })
}

/// 把主题名落到 `article_topics`，失败只记日志
///
/// 归属是附加信息：写不进去不该让整篇抽取失败、连带把事件也丢了——
/// 事件是主产物，主题是索引。而且清单可能在抽取期间被改过，名字解析不到
/// 属于正常情况（`resolve_names` 会静默丢弃未知名字）。
pub(crate) async fn attach_topics(pool: &SqlitePool, article_id: i64, names: &[String]) {
    // 名字为空也要写：`attach_ai` 传空数组等于"这篇文章现在不属于任何主题"，
    // 这是重抽后的合法新结论。跳过不写会让上一轮的旧归属永远留着。
    let ids = match crate::topics::resolve_names(pool, names).await {
        Ok(ids) => ids,
        Err(e) => {
            eprintln!("[research] 文章 {} 主题名解析失败: {}", article_id, e);
            return;
        }
    };
    if let Err(e) = crate::topics::attach_ai(pool, article_id, &ids).await {
        eprintln!("[research] 文章 {} 主题归属写入失败: {}", article_id, e);
    }
}

/// 标记文章已完成提取尝试
///
/// 记录的是"尝试过"而不是"抽到了事件"：模型明确回答"没有可抽取的事实"（输出空数组）
/// 也是一次有效结论，不该每轮重新付费问一遍。因此成功拿到回答就置位，
/// 只有网络/HTTP 层失败（`extract_article` 返回 `Err`）才留空，让下一轮重试。
pub async fn mark_extracted(pool: &SqlitePool, article_id: i64) -> Result<(), String> {
    sqlx::query("UPDATE articles SET ai_extracted_at = CURRENT_TIMESTAMP WHERE id = ?")
        .bind(article_id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// 强情感判定：非中性且置信度 ≥ 0.7
///
/// 阈值与 [`crate::agent::signals`] 的信号显著性同口径——两套阈值会让
/// 「信号榜算了它、审核包没拦它」出现裂缝，所以判定只有这一处实现。
pub(crate) fn is_significant(e: &ExtractedEvent) -> bool {
    matches!(
        e.sentiment.as_deref(),
        Some("positive") | Some("negative")
    ) && e.sentiment_confidence.unwrap_or(0.0) >= 0.7
}

/// 批量抽取的候选文章（只取 id）
///
/// 抽成独立函数只为能单测：`extract_batch` 本身要调模型，测不了；
/// 而这个查询里的 `NOT EXISTS extract_staging` 是「批准后不再重复付费」的
/// 唯一保障，改错不会有任何报错，只表现为账单。
///
/// # 两条闸门
/// - `ai_extracted_at IS NULL`：没尝试过。必须写在 SQL 里而不是取完再在内存里过滤——
///   若"先按时间取最新 N 篇、再把已提取的剔掉"，最新 N 篇提完之后本任务就会永远
///   处理 0 篇，更早的未提取文章再也挤不进候选窗口。
/// - `NOT EXISTS extract_staging`：有暂存行的文章已经抽过、只是有事件在等人审，
///   **不能再抽一遍**（重抽会重复付费，而且会把同一批事件在暂存表里堆两遍）。
///   三条出口（批准 / 拒绝 / 过期）都会置 `ai_extracted_at`，
///   所以排除任意状态的暂存行与排除 pending 等价，但写起来不依赖状态。
pub(crate) async fn batch_candidates(
    pool: &SqlitePool,
    min_score: i64,
    limit: i64,
) -> Result<Vec<i64>, String> {
    // 只取 id：后续 extract_article 会按 id 自行取回整行，这里没必要把正文一并拉进内存
    sqlx::query_scalar::<_, i64>(
        "SELECT id FROM articles \
         WHERE entity_score >= ? AND ai_extracted_at IS NULL \
           AND NOT EXISTS (SELECT 1 FROM extract_staging s WHERE s.article_id = articles.id) \
         ORDER BY published_at DESC LIMIT ?",
    )
    .bind(min_score)
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())
}

/// 批量提取：对命中粗筛阈值且尚未尝试提取的文章逐篇处理
///
/// 抽出的事件按风险分流（见 [`super::staging`]）：低风险直接入库，
/// 高风险（新建实体 / 覆盖清单内实体 / 强情感 / 缺期间的指标）进审核包等人审。
///
/// 单篇失败（网络抖动 / 文章异常 / 归一化入库失败）只记日志继续下一篇，不中断整批。
///
/// 返回 `(处理篇数, 直接入库事件数, 进审核包事件数, 已入库事件列表)`。
/// 最后一项只含**已入库**的事件：进审核包的事件还没人看过，不该拿去推预警。
pub async fn extract_batch(
    pool: &SqlitePool,
    provider: &ai::AIProvider,
    min_score: i64,
    limit: i64,
) -> Result<(usize, u64, u64, Vec<ExtractedEvent>), String> {
    let candidates = batch_candidates(pool, min_score, limit).await?;

    // 整批抽取共用同一套生效枚举：预设领域并集 + 自定义类型，
    // 只算一次避免每篇重复读库；空枚举会让所有事件被 validate 丢弃（无类型可归类）。
    let effective = effective_event_types(pool).await?;
    // 已知实体清单同理：整批读一次。它在抽取期间不会变（本批新建的实体会被
    // 归一化的内存索引接住），所以不必每篇重读。
    let known = super::aliases::known_block(pool).await?;
    // 主题清单同理整批读一次：它的读取代价与实体清单同级，而每篇重读只是浪费一次查库。
    // 与实体清单一样，抽取期间新建的主题进不了本批——本批产出的归属只会指向读到的清单。
    let topic_block =
        crate::topics::render_prompt_block(&crate::topics::prompt_refs(pool).await?);

    let mut processed = 0usize;
    let mut total_events: u64 = 0;
    let mut staged_events: u64 = 0;
    // 收集本批**已直接入库**的事件：P0-D 强情感预警与 P1-F 实体规则预警都在
    // notify 侧按各自门槛二次筛选，这里只负责原样回传，避免重复往返查库。
    // 进审核包的事件**不进这个列表**：它们还没入库、还没人看过，
    // 为它们推预警等于让用户按没审过的材料做反应。
    let mut all_events: Vec<ExtractedEvent> = Vec::new();
    // 归一化用的实体索引整批读一次：载入它要把实体表整读一遍并逐个解析别名 JSON，
    // 每篇重建等于把这件事做 N 遍。本批新建的实体由索引就地登记，后续文章照样命中。
    let mut entity_index = super::normalize::EntityIndex::load(pool).await?;
    // 覆盖清单整批读一次（判定"这条事件指向我在盯的标的"）。与实体索引同理，
    // 抽取期间它不会变。
    let covered: std::collections::HashSet<i64> =
        sqlx::query_scalar::<_, i64>("SELECT entity_id FROM coverage")
            .fetch_all(pool)
            .await
            .map_err(|e| e.to_string())?
            .into_iter()
            .collect();
    // 一次批量任务一个 batch_key：界面按它把暂存事件分组（"这批抽了什么"）
    let batch_key = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();

    for article_id in candidates {
        match extract_article(
            pool, article_id, provider, None, &effective, &known, &topic_block,
        )
        .await
        {
            Ok(outcome) => {
                let events = &outcome.events;
                // 归属先于事件入库：即使事件一条都没写进去（归一化失败），
                // "这篇文章属于哪个主题"仍然成立，不该跟着一起丢
                attach_topics(pool, article_id, &outcome.topics).await;

                // 风险分流必须在**入库之前**判定完：归一化会把本篇新建的实体
                // 就地登记进索引，事后再判"这个名字库里有没有"就永远判不出新建了。
                let mut direct: Vec<ExtractedEvent> = Vec::new();
                let mut risky: Vec<ExtractedEvent> = Vec::new();
                let mut risks: Vec<super::staging::Risk> = Vec::new();
                for e in events {
                    match super::staging::assess(e, &entity_index, &covered) {
                        Some(r) => {
                            risky.push(e.clone());
                            risks.push(r);
                        }
                        None => direct.push(e.clone()),
                    }
                }

                // 暂存先写：写失败就整篇跳过、不入库也不置标记，下一轮重试。
                // 反过来（先入库再暂存）会出现"低风险事件已入库、高风险事件丢了"
                // 的半成品，而这类事件恰恰是最该被看见的。
                if !risky.is_empty() {
                    if let Err(e) = super::staging::stage(
                        pool,
                        article_id,
                        &batch_key,
                        &risky,
                        &risks,
                        &provider.model,
                    )
                    .await
                    {
                        eprintln!("[research] 文章 {} 写入审核包失败，整篇跳过: {}", article_id, e);
                        continue;
                    }
                    staged_events += risky.len() as u64;
                }

                // 入库失败只影响本篇：标记留在未置位状态，下一轮会重试
                match super::normalize::normalize_and_store_events_with_index(
                    pool,
                    &mut entity_index,
                    article_id,
                    &direct,
                    &provider.model,
                    Some(provider),
                )
                .await
                {
                    Ok(inserted) => {
                        // 有暂存行时**不置** `ai_extracted_at`：置了也没关系（候选查询
                        // 另有 NOT EXISTS 闸门），但不置更贴近语义——这篇文章还没处置完。
                        // 三条出口（批准 / 拒绝 / 过期）都会补上这个标记。
                        if risky.is_empty() {
                            // 标记放在最后：先落事件再置位，中途失败时不会出现
                            // "标记为已提取但事件一条没进库"的静默丢失
                            if let Err(e) = mark_extracted(pool, article_id).await {
                                eprintln!(
                                    "[research] 文章 {} 标记提取时间失败: {}",
                                    article_id, e
                                );
                            }
                        }
                        processed += 1;
                        total_events += inserted;
                        // 原样收集本篇已入库的事件，预警的二道筛（强情感 / 实体规则）
                        // 统一下沉到 notify 侧，这里不内置任何门槛
                        for e in &direct {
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
    Ok((processed, total_events, staged_events, all_events))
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
    // 补历史也带主题清单：不然补出来的文章全都没有归属，
    // 主题页签里的"历史数据"会出现一段明文缺口
    let topic_block = crate::topics::render_prompt_block(&crate::topics::prompt_refs(pool).await?);

    let mut processed = 0usize;
    let mut total_events: u64 = 0;
    // 与批量抽取同理：整批共用一份实体索引
    let mut entity_index = super::normalize::EntityIndex::load(pool).await?;
    for article_id in article_ids {
        match extract_article(
            pool,
            article_id,
            &provider,
            None,
            &effective,
            &known,
            &topic_block,
        )
        .await
        {
            Ok(outcome) => {
                // 归属先写：本篇即使没抽到事件（下面 continue 掉），
                // "它属于哪个主题"这个结论仍然有值
                attach_topics(pool, article_id, &outcome.topics).await;
                let events = &outcome.events;
                if events.is_empty() {
                    continue;
                }
                match super::normalize::normalize_and_store_events_with_index(
                    pool,
                    &mut entity_index,
                    article_id,
                    events,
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
        let prompt = build_extract_prompt("标题", "2026-12-04", "正文", &[], "", "");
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
        let prompt = build_extract_prompt("标题", "2026-12-04", "正文", &[], "", "");
        assert!(prompt.contains("发布日期：2026-12-04"), "应传入折算基准");
        assert!(prompt.contains("折算成绝对日期"));
        assert!(
            !prompt.contains("\"event_date\": \"\""),
            "示例不应示范空日期"
        );

        // 没有发布日时整行不出现，不摆一个空的参照物
        let bare = build_extract_prompt("标题", "", "正文", &[], "", "");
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
            financial_period: None,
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
    fn parse_extract_output_handles_wrapped_output() {
        let body = r#"{"events":[{"canonical_name":"OpenAI","event_type":"product","fact":"发布 GPT-5"}]}"#;
        for raw in [
            body.to_string(),
            format!("```json\n{}\n```", body),
            format!("结果如下：\n{}\n以上。", body),
        ] {
            let out = parse_extract_output(&raw);
            assert_eq!(out.events.len(), 1, "应能解析出事件: {}", raw);
            assert_eq!(out.events[0].canonical_name, "OpenAI");
            assert!(out.topics.is_empty(), "没写 topics 时应为空而不是报错");
        }
        // 裸数组：模型偶尔省略外层 {"events": ...}
        let bare = r#"[{"canonical_name":"Anthropic","event_type":"ma","fact":"完成融资"}]"#;
        assert_eq!(parse_extract_output(bare).events.len(), 1);
        // 完全不是 JSON：返回空而不是 panic（单篇失败不能中断整批）
        let none = parse_extract_output("抱歉，我无法处理这段内容");
        assert!(none.events.is_empty() && none.topics.is_empty());
    }

    /// 主题解析：只做形状清理，不校验名字是否在清单内
    ///
    /// 校验留给写入那一刻的 `topics::resolve_names`——清单可能在本批抽取期间
    /// 被用户改过，抽取层缓存的名字清单不是判据。这里锁的是三件会被模型破坏的事：
    /// 元素不是字符串、同一个主题写两遍、给超过 2 个。
    #[test]
    fn parse_extract_output_sanitizes_topics() {
        let raw = r#"{"topics":["固态电池"," 固态电池 ","", "低空经济","关税",{"name":"储能"}],
            "events":[]}"#;
        let out = parse_extract_output(raw);
        assert_eq!(
            out.topics,
            vec!["固态电池".to_string(), "低空经济".to_string()],
            "去空白、去重、对象形式救回名字，再按相关度截断到 2 个"
        );
        assert!(out.events.is_empty());
    }

    /// 归属落库：只写清单内的名字，未知名字静默丢弃，空列表会清掉旧 AI 归属
    ///
    /// 三个断言各自锁一件事：
    /// 1. 模型偶发编出的主题名进不了库（否则主题页签会积累一堆同义空主题）；
    /// 2. 未知名字不阻断已知名字（不能因为多给一个编造的名字就整篇不归属）；
    /// 3. 重抽后"不再属于任何主题"是合法结论——不写空等于让旧归属永远留着。
    #[tokio::test]
    async fn attach_topics_writes_only_known_names_and_replaces_ai_rows() {
        let pool = SqlitePool::connect("sqlite::memory:")
            .await
            .expect("建内存库失败");
        crate::db::create_tables(&pool).await.expect("建表失败");
        sqlx::query("INSERT INTO feeds (name, url) VALUES ('测试源', 'https://e.com/f')")
            .execute(&pool)
            .await
            .expect("插订阅源失败");
        let feed_id: i64 = sqlx::query_scalar("SELECT id FROM feeds LIMIT 1")
            .fetch_one(&pool)
            .await
            .expect("读订阅源失败");
        let aid: i64 = sqlx::query_scalar(
            "INSERT INTO articles (feed_id, guid, link, title, published_at) \
             VALUES (?, 'g', 'https://e.com/a', '固态电池中试线投产', '2026-12-01T00:00:00+00:00') \
             RETURNING id",
        )
        .bind(feed_id)
        .fetch_one(&pool)
        .await
        .expect("插文章失败");
        let tid = crate::topics::create(&pool, "固态电池", "", None)
            .await
            .expect("建主题失败");

        attach_topics(
            &pool,
            aid,
            &["固态电池".to_string(), "库里没有的主题".to_string()],
        )
        .await;
        let ids: Vec<i64> =
            sqlx::query_scalar("SELECT topic_id FROM article_topics WHERE article_id = ?")
                .bind(aid)
                .fetch_all(&pool)
                .await
                .expect("读归属失败");
        assert_eq!(ids, vec![tid], "只写清单内的名字");

        attach_topics(&pool, aid, &[]).await;
        let left: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM article_topics WHERE article_id = ?")
                .bind(aid)
                .fetch_one(&pool)
                .await
                .expect("统计失败");
        assert_eq!(left, 0, "空列表应清掉旧 AI 归属");
    }

    /// 提示词：有主题清单才出现归属段，没有就整段不出现
    ///
    /// 空清单不能渲染成"从下面 0 个里选"——那是在教模型自己编主题名，
    /// 与实体别名分裂是同一类问题。
    #[test]
    fn prompt_includes_topic_section_only_when_topics_exist() {
        let bare = build_extract_prompt("标题", "2026-12-04", "正文", &[], "", "");
        assert!(!bare.contains("主题归属"), "空清单不该有归属段");
        assert!(!bare.contains("`topics` 是**文章级**的"), "空清单不该要求输出 topics");

        let block = "\n已有主题清单（只能从这里选，**不得新建**）：\n- 固态电池：电解质与量产线\n";
        let prompt = build_extract_prompt("标题", "2026-12-04", "正文", &[], "", block);
        assert!(prompt.contains("主题归属"), "有清单应出现归属段");
        assert!(prompt.contains("- 固态电池：电解质与量产线"), "清单原文应带进提示词");
        assert!(prompt.contains("不得新建"), "必须写明禁止新建");
        assert!(prompt.contains("顶层 topics"), "必须说明写到哪个字段");
    }

    /// 候选查询：有暂存行的文章不再被抽
    ///
    /// 这条锁的是「批准后不再重复付费」的唯一保障。改错不会有任何报错：
    /// 表现是同一篇文章每轮 cron 重新抽一遍、暂存表里同一批事件堆两遍，
    /// 而账单只在月底被看见。
    #[tokio::test]
    async fn batch_candidates_skip_articles_already_staged() {
        let pool = SqlitePool::connect("sqlite::memory:")
            .await
            .expect("建内存库失败");
        crate::db::create_tables(&pool).await.expect("建表失败");
        sqlx::query("INSERT INTO feeds (name, url) VALUES ('测试源', 'https://e.com/f')")
            .execute(&pool)
            .await
            .expect("插订阅源失败");

        // 三篇：未处理 / 已抽过 / 有暂存行
        let insert = |guid: &'static str, score: i64, extracted: bool| {
            let pool = pool.clone();
            async move {
                sqlx::query_scalar::<_, i64>(
                    "INSERT INTO articles (feed_id, guid, link, title, entity_score, ai_extracted_at)
                     VALUES (1, ?, 'https://e.com/a', '标题', ?, CASE WHEN ? THEN CURRENT_TIMESTAMP ELSE NULL END)
                     RETURNING id",
                )
                .bind(guid)
                .bind(score)
                .bind(extracted)
                .fetch_one(&pool)
                .await
                .expect("插文章失败")
            }
        };
        let fresh = insert("g1", 80, false).await;
        let done = insert("g2", 80, true).await;
        let staged = insert("g3", 80, false).await;
        // 分数不够的不该进来
        insert("g4", 10, false).await;

        let risk = crate::research::staging::Risk {
            kind: crate::research::staging::risk::NEW_ENTITY,
            detail: "d".into(),
        };
        crate::research::staging::stage(&pool, staged, "b1", &[sample_event()], &[risk], "m")
            .await
            .expect("写暂存失败");

        let ids = batch_candidates(&pool, 40, 50).await.expect("查候选失败");
        assert!(ids.contains(&fresh), "未处理的文章应在候选里");
        assert!(!ids.contains(&done), "已抽过的不该重抽");
        assert!(!ids.contains(&staged), "有暂存行的不该重抽（重复付费）");

        // 处置完之后文章被标记，同样不会回来——三条出口都置 ai_extracted_at
        let row = crate::research::staging::list(&pool, None, None).await.expect("读暂存失败");
        crate::research::staging::reject(&pool, &[row[0].id]).await.expect("拒绝失败");
        let after = batch_candidates(&pool, 40, 50).await.expect("查候选失败");
        assert!(!after.contains(&staged), "拒绝后也不该回来：用户说过不要");
    }

    fn sample_event() -> ExtractedEvent {
        ExtractedEvent {
            canonical_name: "某新公司".into(),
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
}
