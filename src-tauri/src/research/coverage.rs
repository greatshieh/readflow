//! 覆盖范围与组装（阶段三）
//!
//! # 职责
//! 两件事，一件是纪律、一件是产出：
//! - 覆盖清单（[`list`] / [`upsert`] / [`remove`]）：我盯哪些标的、为什么盯、
//!   什么条件才不盯了，以及最近一次被复盘是什么时候；
//! - 生成一页（[`dossier`]）：把一个标的的全部判断、判据、正反证据、
//!   变更记录拼成一页带引用的 markdown，供复制或导出。
//!
//! # 为什么这两件事放在一个模块
//! 它们是同一条链的上下游：覆盖清单回答"写谁"，组装回答"写成什么"。
//! 拆成两个模块会各自持有一半的取数口径（谁的证据算数、哪些论点还在跟踪），
//! 两处一旦漂移，用户就会看到"覆盖表说 5 条判断、导出的那页只有 3 条"。
//!
//! # 边界（写在最前，防止后来扩张）
//! - 不做富文本 / 模板库 / 封面 / 图表编号：排版交给 Obsidian 或 Word，
//!   这里只出骨架（ROADMAP §6）；
//! - 不做自动选题清单 / 热点推荐：给所有人同一份清单等于消灭差异化；
//! - 不做产业链位置自动推断：`position_note` 是用户手写的一句话。
//!   推断错了会被当真，而"它在产业链哪一环"本身就是结论的一部分。
//!
//! # 退出条件为什么不与判据表合并
//! 判据（`thesis_falsifiers`）挂在判断上，回答"什么情况下这条判断不成立"；
//! 退出条件挂在标的上，回答"什么条件下我不再盯它"。两者层级不同，
//! 但形式一样（一句话 + 窗口），所以 ROADMAP 提醒过"将来必然合并"。
//! 本轮的处理是：覆盖表存自由文本，但界面把该标的已有的判据列在同一屏，
//! 让"退出条件往往就是判据里的一条"这件事可见。等真有第二个使用场景
//! 再合并表，而不是现在先猜一个结构出来。
//!
//! # 时间口径
//! 所有"多少天前"都在 SQL 里用 `julianday('now') - julianday(x)` 算成整数，
//! 与 [`crate::research::review`] 保持一致：`CURRENT_TIMESTAMP` 与
//! `julianday('now')` 同为 UTC，不会因为在午夜前后差一天。

use serde::{Deserialize, Serialize};
use sqlx::{Row, SqlitePool};

/// 覆盖档位（三档，与 ROADMAP §1.3 一致）
///
/// 用模块级常量而不是枚举：这一列是 TEXT，将来加档位只需改这里，
/// 不需要重建表（`UNIQUE`/`CHECK` 才会卡住结构演进）。
pub const TIER_CORE: &str = "core";
pub const TIER_WATCH: &str = "watch";
pub const TIER_EXIT: &str = "exit";

/// 档位合法性检查
fn valid_tier(tier: &str) -> bool {
    matches!(tier, TIER_CORE | TIER_WATCH | TIER_EXIT)
}

/// 覆盖条目的写入入参
///
/// 内层不加 `rename_all`：前端手写 `snake_case`（与 `FalsifierInput`、
/// `ReviewMarkInput` 同一约定）。写错会硬失败 `invalid args for command`，
/// 这是好事——比静默写成空串强。
#[derive(Debug, Clone, Deserialize)]
pub struct CoverageInput {
    /// 标的（实体）ID
    pub entity_id: i64,
    /// 档位：core / watch / exit
    pub tier: String,
    /// 为什么盯（一句话）
    #[serde(default)]
    pub reason: String,
    /// 什么条件下不再盯
    #[serde(default)]
    pub exit_condition: String,
    /// 它在产业链上的位置（手写一句话，不自动推断）
    #[serde(default)]
    pub position_note: String,
}

/// 覆盖清单的一行（出参，camelCase）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverageRow {
    /// 标的 ID
    pub entity_id: i64,
    /// 标的名称
    pub entity_name: String,
    /// 标的类型（company / person / ...）
    pub entity_type: String,
    /// 档位
    pub tier: String,
    /// 为什么盯
    pub reason: String,
    /// 退出条件
    pub exit_condition: String,
    /// 产业链位置
    pub position_note: String,
    /// 最后一次改这个条目的时间
    pub updated_at: String,
    /// 当前这一轮覆盖的起点（移出再关注会重置）
    pub created_at: String,
    /// 第一次开始关注的时刻：取 `coverage_history` 里最早那条"首次加入"。
    ///
    /// 与 `created_at` 的区别是实打实的：移出覆盖再关注回来，`coverage` 行是新的，
    /// `created_at` 跟着重置；而"我什么时候开始盯这只票"是全周期事实，不能被
    /// 中途退出改写。没有历史行（老数据）时回落 `created_at`。
    pub first_tracked_at: String,
    /// 从第一次关注至今的天数
    pub days_tracked: i64,
    /// 在跟踪的论点条数（不含归档）——"我对它有多少判断"
    pub thesis_count: i64,
    /// 未结案的判据条数——"有多少事在等结果"
    pub falsifier_open: i64,
    /// 还在跟的备忘录条数——"有多少事我记着要等"
    pub watch_open: i64,
    /// 最近一次被复盘处置的时间（未复盘过为 None）
    pub last_review_at: Option<String>,
    /// 近 30 天的事件条数——"它最近有没有动静"
    pub event_count_30d: i64,
}

/// 编年史里的一项
///
/// `kind` 是给前端分区与上色用的固定串，前端按它决定图标与颜色，
/// 不解析 `title`。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineItem {
    /// 发生时刻（库里原始时间串，UTC）
    pub at: String,
    /// coverage / thesis / revision / review / evidence / debate / watch / watch_close / watch_item
    pub kind: String,
    /// 一句话标题
    pub title: String,
    /// 补充说明（理由 / 来源 / 结论），可为空串
    pub detail: String,
    /// 相关论点（覆盖与备忘录类为 None）
    pub thesis_id: Option<i64>,
    /// 所属论点的那句话（前端显示"这是关于哪条判断的"）
    pub thesis_statement: String,
}

/// 编年史头部的四个数字
///
/// 对错口径必须走 [`crate::research::calibration::resolve_outcome`]：
/// 自己再写一遍 `status='confirmed'` 之类的判定，就等于给"什么算判断对"
/// 造了第二份定义，而两处定义不会同时改。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineSummary {
    /// 该标的的全部论点（含归档）
    pub thesis_total: i64,
    /// 已判定的条数（对 + 错）
    pub judged: i64,
    /// 判断成立
    pub correct: i64,
    /// 判断被推翻
    pub wrong: i64,
    /// 还在跟的备忘录
    pub watch_open: i64,
    /// 第一次开始关注的时刻（从未加入过覆盖则为 None）
    pub first_tracked_at: Option<String>,
}

/// 一个标的的判断编年史
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Timeline {
    pub entity_id: i64,
    pub entity_name: String,
    /// 时间倒序（最近的变化在最上面）
    pub items: Vec<TimelineItem>,
    pub summary: TimelineSummary,
}

/// 生成一页的结果
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Dossier {
    /// 标的 ID
    pub entity_id: i64,
    /// 一级标题用的名字
    pub title: String,
    /// 另存为对话框的预填名（不含扩展名）
    pub default_name: String,
    /// markdown 原文（复制与导出都用它，前端不做二次拼装）
    pub markdown: String,
    /// 收录的论点数
    pub thesis_count: usize,
    /// 收录的证据条数
    pub evidence_count: usize,
}

