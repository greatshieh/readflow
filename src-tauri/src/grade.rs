//! 文章级来源等级（界面上叫「置信度」）
//!
//! # 它不是概率
//!
//! 四档是**来源的一手性**排序，不是一个连续的可信度分数：公司公告是公司自己说的，
//! 大V评论是别人的判断，新闻报道是记者转述的事实，新闻转述是转述的转述。
//! 用 0.87 这种数字表示它，等于把「我认为」包装成「测量结果」——模型给不出来，
//! 用户也无从核查。所以界面上只显示四档，不显示百分比。
//!
//! # 为什么判在文章级
//!
//! 「这篇是公告原文还是转载」是文章属性，跟它里面抽出几条事件无关。逐事件判
//! 会让同一篇里的几条事件给出互相矛盾的档位，还浪费 N 倍的 token。
//!
//! # 谁说了算
//!
//! 人工 > 规则 > 模型。规则只判高确定性的信号（公告域名、公告固定开头、转述措辞），
//! 判不出来就交给模型；人工改过之后，重抽与重判都不许覆盖。

use sqlx::{FromRow, SqlitePool};

/// 公司公告（一手）
pub const GRADE_ANNOUNCEMENT: &str = "announcement";
/// 大V评论（个人判断）
pub const GRADE_KOL: &str = "kol";
/// 新闻报道（媒体转述事实）
pub const GRADE_REPORT: &str = "report";
/// 新闻转述（转载、援引）
pub const GRADE_REPOST: &str = "repost";
/// 本机资料（用户自己的笔记与导入文件），不在四档之内
pub const GRADE_LOCAL: &str = "local";

/// 判定来源：人工改档
pub const BY_MANUAL: &str = "manual";
/// 判定来源：规则命中
pub const BY_RULE: &str = "rule";
/// 判定来源：抽取时由模型判定
pub const BY_AI: &str = "ai";
/// 判定来源：系统固定（本机资料的档位）
pub const BY_SYSTEM: &str = "system";

/// 允许写入的全部档位
pub const GRADES: [&str; 5] = [
    GRADE_ANNOUNCEMENT,
    GRADE_KOL,
    GRADE_REPORT,
    GRADE_REPOST,
    GRADE_LOCAL,
];

/// 档位的中文名（4 字全称，用于展开区与 Agent 输出）
pub fn label(grade: &str) -> &'static str {
    match grade {
        GRADE_ANNOUNCEMENT => "公司公告",
        GRADE_KOL => "大V评论",
        GRADE_REPORT => "新闻报道",
        GRADE_REPOST => "新闻转述",
        GRADE_LOCAL => "本机资料",
        _ => "未判定",
    }
}

/// 档位的两字缩写（事件行左侧固定宽度列）
///
/// 全都是两个字是有意的：事件行的左边缘是「宽度恒定的列」，字数一变，
/// 每一行正文的起始位置就跟着漂，扫读时会找不到落点。
pub fn short(grade: &str) -> &'static str {
    match grade {
        GRADE_ANNOUNCEMENT => "公告",
        GRADE_KOL => "大V",
        GRADE_REPORT => "报道",
        GRADE_REPOST => "转述",
        GRADE_LOCAL => "本机",
        _ => "未判",
    }
}

/// 是否合法档位（供命令层校验，别让前端随便塞字符串进来）
pub fn is_valid(grade: &str) -> bool {
    GRADES.contains(&grade)
}

/// 一条文章级判定
#[derive(Debug, Clone, FromRow, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArticleGrade {
    pub article_id: i64,
    pub grade: String,
    pub decided_by: String,
    pub reason: String,
    pub model: String,
    pub judged_at: String,
}

/// 读一篇的判定（没有行 = 未判定）
pub async fn get(pool: &SqlitePool, article_id: i64) -> Result<Option<ArticleGrade>, String> {
    sqlx::query_as(
        "SELECT article_id, grade, decided_by, reason, COALESCE(model, '') AS model, \
         COALESCE(judged_at, '') AS judged_at FROM article_grades WHERE article_id = ?",
    )
    .bind(article_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())
}

