//! 判断校准与漂移
//!
//! # 这个模块回答什么
//! 已有的 H1–H7（[`super::review::health`]）是逐条诊断：这条判断有没有毛病。
//! 本模块是总体校准：我一共判断了几次、对了几次、我的把握程度有没有信息量。
//! 两者不替代——诊断看单条，校准看人。
//!
//! # 为什么口径要在代码里写死
//! `thesis_falsifiers.verdict` 的语义是「判据是否成立」，而判据句写的是
//! 「什么情况下这条判断不成立」。所以 `verdict='verified'` 意味着「判据成立」
//! = 原判断错了。这一层反转一旦写错，整张校准表的方向就全反了，而且界面
//! 看起来完全正常——所以判定收敛在 [`resolve_outcome`] 一个函数里，配单测。
//!
//! 用户已经下了最终结论（`status`）时以 status 为准：判据是辅助证据，人是裁判。
//!
//! # 为什么不把 `active` 当错
//! 还在跟的判断既没被证实也没被推翻，把它记成"错"会让所有长期跟踪的标的
//! 都变成失败案例，校准曲线立刻失去意义。未判定就是未判定。
//!
//! # 为什么「有结论但没写判据」不进分母
//! 判据是可选的（`thesis::create` 只要求判断句非空），但它回答的是
//! 「当初凭什么说这条会错」——没写判据的结论答不出这一问，半年后无从复盘。
//! 把它算进对/错分母，等于往校准曲线里掺一批无法复盘的样本。
//! 所以这类论点单列一档 [`Calibration::no_falsifier`]，**不给比率**（样本纪律）。
//! 注意改的是"哪些论点进分母"，不是 [`resolve_outcome`] 的口径——两件事别混。
//!
//! # 样本纪律
//! 已判定不足 [`MIN_SAMPLE`] 条时，所有比率都标为「样本不足」。抄的是
//! TradingAgents 的做法：小样本的准确率是噪音，显示出来比不显示更坏。

use std::collections::HashMap;

use serde::Serialize;
use sqlx::{Row, SqlitePool};

/// 低于这个条数时，比率一律视为噪音
pub const MIN_SAMPLE: i64 = 20;

/// 一个判断的最终结果
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// 判断成立（证实）
    Correct,
    /// 判断被推翻
    Wrong,
    /// 还没有结论
    Undecided,
}

/// 判定单个论点的结果（口径的唯一实现，见模块头）
pub fn resolve_outcome(status: &str, verdict: Option<&str>) -> Outcome {
    match status {
        "confirmed" => return Outcome::Correct,
        "refuted" => return Outcome::Wrong,
        // archived = 用户主动收起，原始结论可能已被覆盖，不猜测
        "archived" => return Outcome::Undecided,
        _ => {}
    }
    match verdict {
        // 判据成立 → 原判断不成立
        Some("verified") => Outcome::Wrong,
        // 判据未成立 → 判断仍站得住
        Some("refuted") => Outcome::Correct,
        _ => Outcome::Undecided,
    }
}

/// 一个分档的统计
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Slice {
    /// 分档键（置信分值 / 档位英文名 / 实体 ID）
    pub key: String,
    /// 界面直接显示的中文标签
    pub label: String,
    /// 判断成立的条数
    pub correct: i64,
    /// 判断被推翻的条数
    pub wrong: i64,
}

impl Slice {
    /// 已判定条数
    fn decided(&self) -> i64 {
        self.correct + self.wrong
    }

    /// 准确率；无样本时为 None（前端显示「—」，不是 0%）
    fn accuracy(&self) -> Option<f64> {
        let d = self.decided();
        if d == 0 {
            None
        } else {
            Some(self.correct as f64 / d as f64)
        }
    }
}

/// 校准统计里给前端用的分档（带准确率）
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SliceView {
    /// 分档键
    pub key: String,
    /// 中文标签
    pub label: String,
    /// 成立条数
    pub correct: i64,
    /// 推翻条数
    pub wrong: i64,
    /// 准确率；`None` = 该档还没有已判定的判断
    pub accuracy: Option<f64>,
}

