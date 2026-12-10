//! 待跟踪备忘录（模块 21）
//!
//! # 它是什么
//! 一条**还没有方向**的记录："下季度看它毛利率守不守得住"、"等新厂投产"、
//! "等这笔并购落地"。既不是判断（`theses` 要求写下一句话 + 置信度），
//! 也不是判据（`thesis_falsifiers` 绑在论点上、语义是"什么情况下我算错"），
//! 只是"到时候我要看一眼"。
//!
//! # 为什么不能塞进现有表
//! - `theses`：**会进准确率分母**。一条"我也不知道"混进去，
//!   `calibration::resolve_outcome` 的口径立刻失真（它建立在"分母全是已成型判断"上）。
//! - `thesis_falsifiers`：一对一绑论点，还没立论时无处可挂。
//! - `notes`：Obsidian 的 md 文件（`rel_path` 唯一），是"我读到了什么"，
//!   不是"我接下来要等什么"。
//!
//! # 生命周期（只有这一条方向）
//! `open` →（跟完了）`done` + `resolved_note`，或（发现没意义）`dropped`。
//! 跟出结论时可以升级成论点：回填 `thesis_id`，此后这条判断的来龙去脉
//! 在编年史里仍然连得上。**反向不做**——论点不会自动生成备忘录，
//! 那会造出同一件事的两份记录，而两份记录必然不同步。
//!
//! # 边界
//! - 不做提醒推送：到期条目进现有待办（`watch_due` 类），延后走 `todo_snooze`；
//! - 不做周期循环："每季度看一次"是判据的 `window_kind='cycle'` 的活，
//!   备忘录只管"到那天提醒我一次"；
//! - 不替用户猜到期日：`due_at` 空着是合法状态，空着比编一个更诚实。
//!
//! # 时间口径
//! `due_at` 是**日期串**（`YYYY-MM-DD`），与 `thesis_falsifiers.due_at` 一致。
//! 比较一律在 SQL 里用 `date('now','localtime')`：库里 `CURRENT_TIMESTAMP`
//! 是 UTC，直接比会让东八区用户在早上 8 点前算错一天。

use serde::{Deserialize, Serialize};
use sqlx::{Row, SqlitePool};

/// 状态取值（只有三档：`open` 本身就是 watching，不另设）
pub const STATUS_OPEN: &str = "open";
pub const STATUS_DONE: &str = "done";
pub const STATUS_DROPPED: &str = "dropped";

/// 标题硬上限：备忘要是能写成长文，它就变成了笔记，而笔记已经有地方放了
const MAX_TITLE: usize = 200;
/// 正文上限
const MAX_DETAIL: usize = 1000;
/// 跟完结论上限
const MAX_RESOLVED: usize = 500;

/// 一条备忘录（出参，camelCase）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchNote {
    pub id: i64,
    /// 盯的是哪个标的
    pub entity_id: i64,
    /// 标的名称（读数时 join，前端不必再查）
    pub entity_name: String,
    /// 一句话：要跟踪什么
    pub title: String,
    /// 为什么盯 / 怎么才算跟完了
    pub detail: String,
    /// 什么时候该看；`None` = 不定期
    pub due_at: Option<String>,
    /// open / done / dropped
    pub status: String,
    /// 跟出结论后升级成的论点（可空）
    pub thesis_id: Option<i64>,
    /// 跟完时的一句话结论
    pub resolved_note: String,
    pub created_at: String,
    pub updated_at: String,
    /// 落幕时间（open 时为 `None`）
    pub closed_at: Option<String>,
    /// 到期天数：负数 = 还没到，`0` = 今天到期，正数 = 已逾期；`due_at` 为空时是 `None`
    pub overdue_days: Option<i64>,
}

/// 新建入参（内层 snake_case，与 `CoverageInput` / `FalsifierInput` 同一约定）
#[derive(Debug, Clone, Deserialize)]
pub struct NewWatchNote {
    pub entity_id: i64,
    pub title: String,
    #[serde(default)]
    pub detail: String,
    /// `YYYY-MM-DD`；空串与缺省都当作"不定期"
    pub due_at: Option<String>,
}