/// 无条件写入（人工改档、规则命中、系统固定档位）
pub async fn set(
    pool: &SqlitePool,
    article_id: i64,
    grade: &str,
    decided_by: &str,
    reason: &str,
    model: &str,
) -> Result<(), String> {
    if !is_valid(grade) {
        return Err(format!("未知的来源档：{grade}"));
    }
    sqlx::query(
        "INSERT INTO article_grades (article_id, grade, decided_by, reason, model) \
         VALUES (?, ?, ?, ?, ?) \
         ON CONFLICT(article_id) DO UPDATE SET \
           grade = excluded.grade, decided_by = excluded.decided_by, \
           reason = excluded.reason, model = excluded.model, \
           judged_at = CURRENT_TIMESTAMP",
    )
    .bind(article_id)
    .bind(grade)
    .bind(decided_by)
    .bind(reason)
    .bind(model)
    .execute(pool)
    .await
    .map_err(|e| format!("写入来源档失败：{e}"))?;
    Ok(())
}

/// 模型判定写入：**只在还没有人工判断、也没有规则判断时生效**
///
/// 这条 WHERE 是整个功能可信度的支点。少了它，用户手改的档位会在下一次
/// 批量重抽时被模型悄悄改回去，而用户完全不知道发生了什么。
pub async fn set_ai(
    pool: &SqlitePool,
    article_id: i64,
    grade: &str,
    reason: &str,
    model: &str,
) -> Result<(), String> {
    if !is_valid(grade) {
        return Err(format!("未知的来源档：{grade}"));
    }
    sqlx::query(
        "INSERT INTO article_grades (article_id, grade, decided_by, reason, model) \
         VALUES (?, ?, 'ai', ?, ?) \
         ON CONFLICT(article_id) DO UPDATE SET \
           grade = excluded.grade, reason = excluded.reason, \
           model = excluded.model, judged_at = CURRENT_TIMESTAMP \
         WHERE article_grades.decided_by = 'ai'",
    )
    .bind(article_id)
    .bind(grade)
    .bind(reason)
    .bind(model)
    .execute(pool)
    .await
    .map_err(|e| format!("写入模型判定的来源档失败：{e}"))?;
    Ok(())
}

/// 规则判定结果
#[derive(Debug, Clone, PartialEq)]
pub struct RuleHit {
    pub grade: &'static str,
    pub reason: String,
}