/// 读取覆盖清单
///
/// # 排序
/// 先按档位（核心 → 观察 → 本月退出），同档内按最后更新时间倒序。
/// 不按字母序：清单的用途是"按重要性扫一眼"，字母序对扫读毫无帮助。
pub async fn list(pool: &SqlitePool) -> Result<Vec<CoverageRow>, String> {
    let rows = sqlx::query(
        r#"
        SELECT c.entity_id, COALESCE(e.name, '') AS entity_name,
               COALESCE(e.entity_type, '') AS entity_type,
               c.tier, c.reason, c.exit_condition, c.position_note,
               c.updated_at, c.created_at,
               COALESCE(
                 (SELECT MIN(h.created_at) FROM coverage_history h
                   WHERE h.entity_id = c.entity_id AND h.tier_from = ''),
                 c.created_at
               ) AS first_tracked_at,
               CAST(julianday('now') - julianday(COALESCE(
                 (SELECT MIN(h.created_at) FROM coverage_history h
                   WHERE h.entity_id = c.entity_id AND h.tier_from = ''),
                 c.created_at)) AS INTEGER) AS days_tracked,
               (SELECT COUNT(*) FROM theses t
                 WHERE t.entity_id = c.entity_id AND t.status <> 'archived') AS thesis_count,
               (SELECT COUNT(*) FROM thesis_falsifiers f
                  JOIN theses t ON t.id = f.thesis_id
                 WHERE t.entity_id = c.entity_id AND f.verdict = 'pending') AS falsifier_open,
               (SELECT COUNT(*) FROM watch_notes w
                 WHERE w.entity_id = c.entity_id AND w.status = 'open') AS watch_open,
               (SELECT MAX(ri.created_at) FROM thesis_review_items ri
                  JOIN theses t ON t.id = ri.thesis_id
                 WHERE t.entity_id = c.entity_id) AS last_review_at,
               (SELECT COUNT(*) FROM research_events re
                 WHERE re.entity_id = c.entity_id
                   AND julianday('now') - julianday(re.created_at) <= 30) AS event_count_30d
        FROM coverage c
        LEFT JOIN entities e ON e.id = c.entity_id
        ORDER BY CASE c.tier WHEN 'core' THEN 0 WHEN 'watch' THEN 1 ELSE 2 END,
                 c.updated_at DESC, c.entity_id ASC
        "#,
    )
    .fetch_all(pool)
    .await
    .map_err(|e| format!("读取覆盖清单失败：{e}"))?;

    Ok(rows
        .iter()
        .map(|r| CoverageRow {
            entity_id: r.get("entity_id"),
            entity_name: r.get("entity_name"),
            entity_type: r.get("entity_type"),
            tier: r.get("tier"),
            reason: r.get("reason"),
            exit_condition: r.get("exit_condition"),
            position_note: r.get("position_note"),
            updated_at: r.get("updated_at"),
            created_at: r.get("created_at"),
            first_tracked_at: r.get("first_tracked_at"),
            days_tracked: r.get("days_tracked"),
            thesis_count: r.get("thesis_count"),
            falsifier_open: r.get("falsifier_open"),
            watch_open: r.get("watch_open"),
            last_review_at: r.get("last_review_at"),
            event_count_30d: r.get("event_count_30d"),
        })
        .collect())
}

/// 新增或更新一条覆盖
///
/// # 为什么只有这一个写入口
/// "新建覆盖"与"改覆盖"在用户眼里是同一个动作（都是填那几个框），
/// 分成两条命令只会让前端在两处判断"我是新建还是编辑"，而判断一错就会出现
/// 同标的重复行。这里用 `ON CONFLICT(entity_id) DO UPDATE` 一条兜住。
///
/// # 变更历史何时写
/// 只有档位变了才写（含首次建档：`from=''`）。理由：档位是"我今年盯哪几个"
/// 的决策记录，改错别字不是决策；把每次文本编辑都记进去，历史会淹没真变化，
/// 用户也就不再看了。
pub async fn upsert(pool: &SqlitePool, input: CoverageInput) -> Result<i64, String> {
    let tier = input.tier.trim();
    if !valid_tier(tier) {
        return Err(format!("未知的覆盖档位: {}（支持 core / watch / exit）", tier));
    }
    let reason = input.reason.trim();
    let exit_condition = input.exit_condition.trim();
    let position_note = input.position_note.trim();
    // 上限不是洁癖：这几个字段会进导出的 markdown 单行，
    // 一行三千字在导出文件里既不可读，也会把 Obsidian 的编辑体验拖垮
    if reason.chars().count() > 200 {
        return Err("「为什么盯」最多 200 字".into());
    }
    if exit_condition.chars().count() > 300 {
        return Err("「退出条件」最多 300 字".into());
    }
    if position_note.chars().count() > 100 {
        return Err("「产业链位置」最多 100 字".into());
    }

    // 实体必须存在：给一个已删除的实体建覆盖会留下永远不显示的行
    let exists: Option<i64> = sqlx::query_scalar("SELECT id FROM entities WHERE id = ?")
        .bind(input.entity_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| format!("读取实体失败：{e}"))?;
    if exists.is_none() {
        return Err("标的已不存在，无法加入覆盖".into());
    }

    let old_tier: Option<String> = sqlx::query_scalar("SELECT tier FROM coverage WHERE entity_id = ?")
        .bind(input.entity_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| format!("读取原覆盖失败：{e}"))?;

    sqlx::query(
        r#"
        INSERT INTO coverage (entity_id, tier, reason, exit_condition, position_note)
        VALUES (?1, ?2, ?3, ?4, ?5)
        ON CONFLICT(entity_id) DO UPDATE SET
            tier = excluded.tier,
            reason = excluded.reason,
            exit_condition = excluded.exit_condition,
            position_note = excluded.position_note,
            updated_at = CURRENT_TIMESTAMP
        "#,
    )
    .bind(input.entity_id)
    .bind(tier)
    .bind(reason)
    .bind(exit_condition)
    .bind(position_note)
    .execute(pool)
    .await
    .map_err(|e| format!("保存覆盖失败：{e}"))?;

    if old_tier.as_deref() != Some(tier) {
        let from = old_tier.unwrap_or_default();
        sqlx::query(
            "INSERT INTO coverage_history (entity_id, tier_from, tier_to, note) VALUES (?, ?, ?, ?)",
        )
        .bind(input.entity_id)
        .bind(&from)
        .bind(tier)
        .bind(reason)
        .execute(pool)
        .await
        .map_err(|e| format!("写入覆盖变更史失败：{e}"))?;
    }

    Ok(input.entity_id)
}

/// 把标的移出覆盖
///
/// 只删覆盖行，不动实体：实体还可能在供血论点与事件，
/// 删实体会连带删掉证据（`thesis_evidence` 的 ref 无外键，但论点会被级联）。
/// "我不盯了"与"这个标的从我的世界消失"是两件事。
///
/// 变更史里留一条 `to=''` 的记录：复盘时要能回答"上次把一只移出覆盖，
/// 是在什么条件下决定的"（ROADMAP §1.3 的验收问题）。
pub async fn remove(pool: &SqlitePool, entity_id: i64) -> Result<(), String> {
    let old: Option<(String, String)> =
        sqlx::query_as("SELECT tier, reason FROM coverage WHERE entity_id = ?")
            .bind(entity_id)
            .fetch_optional(pool)
            .await
            .map_err(|e| format!("读取原覆盖失败：{e}"))?;
    let Some((from, reason)) = old else {
        return Ok(());
    };
    sqlx::query("DELETE FROM coverage WHERE entity_id = ?")
        .bind(entity_id)
        .execute(pool)
        .await
        .map_err(|e| format!("移出覆盖失败：{e}"))?;
    // 理由必须跟着搬进历史：coverage 行删掉之后，"为什么盯过"这唯一的记录就没了，
    // 而它正是半年后要回答的那个问题
    sqlx::query("INSERT INTO coverage_history (entity_id, tier_from, tier_to, note) VALUES (?, ?, '', ?)")
        .bind(entity_id)
        .bind(&from)
        .bind(&reason)
        .execute(pool)
        .await
        .map_err(|e| format!("写入覆盖变更史失败：{e}"))?;
    Ok(())
}

