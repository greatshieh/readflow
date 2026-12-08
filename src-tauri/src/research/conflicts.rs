//! 数字冲突判定：同一指标，两个来源说得不一样
//!
//! # 与 `verify` 的分工
//! [`super::verify`] 判的是「产出里的数字在素材里**出现过**」，它保证模型没有编数字。
//! 但它管不了一件事：素材本身互相矛盾。同一家公司同一季度的营收，A 源写 5.2 亿、
//! B 源写 4.8 亿，两篇都真实存在，两处校验都会通过——而基于它下判断的人，
//! 拿到的是一个不知道自己踩在裂缝上的结论。
//!
//! 本模块只做比对，**不做裁决**：谁是权威由来源档回答（公告 > 大V > 报道 > 转述），
//! 由人判断。代码里没有"以哪个为准"的逻辑，也不该有。
//!
//! # 为什么按 `(entity, metric, period)` 分组
//! `financial_data` 的抽取键就是这三项。同一实体、同一指标、同一期间才可比；
//! 跨期间比（2026Q2 营收 vs 2026Q3 营收）差异是正常的增长，报出来全是噪音。
//! `period` 为空表示抽取时没识别出期间——这类行仍然参与比对，但界面上要与
//! 明确了期间的冲突区分开。
//!
//! # 币种不同直接判冲突
//! 5.2 亿人民币与 5.2 亿美元不存在"相对差 0%"，它们是两种东西。币种不同时
//! 不做数值比较（换算汇率是另一个问题，本模块不碰），直接标 `currencyMismatch`。

use std::collections::BTreeMap;

use serde::Serialize;
use sqlx::{Row, SqlitePool};

/// 默认相对差阈值（百分比）
///
/// 1% 抄的是 ai-berkshire `financial_rigor` 的口径。低于这个数通常来自四舍五入
/// 或单位换算的舍入差（4.83 亿 vs 4.8 亿），报出来只会训练用户忽略告警。
pub const DEFAULT_GAP_PCT: f64 = 1.0;

/// 一个来源给出的值
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ConflictValue {
    /// 来源文章 ID
    pub article_id: i64,
    /// 来源文章标题
    pub article_title: String,
    /// 原文写法（保留单位，便于人一眼看出谁写的是"万元"）
    pub value_text: String,
    /// 数值形式
    pub value_numeric: f64,
    /// 币种（可为空串）
    pub currency: String,
    /// 来源档：announcement / kol / report / repost / local / 空串
    pub grade: String,
    /// 期间
    pub period: String,
}

/// 一处冲突
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MetricConflict {
    /// 实体 ID
    pub entity_id: i64,
    /// 实体名称
    pub entity_name: String,
    /// 指标键（revenue / profit / growth_rate …）
    pub metric_key: String,
    /// 期间（可能为空串）
    pub period: String,
    /// 各方给出的值，按来源档从硬到软排列
    pub values: Vec<ConflictValue>,
    /// 数值相对差（百分比）；`currencyMismatch` 为 true 时为 0
    pub max_gap_pct: f64,
    /// 币种不一致（此时数值差无意义）
    pub currency_mismatch: bool,
}