/// 用确定性信号判档（判不出来返回 `None`，交给模型）
///
/// 只放四类信号，全是"一眼能确认"的：交易所/证监会域名、公告的固定开头、
/// 转载的固定措辞、雪球这类 UGC 平台。**故意不做**的：按媒体名判断官方
/// （财新是新闻还是评论，标题看不出来），按语气猜（"据传"可能是真的公告）。
///
/// # 参数
/// * `link` - 文章链接
/// * `title` - 标题
/// * `source_name` - 来源名（手动收录 / 本机资料会带）
/// * `body_head` - 正文前若干字（找公告开头与转载措辞）
pub fn rule_grade(link: &str, title: &str, source_name: &str, body_head: &str) -> Option<RuleHit> {
    let link_l = link.to_ascii_lowercase();
    let title_t = title.trim();

    // 1. 交易所 / 证监会域名：公告的直接发布渠道，没有比它更硬的信号
    const ANNOUNCE_HOSTS: [(&str, &str); 6] = [
        ("cninfo.com.cn", "巨潮资讯（法定披露平台）"),
        ("sse.com.cn", "上交所官网"),
        ("szse.cn", "深交所官网"),
        ("hkexnews.hk", "港交所披露易"),
        ("sec.gov", "SEC EDGAR"),
        ("cninfo", "巨潮资讯（法定披露平台）"),
    ];
    for (host, reason) in ANNOUNCE_HOSTS {
        if link_l.contains(host) {
            return Some(RuleHit {
                grade: GRADE_ANNOUNCEMENT,
                reason: format!("链接来自{reason}"),
            });
        }
    }

    // 2. 公告的固定开头：A 股公告几乎都以这句免责声明起头。
    //    它比"标题里有公告二字"可靠得多——媒体报道也常在标题里写公告。
    const ANNOUNCE_OPENERS: [&str; 3] = [
        "本公司及董事会全体成员保证",
        "本公司董事会及全体董事保证",
        "本公司及监事会全体成员保证",
    ];
    for opener in ANNOUNCE_OPENERS {
        if body_head.contains(opener) {
            return Some(RuleHit {
                grade: GRADE_ANNOUNCEMENT,
                reason: "正文以公告免责声明开头".to_string(),
            });
        }
    }

    // 3. 转载措辞：出现在**开头**才算。正文中段引一句"据XX报道"是正常引用，
    //    把整篇判成转述会冤枉大量原创报道。
    let head = body_head.chars().take(120).collect::<String>();
    const REPOST_MARKS: [&str; 6] = [
        "本文转载",
        "本文转自",
        "转自：",
        "转载自",
        "据……报道，本文",
        "来源：",
    ];
    for mark in REPOST_MARKS {
        if head.contains(mark) {
            return Some(RuleHit {
                grade: GRADE_REPOST,
                reason: format!("正文开头标注「{}」", mark.trim_end_matches(['：', '，'])),
            });
        }
    }
    if title_t.contains("转载") || title_t.contains("转自") {
        return Some(RuleHit {
            grade: GRADE_REPOST,
            reason: "标题标注转载".to_string(),
        });
    }

    // 4. 雪球这类 UGC 平台：发帖人是个人，不是编辑部
    if link_l.contains("xueqiu.com") {
        return Some(RuleHit {
            grade: GRADE_KOL,
            reason: "雪球帖子（个人观点，非编辑部稿件）".to_string(),
        });
    }
    // 用户自己填的来源名里写了"评论/专栏"，尊重用户的表述
    let src = source_name.trim();
    if src.contains("评论") || src.contains("专栏") {
        return Some(RuleHit {
            grade: GRADE_KOL,
            reason: format!("来源名为「{src}」"),
        });
    }

    None
}