/// 更新入参（`None` = 不改）
#[derive(Debug, Clone, Deserialize, Default)]
pub struct WatchPatch {
    pub title: Option<String>,
    pub detail: Option<String>,
    /// **空串表示清空到期日**（改回"不定期"）。serde 无法区分"没传"与"传了 null"，
    /// 所以用空串表达清空，而不是 `Option<Option<String>>`。
    pub due_at: Option<String>,
}

/// 落幕入参
#[derive(Debug, Clone, Deserialize)]
pub struct CloseInput {
    pub id: i64,
    /// done / dropped
    pub status: String,
    #[serde(default)]
    pub resolved_note: String,
}

// ─── 校验 ─────────────────────────────────────────────────────────────────────

/// 校验到期日是 `YYYY-MM-DD`
///
/// 只做形状检查，不做"不能早于今天"的限制：记一条"上周该看但我忘了"是真实需求，
/// 拦下它等于逼用户改日期，日期就变成了假的。
fn check_due(v: &str) -> Result<String, String> {
    let v = v.trim();
    if v.is_empty() {
        return Ok(String::new());
    }
    let (y, rest) = v.split_once('-').ok_or("到期日格式应为 YYYY-MM-DD")?;
    let (m, d) = rest.split_once('-').ok_or("到期日格式应为 YYYY-MM-DD")?;
    let ok = y.len() == 4
        && m.len() == 2
        && d.len() == 2
        && y.chars().all(|c| c.is_ascii_digit())
        && m.chars().all(|c| c.is_ascii_digit())
        && d.chars().all(|c| c.is_ascii_digit());
    if !ok {
        return Err(format!("到期日格式应为 YYYY-MM-DD，收到：{v}"));
    }
    Ok(v.to_string())
}

/// 截断到字符数（中文按字符算，不按字节）
fn clip(s: &str, max: usize) -> String {
    s.trim().chars().take(max).collect()
}

/// 读一条（不存在返回 `None`）
async fn load(pool: &SqlitePool, id: i64) -> Result<Option<WatchNote>, String> {
    let row = sqlx::query(&format!("{SELECT_SQL} WHERE w.id = ?"))
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| format!("读取备忘录失败：{e}"))?;
    Ok(row.as_ref().map(row_to_note))
}

/// 统一 SELECT：`overdue_days` 在 SQL 里算，Rust 侧不做日期算术
const SELECT_SQL: &str = r#"
SELECT w.id, w.entity_id, COALESCE(e.name, '') AS entity_name,
       w.title, w.detail, w.due_at, w.status, w.thesis_id,
       w.resolved_note, w.created_at, w.updated_at, w.closed_at,
       CASE WHEN w.due_at IS NULL OR w.due_at = ''
            THEN NULL
            ELSE CAST(julianday(date('now','localtime')) - julianday(w.due_at) AS INTEGER)
       END AS overdue_days
FROM watch_notes w
LEFT JOIN entities e ON e.id = w.entity_id
"#;

fn row_to_note(r: &sqlx::sqlite::SqliteRow) -> WatchNote {
    WatchNote {
        id: r.get("id"),
        entity_id: r.get("entity_id"),
        entity_name: r.get("entity_name"),
        title: r.get("title"),
        detail: r.get("detail"),
        due_at: r.get("due_at"),
        status: r.get("status"),
        thesis_id: r.get("thesis_id"),
        resolved_note: r.get("resolved_note"),
        created_at: r.get("created_at"),
        updated_at: r.get("updated_at"),
        closed_at: r.get("closed_at"),
        overdue_days: r.get("overdue_days"),
    }
}

// ─── 读 ───────────────────────────────────────────────────────────────────────

