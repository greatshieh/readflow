//! 要闻速览图：把窗口内（昨天整日）全部信息源归纳成一份**日报体例**的结构化数据
//!
//! # 为什么是日报体例
//! 这张图的用途是早上发到朋友圈：读者在信息流里扫一眼，要的是「昨天最值得知道的
//! 三五件事 + 一两条主线」，而不是「35 个源各说了什么」。所以结构照搬应用内日报：
//! 标题（点出主线）→ 导语（一句结论）→ 3–5 条要点（重点 / 关注 / 留意）
//! → 2–4 个主题（主题名 + 段落 + 带数字的关键事实）。
//!
//! # 为什么不引用源
//! 日报正文是成品文字，引用编号是「给人回查用」的附加物。图上放 `[3]` 需要读者
//! 回头去找清单，而这张图会被截图转发——中间那段清单往往第一个被裁掉，剩下
//! 孤零零的编号。所以这里从提示词到渲染全程不带来源：不写媒体名、不写
//! 「据 XX 报道」，也不生成引用清单。真要回查，打开应用里的日报即可。
//!
//! # 时间窗口
//! 与日报同口径：**昨天 00:00 → 今天 00:00**（本地时区，见 `period::natural_window`）。
//! 早上发朋友圈的人要看的是昨天白天发生了什么；按「今天」取窗口的话，图里只有
//! 凌晨那几个小时，前一整个白天全丢。
//!
//! # 同一期的图必须每次都一样
//! 内容来自模型（采样 + 当日素材），天然不可复现。所以生成一次就落 `share_cards`
//! 存档，之后按**覆盖日期**读回，不再调模型：12-03 早上和深夜打开，讲的都是 12-02
//! 那一期，发出去的是哪张、回来看到的还是哪张。只有显式 `force` 才重跑。
//!
//! 配套把不确定性收在采集端：窗口按日期键而不是「调用时刻减一天」，取样按
//! **每源配额**而不是全局按时间抢（否则日更频繁的源会挤掉低频源），排序补
//! `a.id` 兜底（同一秒的多篇要有固定次序）。
//!
//! # 取样为何按源配额
//! `ORDER BY 时间 DESC LIMIT 150` 的后果是「话痨源通吃」：一个日更 30 条的综合
//! 媒体能把四十个低频行业源挤掉大半，读者看到的仍是那两三家。改成每源最多
//! [`MAX_PER_FEED`] 篇、总量 [`MAX_ARTICLES`] 篇，覆盖的源数上一个量级，token
//! 只略增。
//!
//! # 职责边界
//! 只产出数据（结构 / 文案），不产出像素。渲染在前端 Canvas 完成，预览与导出复用
//! 同一个绘制函数——两套实现必然漂移，图一旦漂移就是「预览好看、导出的字挤在一起」
//! 这类无法自动发现的问题。
//!
//! # AI 不可用时的降级
//! 不阻塞出图：退回「按订阅源行业标签分组的提纲」（行业名 + 几条标题），
//! `fallback_reason` 说清缺什么。宁可出一张朴素的图，也不要让用户点完按钮
//! 什么都没发生。

use std::collections::{BTreeMap, HashMap};

use chrono::{Duration, Local};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::ai::{self, AIProvider};
// 摘要清洗与首页要闻共用一份实现：两边都要「去标签、解实体、压空白」，
// 各写一版必然在块级标签这类细节上分叉。
use crate::db::plain_text;

/// 窗口内送模型的文章上限
///
/// 240 篇 × 420 字摘要约 10 万字，接近多数模型的单次上限；再多会挤爆提示词，
/// 而「提示词被截断」比「少收几篇」更糟——模型看到半份材料会当成全部。
const MAX_ARTICLES: usize = 240;
/// 单个源最多送几篇
///
/// 这是「覆盖得广」的关键：全局按时间取前 N 篇时，日更频繁的源会吃掉大半配额，
/// 低频行业源一条都进不去。按源封顶之后，篇幅预算被均摊到订阅的每一个源上。
const MAX_PER_FEED: usize = 6;
/// 每篇摘要送模型的长度（字）
///
/// 写要点只需要「谁、做了什么、多少、什么时候」。600 → 420 是为了把预算让给
/// 篇数：多收 60% 的来源，比每篇多看 180 字更值。
const MAX_SUMMARY_INPUT: usize = 420;
/// 图上要点条数上限
const MAX_HIGHLIGHTS: usize = 5;
/// 图上主题数上限
///
/// 四个主题、每个三五条事实，一张长图读下来约两三屏；再多读者就滑走了。
const MAX_TOPICS: usize = 4;
/// 每个主题的关键事实条数上限
const MAX_FACTS: usize = 5;
/// 单条要点下限（字）：短于此说明模型只写了个短语，比不写更糟
const MIN_HIGHLIGHT_CHARS: usize = 16;

/// 标题上限（字）
///
/// 48px 字号、936 版心下每行约 19 字，40 字约两三行。这不是"行数上限"，而是
/// 内容约束：标题是一句话的主线，超过两三行就不再是标题了。
const MAX_TITLE_CHARS: usize = 40;
/// 导语上限（字）
const MAX_LEAD_CHARS: usize = 90;
/// 单条要点上限（字）
///
/// 27px 字号下每行 33 字，一条要点三行左右正好；再长读者会当正文读，
/// 而要点存在的意义是「不读正文也能知道」。
const MAX_HIGHLIGHT_CHARS: usize = 120;
/// 主题名上限（字）
const MAX_TOPIC_NAME_CHARS: usize = 24;
/// 主题段落上限（字）
const MAX_SUMMARY_CHARS: usize = 260;
/// 单条事实上限（字）
///
/// 24px 字号下每行 38 字，两行装得下「主体 + 数字 + 对谁」。
const MAX_FACT_CHARS: usize = 46;
/// 国内市场主线上限（字）
///
/// 27px 字号下每行 33 字，两句以内正好。这是一句判断，不是一段分析——写到
/// 60 字以上就该拆成 facts 里的一条。
const MAX_DOMESTIC_HEADLINE_CHARS: usize = 60;
/// 国内市场事实条数上限
const MAX_DOMESTIC_FACTS: usize = 3;
/// 中文素材少于这个数就不再尝试单独归纳国内市场
///
/// 十来篇撑不起一段「国内主线」，硬写出来的只会是某一条研报的复述。低于这个
/// 量时宁可图上的这一块直接不出现，也不给读者一句似是而非的判断。
const MIN_ZH_ARTICLES: usize = 20;
/// 补写国内市场时送模型的中文文章上限
///
/// 这一轮只要一段话、三条事实，素材不必铺满：60 篇 × 240 字约 1.5 万字，
/// 是主调用预算的十分之一，换来的是「主调用漏掉国内」时还有一次机会。
const DOMESTIC_MAX_ARTICLES: usize = 60;
/// 补写国内市场时每篇摘要的长度（字）
const DOMESTIC_SUMMARY_INPUT: usize = 240;
/// 兜底分组的桶名
const OTHER: &str = "其他";
/// 降级时单个主题展示的标题条数
const FALLBACK_FACTS_PER_TOPIC: usize = 3;
/// 降级时只剩一个桶（没有任何源打标）展示的标题条数
const FALLBACK_FACTS_SINGLE: usize = 8;

/// 一条要点
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareCardHighlight {
    /// 重要度：high / medium / low
    pub level: String,
    /// 要点正文（已按上限截断）
    pub text: String,
}

/// 一个主题
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareCardTopic {
    /// 主题名
    pub name: String,
    /// 3–4 句的段落（降级时为空）
    pub summary: String,
    /// 带数字的关键事实（无需引用，直接是句子）
    pub facts: Vec<String>,
}

/// 国内市场（A 股）当天的关注点
///
/// # 为什么要单列一块
/// 主线的取舍按「当天最主要的共振点」排，海外大事（央行、巨头、加密资产）天然
/// 更响，3–5 条要点与 2–4 个主题很容易被占满，国内一条也进不去。素材其实够
/// （财经媒体与券商研报占了窗口里的一大半），缺的是**配额**——所以给它单独的
/// 结构，而不是指望模型在同一个列表里雨露均沾。
///
/// # 为什么只写判断与数字，不写分析
/// 图上这一块是「读者扫一眼知道国内昨天怎么走」，不是一段策略报告。方向 +
/// 两三条带数字的事实，足够了；写长会和下面的主题段落撞在一起。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareCardDomestic {
    /// 一句主线（涨跌 / 缩量放量 / 结构分化）
    pub headline: String,
    /// 2–3 条带数字的事实（指数成交 / 资金面 / 政策 / 板块）
    pub facts: Vec<String>,
}