/// 编年史取数：一条 `UNION ALL` 出八个来源
///
/// # 为什么每段只取五个泛用文本列（`a`/`b`/`c`/`d`/`e`）
/// 各段的语义完全不同（档位、置信、立场、结论……），但措辞是产品口径，
/// 口径要收敛在 Rust 里（`tier_label` / `field_label` / `verdict_label` 各只有一份）。
/// 若在 SQL 里拼中文，这套措辞就会分裂成两份：页面改了一处、编年史没改，
/// 用户会看到同一个档位在两处叫不同名字。
/// 第五列 `e` 目前只有证据段在用（`claim_kind`），其余分支补空串——
/// 列数必须一致，加一列比把性质塞进 `d` 里再拆回来干净。
///
/// # 为什么用 CTE + 外层 JOIN
/// 八个分支的列数必须一致，而"这条变更属于哪句话判断"只有部分分支有。
/// 外层统一 `LEFT JOIN theses` 补 `thesis_statement`，比在每个分支里
/// 重复一次相关子查询好读，也少八次查询规划。
///
/// # 归档的论点算不算
/// 算。编年史是历史：归档的含义是"我不再跟了"，不是"这件事没发生过"。
/// （`dossier` 相反——那是对外产物，归档的判断不该出现在里面。）
const TIMELINE_SQL: &str = r#"
WITH ev AS (
    SELECT h.created_at AS at, 'coverage' AS kind,
           h.tier_from AS a, h.tier_to AS b, h.note AS c, '' AS d, '' AS e,
           NULL AS thesis_id
      FROM coverage_history h WHERE h.entity_id = ?1
    UNION ALL
    SELECT t.created_at, 'thesis', t.statement, CAST(t.confidence AS TEXT), t.status, '', '', t.id
      FROM theses t WHERE t.entity_id = ?1
    UNION ALL
    SELECT r.created_at, 'revision', r.field, r.from_value, r.to_value, r.reason, '', r.thesis_id
      FROM thesis_revisions r JOIN theses t ON t.id = r.thesis_id WHERE t.entity_id = ?1
    UNION ALL
    SELECT ri.created_at, 'review', ri.action, ri.from_value, ri.to_value, ri.reason, '', ri.thesis_id
      FROM thesis_review_items ri JOIN theses t ON t.id = ri.thesis_id WHERE t.entity_id = ?1
    UNION ALL
    SELECT v.created_at, 'evidence', v.stance, v.snapshot_text,
           COALESCE(src.source_name, ''), COALESCE(NULLIF(src.published_at, ''), ''),
           v.claim_kind, v.thesis_id
      FROM thesis_evidence v
      JOIN theses t ON t.id = v.thesis_id
      LEFT JOIN thesis_evidence_source src ON src.evidence_id = v.id
     WHERE t.entity_id = ?1
    UNION ALL
    SELECT d.created_at, 'debate', d.verdict, CAST(d.legs_left AS TEXT),
           CAST(d.legs_total AS TEXT), d.model, '', d.thesis_id
      FROM thesis_debates d JOIN theses t ON t.id = d.thesis_id WHERE t.entity_id = ?1
    UNION ALL
    SELECT w.created_at, 'watch', w.title, w.detail, COALESCE(w.due_at, ''), '', '', NULL
      FROM watch_notes w WHERE w.entity_id = ?1
    UNION ALL
    SELECT w.closed_at, 'watch_close', w.title, w.status, w.resolved_note, '', '', w.thesis_id
      FROM watch_notes w WHERE w.entity_id = ?1 AND w.closed_at IS NOT NULL
    UNION ALL
    -- 跟踪点「看过了」：一轮跟踪里逐点看完的痕迹。
    -- 只取 `resolved_at IS NOT NULL`——还没看的点没有时刻可上时间线。
    SELECT i.resolved_at, 'watch_item', i.text, i.resolved_note, w.title, '', '', i.thesis_id
      FROM watch_note_items i JOIN watch_notes w ON w.id = i.note_id
     WHERE w.entity_id = ?1 AND i.resolved_at IS NOT NULL
)
SELECT ev.at, ev.kind, ev.a, ev.b, ev.c, ev.d, ev.e, ev.thesis_id,
       COALESCE(t.statement, '') AS thesis_statement
FROM ev LEFT JOIN theses t ON t.id = ev.thesis_id
ORDER BY ev.at DESC, ev.kind ASC
"#;

/// 一个标的的判断编年史
///
/// 回答的是三个问题：什么时候开始关注的（`coverage_history` 的首次加入行）、
/// 期间怎么变化的（判断、证据、复查、审查、备忘录、跟踪点九类痕迹）、
/// 后来对了没有（头部 summary，对错口径走 `calibration::resolve_outcome`）。
///
/// # 为什么 `thesis_review_items` 必须进来
/// 它是"我复查过但判断没变"的唯一载体：`thesis::update` 在没有字段变更时
/// 直接 return，什么都不写。少了它，时间线上会出现半年空白，
/// 看起来像完全没管，而实际上每周都在复查。
///
/// # 移出覆盖后还能不能看
/// 能。`coverage` 行删了，但 `coverage_history` 还在，所以编年史照常出得来——
/// "上次为什么把它移出"正是这时候最想查的东西。
pub async fn timeline(pool: &SqlitePool, entity_id: i64) -> Result<Timeline, String> {
    let name: Option<String> = sqlx::query_scalar("SELECT name FROM entities WHERE id = ?")
        .bind(entity_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| format!("读取标的失败：{e}"))?;
    let Some(entity_name) = name else {
        return Err("标的已不存在".into());
    };

    let rows = sqlx::query(TIMELINE_SQL)
        .bind(entity_id)
        .fetch_all(pool)
        .await
        .map_err(|e| format!("读取编年史失败：{e}"))?;

    let items = rows
        .iter()
        .map(|r| {
            let kind: String = r.get("kind");
            let a: String = r.get("a");
            let b: String = r.get("b");
            let c: String = r.get("c");
            let d: String = r.get("d");
            let e: String = r.get("e");
            let (title, detail) = render_timeline_item(&kind, &a, &b, &c, &d, &e);
            TimelineItem {
                at: r.get("at"),
                kind,
                title,
                detail,
                thesis_id: r.get("thesis_id"),
                thesis_statement: r.get("thesis_statement"),
            }
        })
        .collect();

    // 对错口径只认 calibration::resolve_outcome —— 别在这里重新定义"什么算对"
    let pairs: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT t.status, f.verdict FROM theses t \
         LEFT JOIN thesis_falsifiers f ON f.thesis_id = t.id WHERE t.entity_id = ?",
    )
    .bind(entity_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("统计判定结果失败：{e}"))?;

    let mut correct = 0i64;
    let mut wrong = 0i64;
    for (status, verdict) in &pairs {
        match crate::research::calibration::resolve_outcome(status, verdict.as_deref()) {
            crate::research::calibration::Outcome::Correct => correct += 1,
            crate::research::calibration::Outcome::Wrong => wrong += 1,
            crate::research::calibration::Outcome::Undecided => {}
        }
    }

    let watch_open: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM watch_notes WHERE entity_id = ? AND status = 'open'",
    )
    .bind(entity_id)
    .fetch_one(pool)
    .await
    .map_err(|e| format!("统计在跟备忘录失败：{e}"))?;

    let first_tracked_at: Option<String> = sqlx::query_scalar(
        "SELECT MIN(created_at) FROM coverage_history WHERE entity_id = ? AND tier_from = ''",
    )
    .bind(entity_id)
    .fetch_one(pool)
    .await
    .map_err(|e| format!("读取关注起点失败：{e}"))?;

    Ok(Timeline {
        entity_id,
        entity_name,
        items,
        summary: TimelineSummary {
            thesis_total: pairs.len() as i64,
            judged: correct + wrong,
            correct,
            wrong,
            watch_open,
            first_tracked_at,
        },
    })
}