impl From<Slice> for SliceView {
    fn from(s: Slice) -> Self {
        let accuracy = s.accuracy();
        Self {
            key: s.key,
            label: s.label,
            correct: s.correct,
            wrong: s.wrong,
            accuracy,
        }
    }
}

/// 一条漂移信号（判断在无声退化）
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DriftItem {
    /// 论点 ID
    pub thesis_id: i64,
    /// 判断原文
    pub statement: String,
    /// 标的名称
    pub entity_name: String,
    /// 变更次数（含"建立"那条之外的全部修订）
    pub revision_count: i64,
    /// 建立至今的天数
    pub age_days: i64,
    /// 证据条数
    pub evidence_count: i64,
    /// 最近一次变更距今天数；无变更为 None
    pub last_change_days: Option<i64>,
    /// 命中的信号编号 D1..D4
    pub signals: Vec<String>,
    /// 每个信号一句话（文案在 Rust 拼，前端只渲染）
    pub texts: Vec<String>,
}

/// 校准总表
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Calibration {
    /// 已判定条数
    pub decided: i64,
    /// 成立条数
    pub correct: i64,
    /// 推翻条数
    pub wrong: i64,
    /// 未判定条数（active / archived）
    pub undecided: i64,
    /// 有结论但没写判据的条数（不进对/错分母，也不给比率）
    pub no_falsifier: i64,
    /// 总体准确率；None = 还没有已判定的判断
    pub accuracy: Option<f64>,
    /// 样本是否不足（不足时前端必须显示提示，不许只显示比率）
    pub sample_warning: bool,
    /// 样本门槛
    pub min_sample: i64,
    /// 按主观置信 1–5 分档，五档恒出现
    pub by_confidence: Vec<SliceView>,
    /// 按支持证据的最高一手性档分档
    pub by_grade: Vec<SliceView>,
    /// 按实体分档（只列已判定 ≥ 2 条的，按准确率升序，最差在前）
    pub by_entity: Vec<SliceView>,
    /// 漂移清单（按严重程度排序）
    pub drift: Vec<DriftItem>,
}

/// 来源档的中文名
///
/// 与 `db.rs` 里 `article_grades` 的注释一致：announcement 公司公告 / kol 大V评论 /
/// report 新闻报道 / repost 新闻转述，另加 local 本机资料与空值未判定。
fn grade_label(grade: &str) -> String {
    match grade {
        "announcement" => "公司公告".to_string(),
        "kol" => "大V评论".to_string(),
        "report" => "新闻报道".to_string(),
        "repost" => "新闻转述".to_string(),
        "local" => "本机资料".to_string(),
        "none" => "无支持证据".to_string(),
        _ => "未判定".to_string(),
    }
}

/// 档位的排序权重（一手性从高到低，未判定垫底）
fn grade_rank(grade: &str) -> u8 {
    match grade {
        "announcement" => 0,
        "kol" => 1,
        "report" => 2,
        "repost" => 3,
        "local" => 4,
        "none" => 5,
        _ => 6,
    }
}

/// 单条论点的原始行（SQL 结果）
struct RowData {
    thesis_id: i64,
    statement: String,
    entity_id: i64,
    entity_name: String,
    status: String,
    confidence: i64,
    verdict: Option<String>,
    /// 有没有判据行（`thesis_falsifiers` 无行 = 没写判据）
    has_falsifier: bool,
    best_grade: String,
    evidence_count: i64,
    support_count: i64,
    oppose_count: i64,
    revision_count: i64,
    statement_revisions: i64,
    confidence_net: i64,
    status_back_to_active: i64,
    age_days: i64,
    last_change_days: Option<i64>,
}