/// 全部备忘录
///
/// # 排序
/// `open` 在前、已落幕在后；`open` 内部按到期日升序（越近越靠前），
/// 没写到期日的排在有到期日的之后——"没定日子"不该压过"今天到期"。
/// 已落幕的按落幕时间倒序。
///
/// # 参数
/// * `pool` - 连接池
/// * `entity_id` - 只看某个标的（`None` = 全部）
///
/// # 错误
/// 查询失败
pub async fn list(pool: &SqlitePool, entity_id: Option<i64>) -> Result<Vec<WatchNote>, String> {
    let sql = format!(
        "{SELECT_SQL} WHERE (?1 IS NULL OR w.entity_id = ?1) \
         ORDER BY CASE w.status WHEN 'open' THEN 0 ELSE 1 END, \
                  CASE WHEN w.due_at IS NULL OR w.due_at = '' THEN 1 ELSE 0 END, \
                  w.due_at ASC, w.id DESC"
    );
    let rows = sqlx::query(&sql)
        .bind(entity_id)
        .fetch_all(pool)
        .await
        .map_err(|e| format!("读取备忘录失败：{e}"))?;
    Ok(rows.iter().map(row_to_note).collect())
}

/// 到期该看的（给首页待办用）
///
/// 只取 `open` 且到期日 ≤ 今天。**已经逾期的也算**——逾期正是最该被看见的那一批。
///
/// # 错误
/// 查询失败
pub async fn due(pool: &SqlitePool, limit: i64) -> Result<Vec<WatchNote>, String> {
    let sql = format!(
        "{SELECT_SQL} WHERE w.status = 'open' \
           AND w.due_at IS NOT NULL AND w.due_at <> '' \
           AND date(w.due_at) <= date('now','localtime') \
         ORDER BY w.due_at ASC, w.id ASC LIMIT ?1"
    );
    let rows = sqlx::query(&sql)
        .bind(limit)
        .fetch_all(pool)
        .await
        .map_err(|e| format!("读取到期备忘录失败：{e}"))?;
    Ok(rows.iter().map(row_to_note).collect())
}

// ─── 写 ───────────────────────────────────────────────────────────────────────

/// 新建一条
///
/// # 校验
/// 标题非空；实体必须存在；到期日形状正确。**在写入前全部校验**，
/// 避免半截数据落库。
///
/// # 返回
/// 新行 ID
///
/// # 错误
/// 校验失败或写入失败
pub async fn create(pool: &SqlitePool, input: NewWatchNote) -> Result<i64, String> {
    let title = clip(&input.title, MAX_TITLE);
    if title.is_empty() {
        return Err("要跟踪什么？写一句话".into());
    }
    let detail = clip(&input.detail, MAX_DETAIL);
    let due = check_due(input.due_at.as_deref().unwrap_or(""))?;

    // 实体必须存在：归属不明的备忘录进不了任何编年史，只会变成孤儿
    let exists: Option<i64> = sqlx::query_scalar("SELECT id FROM entities WHERE id = ?")
        .bind(input.entity_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| format!("读取实体失败：{e}"))?;
    if exists.is_none() {
        return Err("标的已不存在".into());
    }

    let id: i64 = sqlx::query_scalar(
        "INSERT INTO watch_notes (entity_id, title, detail, due_at, status) \
         VALUES (?, ?, ?, NULLIF(?, ''), 'open') RETURNING id",
    )
    .bind(input.entity_id)
    .bind(&title)
    .bind(&detail)
    .bind(&due)
    .fetch_one(pool)
    .await
    .map_err(|e| format!("新建备忘录失败：{e}"))?;

    let _ = crate::audit::record(
        "watch",
        &format!("watch:{id}"),
        &format!("记一条待跟：{title}"),
    );
    Ok(id)
}