/// 图上的统计（只给弹窗用，不画到图上）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareCardStats {
    pub articles: i64,
    pub feeds: i64,
    pub topics: i64,
}

/// 一张要闻速览图的全部数据
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareCard {
    /// 生成日（2026.12.02），图右上角
    pub date: String,
    /// 星期（周三）
    pub weekday: String,
    /// 覆盖区间（12-01 全天），图上一行小字
    pub coverage: String,
    /// 标题（点出主线）
    pub title: String,
    /// 导语（一句结论，可为空）
    pub lead: String,
    pub highlights: Vec<ShareCardHighlight>,
    /// 国内市场关注点
    ///
    /// `default` 是给存档用的：12-03 之前落的那几期 JSON 里没有这个字段，
    /// 缺了它整条存档就解析不出来——用户点开就是一张空白图，而不是「少一块」。
    /// 它同时表达真实语义：模型判断中文素材撑不起一段主线时，这块本来就不该有。
    #[serde(default)]
    pub domestic: Option<ShareCardDomestic>,
    pub topics: Vec<ShareCardTopic>,
    pub stats: ShareCardStats,
    /// 是否真的用上了模型
    pub ai_used: bool,
    /// 降级原因（ai_used 为 false 时给出人话解释）
    pub fallback_reason: String,
    /// 因数字在素材里找不到出处而被整条丢弃的要点 / 事实条数
    ///
    /// 图面不显示这个数（版式是截图转发的，不能带"免责声明"字样），
    /// 但存档与弹窗要能说清"这张图丢了几条"，否则用户以为模型只写了这么多。
    /// `default` 是给旧存档用的：字段缺失时按 0 解析。
    #[serde(default)]
    pub dropped_numbers: i64,
}

/// 窗口内文章（内部行）
#[derive(Debug, sqlx::FromRow)]
struct DayArticle {
    title: String,
    summary: String,
    feed_id: i64,
    /// 是否中文素材
    ///
    /// 不来自 SQL：库里没有语言字段，而「标题里有没有汉字」这件事在 Rust 侧判断
    /// 比在库里可靠得多（SQLite 没有正则，靠 `GLOB` 蹭字符区间既慢又难读）。
    /// 用途只有一个——把素材分成两栏，让模型知道哪些能用来写国内市场。
    #[sqlx(default)]
    is_zh: bool,
}

/// 模型返回的结构（原样解析，清洗在 [`parse_draft`] 里）
#[derive(Debug, Deserialize)]
struct RawDraft {
    #[serde(default)]
    title: String,
    #[serde(default)]
    lead: String,
    #[serde(default)]
    highlights: Vec<RawHighlight>,
    #[serde(default)]
    topics: Vec<RawTopic>,
    /// 主调用可能不给这块（模型漏答 / 中文素材里确实没有国内市场内容）
    #[serde(default)]
    domestic: Option<RawDomestic>,
}

/// 模型返回的国内市场块
#[derive(Debug, Deserialize)]
struct RawDomestic {
    #[serde(default)]
    headline: String,
    #[serde(default)]
    facts: Vec<String>,
}

/// 模型返回的一条要点
#[derive(Debug, Deserialize)]
struct RawHighlight {
    #[serde(default)]
    level: String,
    #[serde(default)]
    text: String,
}

/// 模型返回的一个主题
#[derive(Debug, Deserialize)]
struct RawTopic {
    #[serde(default)]
    name: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    facts: Vec<String>,
}

/// 清洗后的草稿（校验通过、尚未配上统计信息）
struct Draft {
    title: String,
    lead: String,
    highlights: Vec<ShareCardHighlight>,
    domestic: Option<ShareCardDomestic>,
    topics: Vec<ShareCardTopic>,
    /// 数字对不上素材而被丢弃的条数（见 [`numbers_grounded`]）
    dropped: i64,
}

/// 组装一张要闻速览图
///
/// # 参数
/// * `pool` - 连接池
/// * `force` - 忽略存档重新归纳。`false`（默认）时同一覆盖日期只生成一次
///
/// # 返回值
/// 已按上限裁剪的结构化数据；窗口内无文章时 `topics` 为空
///
/// # 错误
/// 查询失败时返回错误；**AI 失败不算错误**（走降级），只有拿不到素材才算失败
pub async fn generate(pool: &SqlitePool, force: bool) -> Result<ShareCard, String> {
    let coverage_day = Local::now().date_naive() - Duration::days(1);
    let coverage_date = coverage_day.format("%Y-%m-%d").to_string();

    // 存档优先。命中的是"这一期已经定稿"，不是"缓存"——所以连模型都不装配：
    // 密钥被删了也应该能翻回早上发出去的那张图。
    if !force {
        if let Some(card) = load_archived(pool, &coverage_date).await {
            return Ok(card);
        }
    }

    let rows = fetch_window_articles(pool, coverage_day).await?;
    // 覆盖日 + 1 天 = 发图日。两者同源，图上的日期与存档主键不会错位
    let (date, weekday, coverage) = header_labels(coverage_day + Duration::days(1));
    let feeds = rows
        .iter()
        .map(|r| r.feed_id)
        .collect::<std::collections::HashSet<_>>()
        .len() as i64;

    if rows.is_empty() {
        return Ok(ShareCard {
            date,
            weekday,
            coverage: coverage.clone(),
            title: String::new(),
            lead: String::new(),
            highlights: Vec::new(),
            domestic: None,
            topics: Vec::new(),
            stats: ShareCardStats {
                articles: 0,
                feeds: 0,
                topics: 0,
            },
            ai_used: false,
            fallback_reason: format!("{coverage}没有收录到文章"),
            dropped_numbers: 0,
        });
    }

    let reason = match load_provider(pool).await {
        Ok(provider) => match compose_with_ai(&provider, &rows, &coverage).await {
            Ok(draft) => {
                let topics_n = draft.topics.len() as i64;
                let dropped_numbers = draft.dropped;
                let card = ShareCard {
                    date,
                    weekday,
                    coverage,
                    title: draft.title,
                    lead: draft.lead,
                    highlights: draft.highlights,
                    domestic: draft.domestic,
                    topics: draft.topics,
                    stats: ShareCardStats {
                        articles: rows.len() as i64,
                        feeds,
                        topics: topics_n,
                    },
                    ai_used: true,
                    fallback_reason: String::new(),
                    dropped_numbers,
                };
                // 只有真用上模型的结果才存档。降级版是「缺配置/调用失败」的临时状态，
                // 存下来会让用户补好 API Key 再打开时，永远拿到那张朴素提纲图。
                save_archive(pool, &coverage_date, &card, &provider.model).await;
                return Ok(card);
            }
            Err(e) => e,
        },
        Err(e) => e,
    };

    Ok(fallback(pool, &rows, &date, &weekday, &coverage, feeds, &reason).await)
}