/// 把一条原始痕迹渲染成（标题, 说明）
///
/// 全部措辞集中在这里：编年史是给人读的，同一个档位、同一个字段名在页面上
/// 出现一次就要一致，分散到 SQL 或前端各写一份必然分叉。
fn render_timeline_item(
    kind: &str,
    a: &str,
    b: &str,
    c: &str,
    d: &str,
    e: &str,
) -> (String, String) {
    let reason_tail = |r: &str| -> String {
        if r.trim().is_empty() {
            String::new()
        } else {
            format!("；理由：{}", one_line(r, 160))
        }
    };

    match kind {
        "coverage" => {
            // a = tier_from（空 = 首次加入），b = tier_to（空 = 移出），c = 当时为什么盯
            let (title, base) = if a.is_empty() {
                ("开始关注".to_string(), format!("加入「{}」档", tier_label(b)))
            } else if b.is_empty() {
                ("移出覆盖".to_string(), format!("从「{}」档移出", tier_label(a)))
            } else {
                (
                    "调整档位".to_string(),
                    format!("「{}」→「{}」", tier_label(a), tier_label(b)),
                )
            };
            let note = if c.trim().is_empty() {
                String::new()
            } else {
                format!("；当时为什么盯：{}", one_line(c, 120))
            };
            (title, format!("{base}{note}"))
        }
        "thesis" => (
            format!("立论：{}", one_line(a, 120)),
            format!("置信 {}/5 · {}", b, status_label(c)),
        ),
        "revision" => {
            // a = field，b = from，c = to，d = reason
            let title = format!(
                "{}：{} → {}",
                field_label(a),
                blank_dash(b),
                blank_dash(c)
            );
            (title, reason_tail(d).trim_start_matches('；').to_string())
        }
        "review" => {
            // a = action，b = from，c = to，d = reason
            let title = match a {
                "unchanged" => "复查：判断没变".to_string(),
                "confidence" => format!("复查：置信 {} → {}", blank_dash(b), blank_dash(c)),
                "status" => format!("复查：状态 {} → {}", blank_dash(b), blank_dash(c)),
                "falsifier" => "复查：补了判据".to_string(),
                "evidence" => "复查：挂了证据".to_string(),
                other => format!("复查：{other}"),
            };
            (title, reason_tail(d).trim_start_matches('；').to_string())
        }
        "evidence" => {
            // a = stance，b = snapshot，c = 来源名，d = 发布日期，e = claim_kind
            let source = if c.trim().is_empty() {
                "来源未记录".to_string()
            } else {
                c.trim().to_string()
            };
            // 性质只改引述的措辞，不改立场：同一句话是"公司自己说的"还是
            // "独立来源说的"，半年后回看的可信度不一样，但当初的判断方向不变。
            // 空值不加强调——没标不等于最低档，凭空写个"未判定"会让回看的人
            // 误以为当初掂量过。
            let quote = match e {
                "company_claim" => format!("公司称「{}」", one_line(b, 100)),
                "third_party" => format!("据独立来源「{}」", one_line(b, 100)),
                "inference" => format!("我的推断「{}」", one_line(b, 100)),
                _ => format!("「{}」", one_line(b, 100)),
            };
            (
                format!("挂{}证据", stance_label(a)),
                format!("{} · {} · {}", date_part(d), source, quote),
            )
        }
        "debate" => {
            // a = 裁决句（`debate::verdict_line` 拼好的一整句，如"5 条假设剩 3 条站着"），
            // b/c = legs_left / legs_total（句子里已含，不再重复），d = 模型
            let model = if d.trim().is_empty() {
                String::new()
            } else {
                format!(" · {}", d.trim())
            };
            ("三席审查".to_string(), format!("{}{}", a.trim(), model))
        }
        "watch" => {
            // a = title，b = detail，c = due_at
            let due = if c.trim().is_empty() {
                "不定期".to_string()
            } else {
                format!("{} 到期", date_part(c))
            };
            let detail = if b.trim().is_empty() {
                due
            } else {
                format!("{due} · {}", one_line(b, 160))
            };
            (format!("记一条待跟：{}", one_line(a, 100)), detail)
        }
        "watch_close" => {
            // a = title，b = status，c = resolved_note
            // 状态文案走 `watch::status_label`：编年史与备忘录列表对同一状态
            // 必须叫同一个名字，两处各写一份迟早分叉。
            let title = format!(
                "{}：{}",
                crate::research::watch::status_label(b),
                one_line(a, 100)
            );
            let detail = if c.trim().is_empty() {
                "（没写结论）".to_string()
            } else {
                one_line(c, 200)
            };
            (title, detail)
        }
        "watch_item" => {
            // a = 点的文字，b = 结论，c = 所属备忘的标题
            //
            // 带上"属于哪一轮"是必要的：同一标的可以有好几轮跟踪，
            // 只写点的文字，半年后看到"毛利率守住了"会不知道说的是哪一轮。
            let ctx = if c.trim().is_empty() {
                String::new()
            } else {
                format!(" · 属于「{}」", one_line(c, 60))
            };
            let detail = if b.trim().is_empty() {
                format!("（没写结论）{ctx}")
            } else {
                format!("{}{ctx}", one_line(b, 200))
            };
            (format!("看完一个点：{}", one_line(a, 100)), detail)
        }
        // 未来新增的来源不会让整条查询失败，但必须让人看出来它没被渲染
        other => (format!("（未识别的痕迹：{other}）"), String::new()),
    }
}

/// 证据立场中文名
fn stance_label(stance: &str) -> &'static str {
    match stance {
        "oppose" => "反驳",
        "mixed" => "存疑",
        "support" => "支持",
        _ => "",
    }
}