/// 抽取跑完后判一次档（规则优先于模型，人工判断不可覆盖）
///
/// 顺序是有讲究的：先看有没有人工判断，有就什么都不做；再看规则命中，
/// 命中就按规则写（规则比模型可靠，因为它看的是"这篇文章从哪来"这个事实）；
/// 都没有才落模型的判断。模型的判断走 [`set_ai`]，那条 SQL 自带
/// `WHERE decided_by = 'ai'`，所以即使并发重抽也覆盖不掉人工的档。
///
/// # 参数
/// * `link` / `title` / `source_name` / `body_head` - 规则判定的输入（正文只取开头）
/// * `ai_grade` - 模型给的档（`None` = 未判定）
/// * `ai_reason` - 模型的理由（可空）
/// * `model` - 抽取所用模型标识
///
/// # 返回
/// 最终生效的档；未判定时返回 `None`
///
/// # 错误
/// 数据库故障。调用方只记日志——档位写不进去不影响事件入库
pub async fn judge_after_extract(
    pool: &SqlitePool,
    article_id: i64,
    link: &str,
    title: &str,
    source_name: &str,
    body_head: &str,
    ai_grade: Option<&str>,
    ai_reason: &str,
    model: &str,
) -> Result<Option<String>, String> {
    if let Some(existing) = get(pool, article_id).await? {
        if existing.decided_by == BY_MANUAL || existing.decided_by == BY_SYSTEM {
            return Ok(Some(existing.grade));
        }
    }

    if let Some(hit) = rule_grade(link, title, source_name, body_head) {
        set(pool, article_id, hit.grade, BY_RULE, &hit.reason, "").await?;
        return Ok(Some(hit.grade.to_string()));
    }

    if let Some(g) = ai_grade.filter(|g| is_valid(g)) {
        set_ai(pool, article_id, g, ai_reason, model).await?;
        return Ok(Some(g.to_string()));
    }

    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    #[test]
    fn exchange_domain_wins_over_everything() {
        let hit = rule_grade("http://www.cninfo.com.cn/new/disclosure/detail?x=1", "关于回购的公告", "", "")
            .expect("应命中公告");
        assert_eq!(hit.grade, GRADE_ANNOUNCEMENT);
    }

    #[test]
    fn announcement_opener_beats_repost_wording() {
        // 公告原文被人转载，正文仍带公告开头：这仍是公告，不是转述
        let body = "本公司及董事会全体成员保证信息披露的内容真实、准确、完整。";
        let hit = rule_grade("", "某公司公告（转载）", "", body).expect("应命中公告");
        assert_eq!(hit.grade, GRADE_ANNOUNCEMENT);
    }

    #[test]
    fn repost_marker_only_counts_at_the_head() {
        let head = "本文转载自某某网，原标题略有改动。".repeat(1);
        let hit = rule_grade("", "某报道", "", &head).expect("应命中转述");
        assert_eq!(hit.grade, GRADE_REPOST);

        // 正文中段出现"来源："不算转述——那只是引用
        let long_head = format!("{}来源：某某社", "正".repeat(200));
        assert!(
            rule_grade("", "原创报道", "", &long_head).is_none(),
            "中段标注来源不该把整篇判成转述"
        );
    }

    #[test]
    fn xueqiu_is_kol() {
        let hit = rule_grade("https://xueqiu.com/1234/5678", "聊聊我对这家的看法", "", "")
            .expect("应命中大V");
        assert_eq!(hit.grade, GRADE_KOL);
    }

    #[test]
    fn plain_media_article_stays_unjudged_for_the_model() {
        assert!(
            rule_grade("https://www.caixin.com/2026-12-01/xxx.html", "某公司宣布裁员", "", "正文开头")
                .is_none(),
            "规则判不出来时必须留空给模型，不能随手标成新闻报道"
        );
    }

    #[test]
    fn labels_are_two_chars() {
        for g in GRADES {
            assert_eq!(
                short(g).chars().count(),
                2,
                "两字缩写是事件行固定宽度列的前提：{}",
                g
            );
        }
    }

    #[tokio::test]
    async fn ai_never_overwrites_manual_grade() {
        let pool = SqlitePool::connect("sqlite::memory:").await.expect("内存库");
        db::create_tables(&pool).await.expect("建表");
        let fid = db::Feed::ensure_local(&pool).await.expect("本机资料源");
        let aid: i64 = sqlx::query_scalar(
            "INSERT INTO articles (feed_id, guid, link, title) VALUES (?, 'g', '', 't') RETURNING id",
        )
        .bind(fid)
        .fetch_one(&pool)
        .await
        .expect("插入文章");

        set(&pool, aid, GRADE_REPORT, BY_MANUAL, "我判定它是报道", "")
            .await
            .expect("人工写入");
        set_ai(&pool, aid, GRADE_ANNOUNCEMENT, "模型认为是公告", "m")
            .await
            .expect("模型写入应被忽略但不报错");

        let got = get(&pool, aid).await.expect("读档").expect("应有行");
        assert_eq!(got.grade, GRADE_REPORT, "人工判断必须挡住模型的覆盖");
        assert_eq!(got.decided_by, BY_MANUAL);

        // 反过来：模型可以覆盖上一次模型判定
        set_ai(&pool, aid, GRADE_KOL, "改口", "m").await.expect("写入");
        let got = get(&pool, aid).await.expect("读档").expect("应有行");
        assert_eq!(got.grade, GRADE_REPORT, "仍是人工档");

        // 另开一篇：没有人工判断时模型可以反复改口
        let bid: i64 = sqlx::query_scalar(
            "INSERT INTO articles (feed_id, guid, link, title) VALUES (?, 'g2', '', 't2') RETURNING id",
        )
        .bind(fid)
        .fetch_one(&pool)
        .await
        .expect("插入文章");
        set_ai(&pool, bid, GRADE_REPORT, "首次", "m").await.expect("写入");
        set_ai(&pool, bid, GRADE_KOL, "改口", "m").await.expect("写入");
        let got = get(&pool, bid).await.expect("读档").expect("应有行");
        assert_eq!(got.grade, GRADE_KOL);
    }

    #[test]
    fn invalid_grade_is_rejected() {
        assert!(!is_valid("official"));
    }

    async fn mem_with_article() -> (SqlitePool, i64) {
        let pool = SqlitePool::connect("sqlite::memory:").await.expect("内存库");
        db::create_tables(&pool).await.expect("建表");
        let fid = db::Feed::ensure_local(&pool).await.expect("本机资料源");
        let aid: i64 = sqlx::query_scalar(
            "INSERT INTO articles (feed_id, guid, link, title) VALUES (?, 'g', '', 't') RETURNING id",
        )
        .bind(fid)
        .fetch_one(&pool)
        .await
        .expect("插入文章");
        (pool, aid)
    }

    #[tokio::test]
    async fn rule_beats_model_even_when_model_disagrees() {
        let (pool, aid) = mem_with_article().await;
        let got = judge_after_extract(
            &pool,
            aid,
            "https://www.cninfo.com.cn/new/disclosure/detail",
            "关于回购的公告",
            "",
            "",
            Some(GRADE_KOL),
            "模型觉得像大V",
            "m",
        )
        .await
        .expect("判档")
        .expect("应有结论");
        assert_eq!(got, GRADE_ANNOUNCEMENT, "交易所域名是硬信号，压过模型");
        let row = get(&pool, aid).await.expect("读档").expect("应有行");
        assert_eq!(row.decided_by, BY_RULE);
    }

    #[tokio::test]
    async fn manual_blocks_later_rule_and_model() {
        let (pool, aid) = mem_with_article().await;
        set(&pool, aid, GRADE_REPORT, BY_MANUAL, "我看过了", "")
            .await
            .expect("人工写入");
        let got = judge_after_extract(
            &pool,
            aid,
            "https://www.cninfo.com.cn/x",
            "公告",
            "",
            "本公司及董事会全体成员保证",
            Some(GRADE_ANNOUNCEMENT),
            "",
            "m",
        )
        .await
        .expect("判档")
        .expect("应有结论");
        assert_eq!(got, GRADE_REPORT, "人工判断连规则都不许覆盖");
        let row = get(&pool, aid).await.expect("读档").expect("应有行");
        assert_eq!(row.decided_by, BY_MANUAL);
    }

    #[tokio::test]
    async fn undecidable_article_stays_unjudged() {
        let (pool, aid) = mem_with_article().await;
        let got = judge_after_extract(
            &pool,
            aid,
            "https://example.com/a.html",
            "某公司裁员",
            "",
            "正文开头",
            Some("news"),
            "",
            "m",
        )
        .await
        .expect("判档");
        assert!(got.is_none(), "非法档位不能被猜成某一档");
        assert!(get(&pool, aid).await.expect("读档").is_none(), "未判定就不该有行");
    }

    #[tokio::test]
    async fn model_grade_is_written_when_rules_are_silent() {
        let (pool, aid) = mem_with_article().await;
        let got = judge_after_extract(
            &pool,
            aid,
            "https://example.com/a.html",
            "某公司裁员",
            "",
            "正文开头",
            Some(GRADE_REPORT),
            "媒体稿件",
            "m",
        )
        .await
        .expect("判档");
        assert_eq!(got.as_deref(), Some(GRADE_REPORT));
        let row = get(&pool, aid).await.expect("读档").expect("应有行");
        assert_eq!(row.decided_by, BY_AI);
        assert_eq!(row.reason, "媒体稿件");
    }
}