/// 拉取窗口内文章（指定整日，本地时区）
///
/// # 日期口径
/// `COALESCE(published_at, created_at)` 按**本地日**比对。只认 published_at 会漏掉
/// 没有发布时间的源；只认 created_at 会把昨天抓到的前天文算进昨天。两者兜底 +
/// localtime 是唯一稳妥的组合。
///
/// 日期由调用方传入而不是 `date('now','-1 day')`：那样窗口会跟着**调用时刻**漂，
/// 同一份报告在跨零点后就换了内容。传进来的日期与存档主键是同一个值，两者必须共源头。
///
/// # 取样：先按源封顶，再按时间排
/// `ROW_NUMBER() OVER (PARTITION BY feed_id)` 给每个源内部按时间排名，只取前
/// [`MAX_PER_FEED`] 篇——这是「覆盖广」的关键，否则日更频繁的源会占满全局配额。
///
/// # 排序必须全序
/// 末尾的 `a.id DESC` 不是装饰：同一秒发布的多篇（批量导入、整点抓取）时间相同，
/// 缺少唯一键时谁进前 N 篇由引擎决定，同一批数据两次跑能取出不同集合。
async fn fetch_window_articles(
    pool: &SqlitePool,
    day: chrono::NaiveDate,
) -> Result<Vec<DayArticle>, String> {
    let rows = sqlx::query_as::<_, DayArticle>(
        r#"
        WITH ranked AS (
            SELECT a.id AS aid,
                   a.title,
                   a.summary,
                   a.feed_id,
                   COALESCE(a.published_at, a.created_at) AS ts,
                   ROW_NUMBER() OVER (
                       PARTITION BY a.feed_id
                       ORDER BY COALESCE(a.published_at, a.created_at) DESC, a.id DESC
                   ) AS rn
            FROM articles a
            JOIN feeds f ON f.id = a.feed_id
            WHERE date(COALESCE(a.published_at, a.created_at), 'localtime') = ?
        )
        SELECT title, summary, feed_id
        FROM ranked
        WHERE rn <= ?
        ORDER BY ts DESC, aid DESC
        LIMIT ?
        "#,
    )
    .bind(day.format("%Y-%m-%d").to_string())
    .bind(MAX_PER_FEED as i64)
    .bind(MAX_ARTICLES as i64)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("读取昨天的文章失败: {e}"))?;

    // 语言标记在取回之后补：它是素材的**用途属性**，不是库里的事实。
    // 放在 SQL 里会让这条查询多一个与筛选无关的输出列，测试也得跟着造列。
    Ok(rows
        .into_iter()
        .map(|mut r| {
            r.is_zh = has_cjk(&r.title);
            r
        })
        .collect())
}

/// 文本里是否含汉字
///
/// 判据只用标题：中文源的标题几乎必然含汉字，英文源（含 Twitter / YouTube）
/// 几乎必然不含。混合标题（英文源偶尔转中文）按中文算——它确实能提供国内视角
/// 的材料，误判的代价只是多一篇素材进中文栏。
fn has_cjk(s: &str) -> bool {
    s.chars().any(|c| {
        matches!(
            c as u32,
            0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF
        )
    })
}

/// 读回某一期的存档
///
/// 解析失败按「没有存档」处理：表结构或字段改过之后，一条旧 JSON 不该把功能锁死，
/// 重新生成一次即可。
async fn load_archived(pool: &SqlitePool, coverage_date: &str) -> Option<ShareCard> {
    let row: Option<(String,)> =
        sqlx::query_as("SELECT payload FROM share_cards WHERE coverage_date = ?")
            .bind(coverage_date)
            .fetch_optional(pool)
            .await
            .map_err(|e| eprintln!("读取速览图存档失败（按未存档处理）: {e}"))
            .ok()?;
    let (payload,) = row?;
    serde_json::from_str(&payload).ok()
}

/// 落存档
///
/// 尽力而为：写失败只记日志，不把已经生成好的图变成一次错误——用户此刻要的是图，
/// 不是一条"存档失败"的提示。代价是这一期下次打开会重新归纳一次。
async fn save_archive(
    pool: &SqlitePool,
    coverage_date: &str,
    card: &ShareCard,
    model: &str,
) {
    let Ok(payload) = serde_json::to_string(card) else {
        return;
    };
    let res = sqlx::query(
        "INSERT INTO share_cards \
            (coverage_date, payload, article_count, feed_count, model, dropped_numbers) \
         VALUES (?, ?, ?, ?, ?, ?) \
         ON CONFLICT(coverage_date) DO UPDATE SET \
            payload = excluded.payload, \
            article_count = excluded.article_count, \
            feed_count = excluded.feed_count, \
            model = excluded.model, \
            dropped_numbers = excluded.dropped_numbers, \
            created_at = CURRENT_TIMESTAMP",
    )
    .bind(coverage_date)
    .bind(payload)
    .bind(card.stats.articles)
    .bind(card.stats.feeds)
    .bind(model)
    .bind(card.dropped_numbers)
    .execute(pool)
    .await;
    if let Err(e) = res {
        eprintln!("写入速览图存档失败（不影响本次出图）: {e}");
    }
}

/// 图上的日期、星期与覆盖区间
///
/// 三个值都按**本地时区**算：日期是「今天」（发图的这天），覆盖区间是「昨天」。
/// 只写一个日期会让人误会——图在 12-03 早上发出、讲的却是 12-02 的事，
/// 缺了覆盖区间那一行，读者会以为这是今天的新闻。
///
/// # 参数
/// * `today` - 发图这天（本地日期）。由调用方的 `coverage_day` 推出，**不在这里
///   各自读一次时钟**：跨零点时两次 `now()` 可能落在不同的日子，图上的日期就会
///   和存档主键对不上。
fn header_labels(today: chrono::NaiveDate) -> (String, String, String) {
    use chrono::Datelike;
    let y = today - Duration::days(1);
    let weekday = match today.weekday() {
        chrono::Weekday::Mon => "周一",
        chrono::Weekday::Tue => "周二",
        chrono::Weekday::Wed => "周三",
        chrono::Weekday::Thu => "周四",
        chrono::Weekday::Fri => "周五",
        chrono::Weekday::Sat => "周六",
        chrono::Weekday::Sun => "周日",
    };
    (
        format!("{}.{:02}.{:02}", today.year(), today.month(), today.day()),
        weekday.to_string(),
        format!("{:02}-{:02} 全天", y.month(), y.day()),
    )
}

/// 装配 AI 提供商
///
/// 设置里若显式写了 `ai_provider` 就按它走（给将来多提供商留口），否则用
/// [`ai::DEFAULT_PROVIDER_ID`]。**不能各写各的字符串默认值**：写成别的 id
/// 会去读一套不存在的 `ai_xxx_url`，症状就是「明明填了密钥却提示未配置」。
async fn load_provider(pool: &SqlitePool) -> Result<AIProvider, String> {
    let provider_id = crate::db::Setting::get(pool, "ai_provider")
        .await
        .ok()
        .flatten()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| ai::DEFAULT_PROVIDER_ID.to_string());
    ai::load_provider(pool, &provider_id)
        .await
        .map_err(|e| config_reason(&e))
}

/// 把装配失败的技术错误翻译成「下一步该做什么」
///
/// `ai::load_provider` 的错误是给日志看的（`AI provider URL not configured`），
/// 直接甩到弹窗里用户不知道去哪填。这里只做映射，不吞掉未知错误。
fn config_reason(err: &str) -> String {
    let lower = err.to_lowercase();
    if lower.contains("url") {
        "设置 → AI 里还没填 Base URL".into()
    } else if lower.contains("api key") {
        "设置 → AI 里还没填 API Key".into()
    } else if lower.contains("model") {
        "设置 → AI 里还没填模型名".into()
    } else {
        err.to_string()
    }
}

/// 一次调用拿到整份日报结构
///
/// 与旧实现（先分类、再写导语、再逐条写简讯 = 三次调用）不同：日报体例本身就是
/// 一份归纳结果，拆成多次调用只会让「主题」与「要点」互相看不见。
async fn compose_with_ai(
    provider: &AIProvider,
    rows: &[DayArticle],
    coverage: &str,
) -> Result<Draft, String> {
    let prompt = build_prompt(rows, coverage);
    // temperature 0：同一份材料 + 同一个提示词，尽量给出同一份结果。它不保证
    // 逐字一致（多数推理后端仍有非确定性），但把随机幅度压到最小——真正的"每次都
    // 一样"由存档负责，这里只是让首次生成更稳、重跑时不会面目全非。
    let raw = ai::chat_completion(provider, &prompt, Some(0.0), "速览图").await?;
    let corpus = number_corpus(rows);
    let mut draft = parse_draft(&raw, &corpus, coverage)
        .ok_or_else(|| "模型返回的内容无法解析成日报结构".to_string())?;

    // 主调用没写国内市场：用中文素材单独补一轮。
    //
    // # 为什么不重跑整份提示词
    // temperature 0 下同一份材料多半给出同一份取舍，重跑一次既多花一倍 token，
    // 又可能把已经合格的标题与要点换掉。这一轮只发中文素材、只讨一段话，
    // 预算约为主调用的十分之一，失败也只是少一块（图上不留空壳）。
    if draft.domestic.is_none() {
        draft.domestic = compose_domestic(provider, rows, &corpus, coverage).await;
    }
    Ok(draft)
}