/// 改标题 / 正文 / 到期日（`None` = 不改）
///
/// 已落幕（done / dropped）的条目**不允许**改内容：它已经是历史，
/// 改它等于无声地重写"我当初记的是什么"。要改先 `reopen`。
///
/// # 错误
/// 条目不存在、已落幕、校验失败或写入失败
pub async fn update(pool: &SqlitePool, id: i64, patch: WatchPatch) -> Result<(), String> {
    let Some(old) = load(pool, id).await? else {
        return Err("这条备忘录已不存在".into());
    };
    if old.status != STATUS_OPEN {
        return Err("已跟完的条目不能改内容，要改先重新打开".into());
    }

    let mut sets: Vec<&str> = Vec::new();
    let mut binds: Vec<String> = Vec::new();

    if let Some(t) = patch.title {
        let t = clip(&t, MAX_TITLE);
        if t.is_empty() {
            return Err("要跟踪什么？写一句话".into());
        }
        if t != old.title {
            sets.push("title = ?");
            binds.push(t);
        }
    }
    if let Some(d) = patch.detail {
        let d = clip(&d, MAX_DETAIL);
        if d != old.detail {
            sets.push("detail = ?");
            binds.push(d);
        }
    }
    if let Some(due) = patch.due_at {
        let due = check_due(&due)?;
        let old_due = old.due_at.clone().unwrap_or_default();
        if due != old_due {
            sets.push("due_at = NULLIF(?, '')");
            binds.push(due);
        }
    }

    if sets.is_empty() {
        return Ok(());
    }
    sets.push("updated_at = CURRENT_TIMESTAMP");

    let sql = format!("UPDATE watch_notes SET {} WHERE id = ?", sets.join(", "));
    let mut q = sqlx::query(&sql);
    for b in &binds {
        q = q.bind(b);
    }
    q.bind(id)
        .execute(pool)
        .await
        .map_err(|e| format!("更新备忘录失败：{e}"))?;
    Ok(())
}

/// 落幕：跟完了（done）或不跟了（dropped）
///
/// `done` **必须**写一句结论——否则"跟完了"和"忘了它"在半年后无法区分，
/// 这条记录就白记了。`dropped` 可以不写（"没意义"本身就是结论）。
///
/// # 错误
/// 条目不存在、状态非法、已落幕、缺结论或写入失败
pub async fn close(pool: &SqlitePool, input: CloseInput) -> Result<(), String> {
    let status = input.status.trim();
    if status != STATUS_DONE && status != STATUS_DROPPED {
        return Err(format!("落幕状态只能是 done 或 dropped，收到：{status}"));
    }
    let Some(old) = load(pool, input.id).await? else {
        return Err("这条备忘录已不存在".into());
    };
    if old.status != STATUS_OPEN {
        return Err("这条已经落幕了".into());
    }
    let resolved = clip(&input.resolved_note, MAX_RESOLVED);
    if status == STATUS_DONE && resolved.is_empty() {
        return Err("跟完了就写一句结论——否则半年后分不清是跟完了还是忘了".into());
    }

    sqlx::query(
        "UPDATE watch_notes SET status = ?, resolved_note = ?, \
         closed_at = CURRENT_TIMESTAMP, updated_at = CURRENT_TIMESTAMP WHERE id = ?",
    )
    .bind(status)
    .bind(&resolved)
    .bind(input.id)
    .execute(pool)
    .await
    .map_err(|e| format!("落幕失败：{e}"))?;

    let _ = crate::audit::record(
        "watch",
        &format!("watch:{}", input.id),
        &format!("落幕 {status}：{}", if resolved.is_empty() { "（无结论）" } else { &resolved }),
    );
    Ok(())
}

/// 重新打开一条已落幕的条目
///
/// 结论清空：重开意味着"上次那个结论不算数了"，留着它会出现
/// "状态是 open 但带着一句旧结论"的自相矛盾。
///
/// # 错误
/// 条目不存在或写入失败
pub async fn reopen(pool: &SqlitePool, id: i64) -> Result<(), String> {
    let Some(old) = load(pool, id).await? else {
        return Err("这条备忘录已不存在".into());
    };
    if old.status == STATUS_OPEN {
        return Ok(());
    }
    sqlx::query(
        "UPDATE watch_notes SET status = 'open', resolved_note = '', \
         closed_at = NULL, updated_at = CURRENT_TIMESTAMP WHERE id = ?",
    )
    .bind(id)
    .execute(pool)
    .await
    .map_err(|e| format!("重新打开失败：{e}"))?;
    Ok(())
}