pub async fn compute(pool: &SqlitePool) -> Result<Calibration, String> {
    // 一次取全：论点 + 判据 + 计数 + 变更聚合。
    // 证据档位用相关子查询取「支持证据里一手性最高的那一档」：一条判断的质量
    // 上限由它最硬的那条证据决定，取平均会把公告和转述混成一个说不清的数字。
    let rows = sqlx::query(
        r#"SELECT t.id,
                  t.statement,
                  t.entity_id,
                  en.name AS entity_name,
                  t.status,
                  t.confidence,
                  f.verdict,
                  (f.thesis_id IS NOT NULL) AS has_falsifier,
                  COALESCE((
                    SELECT ag.grade FROM thesis_evidence e
                    JOIN thesis_evidence_source s ON s.evidence_id = e.id
                    LEFT JOIN article_grades ag ON ag.article_id = s.article_id
                    WHERE e.thesis_id = t.id AND e.stance = 'support'
                      AND COALESCE(ag.grade, '') <> ''
                    ORDER BY CASE ag.grade
                               WHEN 'announcement' THEN 0 WHEN 'kol' THEN 1
                               WHEN 'report' THEN 2 WHEN 'repost' THEN 3
                               WHEN 'local' THEN 4 ELSE 6 END
                    LIMIT 1
                  ), '') AS best_grade,
                  (SELECT COUNT(*) FROM thesis_evidence e WHERE e.thesis_id = t.id) AS evidence_count,
                  (SELECT COUNT(*) FROM thesis_evidence e WHERE e.thesis_id = t.id AND e.stance = 'support') AS support_count,
                  (SELECT COUNT(*) FROM thesis_evidence e WHERE e.thesis_id = t.id AND e.stance = 'oppose') AS oppose_count,
                  (SELECT COUNT(*) FROM thesis_revisions r WHERE r.thesis_id = t.id) AS revision_count,
                  (SELECT COUNT(*) FROM thesis_revisions r WHERE r.thesis_id = t.id AND r.field = 'statement') AS statement_revisions,
                  COALESCE((
                    SELECT SUM(CAST(r.to_value AS INTEGER) - CAST(r.from_value AS INTEGER))
                    FROM thesis_revisions r
                    WHERE r.thesis_id = t.id AND r.field = 'confidence'
                      AND CAST(r.to_value AS INTEGER) > 0 AND CAST(r.from_value AS INTEGER) > 0
                  ), 0) AS confidence_net,
                  (SELECT COUNT(*) FROM thesis_revisions r
                    WHERE r.thesis_id = t.id AND r.field = 'status'
                      AND r.to_value = 'active'
                      AND r.from_value IN ('confirmed', 'refuted')) AS status_back_to_active,
                  COALESCE(CAST(julianday('now') - julianday(t.created_at) AS INTEGER), 0) AS age_days,
                  (SELECT CAST(julianday('now') - MAX(julianday(r.created_at)) AS INTEGER)
                     FROM thesis_revisions r WHERE r.thesis_id = t.id) AS last_change_days
           FROM theses t
           JOIN entities en ON en.id = t.entity_id
           LEFT JOIN thesis_falsifiers f ON f.thesis_id = t.id"#,
    )
    .fetch_all(pool)
    .await
    .map_err(|e| format!("读取校准数据失败：{e}"))?;

    let mut data: Vec<RowData> = Vec::with_capacity(rows.len());
    let mut decided = 0i64;
    let mut correct = 0i64;
    let mut wrong = 0i64;
    let mut no_falsifier = 0i64;
    let mut by_conf: HashMap<i64, Slice> = HashMap::new();
    let mut by_grade: HashMap<String, Slice> = HashMap::new();
    let mut by_entity: HashMap<i64, Slice> = HashMap::new();

    for row in &rows {
        let item = RowData {
            thesis_id: row.get("id"),
            statement: row.get("statement"),
            entity_id: row.get("entity_id"),
            entity_name: row.get("entity_name"),
            status: row.get("status"),
            confidence: row.get("confidence"),
            verdict: row.get("verdict"),
            has_falsifier: row.get::<bool, _>("has_falsifier"),
            best_grade: row.get::<String, _>("best_grade"),
            evidence_count: row.get("evidence_count"),
            support_count: row.get("support_count"),
            oppose_count: row.get("oppose_count"),
            revision_count: row.get("revision_count"),
            statement_revisions: row.get("statement_revisions"),
            confidence_net: row.get("confidence_net"),
            status_back_to_active: row.get("status_back_to_active"),
            age_days: row.get("age_days"),
            last_change_days: row.get("last_change_days"),
        };

        let outcome = resolve_outcome(&item.status, item.verdict.as_deref());
        if outcome == Outcome::Undecided {
            data.push(item);
            continue;
        }

        // 有结论但没写判据：单列一档，不进分母。
        // 仍要进 `data`——漂移诊断是逐条看的，与分母无关。
        if !item.has_falsifier {
            no_falsifier += 1;
            data.push(item);
            continue;
        }

        decided += 1;
        let is_correct = outcome == Outcome::Correct;
        if is_correct {
            correct += 1;
        } else {
            wrong += 1;
        }

        // 置信分档：五档恒出现，空档在最后统一补齐
        let c = item.confidence.clamp(1, 5);
        let slot = by_conf.entry(c).or_insert_with(|| Slice {
            key: c.to_string(),
            label: format!("{c} 分"),
            correct: 0,
            wrong: 0,
        });
        if is_correct {
            slot.correct += 1;
        } else {
            slot.wrong += 1;
        }

        // 来源档分档：没有支持证据的单列一档，不并入"未判定"
        let grade_key = if item.best_grade.is_empty() {
            if item.support_count == 0 {
                "none".to_string()
            } else {
                "unknown".to_string()
            }
        } else {
            item.best_grade.clone()
        };
        let slot = by_grade.entry(grade_key.clone()).or_insert_with(|| Slice {
            key: grade_key.clone(),
            label: grade_label(&grade_key),
            correct: 0,
            wrong: 0,
        });
        if is_correct {
            slot.correct += 1;
        } else {
            slot.wrong += 1;
        }

        let slot = by_entity
            .entry(item.entity_id)
            .or_insert_with(|| Slice {
                key: item.entity_id.to_string(),
                label: item.entity_name.clone(),
                correct: 0,
                wrong: 0,
            });
        if is_correct {
            slot.correct += 1;
        } else {
            slot.wrong += 1;
        }

        data.push(item);
    }

    // 置信五档恒出现：缺档显示「—」而不是消失，否则曲线会被"好看"地裁掉
    let by_confidence = (1..=5)
        .map(|c| {
            by_conf
                .remove(&c)
                .unwrap_or_else(|| Slice {
                    key: c.to_string(),
                    label: format!("{c} 分"),
                    correct: 0,
                    wrong: 0,
                })
                .into()
        })
        .collect();

    let mut grades: Vec<Slice> = by_grade.into_values().collect();
    grades.sort_by_key(|s| grade_rank(&s.key));

    // 实体只列已判定 ≥ 2 条的：单条样本的准确率只有 0% 和 100%，没有信息量
    let mut entities: Vec<Slice> = by_entity
        .into_values()
        .filter(|s| s.decided() >= 2)
        .collect();
    entities.sort_by(|a, b| {
        a.accuracy()
            .partial_cmp(&b.accuracy())
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.decided().cmp(&a.decided()))
    });
    entities.truncate(8);

    let mut drift: Vec<DriftItem> = data.iter().filter_map(drift_of).collect();
    // 信号多的排前面；同数量时改动次数多的先看
    drift.sort_by(|a, b| {
        b.signals
            .len()
            .cmp(&a.signals.len())
            .then_with(|| b.revision_count.cmp(&a.revision_count))
    });
    drift.truncate(12);

    let accuracy = if decided == 0 {
        None
    } else {
        Some(correct as f64 / decided as f64)
    };

    Ok(Calibration {
        decided,
        correct,
        wrong,
        // `no_falsifier` 那批既不算已判定也不算未判定，单独一档
        undecided: data.len() as i64 - decided - no_falsifier,
        no_falsifier,
        accuracy,
        sample_warning: decided < MIN_SAMPLE,
        min_sample: MIN_SAMPLE,
        by_confidence,
        by_grade: grades.into_iter().map(Into::into).collect(),
        by_entity: entities.into_iter().map(Into::into).collect(),
        drift,
    })
}