/// 只用中文素材补写国内市场块
///
/// 返回 `None` 的三种情况都是正常的：中文素材不够 [`MIN_ZH_ARTICLES`]、调用失败、
/// 或模型认为素材里没有可写的国内市场内容。调用方一律当作「这块不出现」。
async fn compose_domestic(
    provider: &AIProvider,
    rows: &[DayArticle],
    corpus: &str,
    coverage: &str,
) -> Option<ShareCardDomestic> {
    let zh: Vec<&DayArticle> = rows.iter().filter(|r| r.is_zh).take(DOMESTIC_MAX_ARTICLES).collect();
    if zh.len() < MIN_ZH_ARTICLES {
        return None;
    }
    let prompt = build_domestic_prompt(&zh, coverage);
    let raw = ai::chat_completion(provider, &prompt, Some(0.0), "行业归类").await.ok()?;
    parse_domestic(&raw, corpus)
}

/// 拼装提示词
///
/// 每篇给「标题 + 摘要前 420 字」：写要点需要主体、数字与时间，只有标题不够；
/// 全文送进去则必然超预算。摘要为空时只给标题并让模型自己判断信息量——
/// 硬凑出来的要点比空白更难发现。
///
/// # 为什么素材要分两栏
/// 国内市场那一块只许取自中文素材。要让模型「知道哪些是中文素材」，最省事的
/// 办法是在提示词里分开——比让它靠标题语言自己猜稳，也省得它在英文源里找
/// 「中国」两个字拼出一段二手评论。
fn build_prompt(rows: &[DayArticle], coverage: &str) -> String {
    let zh: Vec<&DayArticle> = rows.iter().filter(|r| r.is_zh).collect();
    let en: Vec<&DayArticle> = rows.iter().filter(|r| !r.is_zh).collect();

    let mut list = String::with_capacity(rows.len() * 220);
    if !zh.is_empty() {
        list.push_str(&format!("【中文素材】（{} 篇）\n", zh.len()));
        push_articles(&mut list, &zh);
        list.push('\n');
    }
    if !en.is_empty() {
        list.push_str(&format!("【外文素材】（{} 篇）\n", en.len()));
        push_articles(&mut list, &en);
        list.push('\n');
    }

    format!(
        "你是一位资深行业研究员，正在为「要闻晨报」写一份面向同行的综述。\n\
         覆盖范围：{coverage}（共 {count} 篇，其中中文素材 {zh} 篇、外文素材 {en} 篇）。\n\n\
         下面是这批文章的标题与摘要：\n{list}\n\
         请完成五件事，只输出 JSON：\n\
         1) title：一句话标题，点出这一天最主要的共振点，不超过 {max_title} 字；\n\
         2) lead：一句话结论，不超过 {max_lead} 字；\n\
         3) highlights：3–5 条当天最值得知道的要点，每条 60–{max_hl} 字，按重要性排序，\
         level 取值只能是 high / medium / low；\n\
         4) topics：2–4 个主题，把内容相近的文章聚在一起，\
         每个主题含 name（不超过 {max_topic} 字）、summary（3–4 句）、\
         facts（2–5 条带数字的关键事实，每条不超过 {max_fact} 字）；\n\
         5) domestic：国内市场（A 股）当天的关注点，**只能取自【中文素材】**，\
         结构为 {{\"headline\":\"...\",\"facts\":[\"...\"]}}：\n\
         · headline：一句话点出当天国内主线，不超过 {max_dh} 字，写清方向\
         （涨跌、缩量还是放量、结构分化在哪），不要写“值得关注”“需留意”这类空话；\n\
         · facts：2–{max_df} 条带数字的事实，每条不超过 {max_fact} 字，\
         至少覆盖下面两类：指数与成交（点位、涨跌幅、成交额）、资金面（北向、两融、ETF）、\
         政策与监管（会议、文件、表态）、板块与个股（领涨领跌、龙头动作）；\n\
         · 中文素材里没有对应的内容就给空数组，不要用外文素材里的说法拼凑。\n\n\
         硬约束：\n\
         - 这是**成品文字**：不要写来源、媒体名、「据 XX 报道」「相关报道」这类字样，\
         也不要输出编号、引用或参考文献；\n\
         - 只能依据上述材料，材料没写的数据一律不提；\n\
         - 不要输出 Markdown 代码块或任何解释文字，直接输出 JSON：\n\
         {{\"title\":\"...\",\"lead\":\"...\",\"highlights\":[{{\"level\":\"high\",\"text\":\"...\"}}],\
         \"domestic\":{{\"headline\":\"...\",\"facts\":[\"...\"]}},\
         \"topics\":[{{\"name\":\"...\",\"summary\":\"...\",\"facts\":[\"...\"]}}]}}",
        coverage = coverage,
        count = rows.len(),
        zh = zh.len(),
        en = en.len(),
        list = list,
        max_title = MAX_TITLE_CHARS,
        max_lead = MAX_LEAD_CHARS,
        max_hl = MAX_HIGHLIGHT_CHARS,
        max_topic = MAX_TOPIC_NAME_CHARS,
        max_fact = MAX_FACT_CHARS,
        max_dh = MAX_DOMESTIC_HEADLINE_CHARS,
        max_df = MAX_DOMESTIC_FACTS,
    )
}

/// 往素材列表里追加一组文章（编号组内从 1 开始）
fn push_articles(list: &mut String, group: &[&DayArticle]) {
    for (idx, r) in group.iter().enumerate() {
        list.push_str(&format!("{}. {}\n", idx + 1, r.title.trim()));
        let summary = plain_text(&r.summary);
        if !summary.is_empty() {
            list.push_str(&format!(
                "   摘要：{}\n",
                clip(&summary, MAX_SUMMARY_INPUT)
            ));
        }
    }
}

/// 补写国内市场块的提示词
///
/// 只给中文素材、只要一段话。措辞与主提示词的第 5 项保持一致——两处口径不同
/// 会让「第一次漏了、第二次补上」的这块和主调用产的截然两种写法。
fn build_domestic_prompt(rows: &[&DayArticle], coverage: &str) -> String {
    let mut list = String::with_capacity(rows.len() * 200);
    for (idx, r) in rows.iter().enumerate() {
        list.push_str(&format!("{}. {}\n", idx + 1, r.title.trim()));
        let summary = plain_text(&r.summary);
        if !summary.is_empty() {
            list.push_str(&format!(
                "   摘要：{}\n",
                clip(&summary, DOMESTIC_SUMMARY_INPUT)
            ));
        }
    }
    format!(
        "你是一位 A 股策略研究员。下面是 {coverage} 的国内财经素材（共 {count} 篇）。\n\n\
         {list}\n\
         请只依据这些素材，写一段国内市场回顾，只输出 JSON：\n\
         {{\"headline\":\"...\",\"facts\":[\"...\"]}}\n\n\
         要求：\n\
         - headline：一句话点出当天国内主线，不超过 {max_dh} 字，写清方向\
         （涨跌、缩量还是放量、结构分化在哪），不要写“值得关注”“需留意”这类空话；\n\
         - facts：2–{max_df} 条带数字的事实，每条不超过 {max_fact} 字，\
         至少覆盖两类：指数与成交、资金面（北向、两融、ETF）、政策与监管、板块与个股；\n\
         - 不要写来源、媒体名、「据 XX 报道」；材料没写的数据一律不提；\n\
         - 素材里确实没有国内市场的内容时，facts 返回空数组；\n\
         - 不要输出 Markdown 代码块或任何解释文字。",
        coverage = coverage,
        count = rows.len(),
        list = list,
        max_dh = MAX_DOMESTIC_HEADLINE_CHARS,
        max_df = MAX_DOMESTIC_FACTS,
        max_fact = MAX_FACT_CHARS,
    )
}

/// 从模型原始输出里提取 JSON 对象
///
/// 兼容两种常见的"不听话"：包了 ```json 围栏、或前后带解释文字。
fn extract_json(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    match (trimmed.find('{'), trimmed.rfind('}')) {
        (Some(s), Some(e)) if e > s => Some(&trimmed[s..=e]),
        _ => None,
    }
}