/// 生成「一页」（五节 markdown 骨架）
///
/// # 输出形态是刻意朴素的
/// 只有标题、列表、引用块，没有表格、没有自定义语法、没有排版指令。
/// 理由：这页东西的终点是 Obsidian / Word，在那里排版是用户的活。
/// 我们如果输出带样式的 HTML 或自定义标记，用户第一次想改一个词就得先
/// 理解我们的格式——那等于把"能出东西"换成"能出我们的东西"。
///
/// # 五节的顺序及其不可换
/// 我的判断 → 判据与结论 → 反对证据 → 支持证据 → 变更记录。
/// 反对证据在支持证据之前：这是全产品一致对抗确认偏误的位置
/// （`thesis::get_detail` 的排序、详情页的反驳置顶都是同一件事）。
/// 导出物如果反过来，等于在最后一道出口上把偏误还回去。
///
/// # 混合立场为什么不并进支持/反对
/// `stance='mixed'` 记的是"这条证据两面都有"。并进任何一边都是篡改，
/// 而丢弃它会让"我明明挂过这条"的记忆断掉。所以它单独成一节，
/// 且只在非空时出现。
pub async fn dossier(pool: &SqlitePool, entity_id: i64) -> Result<Dossier, String> {
    let entity: Option<(String, String)> =
        sqlx::query_as("SELECT name, COALESCE(entity_type, '') FROM entities WHERE id = ?")
            .bind(entity_id)
            .fetch_optional(pool)
            .await
            .map_err(|e| format!("读取标的失败：{e}"))?;
    let Some((name, _entity_type)) = entity else {
        return Err("标的已不存在".into());
    };

    let (tier, reason, exit_condition, position_note) =
        load_coverage_meta(pool, entity_id).await?;

    let theses = load_theses(pool, entity_id).await?;
    let falsifiers = load_falsifiers(pool, entity_id).await?;
    let evidence = load_evidence(pool, entity_id).await?;
    let revisions = load_revisions(pool, entity_id).await?;

    // 生成日期只用于展示与文件名，取本地日期而不是 UTC：
    // 北京时间 08:00 导出的一页若写成昨天的日期，用户会以为导出失败过。
    let today: String = sqlx::query_scalar("SELECT date('now', 'localtime')")
        .fetch_one(pool)
        .await
        .map_err(|e| format!("读取当前日期失败：{e}"))?;

    let mut md = String::new();
    md.push_str(&format!("# {}\n\n", name));
    md.push_str(&format!(
        "> 覆盖档位：{} · 生成于 {}\n",
        tier_label(&tier),
        today
    ));
    if !reason.is_empty() {
        md.push_str(&format!("> 为什么盯：{}\n", reason));
    }
    if !exit_condition.is_empty() {
        md.push_str(&format!("> 退出条件：{}\n", exit_condition));
    }
    if !position_note.is_empty() {
        md.push_str(&format!("> 产业链位置：{}\n", position_note));
    }
    md.push('\n');

    md.push_str("## 我的判断\n\n");
    if theses.is_empty() {
        md.push_str("_还没有对这个标的的判断。判断是一句话，写在「研究工作台 → 论点」里。_\n\n");
    }
    for t in &theses {
        md.push_str(&format!(
            "- **{}**（置信 {}/5 · {} · {} 建立）\n",
            t.statement,
            t.confidence,
            status_label(&t.status),
            date_part(&t.created_at)
        ));
    }
    if !theses.is_empty() {
        md.push('\n');
    }

    md.push_str("## 判据与结论\n\n");
    if falsifiers.is_empty() {
        md.push_str("_还没有写判据。没有判据的判断无法被证伪，也就不会在复盘时被顶到面前。_\n\n");
    }
    for f in &falsifiers {
        md.push_str(&format!("- {}\n", f.statement));
        md.push_str(&format!("  - 窗口：{}\n", window_label(f)));
        md.push_str(&format!("  - 结论：{}\n", verdict_label(&f.verdict)));
    }
    if !falsifiers.is_empty() {
        md.push('\n');
    }

    let oppose: Vec<&EvidenceLine> = evidence.iter().filter(|e| e.stance == "oppose").collect();
    let support: Vec<&EvidenceLine> = evidence.iter().filter(|e| e.stance == "support").collect();
    let mixed: Vec<&EvidenceLine> = evidence.iter().filter(|e| e.stance == "mixed").collect();

    md.push_str("## 反对证据\n\n");
    if oppose.is_empty() {
        md.push_str("_一条反对证据都没有——这本身就是个信号。_\n\n");
    } else {
        push_evidence(&mut md, &oppose);
    }

    md.push_str("## 支持证据\n\n");
    if support.is_empty() {
        md.push_str("_暂无支持证据。_\n\n");
    } else {
        push_evidence(&mut md, &support);
    }

    if !mixed.is_empty() {
        md.push_str("## 存疑 / 混合证据\n\n");
        push_evidence(&mut md, &mixed);
    }

    // 数据冲突：同一指标在不同来源里数值不一致时，这一页必须显式说出来。
    // 放在证据之后、变更记录之前——它是"这些材料本身可信吗"的注脚，
    // 该出现的位置是论证结束、准备下结论的那一处。
    // 检测失败不阻断导出：一页研究可以没有冲突提示，但不能因为比对失败就出不来。
    if let Ok(conflicts) = crate::research::conflicts::detect(
        pool,
        365,
        crate::research::conflicts::DEFAULT_GAP_PCT,
        200,
    )
    .await
    {
        let section = crate::research::conflicts::render_section(entity_id, &conflicts);
        if !section.is_empty() {
            md.push_str(section.trim_start_matches('\n'));
            md.push('\n');
        }
    }

    md.push_str("## 变更记录\n\n");
    if revisions.is_empty() {
        md.push_str("_还没有改过判断。_\n\n");
    }
    for r in &revisions {
        let reason = if r.reason.trim().is_empty() {
            String::new()
        } else {
            format!("：{}", r.reason.trim())
        };
        md.push_str(&format!(
            "- {} · {}：{} → {}{}\n",
            date_part(&r.created_at),
            field_label(&r.field),
            blank_dash(&r.from_value),
            blank_dash(&r.to_value),
            reason
        ));
    }

    let default_name = format!("{}-研究一页-{}", name, today);
    Ok(Dossier {
        entity_id,
        title: format!("{} · 研究一页", name),
        default_name,
        markdown: md,
        thesis_count: theses.len(),
        evidence_count: evidence.len(),
    })
}

/// 覆盖元信息（无覆盖行时全部为空串，档位为空表示"未在覆盖内"）
async fn load_coverage_meta(
    pool: &SqlitePool,
    entity_id: i64,
) -> Result<(String, String, String, String), String> {
    let row = sqlx::query(
        "SELECT tier, reason, exit_condition, position_note FROM coverage WHERE entity_id = ?",
    )
    .bind(entity_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("读取覆盖信息失败：{e}"))?;
    Ok(match row {
        Some(r) => (
            r.get("tier"),
            r.get("reason"),
            r.get("exit_condition"),
            r.get("position_note"),
        ),
        None => (String::new(), String::new(), String::new(), String::new()),
    })
}

/// 一页里的判断行
struct ThesisLine {
    statement: String,
    confidence: i64,
    status: String,
    created_at: String,
}

/// 一页里的判据行
struct FalsifierLine {
    statement: String,
    window_kind: String,
    due_at: Option<String>,
    every_n_days: Option<i64>,
    verdict: String,
}

/// 一页里的证据行
///
/// `source_name` / `published_at` 来自 [`crate::research::review`] 维护的
/// `thesis_evidence_source`：源文章被保留策略清掉之后，`snapshot_text` 保住了
/// "说了什么"，这张表保住"谁说的、哪天说的"。这正是 TASK-00 存在的理由。
struct EvidenceLine {
    stance: String,
    snapshot_text: String,
    note: String,
    source_name: String,
    published_at: String,
}

/// 一页里的变更行
struct RevisionLine {
    field: String,
    from_value: String,
    to_value: String,
    reason: String,
    created_at: String,
}

/// 读该标的的在跟踪论点（不含归档）
///
/// 归档的排除在外：归档的含义就是"这条判断我不再跟了"，
/// 把它写进对外的一页，会让人以为它还在观察名单上。
async fn load_theses(pool: &SqlitePool, entity_id: i64) -> Result<Vec<ThesisLine>, String> {
    let rows = sqlx::query(
        "SELECT statement, confidence, status, created_at FROM theses \
         WHERE entity_id = ? AND status <> 'archived' \
         ORDER BY CASE status WHEN 'active' THEN 0 WHEN 'confirmed' THEN 1 ELSE 2 END, \
                  created_at DESC, id DESC",
    )
    .bind(entity_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("读取论点失败：{e}"))?;
    Ok(rows
        .iter()
        .map(|r| ThesisLine {
            statement: r.get("statement"),
            confidence: r.get("confidence"),
            status: r.get("status"),
            created_at: r.get("created_at"),
        })
        .collect())
}

/// 读该标的全部判据（跨它的所有论点，按论点建立顺序）
async fn load_falsifiers(pool: &SqlitePool, entity_id: i64) -> Result<Vec<FalsifierLine>, String> {
    let rows = sqlx::query(
        "SELECT f.statement, f.window_kind, f.due_at, f.every_n_days, f.verdict \
         FROM thesis_falsifiers f JOIN theses t ON t.id = f.thesis_id \
         WHERE t.entity_id = ? AND t.status <> 'archived' \
         ORDER BY CASE f.verdict WHEN 'pending' THEN 0 ELSE 1 END, f.due_at ASC, f.id ASC",
    )
    .bind(entity_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("读取判据失败：{e}"))?;
    Ok(rows
        .iter()
        .map(|r| FalsifierLine {
            statement: r.get("statement"),
            window_kind: r.get("window_kind"),
            due_at: r.get("due_at"),
            every_n_days: r.get("every_n_days"),
            verdict: r.get("verdict"),
        })
        .collect())
}

/// 读该标的全部证据（带来源身份）
///
/// 排序：先说反对（0）再说混合（1）最后支持（2），同档内新证据在前。
/// `dossier` 里虽然有分区兜底，这里仍按立场排一遍——将来若有人改成
/// "证据按时间排列"，分区还在，不会因为排序改动而让反证沉到危险的位置。
async fn load_evidence(pool: &SqlitePool, entity_id: i64) -> Result<Vec<EvidenceLine>, String> {
    let rows = sqlx::query(
        r#"
        SELECT v.stance, v.snapshot_text, v.note,
               COALESCE(src.source_name, '') AS source_name,
               COALESCE(NULLIF(src.published_at, ''), substr(v.created_at, 1, 10)) AS published_at
          FROM thesis_evidence v
          JOIN theses t ON t.id = v.thesis_id
          LEFT JOIN thesis_evidence_source src ON src.evidence_id = v.id
         WHERE t.entity_id = ? AND t.status <> 'archived'
         ORDER BY CASE v.stance WHEN 'oppose' THEN 0 WHEN 'mixed' THEN 1 ELSE 2 END,
                  v.created_at DESC, v.id DESC
        "#,
    )
    .bind(entity_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("读取证据失败：{e}"))?;
    Ok(rows
        .iter()
        .map(|r| EvidenceLine {
            stance: r.get("stance"),
            snapshot_text: r.get("snapshot_text"),
            note: r.get("note"),
            source_name: r.get("source_name"),
            published_at: r.get("published_at"),
        })
        .collect())
}