/// 把一条备忘录挂到它升级出来的论点上
///
/// 只做关联，不改状态：升级成判断之后，这条备忘通常仍然要继续跟一段时间
/// （判断还没出结果）。状态由用户自己决定什么时候落幕。
///
/// # 错误
/// 条目或论点不存在、写入失败
pub async fn link_thesis(pool: &SqlitePool, id: i64, thesis_id: i64) -> Result<(), String> {
    let exists: Option<i64> = sqlx::query_scalar("SELECT id FROM theses WHERE id = ?")
        .bind(thesis_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| format!("读取论点失败：{e}"))?;
    if exists.is_none() {
        return Err("那条论点已不存在".into());
    }
    sqlx::query("UPDATE watch_notes SET thesis_id = ?, updated_at = CURRENT_TIMESTAMP WHERE id = ?")
        .bind(thesis_id)
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| format!("关联论点失败：{e}"))?;
    Ok(())
}

/// 删除一条
///
/// # 错误
/// 写入失败
pub async fn delete(pool: &SqlitePool, id: i64) -> Result<(), String> {
    sqlx::query("DELETE FROM watch_notes WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| format!("删除备忘录失败：{e}"))?;
    Ok(())
}

/// 状态中文名
pub fn status_label(status: &str) -> &'static str {
    match status {
        STATUS_OPEN => "在跟",
        STATUS_DONE => "已跟完",
        STATUS_DROPPED => "不跟了",
        _ => "未知",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::sqlite::SqlitePoolOptions;

    async fn test_pool() -> SqlitePool {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .expect("建库失败");
        crate::db::create_tables(&pool).await.expect("建表失败");
        pool
    }

    async fn seed_entity(pool: &SqlitePool, name: &str) -> i64 {
        sqlx::query_scalar(
            "INSERT INTO entities (name, entity_type) VALUES (?, 'company') RETURNING id",
        )
        .bind(name)
        .fetch_one(pool)
        .await
        .expect("插实体失败")
    }

    fn new_note(entity_id: i64, title: &str, due: Option<&str>) -> NewWatchNote {
        NewWatchNote {
            entity_id,
            title: title.into(),
            detail: String::new(),
            due_at: due.map(|d| d.to_string()),
        }
    }

    /// 没有到期日是合法状态：空着比编一个更诚实
    #[tokio::test]
    async fn due_at_is_optional() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;
        let id = create(&pool, new_note(eid, "等新厂投产", None)).await.unwrap();
        let note = load(&pool, id).await.unwrap().unwrap();
        assert!(note.due_at.is_none(), "不写到期日要落成 NULL，不是空串");
        assert!(note.overdue_days.is_none(), "没有到期日就不该有逾期天数");
    }

    /// 标题为空直接拒绝：一条不知道要跟什么的备忘等于没记
    #[tokio::test]
    async fn rejects_empty_title_and_bad_date() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;
        assert!(create(&pool, new_note(eid, "   ", None)).await.is_err());
        assert!(create(&pool, new_note(eid, "看毛利率", Some("2026/12/31"))).await.is_err());
        assert!(create(&pool, new_note(9999, "看毛利率", None)).await.is_err());
    }

    /// 跟完必须写结论；不跟了可以不写
    #[tokio::test]
    async fn done_requires_resolution() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;
        let id = create(&pool, new_note(eid, "看毛利率", None)).await.unwrap();

        assert!(
            close(&pool, CloseInput { id, status: "done".into(), resolved_note: String::new() })
                .await
                .is_err(),
            "done 没有结论必须报错"
        );
        close(
            &pool,
            CloseInput {
                id,
                status: "dropped".into(),
                resolved_note: String::new(),
            },
        )
        .await
        .expect("dropped 不写结论是合法的");
    }

    /// 落幕后不可改内容，重开后结论清空
    #[tokio::test]
    async fn closed_note_is_frozen_until_reopened() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;
        let id = create(&pool, new_note(eid, "看毛利率", None)).await.unwrap();
        close(
            &pool,
            CloseInput {
                id,
                status: "done".into(),
                resolved_note: "守住了".into(),
            },
        )
        .await
        .unwrap();

        assert!(
            update(&pool, id, WatchPatch { title: Some("偷偷改".into()), ..Default::default() })
                .await
                .is_err(),
            "已落幕的条目不能改内容"
        );

        reopen(&pool, id).await.unwrap();
        let note = load(&pool, id).await.unwrap().unwrap();
        assert_eq!(note.status, STATUS_OPEN);
        assert_eq!(note.resolved_note, "", "重开必须清掉旧结论");
        assert!(note.closed_at.is_none());
    }

    /// 到期清单只含 open 且已到期的；没到期与没写日期的都不进
    #[tokio::test]
    async fn due_only_returns_open_and_reached() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;

        // 明确写死一个过去的日期与一个未来的日期，不依赖"今天"是哪天
        let past = create(&pool, new_note(eid, "过去的", Some("2000-01-01"))).await.unwrap();
        let _future = create(&pool, new_note(eid, "未来的", Some("2999-12-31"))).await.unwrap();
        let _none = create(&pool, new_note(eid, "没写日期", None)).await.unwrap();

        let rows = due(&pool, 20).await.unwrap();
        assert_eq!(rows.len(), 1, "只有到期的那条该出现");
        assert_eq!(rows[0].id, past);
        assert!(rows[0].overdue_days.unwrap() > 0, "逾期天数应为正");
    }

    /// 排序：open 在前，有到期日的排在没写日期的前面
    #[tokio::test]
    async fn list_orders_open_first_and_dated_before_undated() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;
        let undated = create(&pool, new_note(eid, "没写日期", None)).await.unwrap();
        let dated = create(&pool, new_note(eid, "有日期", Some("2999-12-31"))).await.unwrap();
        close(
            &pool,
            CloseInput {
                id: undated,
                status: "dropped".into(),
                resolved_note: String::new(),
            },
        )
        .await
        .unwrap();

        let rows = list(&pool, None).await.unwrap();
        assert_eq!(rows[0].id, dated, "open 且有到期日的排最前");
        assert_eq!(rows[1].id, undated, "已落幕的排最后");
    }

    /// 升级成论点：只关联，不改状态
    #[tokio::test]
    async fn link_thesis_keeps_status() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;
        let tid: i64 = sqlx::query_scalar(
            "INSERT INTO theses (statement, entity_id) VALUES ('毛利率见底', ?) RETURNING id",
        )
        .bind(eid)
        .fetch_one(&pool)
        .await
        .unwrap();
        let id = create(&pool, new_note(eid, "看毛利率", None)).await.unwrap();

        link_thesis(&pool, id, tid).await.unwrap();
        let note = load(&pool, id).await.unwrap().unwrap();
        assert_eq!(note.thesis_id, Some(tid));
        assert_eq!(note.status, STATUS_OPEN, "升级不该顺手落幕");
        assert!(link_thesis(&pool, id, 9999).await.is_err(), "论点不存在要报错");
    }

    /// 序列化契约（camelCase）
    #[test]
    fn watch_note_serializes_as_camel_case() {
        let n = WatchNote {
            id: 1,
            entity_id: 2,
            entity_name: "宁德时代".into(),
            title: "看毛利率".into(),
            detail: String::new(),
            due_at: Some("2026-12-31".into()),
            status: STATUS_OPEN.into(),
            thesis_id: None,
            resolved_note: String::new(),
            created_at: "2026-12-10 00:00:00".into(),
            updated_at: "2026-12-10 00:00:00".into(),
            closed_at: None,
            overdue_days: Some(3),
        };
        let v = serde_json::to_value(&n).unwrap();
        assert_eq!(v["entityId"], 2);
        assert_eq!(v["dueAt"], "2026-12-31");
        assert_eq!(v["overdueDays"], 3);
        assert!(v.get("entity_id").is_none(), "不该同时输出 snake_case");
    }
}