/// 把模型输出解析并校验成可渲染的结构
///
/// 校验规则（缺一不可）：
/// 1. 长度在代码里硬截——提示词里的字数约束拦不住；
/// 2. 两位以上的数字必须能在素材里找到，找不到的**整条丢弃**（见 [`numbers_grounded`]）；
/// 3. 要点少于 [`MIN_HIGHLIGHT_CHARS`] 视为废句；
/// 4. 要点与主题全空则判定整份作废，走降级；
/// 5. 残留的电头（「据……报道，」）在代码里剥掉，不指望模型每次都听话。
///
/// # 参数
/// * `raw` - 模型原始文本
/// * `corpus` - 素材的数字语料（已归一化）
/// * `coverage` - 覆盖区间，用作标题兜底
///
/// # 返回值
/// `Some(draft)` 表示至少解析出了可用结构；`None` 表示完全不可用
fn parse_draft(raw: &str, corpus: &str, coverage: &str) -> Option<Draft> {
    let json = extract_json(raw)?;
    let parsed: RawDraft = serde_json::from_str(json).ok()?;

    let title = strip_attribution(&clip(&parsed.title, MAX_TITLE_CHARS));
    let title = if title.is_empty() {
        format!("{coverage}要闻")
    } else {
        title
    };
    let lead = strip_attribution(&clip(&parsed.lead, MAX_LEAD_CHARS));

    // 数字对不上素材而被丢弃的条数：只统计"本可以显示、但数字没出处"的那些，
    // 长度不够的废句不计入——那不是可信度问题，是模型没写够。
    let mut dropped: i64 = 0;

    let highlights: Vec<ShareCardHighlight> = parsed
        .highlights
        .iter()
        .filter_map(|h| {
            let text = strip_attribution(&clip(&h.text, MAX_HIGHLIGHT_CHARS));
            if text.chars().count() < MIN_HIGHLIGHT_CHARS {
                return None;
            }
            if !numbers_grounded(&text, corpus) {
                dropped += 1;
                return None;
            }
            Some(ShareCardHighlight {
                level: normalize_level(&h.level),
                text,
            })
        })
        .take(MAX_HIGHLIGHTS)
        .collect();

    let topics: Vec<ShareCardTopic> = parsed
        .topics
        .iter()
        .filter(|t| !t.name.trim().is_empty())
        .take(MAX_TOPICS)
        .map(|t| ShareCardTopic {
            name: strip_attribution(&clip(&t.name, MAX_TOPIC_NAME_CHARS)),
            summary: strip_attribution(&clip(&plain_text(&t.summary), MAX_SUMMARY_CHARS)),
            facts: t
                .facts
                .iter()
                .map(|f| strip_attribution(&clip(f, MAX_FACT_CHARS)))
                .filter(|f| {
                    if f.is_empty() {
                        return false;
                    }
                    if !numbers_grounded(f, corpus) {
                        dropped += 1;
                        return false;
                    }
                    true
                })
                .take(MAX_FACTS)
                .collect(),
        })
        .collect();

    if topics.is_empty() && highlights.is_empty() {
        return None;
    }
    Some(Draft {
        title,
        lead,
        highlights,
        domestic: clean_domestic(parsed.domestic, corpus),
        topics,
        dropped,
    })
}

/// 解析二次调用（只写国内市场）的返回
fn parse_domestic(raw: &str, corpus: &str) -> Option<ShareCardDomestic> {
    let json = extract_json(raw)?;
    let parsed: RawDomestic = serde_json::from_str(json).ok()?;
    clean_domestic(Some(parsed), corpus)
}

/// 清洗国内市场块
///
/// 三条规则，缺一不可：
/// 1. **没有事实就不出块**——只有一句「缩量整理、结构分化」而没有数字支撑，
///    读者无从判断这是真的还是模型的套话；图上少一块，好过多一句空话。
/// 2. facts 逐条裁长并做数字接地，剩下的才留；数字对不上素材的整条丢弃
///    （与要点、主题事实同一把尺子，不能这块松一档）。
/// 3. headline 不做数字校验：它是方向判断，「缩量」「结构分化」这类词天然
///    不带数，硬校验会把合格的判断整句扔掉。
fn clean_domestic(raw: Option<RawDomestic>, corpus: &str) -> Option<ShareCardDomestic> {
    let raw = raw?;
    let headline = strip_attribution(&clip(&raw.headline, MAX_DOMESTIC_HEADLINE_CHARS));
    if headline.is_empty() {
        return None;
    }
    let facts: Vec<String> = raw
        .facts
        .iter()
        .map(|f| strip_attribution(&clip(f, MAX_FACT_CHARS)))
        .filter(|f| !f.is_empty() && numbers_grounded(f, corpus))
        .take(MAX_DOMESTIC_FACTS)
        .collect();
    if facts.is_empty() {
        return None;
    }
    Some(ShareCardDomestic { headline, facts })
}

/// 剥掉正文开头的电头
///
/// 提示词里明确说了不要写来源，模型仍会偶尔带出「据芯智讯报道，……」。这句话
/// 由代码剥掉而不是再问一次模型：电头位置固定、句式有限，剥一次的成本远低于
/// 一次重试。
///
/// 只处理**开头**的电头：正文里出现的「据报道」属于行文，硬删会把句子弄断。
fn strip_attribution(text: &str) -> String {
    let t = text.trim();
    let Some(rest) = t.strip_prefix('据') else {
        return t.to_string();
    };
    // 顺序有讲究：「报道称，」必须排在「报道，」之前，否则会命中较短的那个
    for mark in ["报道称，", "报道，", "消息，", "公告，"] {
        if let Some(pos) = rest.find(mark) {
            // 电头本身很短，找到的标记离开头很远说明是行文的一部分，不动它
            if pos <= 20 {
                return rest[pos + mark.len()..].trim().to_string();
            }
        }
    }
    t.to_string()
}

/// 重要度归一化
///
/// 模型偶尔回中文（「重点」）。非法值一律降为 `medium` 而不是丢弃整条：
/// 要点本身的价值与它的分级无关。
fn normalize_level(raw: &str) -> String {
    match raw.trim().to_lowercase().as_str() {
        "high" | "重点" | "高" => "high",
        "low" | "留意" | "低" => "low",
        _ => "medium",
    }
    .to_string()
}

/// 素材的数字语料（空白与千分位逗号去掉）
///
/// 校验与语料必须走同一个归一化函数，否则「12 英寸」在正文里是两段、在语料里
/// 是一段，永远对不上。
fn number_corpus(rows: &[DayArticle]) -> String {
    let mut raw = String::with_capacity(rows.len() * 800);
    for r in rows {
        raw.push_str(&r.title);
        raw.push(' ');
        raw.push_str(&plain_text(&r.summary));
        raw.push(' ');
    }
    normalize_digits(&raw)
}

/// 归一化为「数字可比对」的形态：去空白、去半角/全角逗号
fn normalize_digits(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace() && *c != ',' && *c != '，')
        .collect()
}

/// 正文里的两位以上数字是否都能在素材里找到
///
/// 这是「主体蒙对、数字蒙错」的唯一防线：图上写着「15 亿元入股」，材料里是
/// 「1.5 亿元」，读者无法分辨，发出去就撤不回。单个数字不校验——「三条」与
/// 「3 条」是同一件事的两种写法，按字面比会误杀。
///
/// 与旧实现（逐条对单篇原文校验）相比，这里比对的是**整批素材**：卡片不再保留
/// 每条与文章的对应关系，代价是松开了一点；但编造的数字几乎不可能在 150 篇里
/// 恰好出现，实际拦截效果接近。
fn numbers_grounded(text: &str, corpus: &str) -> bool {
    let normalized = normalize_digits(text);
    for num in multi_digit_numbers(&normalized) {
        if !corpus.contains(&num) {
            return false;
        }
    }
    true
}

/// 抽出正文里长度 ≥2 的数字（`12`、`4200`、`2027`）
fn multi_digit_numbers(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() {
            cur.push(c);
        } else if cur.chars().count() >= 2 {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.clear();
        }
    }
    if cur.chars().count() >= 2 {
        out.push(cur);
    }
    out
}