/// 读该标的的变更记录（跨它的所有论点）
async fn load_revisions(pool: &SqlitePool, entity_id: i64) -> Result<Vec<RevisionLine>, String> {
    let rows = sqlx::query(
        "SELECT r.field, r.from_value, r.to_value, r.reason, r.created_at \
         FROM thesis_revisions r JOIN theses t ON t.id = r.thesis_id \
         WHERE t.entity_id = ? AND t.status <> 'archived' \
         ORDER BY r.created_at DESC, r.id DESC",
    )
    .bind(entity_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("读取变更记录失败：{e}"))?;
    Ok(rows
        .iter()
        .map(|r| RevisionLine {
            field: r.get("field"),
            from_value: r.get("from_value"),
            to_value: r.get("to_value"),
            reason: r.get("reason"),
            created_at: r.get("created_at"),
        })
        .collect())
}

/// 把一组证据写进 markdown
///
/// 每条一行 `- 日期 · 来源 · 「快照」`，备注折进下一层缩进列表。
/// 快照压成单行并截断到 120 字：导出物是给人扫读的，
/// 一条三百字的报价原文会把五节的层次压平，用户就只看第一条了。
fn push_evidence(md: &mut String, items: &[&EvidenceLine]) {
    for e in items {
        let source = if e.source_name.trim().is_empty() {
            "来源未记录".to_string()
        } else {
            e.source_name.trim().to_string()
        };
        let snap = one_line(&e.snapshot_text, 120);
        md.push_str(&format!(
            "- {} · {} · 「{}」\n",
            date_part(&e.published_at),
            source,
            snap
        ));
        let note = e.note.trim();
        if !note.is_empty() {
            md.push_str(&format!("  - 备注：{}\n", one_line(note, 200)));
        }
    }
    md.push('\n');
}

/// 压缩空白并截断到 `max` 个字符（按字符而非字节，中文不会被切坏）
fn one_line(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        return flat;
    }
    format!("{}…", flat.chars().take(max).collect::<String>())
}

/// 取时间的日期部分（`2026-10-28 12:00:00` → `2026-10-28`）
///
/// 空串原样返回：导出物里宁可留空，也不要出现 `1970-01-01` 这种假日期。
fn date_part(ts: &str) -> String {
    ts.split([' ', 'T']).next().unwrap_or(ts).to_string()
}

/// 空值占位
fn blank_dash(v: &str) -> String {
    if v.trim().is_empty() {
        "（空）".into()
    } else {
        v.trim().to_string()
    }
}

/// 档位中文名
fn tier_label(tier: &str) -> &'static str {
    match tier {
        TIER_CORE => "核心",
        TIER_WATCH => "观察",
        TIER_EXIT => "本月退出",
        _ => "未加入覆盖",
    }
}

/// 论点状态中文名
fn status_label(status: &str) -> &'static str {
    match status {
        "active" => "跟进中",
        "confirmed" => "已确认",
        "refuted" => "已否定",
        "archived" => "已归档",
        _ => "未知",
    }
}

/// 判据结论中文名
///
/// 取值与 `review::falsifier_save` 的写入口径一致（`pending` / `verified` /
/// `refuted` / `unclear`）。措辞刻意带上"这对判断意味着什么"：
/// 「判据已成立」单独看是中性的，但它真正的含义是"我原来押的那个前提错了"，
/// 只写前半句，读的人会把它当成好消息。
fn verdict_label(verdict: &str) -> &'static str {
    match verdict {
        "verified" => "判据已成立（该下调这条判断）",
        "refuted" => "判据未成立（判断仍站得住）",
        "unclear" => "存疑（材料不足以下结论）",
        "pending" => "待验证",
        _ => "待验证",
    }
}

/// 变更字段中文名
///
/// `falsifier` 与 `falsifier_verdict` 是模块 21 之后才有的两种变更：
/// 前者记"判据这句话改了"，后者记"判据的结论变了"。两者必须分开命名——
/// 混成一个字段，编年史就分不清"我改了个错别字"和"我认错了"。
fn field_label(field: &str) -> &'static str {
    match field {
        "confidence" => "置信度",
        "status" => "状态",
        "statement" => "判断表述",
        "falsifier" => "判据",
        "falsifier_verdict" => "判据结论",
        _ => "其它",
    }
}