/// 按字符截断（不按字节，中文不能从半个字切开）
///
/// 复制而非复用 `thesis::clip`：那个函数是私有的，为一行截断把它的可见性放宽
/// 会让两处产出的文案格式互相绑定，改一处动另一处。
fn clip(text: &str, max: usize) -> String {
    let trimmed = text.trim();
    let mut out = String::new();
    for (i, ch) in trimmed.chars().enumerate() {
        if i >= max {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

/// 来源档排序权重（与 `calibration` 口径一致）
fn grade_rank(grade: &str) -> u8 {
    match grade {
        "announcement" => 0,
        "kol" => 1,
        "report" => 2,
        "repost" => 3,
        "local" => 4,
        _ => 5,
    }
}

/// 相对差（百分比）
///
/// 分母取两者绝对值的较大者：`|a-b| / max(|a|,|b|)`。
/// 用较小者做分母会在"4.8 vs 5.2"时得到 8.3%，放大差异；用较大者得到 7.7%，
/// 更接近人的直觉，也避免 a 或 b 接近 0 时比率爆掉。
fn relative_gap(a: f64, b: f64) -> f64 {
    let denom = a.abs().max(b.abs());
    if denom == 0.0 {
        return 0.0;
    }
    (a - b).abs() / denom * 100.0
}

/// 检测数据冲突
///
/// # 参数
/// * `pool` - 数据库连接池
/// * `days` - 只看最近 N 天入库的财务数据（1–3650）
/// * `min_gap_pct` - 相对差阈值（百分比，0–100）
/// * `limit` - 最多返回多少处冲突
///
/// # 返回值
/// 按相对差从大到小的冲突列表。同一 `article_id` 的重复抽取只算一个来源。
///
/// # 错误
/// 查询失败时返回错误信息
pub async fn detect(
    pool: &SqlitePool,
    days: i64,
    min_gap_pct: f64,
    limit: i64,
) -> Result<Vec<MetricConflict>, String> {
    let rows = sqlx::query(
        r#"SELECT fd.entity_id,
                  en.name AS entity_name,
                  fd.metric_key,
                  COALESCE(fd.period, '') AS period,
                  fd.article_id,
                  a.title AS article_title,
                  fd.metric_value,
                  fd.metric_numeric,
                  COALESCE(fd.currency, '') AS currency,
                  COALESCE(ag.grade, '') AS grade
           FROM financial_data fd
           JOIN entities en ON en.id = fd.entity_id
           JOIN articles a ON a.id = fd.article_id
           LEFT JOIN article_grades ag ON ag.article_id = fd.article_id
           WHERE fd.metric_numeric <> 0
             AND fd.metric_key <> ''
             AND fd.created_at >= date('now', ?)"#,
    )
    .bind(format!("-{} days", days))
    .fetch_all(pool)
    .await
    .map_err(|e| format!("读取财务数据失败：{e}"))?;

    // BTreeMap 让结果按实体 + 指标天然有序，便于稳定断言
    let mut groups: BTreeMap<(i64, String, String), Vec<ConflictValue>> = BTreeMap::new();
    let mut names: BTreeMap<i64, String> = BTreeMap::new();

    for row in &rows {
        let entity_id: i64 = row.get("entity_id");
        names.insert(entity_id, row.get("entity_name"));
        let key = (
            entity_id,
            row.get::<String, _>("metric_key"),
            row.get::<String, _>("period"),
        );
        let value = ConflictValue {
            article_id: row.get("article_id"),
            article_title: row.get("article_title"),
            value_text: row.get("metric_value"),
            value_numeric: row.get("metric_numeric"),
            currency: row.get("currency"),
            grade: row.get("grade"),
            period: row.get::<String, _>("period"),
        };
        let bucket = groups.entry(key).or_default();
        // 同一篇文章重复抽取同指标只算一个来源（UNIQUE 挡得住，但历史数据可能脏）
        if !bucket.iter().any(|v| v.article_id == value.article_id) {
            bucket.push(value);
        }
    }

    let mut out: Vec<MetricConflict> = Vec::new();
    for ((entity_id, metric_key, period), mut values) in groups {
        if values.len() < 2 {
            continue;
        }

        // 币种：忽略空串（没写币种不等于币种不同），非空值去重后 > 1 才算不一致
        let mut currencies: Vec<&str> = values
            .iter()
            .map(|v| v.currency.trim())
            .filter(|c| !c.is_empty())
            .collect();
        currencies.sort_unstable();
        currencies.dedup();
        let currency_mismatch = currencies.len() > 1;

        let max_gap_pct = if currency_mismatch {
            0.0
        } else {
            let max = values
                .iter()
                .map(|v| v.value_numeric)
                .fold(f64::NEG_INFINITY, f64::max);
            let min = values
                .iter()
                .map(|v| v.value_numeric)
                .fold(f64::INFINITY, f64::min);
            relative_gap(max, min)
        };

        if !currency_mismatch && max_gap_pct <= min_gap_pct {
            continue;
        }

        values.sort_by(|a, b| {
            grade_rank(&a.grade)
                .cmp(&grade_rank(&b.grade))
                .then_with(|| b.article_id.cmp(&a.article_id))
        });
        values.truncate(5);

        out.push(MetricConflict {
            entity_id,
            entity_name: names.get(&entity_id).cloned().unwrap_or_default(),
            metric_key,
            period,
            values,
            max_gap_pct: (max_gap_pct * 10.0).round() / 10.0,
            currency_mismatch,
        });
    }

    // 币种不一致排最前（那是根本不可比），其余按相对差从大到小
    out.sort_by(|a, b| {
        b.currency_mismatch
            .cmp(&a.currency_mismatch)
            .then_with(|| {
                b.max_gap_pct
                    .partial_cmp(&a.max_gap_pct)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });
    out.truncate(limit.max(1) as usize);
    Ok(out)
}

/// 把冲突渲染成一段 markdown（覆盖档案用）
///
/// # 参数
/// * `entity_id` - 只取该实体的冲突
/// * `conflicts` - [`detect`] 的结果
///
/// # 返回值
/// 无冲突时返回空串（调用方据此决定是否加这一节，避免出现空标题）
pub fn render_section(entity_id: i64, conflicts: &[MetricConflict]) -> String {
    let mine: Vec<&MetricConflict> = conflicts
        .iter()
        .filter(|c| c.entity_id == entity_id)
        .collect();
    if mine.is_empty() {
        return String::new();
    }

    let mut s = String::from("\n## 数据冲突\n\n同一指标在不同来源里数值不一致。不裁决谁对，只把差异摆出来。\n\n");
    for c in mine {
        let period = if c.period.is_empty() {
            "期间未标注".to_string()
        } else {
            c.period.clone()
        };
        let head = if c.currency_mismatch {
            format!("- **{}**（{}）：币种不一致，不可比\n", c.metric_key, period)
        } else {
            format!(
                "- **{}**（{}）：最大差 {:.1}%\n",
                c.metric_key, period, c.max_gap_pct
            )
        };
        s.push_str(&head);
        for v in &c.values {
            let grade = match v.grade.as_str() {
                "announcement" => "公告",
                "kol" => "大V",
                "report" => "报道",
                "repost" => "转述",
                "local" => "本机资料",
                _ => "未判定",
            };
            s.push_str(&format!(
                "  - {}｜{}｜{}\n",
                v.value_text,
                grade,
                crate::research::conflicts::clip(&v.article_title, 40)
            ));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::SqlitePool;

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
        pool
    }

    /// 插一篇文章，返回 ID
    async fn article(pool: &SqlitePool, title: &str) -> i64 {
        sqlx::query(
            "INSERT INTO articles (feed_id, guid, link, title, published_at)
             VALUES (1, ?, ?, ?, datetime('now'))",
        )
        .bind(title)
        .bind(format!("https://e.com/{}", title))
        .bind(title)
        .execute(pool)
        .await
        .expect("插入文章失败")
        .last_insert_rowid()
    }

    /// 插一条财务数据
    async fn metric(
        pool: &SqlitePool,
        article_id: i64,
        key: &str,
        period: &str,
        value_text: &str,
        numeric: f64,
        currency: &str,
    ) {
        sqlx::query(
            "INSERT INTO financial_data
             (article_id, entity_id, metric_key, metric_value, metric_numeric, currency, period)
             VALUES (?, 1, ?, ?, ?, ?, ?)",
        )
        .bind(article_id)
        .bind(key)
        .bind(value_text)
        .bind(numeric)
        .bind(currency)
        .bind(period)
        .execute(pool)
        .await
        .expect("插入财务数据失败");
    }

    #[tokio::test]
    async fn same_value_is_not_a_conflict() {
        let pool = pool().await;
        let a = article(&pool, "A").await;
        let b = article(&pool, "B").await;
        metric(&pool, a, "revenue", "2026Q3", "5.2 亿", 520_000_000.0, "CNY").await;
        metric(&pool, b, "revenue", "2026Q3", "5.18 亿", 518_000_000.0, "CNY").await;
        let out = detect(&pool, 365, DEFAULT_GAP_PCT, 20).await.expect("检测失败");
        assert!(out.is_empty(), "0.4% 差异不报，那是舍入");
    }

    #[tokio::test]
    async fn big_gap_is_reported_with_gap() {
        let pool = pool().await;
        let a = article(&pool, "A").await;
        let b = article(&pool, "B").await;
        metric(&pool, a, "revenue", "2026Q3", "5.2 亿", 520_000_000.0, "CNY").await;
        metric(&pool, b, "revenue", "2026Q3", "4.8 亿", 480_000_000.0, "CNY").await;
        let out = detect(&pool, 365, DEFAULT_GAP_PCT, 20).await.expect("检测失败");
        assert_eq!(out.len(), 1);
        assert!(!out[0].currency_mismatch);
        // (5.2-4.8)/5.2 = 7.69% → 一位小数 7.7
        assert!((out[0].max_gap_pct - 7.7).abs() < 1e-9, "实际 {}", out[0].max_gap_pct);
        assert_eq!(out[0].values.len(), 2);
    }

    #[tokio::test]
    async fn currency_mismatch_wins_regardless_of_number() {
        let pool = pool().await;
        let a = article(&pool, "A").await;
        let b = article(&pool, "B").await;
        metric(&pool, a, "revenue", "2026Q3", "5.2 亿元", 520_000_000.0, "CNY").await;
        metric(&pool, b, "revenue", "2026Q3", "5.2 亿港元", 520_000_000.0, "HKD").await;
        let out = detect(&pool, 365, DEFAULT_GAP_PCT, 20).await.expect("检测失败");
        assert_eq!(out.len(), 1, "币种不同必须报，哪怕数字一样");
        assert!(out[0].currency_mismatch);
    }

    #[tokio::test]
    async fn empty_currency_does_not_trigger_mismatch() {
        let pool = pool().await;
        let a = article(&pool, "A").await;
        let b = article(&pool, "B").await;
        metric(&pool, a, "revenue", "2026Q3", "5.2 亿", 520_000_000.0, "").await;
        metric(&pool, b, "revenue", "2026Q3", "5.2 亿", 520_000_000.0, "CNY").await;
        let out = detect(&pool, 365, DEFAULT_GAP_PCT, 20).await.expect("检测失败");
        assert!(out.is_empty(), "没写币种不等于币种不同");
    }

    #[tokio::test]
    async fn different_periods_are_not_compared() {
        let pool = pool().await;
        let a = article(&pool, "A").await;
        let b = article(&pool, "B").await;
        metric(&pool, a, "revenue", "2026Q2", "4.0 亿", 400_000_000.0, "CNY").await;
        metric(&pool, b, "revenue", "2026Q3", "5.2 亿", 520_000_000.0, "CNY").await;
        let out = detect(&pool, 365, DEFAULT_GAP_PCT, 20).await.expect("检测失败");
        assert!(out.is_empty(), "跨期间差异是增长，不是冲突");
    }

    #[tokio::test]
    async fn one_source_is_never_a_conflict() {
        let pool = pool().await;
        let a = article(&pool, "A").await;
        metric(&pool, a, "revenue", "2026Q3", "5.2 亿", 520_000_000.0, "CNY").await;
        let out = detect(&pool, 365, DEFAULT_GAP_PCT, 20).await.expect("检测失败");
        assert!(out.is_empty(), "单来源没有比对对象");
    }

    #[test]
    fn relative_gap_uses_larger_denominator() {
        assert!((relative_gap(5.2, 4.8) - 7.692307).abs() < 1e-5);
        assert_eq!(relative_gap(0.0, 0.0), 0.0, "除零不得 panic");
        assert!((relative_gap(-2.0, 2.0) - 200.0).abs() < 1e-9, "正负号不同是最严重的冲突");
    }

    #[tokio::test]
    async fn render_section_is_empty_without_conflict() {
        assert_eq!(render_section(1, &[]), "", "无冲突时不加空标题");
    }
}