/// 降级版：按订阅源行业标签拉一份提纲
///
/// 没有模型时必须仍然「像一份东西」：标题说明这是哪一天、收录多少篇，
/// 主题用行业名（用户自己打的标签），每个主题下面是几条标题。
async fn fallback(
    pool: &SqlitePool,
    rows: &[DayArticle],
    date: &str,
    weekday: &str,
    coverage: &str,
    feeds: i64,
    reason: &str,
) -> ShareCard {
    let labels = feed_labels(pool).await.unwrap_or_default();
    let topics = outline_topics(rows, &labels);
    ShareCard {
        date: date.to_string(),
        weekday: weekday.to_string(),
        coverage: coverage.to_string(),
        title: format!("{coverage}收录 {} 篇", rows.len()),
        lead: String::new(),
        highlights: Vec::new(),
        domestic: None,
        stats: ShareCardStats {
            articles: rows.len() as i64,
            feeds,
            topics: topics.len() as i64,
        },
        topics,
        ai_used: false,
        fallback_reason: reason.to_string(),
        // 降级版是直接取标题拼的，没有经过模型，也就没有"编数字"这回事
        dropped_numbers: 0,
    }
}

/// 每个订阅源已打标的行业名
///
/// # 为什么多标签的源不算"已归好类"
/// 综合媒体天然跨行业（这正是 `feed_industries` 做成多对多的原因）。若从中
/// 随便挑一个当成定论，提纲里就会出现「36氪的文章全算半导体」这种明显失真。
/// 只有一个标签时才是用户明确表态，可以直接用；多个标签归入「其他」。
async fn feed_labels(pool: &SqlitePool) -> Result<HashMap<i64, Vec<String>>, String> {
    let rows = sqlx::query_as::<_, (i64, String)>(
        r#"
        SELECT fi.feed_id, i.name
        FROM feed_industries fi
        JOIN industries i ON i.id = fi.industry_id AND i.enabled = 1
        ORDER BY fi.feed_id, i.sort ASC, i.id ASC
        "#,
    )
    .fetch_all(pool)
    .await
    .map_err(|e| format!("读取订阅源行业失败: {e}"))?;
    let mut map: HashMap<i64, Vec<String>> = HashMap::new();
    for (feed_id, name) in rows {
        map.entry(feed_id).or_default().push(name);
    }
    Ok(map)
}

/// 按行业标签分桶，产出降级版主题
///
/// 排序按条数降序，`其他` 永远沉底——它是兜底桶，同批里不该排在最前面。
/// 若全部文章都落在「其他」（一个源都没打标），只出一节「全天收录」：
/// 一整块行业名再套「其他」两个字，读者看不出任何结构。
fn outline_topics(rows: &[DayArticle], labels: &HashMap<i64, Vec<String>>) -> Vec<ShareCardTopic> {
    let mut map: BTreeMap<String, (i64, Vec<String>)> = BTreeMap::new();
    for r in rows {
        let name = match labels.get(&r.feed_id) {
            Some(names) if names.len() == 1 => names[0].clone(),
            _ => OTHER.to_string(),
        };
        let entry = map.entry(name).or_insert((0, Vec::new()));
        entry.0 += 1;
        if entry.1.len() < FALLBACK_FACTS_PER_TOPIC {
            entry.1.push(as_sentence(&clip(&r.title, MAX_FACT_CHARS)));
        }
    }

    let only_other = map.len() == 1 && map.contains_key(OTHER);
    if only_other {
        return vec![ShareCardTopic {
            name: "全天收录".into(),
            summary: String::new(),
            facts: rows
                .iter()
                .take(FALLBACK_FACTS_SINGLE)
                .map(|r| as_sentence(&clip(&r.title, MAX_FACT_CHARS)))
                .collect(),
        }];
    }

    let mut buckets: Vec<(String, i64, Vec<String>)> = map
        .into_iter()
        .map(|(name, (count, facts))| (name, count, facts))
        .collect();
    buckets.sort_by(|a, b| {
        let a_other = a.0 == OTHER;
        let b_other = b.0 == OTHER;
        a_other
            .cmp(&b_other)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.0.cmp(&b.0))
    });
    buckets
        .into_iter()
        .take(MAX_TOPICS)
        .map(|(name, _, facts)| ShareCardTopic {
            name,
            summary: String::new(),
            facts,
        })
        .collect()
}

/// 补句号：条目必须是完整的一句，模型/标题经常没有标点
fn as_sentence(s: &str) -> String {
    let t = s.trim();
    if t.ends_with('。') || t.ends_with('！') || t.ends_with('？') || t.ends_with('…') {
        return t.to_string();
    }
    format!("{t}。")
}