/// 判据窗口的可读描述
fn window_label(f: &FalsifierLine) -> String {
    if f.window_kind == "cycle" {
        match f.every_n_days {
            Some(n) => format!("每 {} 天检查一次", n),
            None => "周期检查".to_string(),
        }
    } else {
        match f.due_at.as_deref() {
            Some(d) if !d.is_empty() => format!("{} 到期", date_part(d)),
            _ => "未设到期日".to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::sqlite::SqlitePoolOptions;

    /// 真实 schema 内存库（手抄表结构会在演进时静默漂移）
    async fn test_pool() -> SqlitePool {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .expect("建库失败");
        crate::db::create_tables(&pool).await.expect("建表失败");
        pool
    }

    /// 造一个实体
    async fn seed_entity(pool: &SqlitePool, name: &str) -> i64 {
        sqlx::query_scalar("INSERT INTO entities (name, entity_type) VALUES (?, 'company') RETURNING id")
            .bind(name)
            .fetch_one(pool)
            .await
            .expect("插实体失败")
    }

    /// 造一个论点（`created_at` 用当前时间，本组用例不关心天数）
    async fn seed_thesis(pool: &SqlitePool, entity_id: i64, statement: &str) -> i64 {
        sqlx::query_scalar("INSERT INTO theses (statement, entity_id) VALUES (?, ?) RETURNING id")
            .bind(statement)
            .bind(entity_id)
            .fetch_one(pool)
            .await
            .expect("插论点失败")
    }

    /// 挂一条带来源的证据
    ///
    /// `ref_id` 用快照文本的哈希做区分：`thesis_evidence` 上有
    /// `UNIQUE(thesis_id, kind, ref_id)`，写死同一个 ref_id 第二条就撞了。
    async fn attach_evidence(pool: &SqlitePool, thesis_id: i64, stance: &str, text: &str, source: &str) {
        let ref_id: i64 = text.bytes().map(|b| b as i64).sum();
        let eid: i64 = sqlx::query_scalar(
            "INSERT INTO thesis_evidence (thesis_id, kind, ref_id, stance, snapshot_text) \
             VALUES (?, 'highlight', ?, ?, ?) RETURNING id",
        )
        .bind(thesis_id)
        .bind(ref_id)
        .bind(stance)
        .bind(text)
        .fetch_one(pool)
        .await
        .expect("插证据失败");
        sqlx::query(
            "INSERT INTO thesis_evidence_source (evidence_id, article_id, source_name, published_at) \
             VALUES (?, NULL, ?, '2026-10-28')",
        )
        .bind(eid)
        .bind(source)
        .execute(pool)
        .await
        .expect("插来源失败");
    }

    fn input(entity_id: i64, tier: &str, reason: &str) -> CoverageInput {
        CoverageInput {
            entity_id,
            tier: tier.into(),
            reason: reason.into(),
            exit_condition: String::new(),
            position_note: String::new(),
        }
    }

    #[tokio::test]
    async fn upsert_is_idempotent_per_entity() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;

        upsert(&pool, input(eid, TIER_CORE, "储能出货拐点")).await.unwrap();
        upsert(&pool, input(eid, TIER_CORE, "储能出货拐点已确认")).await.unwrap();

        let rows = list(&pool).await.unwrap();
        assert_eq!(rows.len(), 1, "同一标的只能有一行覆盖");
        assert_eq!(rows[0].reason, "储能出货拐点已确认");
    }

    #[tokio::test]
    async fn history_records_tier_changes_only() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;

        // 首次加入：'' → core
        upsert(&pool, input(eid, TIER_CORE, "拐点")).await.unwrap();
        // 只改文字，不改档位：不该多一条历史
        upsert(&pool, input(eid, TIER_CORE, "拐点（补一句）")).await.unwrap();
        // 改档位：该多一条
        upsert(&pool, input(eid, TIER_EXIT, "逻辑已破")).await.unwrap();

        let rows: Vec<(String, String, String)> = sqlx::query_as(
            "SELECT tier_from, tier_to, note FROM coverage_history ORDER BY id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(rows.len(), 2, "只有档位变化才进历史，改错别字不算");
        assert_eq!(rows[0], (String::new(), TIER_CORE.to_string(), "拐点".to_string()));
        assert_eq!(rows[1].1, TIER_EXIT);
    }

    #[tokio::test]
    async fn remove_keeps_entity_and_leaves_trace() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;
        upsert(&pool, input(eid, TIER_WATCH, "先看着")).await.unwrap();

        remove(&pool, eid).await.unwrap();

        // 覆盖没了
        assert!(list(&pool).await.unwrap().is_empty());
        // 实体还在：移出覆盖不等于删标的
        let still: Option<i64> = sqlx::query_scalar("SELECT id FROM entities WHERE id = ?")
            .bind(eid)
            .fetch_optional(&pool)
            .await
            .unwrap();
        assert!(still.is_some(), "移出覆盖不该删实体");
        // 历史留痕：to 为空串表示移出，note 保留当时的理由
        let row: (String, String, String) = sqlx::query_as(
            "SELECT tier_from, tier_to, note FROM coverage_history ORDER BY id DESC LIMIT 1",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(row.0, TIER_WATCH);
        assert_eq!(row.1, "", "移出覆盖用空 tier_to 表达");
        assert_eq!(row.2, "先看着", "理由要跟着留，否则半年后说不清当初为什么盯");
    }

    #[tokio::test]
    async fn rejects_unknown_tier_and_missing_entity() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;
        assert!(upsert(&pool, input(eid, "vip", "")).await.is_err());
        assert!(upsert(&pool, input(9999, TIER_CORE, "")).await.is_err());
    }

    #[tokio::test]
    async fn dossier_puts_oppose_before_support() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;
        let tid = seed_thesis(&pool, eid, "储能出货将超预期").await;
        attach_evidence(&pool, tid, "support", "出货增长 40%", "财新").await;
        attach_evidence(&pool, tid, "oppose", "友商降价抢单", "晚点").await;

        let d = dossier(&pool, eid).await.unwrap();
        let oppose_at = d.markdown.find("## 反对证据").expect("应有一段反对证据");
        let support_at = d.markdown.find("## 支持证据").expect("应有一段支持证据");
        assert!(oppose_at < support_at, "反对证据必须排在支持证据之前");
        // 反证与支持各自带着来源
        assert!(d.markdown.contains("晚点"));
        assert!(d.markdown.contains("财新"));
        assert_eq!(d.evidence_count, 2);
        assert_eq!(d.thesis_count, 1);
    }

    #[tokio::test]
    async fn dossier_keeps_mixed_evidence_in_own_section() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;
        let tid = seed_thesis(&pool, eid, "判断").await;
        attach_evidence(&pool, tid, "mixed", "两面说法都有", "第一财经").await;

        let d = dossier(&pool, eid).await.unwrap();
        assert!(
            d.markdown.contains("## 存疑 / 混合证据"),
            "混合立场不能被并进支持或反对，也不能丢"
        );
        assert!(d.markdown.contains("两面说法都有"));
    }

    #[tokio::test]
    async fn dossier_marks_evidence_without_source() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;
        let tid = seed_thesis(&pool, eid, "判断").await;
        // 不带来源行：模拟 TASK-00 之前的证据
        sqlx::query(
            "INSERT INTO thesis_evidence (thesis_id, kind, ref_id, stance, snapshot_text) \
             VALUES (?, 'article', 1, 'support', '原文片段')",
        )
        .bind(tid)
        .execute(&pool)
        .await
        .unwrap();

        let d = dossier(&pool, eid).await.unwrap();
        assert!(d.markdown.contains("来源未记录"), "来源缺失要明说，不能留空让人以为是排版问题");
    }

    #[tokio::test]
    async fn dossier_of_unknown_entity_errors() {
        let pool = test_pool().await;
        assert!(dossier(&pool, 9999).await.is_err());
    }

    #[test]
    fn coverage_row_serializes_as_camel_case() {
        // 跨边界字段名是契约：Rust 侧 snake_case、前端 camelCase，
        // 漏 rename 不会报错，只表现为前端字段 undefined（数字空、日期 NaN）
        let row = CoverageRow {
            entity_id: 1,
            entity_name: "宁德时代".into(),
            entity_type: "company".into(),
            tier: TIER_CORE.into(),
            reason: String::new(),
            exit_condition: String::new(),
            position_note: String::new(),
            updated_at: "2026-11-01 00:00:00".into(),
            created_at: "2026-10-01 00:00:00".into(),
            first_tracked_at: "2026-08-04 00:00:00".into(),
            days_tracked: 128,
            thesis_count: 2,
            falsifier_open: 1,
            watch_open: 3,
            last_review_at: None,
            event_count_30d: 3,
        };
        let v = serde_json::to_value(&row).unwrap();
        assert!(v.get("entityId").is_some());
        assert!(v.get("thesisCount").is_some());
        assert!(v.get("falsifierOpen").is_some());
        assert!(v.get("eventCount30d").is_some());
        assert!(v.get("firstTrackedAt").is_some(), "关注起点是契约的一部分");
        assert!(v.get("daysTracked").is_some());
        assert!(v.get("watchOpen").is_some());
        assert!(v.get("entity_id").is_none(), "不该同时输出 snake_case");
    }

    // ─── 编年史

    /// 起点取「第一次加入」那条历史，移出再关注不重置
    ///
    /// 这是整个定位里"我什么时候开始盯这只票"的口径：`coverage.created_at`
    /// 会被"移出再关注"重置，用它做起点会让中断过的标的看起来刚盯了三天。
    #[tokio::test]
    async fn first_tracked_survives_leave_and_rejoin() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;

        upsert(&pool, input(eid, TIER_CORE, "拐点")).await.unwrap();
        // 把首次加入那条历史推到半年前，模拟"很久以前开始盯"
        sqlx::query(
            "UPDATE coverage_history SET created_at = '2026-06-01 00:00:00' \
             WHERE entity_id = ? AND tier_from = ''",
        )
        .bind(eid)
        .execute(&pool)
        .await
        .unwrap();

        remove(&pool, eid).await.unwrap();
        upsert(&pool, input(eid, TIER_WATCH, "再看一次")).await.unwrap();

        let rows = list(&pool).await.unwrap();
        assert_eq!(rows[0].first_tracked_at, "2026-06-01 00:00:00");
        assert_ne!(
            rows[0].created_at, rows[0].first_tracked_at,
            "本轮起点与全周期起点必须是两个值，否则这个字段没有意义"
        );
        assert!(rows[0].days_tracked > 100, "按全周期算天数");
    }

    /// 从未加入过覆盖的标的没有起点（不是 1970-01-01）
    #[tokio::test]
    async fn timeline_of_untracked_entity_has_no_start() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;
        let tl = timeline(&pool, eid).await.unwrap();
        assert!(
            tl.summary.first_tracked_at.is_none(),
            "没加入过覆盖就不能给起点"
        );
        assert!(tl.items.is_empty());
        assert_eq!(tl.summary.judged, 0);
    }

    /// 复查「保持不变」必须进时间线
    ///
    /// 它是"我看过、判断没变"的唯一载体（`thesis::update` 无字段变更时直接 return）。
    /// 少了它，时间线上会出现半年空白，看起来像完全没管。
    #[tokio::test]
    async fn timeline_keeps_unchanged_reviews() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;
        let tid = seed_thesis(&pool, eid, "储能出货将超预期").await;
        let rid: i64 = sqlx::query_scalar("INSERT INTO thesis_reviews DEFAULT VALUES RETURNING id")
            .fetch_one(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO thesis_review_items (review_id, thesis_id, action, reason) \
             VALUES (?, ?, 'unchanged', '')",
        )
        .bind(rid)
        .bind(tid)
        .execute(&pool)
        .await
        .unwrap();

        let tl = timeline(&pool, eid).await.unwrap();
        let review = tl
            .items
            .iter()
            .find(|i| i.kind == "review")
            .expect("unchanged 必须出现在时间线上");
        assert_eq!(review.title, "复查：判断没变");
        assert_eq!(review.thesis_id, Some(tid));
        assert_eq!(review.thesis_statement, "储能出货将超预期");
    }

    /// 对错口径必须与 `calibration::resolve_outcome` 一致：判据成立 = 原判断错
    ///
    /// 在这里自己写一遍 `status='confirmed'` 之类的判定，就等于给"什么算判断对"
    /// 造了第二份定义。
    #[tokio::test]
    async fn timeline_summary_follows_resolve_outcome() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;

        // ① status 优先：已确认
        let t1 = seed_thesis(&pool, eid, "判断一").await;
        sqlx::query("UPDATE theses SET status = 'confirmed' WHERE id = ?")
            .bind(t1)
            .execute(&pool)
            .await
            .unwrap();
        // ② active + 判据成立 → 错
        let t2 = seed_thesis(&pool, eid, "判断二").await;
        seed_falsifier(&pool, t2, "verified").await;
        // ③ active + 判据不成立 → 对
        let t3 = seed_thesis(&pool, eid, "判断三").await;
        seed_falsifier(&pool, t3, "refuted").await;
        // ④ active + pending → 未判定
        let t4 = seed_thesis(&pool, eid, "判断四").await;
        seed_falsifier(&pool, t4, "pending").await;

        let s = timeline(&pool, eid).await.unwrap().summary;
        assert_eq!(s.thesis_total, 4);
        assert_eq!(s.correct, 2, "confirmed 与 refuted 各算一条对");
        assert_eq!(s.wrong, 1, "判据成立 = 原判断错");
        assert_eq!(s.judged, 3, "pending 不算已判定");
    }

    /// 备忘录两段都进时间线：记下要跟、跟完了
    #[tokio::test]
    async fn timeline_includes_watch_open_and_close() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;

        let id = crate::research::watch::create(
            &pool,
            crate::research::watch::NewWatchNote {
                entity_id: eid,
                title: "等新厂投产".into(),
                detail: String::new(),
                due_at: Some("2026-12-31".into()),
                items: Vec::new(),
            },
        )
        .await
        .unwrap();
        crate::research::watch::close(
            &pool,
            crate::research::watch::CloseInput {
                id,
                status: crate::research::watch::STATUS_DONE.into(),
                resolved_note: "投产推迟到明年二季度".into(),
            },
        )
        .await
        .unwrap();

        let tl = timeline(&pool, eid).await.unwrap();
        let open = tl.items.iter().find(|i| i.kind == "watch").expect("记下要跟要进时间线");
        assert!(open.title.contains("等新厂投产"));
        assert!(open.detail.contains("2026-12-31"), "到期日要显示出来");
        let closed = tl
            .items
            .iter()
            .find(|i| i.kind == "watch_close")
            .expect("跟完了要进时间线");
        assert!(closed.title.starts_with("已跟完"), "状态文案走 watch::status_label");
        assert_eq!(closed.detail, "投产推迟到明年二季度");
        assert_eq!(tl.summary.watch_open, 0, "已落幕的不算在跟");
    }

    /// 跟踪点「看过了」进时间线，且带上"属于哪一轮"
    ///
    /// 只取已看的点：还没看的点没有时刻，上不了时间线。
    #[tokio::test]
    async fn timeline_includes_resolved_watch_items() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;

        let id = crate::research::watch::create(
            &pool,
            crate::research::watch::NewWatchNote {
                entity_id: eid,
                title: "下季度财报看三件事".into(),
                detail: String::new(),
                due_at: None,
                items: vec!["毛利率守不守得住".into(), "海外占比".into()],
            },
        )
        .await
        .unwrap();
        let notes = crate::research::watch::list(&pool, Some(eid)).await.unwrap();
        let note = notes.iter().find(|n| n.id == id).unwrap();
        let seen = note.items[0].id;
        let unseen = note.items[1].id;

        crate::research::watch::item_update(
            &pool,
            seen,
            crate::research::watch::WatchItemPatch {
                resolved: Some(true),
                resolved_note: Some("守住了".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();

        let tl = timeline(&pool, eid).await.unwrap();
        let items: Vec<_> = tl.items.iter().filter(|i| i.kind == "watch_item").collect();
        assert_eq!(items.len(), 1, "只有看过的点该上时间线");
        assert!(items[0].title.contains("毛利率守不守得住"));
        assert!(items[0].detail.contains("守住了"), "结论要显示出来");
        assert!(
            items[0].detail.contains("下季度财报看三件事"),
            "必须带上属于哪一轮：同一标的可以有好几轮跟踪"
        );
        assert!(
            !tl.items.iter().any(|i| i.title.contains("海外占比")),
            "还没看的点不该出现在时间线上"
        );
        assert_eq!(unseen, note.items[1].id, "未看的点仍在（sanity）");
    }

    /// 移出覆盖后编年史照常出得来
    ///
    /// `coverage` 行删了，但 `coverage_history` 还在——"上次为什么把它移出"
    /// 正是这时候最想查的东西。
    #[tokio::test]
    async fn timeline_survives_removal_from_coverage() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;
        upsert(&pool, input(eid, TIER_CORE, "拐点")).await.unwrap();
        remove(&pool, eid).await.unwrap();

        let tl = timeline(&pool, eid).await.unwrap();
        assert!(
            tl.items.iter().any(|i| i.kind == "coverage" && i.title == "移出覆盖"),
            "移出这条痕迹必须还在"
        );
        assert!(tl.summary.first_tracked_at.is_some());
    }

    /// 不存在的标的报错，而不是返回一份空编年史
    #[tokio::test]
    async fn timeline_of_unknown_entity_errors() {
        let pool = test_pool().await;
        assert!(timeline(&pool, 9999).await.is_err());
    }

    /// 挂一条判据（只关心 verdict 列）
    async fn seed_falsifier(pool: &SqlitePool, thesis_id: i64, verdict: &str) {
        sqlx::query(
            "INSERT INTO thesis_falsifiers (thesis_id, statement, window_kind, verdict) \
             VALUES (?, '判据句', 'date', ?)",
        )
        .bind(thesis_id)
        .bind(verdict)
        .execute(pool)
        .await
        .expect("插判据失败");
    }

    /// 编年史的证据措辞要跟着性质走
    ///
    /// 「公司称」与「据独立来源」在半年后回看时可信度不一样；
    /// 空值不加强调——没标不等于最低档，凭空写个"未判定"会让人以为当初掂量过。
    #[tokio::test]
    async fn timeline_evidence_wording_follows_claim_kind() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;
        let tid = seed_thesis(&pool, eid, "判断").await;

        for (i, claim) in ["company_claim", "third_party", ""].into_iter().enumerate() {
            sqlx::query(
                "INSERT INTO thesis_evidence (thesis_id, kind, ref_id, stance, claim_kind, snapshot_text) \
                 VALUES (?, 'highlight', ?, 'support', ?, '公司口径')",
            )
            .bind(tid)
            .bind(i as i64 + 1)
            .bind(claim)
            .execute(&pool)
            .await
            .expect("插证据失败");
        }

        let tl = timeline(&pool, eid).await.unwrap();
        let details: Vec<&str> = tl
            .items
            .iter()
            .filter(|i| i.kind == "evidence")
            .map(|i| i.detail.as_str())
            .collect();
        assert_eq!(details.len(), 3);
        assert!(details.iter().any(|d| d.contains("公司称「公司口径」")));
        assert!(details.iter().any(|d| d.contains("据独立来源「公司口径」")));
        // 空值那条不加任何性质前缀，但快照原文仍在
        assert!(details
            .iter()
            .any(|d| d.contains("· 「公司口径」") && !d.contains("公司称") && !d.contains("据独立来源")));
    }
}