/// 判定一条论点是否在漂移（D1–D4）
///
/// # 为什么用"净下调"而不是"下调过"
/// 置信 3→4→3 是重新想了一遍，不是掉信心；只有净变化才说明认识朝一个方向走了。
fn drift_of(item: &RowData) -> Option<DriftItem> {
    let mut signals: Vec<String> = Vec::new();
    let mut texts: Vec<String> = Vec::new();

    // D1：改得多，认识没变——证据一条没增
    if item.revision_count >= 3 && item.evidence_count == 0 {
        signals.push("D1".into());
        texts.push(format!(
            "改过 {} 次，但一条证据都没挂过——改的是说法，不是认识",
            item.revision_count
        ));
    }

    // D2：判断本身被改写两次以上，位置在挪
    if item.statement_revisions >= 2 {
        signals.push("D2".into());
        texts.push(format!(
            "判断表述被改写 {} 次，已经不是在说同一件事",
            item.statement_revisions
        ));
    }

    // D3：净下调 ≥ 2 分，且期间没有新增反驳证据
    if item.confidence_net <= -2 && item.oppose_count == 0 {
        signals.push("D3".into());
        texts.push(format!(
            "置信净下调 {} 分，却没有任何一条反驳证据——信心掉了但没说为什么",
            -item.confidence_net
        ));
    }

    // D4：结论被撤回（已确认 / 已否定 → active）
    if item.status_back_to_active > 0 {
        signals.push("D4".into());
        texts.push(format!(
            "结论被撤回 {} 次（已确认或已否定又改回跟进中）",
            item.status_back_to_active
        ));
    }

    if signals.is_empty() {
        return None;
    }

    Some(DriftItem {
        thesis_id: item.thesis_id,
        statement: item.statement.clone(),
        entity_name: item.entity_name.clone(),
        revision_count: item.revision_count,
        age_days: item.age_days,
        evidence_count: item.evidence_count,
        last_change_days: item.last_change_days,
        signals,
        texts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::SqlitePool;

    /// 建内存库（复用正式建表，避免夹具与 schema 漂移）
    async fn pool() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:").await.expect("建库失败");
        crate::db::create_tables(&pool).await.expect("建表失败");
        sqlx::query("INSERT INTO entities (id, name) VALUES (1, '宁德时代'), (2, '比亚迪')")
            .execute(&pool)
            .await
            .expect("插入实体失败");
        pool
    }

    /// 插一条论点，返回 ID
    async fn thesis(pool: &SqlitePool, entity: i64, status: &str, conf: i64) -> i64 {
        sqlx::query(
            "INSERT INTO theses (statement, entity_id, status, confidence) VALUES ('判断句', ?, ?, ?)",
        )
        .bind(entity)
        .bind(status)
        .bind(conf)
        .execute(pool)
        .await
        .expect("插入论点失败")
        .last_insert_rowid()
    }

    /// 给论点挂一条判据
    async fn falsifier(pool: &SqlitePool, thesis_id: i64, verdict: &str) {
        sqlx::query(
            "INSERT INTO thesis_falsifiers (thesis_id, statement, window_kind, verdict)
             VALUES (?, '不成立的判据', 'date', ?)",
        )
        .bind(thesis_id)
        .bind(verdict)
        .execute(pool)
        .await
        .expect("插入判据失败");
    }

    // ─── 口径：判据语义反转

    #[test]
    fn verified_falsifier_means_wrong() {
        // 这是全模块最容易写反的一处：判据成立 = 原判断不成立
        assert_eq!(resolve_outcome("active", Some("verified")), Outcome::Wrong);
        assert_eq!(resolve_outcome("active", Some("refuted")), Outcome::Correct);
        assert_eq!(resolve_outcome("active", Some("unclear")), Outcome::Undecided);
        assert_eq!(resolve_outcome("active", Some("pending")), Outcome::Undecided);
        assert_eq!(resolve_outcome("active", None), Outcome::Undecided);
    }

    #[test]
    fn status_wins_over_falsifier() {
        // 人已经下了最终结论，判据不再翻案
        assert_eq!(resolve_outcome("confirmed", Some("verified")), Outcome::Correct);
        assert_eq!(resolve_outcome("refuted", Some("refuted")), Outcome::Wrong);
    }

    #[test]
    fn active_is_never_counted_as_wrong() {
        let m = resolve_outcome("active", None);
        assert_eq!(m, Outcome::Undecided, "还在跟的判断不能记成失败");
    }

    #[test]
    fn archived_is_undecided_even_with_verdict() {
        // 归档时状态已被覆盖，不猜原始结论
        assert_eq!(resolve_outcome("archived", Some("verified")), Outcome::Undecided);
    }

    // ─── 聚合

    #[tokio::test]
    async fn counts_by_status_and_verdict() {
        let pool = pool().await;
        let a = thesis(&pool, 1, "confirmed", 4).await;
        falsifier(&pool, a, "pending").await; // status 优先于判据
        let b = thesis(&pool, 1, "refuted", 2).await;
        falsifier(&pool, b, "pending").await;
        let c = thesis(&pool, 1, "active", 5).await;
        falsifier(&pool, c, "verified").await; // 判据成立 → 错
        let d = thesis(&pool, 1, "active", 3).await;
        falsifier(&pool, d, "pending").await; // 未判定
        let _e = thesis(&pool, 1, "archived", 3).await;

        let cal = compute(&pool).await.expect("计算失败");
        assert_eq!(cal.decided, 3, "confirmed / refuted / 判据成立 三条");
        assert_eq!(cal.correct, 1);
        assert_eq!(cal.wrong, 2);
        assert_eq!(cal.undecided, 2, "pending 与 archived 都未判定");
        assert_eq!(cal.no_falsifier, 0);
        assert!((cal.accuracy.expect("应有准确率") - 1.0 / 3.0).abs() < 1e-9);
    }

    /// 有结论但没写判据：单列一档，不进对/错分母
    ///
    /// 判据回答「当初凭什么说这条会错」。没写判据的结论无从复盘，
    /// 掺进分母会让校准曲线失真——但也不能记成错，它是"无法复盘"不是"判断错了"。
    #[tokio::test]
    async fn decided_without_falsifier_is_excluded_from_denominator() {
        let pool = pool().await;
        // 有判据且已确认
        let a = thesis(&pool, 1, "confirmed", 4).await;
        falsifier(&pool, a, "pending").await;
        // 无判据且已确认
        let _b = thesis(&pool, 1, "confirmed", 4).await;
        // 还在跟
        let _c = thesis(&pool, 1, "active", 3).await;

        let cal = compute(&pool).await.expect("计算失败");
        assert_eq!(cal.decided, 1, "分母只含有判据的那条");
        assert_eq!(cal.correct, 1);
        assert_eq!(cal.wrong, 0);
        assert_eq!(cal.no_falsifier, 1);
        assert_eq!(cal.undecided, 1);
        assert_eq!(cal.accuracy, Some(1.0), "分母是 1 不是 2");

        // 补上判据后重算：无判据归零，分母变 2
        let b: i64 = sqlx::query_scalar("SELECT id FROM theses WHERE status = 'confirmed' AND id <> ?")
            .bind(a)
            .fetch_one(&pool)
            .await
            .expect("查论点失败");
        falsifier(&pool, b, "pending").await;
        let cal = compute(&pool).await.expect("计算失败");
        assert_eq!(cal.no_falsifier, 0);
        assert_eq!(cal.decided, 2);
    }

    /// `active` 且无判据不算「无判据」——还没结论，谈不上不可复盘
    #[tokio::test]
    async fn active_without_falsifier_stays_undecided() {
        let pool = pool().await;
        thesis(&pool, 1, "active", 3).await;
        let cal = compute(&pool).await.expect("计算失败");
        assert_eq!(cal.no_falsifier, 0);
        assert_eq!(cal.undecided, 1);
    }

    #[tokio::test]
    async fn confidence_buckets_always_have_five() {
        let pool = pool().await;
        let t = thesis(&pool, 1, "confirmed", 4).await;
        falsifier(&pool, t, "pending").await;
        let cal = compute(&pool).await.expect("计算失败");
        let keys: Vec<&str> = cal.by_confidence.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(keys, vec!["1", "2", "3", "4", "5"], "五档恒出现");
        // 空档准确率是 None，不是 0
        assert_eq!(cal.by_confidence[0].accuracy, None);
        assert_eq!(cal.by_confidence[3].accuracy, Some(1.0));
    }

    #[tokio::test]
    async fn sample_warning_below_threshold() {
        let pool = pool().await;
        let t = thesis(&pool, 1, "confirmed", 3).await;
        falsifier(&pool, t, "pending").await;
        let cal = compute(&pool).await.expect("计算失败");
        assert!(cal.sample_warning, "1 条判定必须标样本不足");
        assert_eq!(cal.min_sample, MIN_SAMPLE);
    }

    #[tokio::test]
    async fn empty_pool_reports_zero_not_error() {
        let pool = pool().await;
        let cal = compute(&pool).await.expect("空库不该报错");
        assert_eq!(cal.decided, 0);
        assert_eq!(cal.no_falsifier, 0);
        assert_eq!(cal.accuracy, None);
        assert!(cal.sample_warning);
        assert_eq!(cal.by_confidence.len(), 5);
        assert!(cal.by_entity.is_empty());
    }

    #[tokio::test]
    async fn entity_slice_needs_two_decided() {
        let pool = pool().await;
        // 实体 1：两条已判定；实体 2：一条
        let a = thesis(&pool, 1, "confirmed", 3).await;
        falsifier(&pool, a, "pending").await;
        let b = thesis(&pool, 1, "refuted", 3).await;
        falsifier(&pool, b, "pending").await;
        let c = thesis(&pool, 2, "refuted", 3).await;
        falsifier(&pool, c, "pending").await;
        let cal = compute(&pool).await.expect("计算失败");
        assert_eq!(cal.by_entity.len(), 1, "单条样本的实体不进榜");
        assert_eq!(cal.by_entity[0].label, "宁德时代");
        assert_eq!(cal.by_entity[0].accuracy, Some(0.5));
    }

    // ─── 漂移

    #[tokio::test]
    async fn drift_d1_requires_no_evidence() {
        let pool = pool().await;
        let t = thesis(&pool, 1, "active", 3).await;
        for _ in 0..3 {
            sqlx::query(
                "INSERT INTO thesis_revisions (thesis_id, field, from_value, to_value)
                 VALUES (?, 'confidence', '3', '3')",
            )
            .bind(t)
            .execute(&pool)
            .await
            .expect("插入变更失败");
        }
        let cal = compute(&pool).await.expect("计算失败");
        let item = cal.drift.iter().find(|d| d.thesis_id == t).expect("应命中漂移");
        assert!(item.signals.contains(&"D1".to_string()));
        assert!(item.texts.len() == item.signals.len(), "每条信号一句文案");
    }

    #[tokio::test]
    async fn drift_d3_needs_net_drop_and_no_oppose() {
        let pool = pool().await;
        let t = thesis(&pool, 1, "active", 3).await;
        // 3 → 1：净下调 2 分
        sqlx::query(
            "INSERT INTO thesis_revisions (thesis_id, field, from_value, to_value)
             VALUES (?, 'confidence', '3', '1')",
        )
        .bind(t)
        .execute(&pool)
        .await
        .expect("插入变更失败");

        let cal = compute(&pool).await.expect("计算失败");
        let item = cal.drift.iter().find(|d| d.thesis_id == t).expect("应命中 D3");
        assert!(item.signals.contains(&"D3".to_string()));

        // 挂一条反驳证据后，D3 不再成立（掉信心有了理由）
        sqlx::query(
            "INSERT INTO thesis_evidence (thesis_id, kind, ref_id, stance) VALUES (?, 'event', 1, 'oppose')",
        )
        .bind(t)
        .execute(&pool)
        .await
        .expect("插入证据失败");
        let cal = compute(&pool).await.expect("计算失败");
        assert!(
            !cal.drift.iter().any(|d| d.thesis_id == t && d.signals.contains(&"D3".to_string())),
            "有反驳证据后不该再报 D3"
        );
    }

    #[tokio::test]
    async fn healthy_thesis_produces_no_drift() {
        let pool = pool().await;
        let t = thesis(&pool, 1, "active", 3).await;
        sqlx::query(
            "INSERT INTO thesis_evidence (thesis_id, kind, ref_id, stance) VALUES (?, 'event', 1, 'support')",
        )
        .bind(t)
        .execute(&pool)
        .await
        .expect("插入证据失败");
        let cal = compute(&pool).await.expect("计算失败");
        assert!(cal.drift.is_empty(), "没有变更记录不该进漂移清单");
    }

    #[test]
    fn grade_rank_puts_announcement_first() {
        assert!(grade_rank("announcement") < grade_rank("repost"));
        assert!(grade_rank("unknown") > grade_rank("none"));
        assert_eq!(grade_label("repost"), "新闻转述");
    }
}