/// 按**字符**截断（不是字节），超长补省略号
fn clip(s: &str, max: usize) -> String {
    let trimmed = s.trim();
    let count = trimmed.chars().count();
    if count <= max {
        return trimmed.to_string();
    }
    let mut out: String = trimmed.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

// ─── 行业标签（订阅源管理里的多选，首页「源活跃度」按它聚合）───────────────────

/// 行业行（含统计字段，打标签的界面直接用）
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct IndustryRow {
    pub id: i64,
    pub name: String,
    /// 已挂到该行业的订阅源数（帮用户判断标签是否形同虚设）
    pub feed_count: i64,
    pub builtin: i64,
}

/// 全部行业（按 sort，停用的不返回）
pub async fn list_industries(pool: &SqlitePool) -> Result<Vec<IndustryRow>, String> {
    sqlx::query_as::<_, IndustryRow>(
        r#"
        SELECT i.id,
               i.name,
               i.builtin,
               (SELECT COUNT(*) FROM feed_industries fi WHERE fi.industry_id = i.id) AS feed_count
        FROM industries i
        WHERE i.enabled = 1
        ORDER BY i.sort ASC, i.id ASC
        "#,
    )
    .fetch_all(pool)
    .await
    .map_err(|e| format!("读取行业清单失败: {e}"))
}

/// 某订阅源已设置的行业
pub async fn feed_industries(pool: &SqlitePool, feed_id: i64) -> Result<Vec<i64>, String> {
    sqlx::query_scalar::<_, i64>(
        "SELECT industry_id FROM feed_industries WHERE feed_id = ? ORDER BY industry_id",
    )
    .bind(feed_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("读取订阅源行业失败: {e}"))
}

/// 整体替换某订阅源的行业标签
///
/// # 为什么"先删后插"而不是差量更新
/// 一次提交的标签集合最多十来个，删+插在同一个事务里是原子的；差量更新要算
/// 增删两个集合，多出来的分支只为省两次写库，不划算。
pub async fn set_feed_industries(
    pool: &SqlitePool,
    feed_id: i64,
    industry_ids: &[i64],
) -> Result<(), String> {
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM feed_industries WHERE feed_id = ?")
        .bind(feed_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("清除订阅源行业失败: {e}"))?;
    for id in industry_ids {
        sqlx::query("INSERT OR IGNORE INTO feed_industries (feed_id, industry_id) VALUES (?, ?)")
            .bind(feed_id)
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(|e| format!("写入订阅源行业失败: {e}"))?;
    }
    tx.commit().await.map_err(|e| e.to_string())
}

// ─── base64 解码（保存 PNG 用）───────────────────────────────────────────────

/// 标准 base64 解码（带 `=` 填充，忽略换行与空白）
///
/// # 为什么自己写而不引 crate
/// 只为一个保存动作引入一个依赖，会牵动 Cargo.lock 与打包产物体积；
/// 这段逻辑 30 行、语义封闭、出错只有"图像打不开"一种表现，测试能覆盖。
/// 前端给的一定是 Canvas `toDataURL` 的产物（标准字母表 + padding），
/// 因此不支持 URL-safe 变体，遇到非法字符直接报错而不是猜。
pub fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    /// 字母表索引：非法字符返回 None
    fn val(c: u8) -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }

    let bytes: Vec<u8> = input
        .bytes()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let mut buf: u32 = 0;
    let mut bits = 0u8;
    for (i, &c) in bytes.iter().enumerate() {
        // 末尾的 '=' 直接结束：后面的填充位没有信息量
        if c == b'=' {
            break;
        }
        let v = val(c).ok_or_else(|| format!("图片数据含非法字符（位置 {}）", i))?;
        buf = (buf << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 造一条素材行
    fn row(title: &str, summary: &str) -> DayArticle {
        DayArticle {
            title: title.into(),
            summary: summary.into(),
            feed_id: 1,
            is_zh: has_cjk(title),
        }
    }

    /// 语言判定只看标题里的汉字：中文源一定有，英文源一定没有
    ///
    /// 判错的代价不对称——把英文源当中文只是多一篇素材进国内栏，
    /// 反过来会让中文源被排除在国内市场之外。所以区间给宽，只认汉字本体。
    #[test]
    fn has_cjk_detects_chinese_titles() {
        assert!(has_cjk("沪指缩量收跌 0.42%"));
        assert!(has_cjk("东方财富：券商晨报"));
        assert!(!has_cjk("Nvidia unveils next-gen GPU"));
        assert!(!has_cjk(""));
        // 全角标点与间隔号不是汉字，不能被当成中文证据
        assert!(!has_cjk("—— · “ ”"));
    }

    /// 国内市场块只保留数字有出处的事实，没有事实就整块不出
    #[test]
    fn domestic_keeps_only_grounded_facts() {
        let corpus = normalize_digits("沪指收跌0.42%，两市成交1.18万亿元。");
        let raw = |headline: &str, facts: Vec<&str>| RawDomestic {
            headline: headline.into(),
            facts: facts.into_iter().map(|s| s.to_string()).collect(),
        };

        let kept = clean_domestic(
            Some(raw(
                "沪指缩量收跌",
                vec!["沪指跌 0.42%，两市成交 1.18 万亿元", "北向资金净卖出 37 亿元"],
            )),
            &corpus,
        )
        .expect("应保留有据可查的那一条");
        assert_eq!(kept.facts.len(), 1, "37 亿在素材里找不到，必须丢掉");
        assert!(kept.facts[0].contains("1.18"));

        // 全部对不上素材 → 整块丢弃，不留一句没有数字支撑的主线
        assert!(clean_domestic(
            Some(raw("沪指缩量收跌", vec!["北向资金净卖出 37 亿元"])),
            &corpus
        )
        .is_none());
        // 没有事实 / 没有主线的块同样不出
        assert!(clean_domestic(Some(raw("沪指缩量收跌", vec![])), &corpus).is_none());
        assert!(clean_domestic(Some(raw("", vec!["沪指跌 0.42%"])), &corpus).is_none());
    }

    /// 素材必须分栏，且中文在前
    ///
    /// 模型是按顺序读提示词的：先看到国内素材，写 domestic 时才会想到它。
    #[test]
    fn prompt_splits_domestic_material() {
        let rows = vec![
            row("Fed holds rates steady", ""),
            row("沪指缩量收跌，两市成交 1.18 万亿", ""),
        ];
        let prompt = build_prompt(&rows, "12-02 全天");
        assert!(prompt.contains("【中文素材】（1 篇）"));
        assert!(prompt.contains("【外文素材】（1 篇）"));
        assert!(prompt.contains("domestic"));
        assert!(
            prompt.find("【中文素材】").unwrap() < prompt.find("【外文素材】").unwrap(),
            "中文素材应排在前面"
        );
    }

    /// PNG 头（base64 的 "iVBORw0KGgo="）能还原出 8 字节签名
    ///
    /// 这条锁住的是"前端传来的就是这几字节"这一契约，解码错位会表现为
    /// 图片打不开而不是报错，必须在单元测试里挡住。
    #[test]
    fn base64_decodes_png_signature() {
        let bytes = decode_base64("iVBORw0KGgo=").unwrap();
        assert_eq!(&bytes, &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
    }

    /// 换行与空白不影响解码（dataURL 可能被折行）
    #[test]
    fn base64_ignores_whitespace() {
        let a = decode_base64("aGVs\nbG8=").unwrap();
        let b = decode_base64("aGVsbG8=").unwrap();
        assert_eq!(a, b);
        assert_eq!(String::from_utf8(a).unwrap(), "hello");
    }

    /// 非法字符必须报错，不能静默产出半张图
    #[test]
    fn base64_rejects_invalid_chars() {
        assert!(decode_base64("!!!").is_err());
    }

    /// 截断按字符而不是字节：中文标题不会把字砍成半个
    #[test]
    fn clip_counts_chars_not_bytes() {
        let s = "国产刻蚀设备中标三条十二英寸产线";
        let out = clip(s, 10);
        assert_eq!(out.chars().count(), 10);
        assert!(out.ends_with('…'));
    }

    /// 短文本原样返回，不补省略号
    #[test]
    fn clip_keeps_short_text() {
        assert_eq!(clip("  半导体  ", 10), "半导体");
    }

    /// 完整结构能解析：标题 / 导语 / 要点 / 主题都要过
    #[test]
    fn parse_draft_keeps_full_structure() {
        let corpus = normalize_digits(
            "北方华创中标 3 条 12 英寸刻蚀产线 天岳先进下调 6 英寸衬底报价降至每片 4200 元",
        );
        let raw = r#"{"title":"设备与材料国产化提速","lead":"两条主线同时推进。",
            "highlights":[{"level":"high","text":"北方华创中标 3 条 12 英寸刻蚀产线，交付落在明年二季度。"},
                          {"level":"medium","text":"天岳先进把 6 英寸衬底降到每片 4200 元。"}],
            "topics":[{"name":"设备国产化","summary":"刻蚀环节率先放量。","facts":["北方华创中标 3 条 12 英寸产线"]}]}"#;
        let d = parse_draft(raw, &corpus, "12-01 全天").expect("应能解析");
        assert_eq!(d.title, "设备与材料国产化提速");
        assert_eq!(d.lead, "两条主线同时推进。");
        assert_eq!(d.highlights.len(), 2);
        assert_eq!(d.highlights[0].level, "high");
        assert_eq!(d.topics.len(), 1);
        assert_eq!(d.topics[0].facts.len(), 1);
    }

    /// 编造的数字必须把那条丢掉，不能整句带上图
    ///
    /// 锁的是「材料里 4200、图上写 4500」这类最危险的情况：主体蒙对、数字蒙错，
    /// 图上看起来完全可信，发出去撤不回。
    #[test]
    fn parse_draft_drops_invented_numbers() {
        let corpus = normalize_digits("天岳先进下调 6 英寸导电型碳化硅衬底报价，降至每片 4200 元");
        let raw = r#"{"title":"衬底降价","lead":"",
            "highlights":[{"level":"high","text":"天岳先进把 6 英寸衬底降到每片 4500 元，为年内第三次调价。"}],
            "topics":[{"name":"衬底","summary":"","facts":["天岳先进降至每片 4500 元"]}]}"#;
        let d = parse_draft(raw, &corpus, "12-01 全天").expect("主题仍在，不能整份作废");
        assert!(d.highlights.is_empty(), "编造数字的要点必须丢弃");
        assert!(d.topics[0].facts.is_empty(), "编造数字的事实必须丢弃");
    }

    /// 电头要被剥掉：模型仍会写「据芯智讯报道，」
    #[test]
    fn strip_attribution_removes_media_lead() {
        assert_eq!(
            strip_attribution("据芯智讯报道，北方华创中标三条产线。"),
            "北方华创中标三条产线。"
        );
        assert_eq!(
            strip_attribution("据彭博社报道称，交易已获批准。"),
            "交易已获批准。"
        );
        // 正文里的「据报道」属于行文，不动
        assert_eq!(
            strip_attribution("有报道，该公司已停产。"),
            "有报道，该公司已停产。"
        );
    }

    /// 要点与主题全空则整份作废（走降级，而不是出一张只有标题的图）
    #[test]
    fn parse_draft_rejects_empty_structure() {
        let raw = r#"{"title":"标题","lead":"","highlights":[],"topics":[]}"#;
        assert!(parse_draft(raw, "", "12-01 全天").is_none());
    }

    /// 标题缺失时用覆盖区间兜底，不能空着（图上第一眼就是它）
    #[test]
    fn parse_draft_falls_back_to_coverage_title() {
        let corpus = normalize_digits("某公司中标 12 条产线");
        let raw = r#"{"title":"","lead":"","highlights":[{"level":"low","text":"某公司中标 12 条产线，金额未披露但规模可观。"}],"topics":[]}"#;
        let d = parse_draft(raw, &corpus, "12-01 全天").expect("要点仍在");
        assert_eq!(d.title, "12-01 全天要闻");
    }

    /// 分级归一化：中文与拼错的写法都落回三档
    #[test]
    fn normalize_level_maps_to_three_tiers() {
        assert_eq!(normalize_level("HIGH"), "high");
        assert_eq!(normalize_level("重点"), "high");
        assert_eq!(normalize_level("留意"), "low");
        assert_eq!(normalize_level("随便写的"), "medium");
    }

    /// 降级提纲：按行业标签分桶，条数多的在前，「其他」沉底
    #[test]
    fn outline_groups_by_label_and_sinks_other() {
        // 两条来自打过标的源，一条来自没打标的源
        let mut rows = vec![row("a", ""), row("b", ""), row("c", "")];
        rows[2].feed_id = 7;

        let mut labels: HashMap<i64, Vec<String>> = HashMap::new();
        labels.insert(1, vec!["半导体与设备".to_string()]);

        let topics = outline_topics(&rows, &labels);
        assert_eq!(topics[0].name, "半导体与设备");
        assert_eq!(topics[0].facts.len(), 2);
        assert_eq!(topics[1].name, OTHER);
        assert_eq!(topics[1].facts.len(), 1);
    }

    /// 一个源都没打标时只出一节「全天收录」，而不是一整块「其他」
    #[test]
    fn outline_falls_back_to_single_section() {
        let rows = vec![row("a", ""), row("b", "")];
        let topics = outline_topics(&rows, &HashMap::new());
        assert_eq!(topics.len(), 1);
        assert_eq!(topics[0].name, "全天收录");
        assert_eq!(topics[0].facts.len(), 2);
        assert!(topics[0].facts[0].ends_with('。'));
    }

    /// 摘要去标签：标签当分隔符（不能让相邻段落粘成一个词），实体要解码
    #[test]
    fn plain_text_strips_tags_and_entities() {
        let html = "<p>亚马逊云科技宣布<strong>超 20 项</strong>更新</p>\n<p>含&nbsp;AI 芯片</p>";
        assert_eq!(
            plain_text(html),
            "亚马逊云科技宣布超 20 项更新 含 AI 芯片"
        );
    }

    /// 建只含必要表的内存库（走 `create_tables`，不手抄 DDL）
    async fn setup() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:")
            .await
            .expect("建内存库失败");
        crate::db::create_tables(&pool).await.expect("建表失败");
        pool
    }

    /// 图上的日期与覆盖区间必须同源
    ///
    /// 两者各读一次时钟时，跨零点那次调用会得到「12-03 / 12-02 全天」之外的组合，
    /// 而存档主键用的是覆盖日——图上写的日子与档案里存的日子对不上，
    /// 用户翻回来会看到一张"不是这一天"的图。
    #[test]
    fn header_labels_derive_from_one_date() {
        use chrono::NaiveDate;
        let coverage = NaiveDate::from_ymd_opt(2026, 12, 2).expect("日期");
        let (date, weekday, label) = header_labels(coverage + Duration::days(1));
        assert_eq!(date, "2026.12.03");
        assert_eq!(weekday, "周四");
        assert_eq!(label, "12-02 全天");
    }

    /// 按源封顶：日更频繁的源不能把全局配额吃干净
    ///
    /// 这是「覆盖广」这条承诺的实现点。用全局 `LIMIT` 取时间最近的 N 篇时，
    /// 一个日更三十条的综合媒体就能挤掉大半行业源——订阅越多，这个偏差越大。
    #[tokio::test]
    async fn fetch_caps_each_feed_then_fills_global_quota() {
        let pool = setup().await;
        let busy = sqlx::query("INSERT INTO feeds (name, url) VALUES ('日更源', 'https://e.com/busy')")
            .execute(&pool)
            .await
            .expect("插入源")
            .last_insert_rowid();
        let quiet = sqlx::query("INSERT INTO feeds (name, url) VALUES ('低产源', 'https://e.com/quiet')")
            .execute(&pool)
            .await
            .expect("插入源")
            .last_insert_rowid();
        // 繁忙源 10 篇、低产源 1 篇，全部落在同一天
        for i in 0..10 {
            sqlx::query(
                "INSERT INTO articles (feed_id, guid, link, title, summary, created_at) \
                 VALUES (?, ?, ?, ?, '', '2026-12-02 04:00:00')",
            )
            .bind(busy)
            .bind(format!("b{i}"))
            .bind(format!("https://e.com/b/{i}"))
            .bind(format!("繁忙 {i}"))
            .execute(&pool)
            .await
            .expect("插入文章");
        }
        sqlx::query(
            "INSERT INTO articles (feed_id, guid, link, title, summary, created_at) \
             VALUES (?, 'q0', 'https://e.com/q/0', '低产 0', '', '2026-12-02 04:00:00')",
        )
        .bind(quiet)
        .execute(&pool)
        .await
        .expect("插入文章");

        let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 2).expect("日期");
        let rows = fetch_window_articles(&pool, day).await.expect("取数");

        assert_eq!(
            rows.iter().filter(|r| r.feed_id == busy).count(),
            MAX_PER_FEED,
            "繁忙源必须被截到每源配额"
        );
        assert_eq!(
            rows.iter().filter(|r| r.feed_id == quiet).count(),
            1,
            "低产源不能因为总量配额被挤掉"
        );
    }

    /// 存档读回必须原样，同一天重写只留一份
    ///
    /// 「每次都一样」靠的就是这条：前端每次打开都走 `generate`，命中存档即返回。
    /// 若写入没有覆盖语义，同一天会出现两份（或读回旧的那份），
    /// 「重新归纳」点了不生效。
    #[tokio::test]
    async fn archive_roundtrip_is_idempotent_per_day() {
        let pool = setup().await;
        let mut card = fallback_card();
        card.title = "第一版".into();
        save_archive(&pool, "2026-12-02", &card, "test-model").await;

        let got = load_archived(&pool, "2026-12-02").await.expect("应能读回");
        assert_eq!(got.title, "第一版");
        assert_eq!(got.topics.len(), card.topics.len());
        assert_eq!(got.stats.articles, card.stats.articles);

        // 同日覆盖
        let mut second = card.clone();
        second.title = "第二版".into();
        save_archive(&pool, "2026-12-02", &second, "test-model").await;
        let again = load_archived(&pool, "2026-12-02").await.expect("应能读回");
        assert_eq!(again.title, "第二版");
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM share_cards")
            .fetch_one(&pool)
            .await
            .expect("计数");
        assert_eq!(n, 1, "同一天只能有一份存档");

        // 别一天不受影响
        assert!(load_archived(&pool, "2026-12-01").await.is_none());
    }

    /// 旧版 JSON 解析不了时按未存档处理，不能把功能锁死
    #[tokio::test]
    async fn archive_ignores_corrupt_payload() {
        let pool = setup().await;
        sqlx::query(
            "INSERT INTO share_cards (coverage_date, payload, article_count, feed_count, model) \
             VALUES ('2026-12-02', '{\"title\":', 0, 0, '')",
        )
        .execute(&pool)
        .await
        .expect("插入坏存档");
        assert!(load_archived(&pool, "2026-12-02").await.is_none());
    }

    /// 一份用于存档测试的最小卡片
    fn fallback_card() -> ShareCard {
        ShareCard {
            dropped_numbers: 0,
            date: "2026.12.03".into(),
            weekday: "周四".into(),
            coverage: "12-02 全天".into(),
            title: "标题".into(),
            lead: String::new(),
            highlights: Vec::new(),
            domestic: None,
            topics: vec![ShareCardTopic {
                name: "半导体与设备".into(),
                summary: String::new(),
                facts: vec!["某公司中标三条产线。".into()],
            }],
            stats: ShareCardStats {
                articles: 12,
                feeds: 5,
                topics: 1,
            },
            ai_used: true,
            fallback_reason: String::new(),
        }
    }

    /// 装配失败的错误要翻译成"去哪填"，不能把英文原样甩到弹窗里
    #[test]
    fn config_reason_maps_missing_credentials() {
        assert_eq!(
            config_reason("AI provider URL not configured"),
            "设置 → AI 里还没填 Base URL"
        );
        assert_eq!(
            config_reason("AI provider API key not configured"),
            "设置 → AI 里还没填 API Key"
        );
        assert_eq!(config_reason("网络不可达"), "网络不可达");
    }
}
