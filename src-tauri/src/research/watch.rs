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
//! # 一条备忘 = 一轮跟踪，下面挂若干跟踪点
//! "下季度财报出来要看三件事"是常态。三个点各有一句结论、成熟时间也不同，
//! 塞进 `title` 一句话里，结论与升级就都没地方放了——所以有点级子表
//! `watch_note_items`（见 `db.rs` 里它的建表注释）。
//!
//! 三条口径：
//! - 点级只有两态：`resolved_at IS NULL` = 还没看，非空 = 看过了。不引入 `dropped`，
//!   "这个点不看了"就是把它删掉，留一行已死的记录没有意义。
//! - **点级「已看」不等于备忘落幕**：部分看完继续跟是常态。
//! - **点级 `thesis_id` 独立于备忘级**：三个点成熟一个升一个，互不牵连。
//!   备忘级 `thesis_id` 保留给"整条备忘就是一个观点"（没有点）的旧路径与存量数据。
//!
//! # 边界
//! - 不做提醒推送：到期条目进现有待办（`watch_due` 类），延后走 `todo_snooze`；
//! - 不做周期循环："每季度看一次"是判据的 `window_kind='cycle'` 的活，
//!   备忘录只管"到那天提醒我一次"；
//! - 不替用户猜到期日：`due_at` 空着是合法状态，空着比编一个更诚实；
//! - **到期日整条共享，不做点级到期**：一轮跟踪本来就是"到那天把这几件事一起看"。
//!   点级到期会把 `due()` 的口径从"按备忘扫"改成"按点扫"，首页待办与静默
//!   （`todo_snooze` 主键是 `(kind, target_id)`）都得跟着换键，代价远超收益。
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
/// 单个跟踪点的字数上限
const MAX_ITEM_TEXT: usize = 200;
/// 单个跟踪点的结论上限（与备忘级结论同档：一句人话，不是一篇复盘）
const MAX_ITEM_RESOLVED: usize = 500;
/// 一轮跟踪最多挂几个点
///
/// 上限存在的理由是**防误用**：跟踪点是"这轮要看的几件事"，不是清单工具。
/// 超过 12 条的东西应该进笔记或判据关键词，挤在待办里没人会逐条看。
const MAX_ITEMS_PER_NOTE: usize = 12;

/// 一个跟踪点（出参，camelCase）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchItem {
    pub id: i64,
    /// 属于哪一轮跟踪
    pub note_id: i64,
    /// 展示顺序
    pub seq: i64,
    /// 一句话：这一条要跟什么
    pub text: String,
    /// 看过了之后的一句结论（可空）
    pub resolved_note: String,
    /// 什么时候看的；`None` = 还没看
    pub resolved_at: Option<String>,
    /// 这一条升级成的论点（可空）
    pub thesis_id: Option<i64>,
    pub created_at: String,
    pub updated_at: String,
}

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
    /// 这一轮挂的跟踪点（按 `seq` 升序；没有点时为空数组，不是 `None`）
    ///
    /// 空数组与 null 的区别在这里是实质性的：前端要按 `items.length` 决定
    /// 渲染子列表还是只显示标题，`null` 会让每个使用点都得判一次。
    pub items: Vec<WatchItem>,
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
    /// 一并建出来的跟踪点（可为空）
    ///
    /// 与备忘同一次写入：先建备忘再逐条加点会留下"建到一半"的中间态
    /// ——用户看到标题却没看到点，会以为点没存上。
    #[serde(default)]
    pub items: Vec<String>,
}

/// 跟踪点的新建入参
#[derive(Debug, Clone, Deserialize)]
pub struct NewWatchItem {
    pub note_id: i64,
    pub text: String,
}

/// 跟踪点的更新入参（`None` = 不改）
#[derive(Debug, Clone, Deserialize, Default)]
pub struct WatchItemPatch {
    pub text: Option<String>,
    pub resolved_note: Option<String>,
    /// `Some(true)` = 标为已看；`Some(false)` = 取消已看（清空 `resolved_at` 与结论）
    ///
    /// 用 bool 而不是"传 resolved_at 时间戳"：标已看的时刻就是现在，
    /// 让前端算时间戳只会得到一个与库里时区口径不一致的串。
    pub resolved: Option<bool>,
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
    let Some(row) = row else {
        return Ok(None);
    };
    let mut note = row_to_note(&row);
    attach_items(pool, std::slice::from_mut(&mut note)).await?;
    Ok(Some(note))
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

/// 跟踪点的统一 SELECT
const ITEM_SELECT_SQL: &str = r#"
SELECT i.id, i.note_id, i.seq, i.text, i.resolved_note, i.resolved_at,
       i.thesis_id, i.created_at, i.updated_at
FROM watch_note_items i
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
        items: Vec::new(),
    }
}

fn row_to_item(r: &sqlx::sqlite::SqliteRow) -> WatchItem {
    WatchItem {
        id: r.get("id"),
        note_id: r.get("note_id"),
        seq: r.get("seq"),
        text: r.get("text"),
        resolved_note: r.get("resolved_note"),
        resolved_at: r.get("resolved_at"),
        thesis_id: r.get("thesis_id"),
        created_at: r.get("created_at"),
        updated_at: r.get("updated_at"),
    }
}

/// 给一批备忘补上各自的跟踪点（**一次查询**，不是每条一次）
///
/// 一条备忘一次查询在列表页就是 N+1：几十条备忘会打出几十次 IPC 往返，
/// 而它们本来可以在同一条 SQL 里取回。
///
/// # 为什么不用 `LEFT JOIN` 拼进主查询
/// 一对多 join 会让主表字段在结果里重复出现，`row_to_note` 得逐行去重，
/// 而去重逻辑一旦写错就是"某条备忘的到期日变成了上一条的值"——
/// 这类错在测试里很难撞上，因为数据一多就看起来正常。
async fn attach_items(pool: &SqlitePool, notes: &mut [WatchNote]) -> Result<(), String> {
    if notes.is_empty() {
        return Ok(());
    }
    // 动态 IN 的占位符：?1..?N。SQLite 默认参数上限 32766，备忘条数远在此之下。
    let marks = (1..=notes.len())
        .map(|i| format!("?{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!(
        "{ITEM_SELECT_SQL} WHERE i.note_id IN ({marks}) ORDER BY i.note_id ASC, i.seq ASC, i.id ASC"
    );
    let mut q = sqlx::query(&sql);
    for n in notes.iter() {
        q = q.bind(n.id);
    }
    let rows = q
        .fetch_all(pool)
        .await
        .map_err(|e| format!("读取跟踪点失败：{e}"))?;

    // 按 note_id 分桶：notes 已按 id 可查，用 HashMap 接住再逐条回填
    let mut bucket: std::collections::HashMap<i64, Vec<WatchItem>> = std::collections::HashMap::new();
    for r in &rows {
        let item = row_to_item(r);
        bucket.entry(item.note_id).or_default().push(item);
    }
    for n in notes.iter_mut() {
        if let Some(items) = bucket.remove(&n.id) {
            n.items = items;
        }
    }
    Ok(())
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
    let mut notes: Vec<WatchNote> = rows.iter().map(row_to_note).collect();
    attach_items(pool, &mut notes).await?;
    Ok(notes)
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
    let mut notes: Vec<WatchNote> = rows.iter().map(row_to_note).collect();
    attach_items(pool, &mut notes).await?;
    Ok(notes)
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

    // 跟踪点：先全部校验再写。空串直接丢掉（表单里留了空行是常事，
    // 报错等于逼用户回去删那一行），超过上限则拒绝——悄悄截断会让用户
    // 以为存全了，半年后看到半句话。
    let mut texts: Vec<String> = Vec::new();
    for raw in &input.items {
        let t = clip(raw, MAX_ITEM_TEXT);
        if !t.is_empty() {
            texts.push(t);
        }
    }
    if texts.len() > MAX_ITEMS_PER_NOTE {
        return Err(format!(
            "一轮跟踪最多 {MAX_ITEMS_PER_NOTE} 个点——再多就该进笔记或判据关键词了"
        ));
    }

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

    for (i, t) in texts.iter().enumerate() {
        sqlx::query("INSERT INTO watch_note_items (note_id, seq, text) VALUES (?, ?, ?)")
            .bind(id)
            .bind(i as i64)
            .bind(t)
            .execute(pool)
            .await
            .map_err(|e| format!("写入跟踪点失败：{e}"))?;
    }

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
/// 跟踪点**先**删：它靠 `note_id` 定位，备忘行先没了那条 IN 子查询就查不到
/// 任何行，孤儿点永远留下且不报错。
///
/// # 错误
/// 写入失败
pub async fn delete(pool: &SqlitePool, id: i64) -> Result<(), String> {
    sqlx::query("DELETE FROM watch_note_items WHERE note_id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| format!("删除跟踪点失败：{e}"))?;
    sqlx::query("DELETE FROM watch_notes WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| format!("删除备忘录失败：{e}"))?;
    Ok(())
}

// ─── 跟踪点 ───────────────────────────────────────────────────────────────────

/// 读一个点（不存在返回 `None`）
async fn load_item(pool: &SqlitePool, id: i64) -> Result<Option<WatchItem>, String> {
    let row = sqlx::query(&format!("{ITEM_SELECT_SQL} WHERE i.id = ?"))
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| format!("读取跟踪点失败：{e}"))?;
    Ok(row.as_ref().map(row_to_item))
}

/// 确认点所属的备忘还在、且**没落幕**
///
/// 落幕后整条备忘是历史，点也不该再动——与 `update` 拒绝改已落幕条目同一条口径：
/// 改它等于无声地重写"我当初记的是什么"。要改先 `reopen`。
async fn require_open_note(pool: &SqlitePool, note_id: i64) -> Result<(), String> {
    let status: Option<String> = sqlx::query_scalar("SELECT status FROM watch_notes WHERE id = ?")
        .bind(note_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| format!("读取备忘录失败：{e}"))?;
    match status.as_deref() {
        None => Err("这条备忘录已不存在".into()),
        Some(STATUS_OPEN) => Ok(()),
        Some(_) => Err("已跟完的条目不能改内容，要改先重新打开".into()),
    }
}

/// 给一轮跟踪加一个点
///
/// # 校验
/// 备忘存在且未落幕；点在上限之内；文字非空。`seq` 取当前最大值 +1，
/// 不要求前端算顺序——前端算出来的顺序在并发写入时会撞。
///
/// # 返回
/// 新点 ID
///
/// # 错误
/// 校验失败或写入失败
pub async fn item_add(pool: &SqlitePool, input: NewWatchItem) -> Result<i64, String> {
    require_open_note(pool, input.note_id).await?;
    let text = clip(&input.text, MAX_ITEM_TEXT);
    if text.is_empty() {
        return Err("这个点要跟什么？写一句话".into());
    }

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM watch_note_items WHERE note_id = ?")
        .bind(input.note_id)
        .fetch_one(pool)
        .await
        .map_err(|e| format!("统计跟踪点失败：{e}"))?;
    if count as usize >= MAX_ITEMS_PER_NOTE {
        return Err(format!(
            "一轮跟踪最多 {MAX_ITEMS_PER_NOTE} 个点——再多就该进笔记或判据关键词了"
        ));
    }

    let next_seq: i64 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(seq), -1) + 1 FROM watch_note_items WHERE note_id = ?",
    )
    .bind(input.note_id)
    .fetch_one(pool)
    .await
    .map_err(|e| format!("读取顺序失败：{e}"))?;

    let id: i64 = sqlx::query_scalar(
        "INSERT INTO watch_note_items (note_id, seq, text) VALUES (?, ?, ?) RETURNING id",
    )
    .bind(input.note_id)
    .bind(next_seq)
    .bind(&text)
    .fetch_one(pool)
    .await
    .map_err(|e| format!("新增跟踪点失败：{e}"))?;

    sqlx::query("UPDATE watch_notes SET updated_at = CURRENT_TIMESTAMP WHERE id = ?")
        .bind(input.note_id)
        .execute(pool)
        .await
        .map_err(|e| format!("更新备忘录失败：{e}"))?;
    Ok(id)
}

/// 改一个点：文字 / 结论 / 已看状态（`None` = 不改）
///
/// # 关于 `resolved = Some(false)`
/// 取消已看会**清空结论**。留着会出现"没看过却带着一句结论"的自相矛盾，
/// 与 `reopen` 清空 `resolved_note` 同一条口径。
///
/// # 错误
/// 点不存在、所属备忘已落幕、校验失败或写入失败
pub async fn item_update(pool: &SqlitePool, id: i64, patch: WatchItemPatch) -> Result<(), String> {
    let Some(old) = load_item(pool, id).await? else {
        return Err("这个跟踪点已不存在".into());
    };
    require_open_note(pool, old.note_id).await?;

    let mut sets: Vec<&str> = Vec::new();
    let mut binds: Vec<String> = Vec::new();

    if let Some(t) = patch.text {
        let t = clip(&t, MAX_ITEM_TEXT);
        if t.is_empty() {
            return Err("这个点要跟什么？写一句话".into());
        }
        if t != old.text {
            sets.push("text = ?");
            binds.push(t);
        }
    }
    if let Some(r) = patch.resolved_note {
        let r = clip(&r, MAX_ITEM_RESOLVED);
        if r != old.resolved_note {
            sets.push("resolved_note = ?");
            binds.push(r);
        }
    }

    // 已看状态单独处理：它要动 `resolved_at`，而"取消已看"还要连带清结论
    let mut clear_resolved = false;
    match patch.resolved {
        Some(true) if old.resolved_at.is_none() => {
            sets.push("resolved_at = CURRENT_TIMESTAMP");
        }
        Some(false) if old.resolved_at.is_some() => {
            sets.push("resolved_at = NULL");
            clear_resolved = true;
        }
        _ => {}
    }

    if sets.is_empty() {
        return Ok(());
    }
    if clear_resolved {
        sets.push("resolved_note = ''");
    }
    sets.push("updated_at = CURRENT_TIMESTAMP");

    let sql = format!("UPDATE watch_note_items SET {} WHERE id = ?", sets.join(", "));
    let mut q = sqlx::query(&sql);
    for b in &binds {
        q = q.bind(b);
    }
    q.bind(id)
        .execute(pool)
        .await
        .map_err(|e| format!("更新跟踪点失败：{e}"))?;

    sqlx::query("UPDATE watch_notes SET updated_at = CURRENT_TIMESTAMP WHERE id = ?")
        .bind(old.note_id)
        .execute(pool)
        .await
        .map_err(|e| format!("更新备忘录失败：{e}"))?;
    Ok(())
}

/// 删掉一个点
///
/// 点没有 `dropped` 档："这个点不看了"就是删掉，留一行已死的记录没有意义。
/// 删完把剩下的点重新排 `seq`，避免出现 0,2,3 这种空档
/// ——空档不影响排序，但会让"第几个点"这种话在半年后对不上。
///
/// # 错误
/// 点不存在、所属备忘已落幕或写入失败
pub async fn item_delete(pool: &SqlitePool, id: i64) -> Result<(), String> {
    let Some(old) = load_item(pool, id).await? else {
        return Err("这个跟踪点已不存在".into());
    };
    require_open_note(pool, old.note_id).await?;

    sqlx::query("DELETE FROM watch_note_items WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| format!("删除跟踪点失败：{e}"))?;

    // 重新编号：按原顺序（seq, id）排好后写回 0..n-1
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM watch_note_items WHERE note_id = ? ORDER BY seq ASC, id ASC",
    )
    .bind(old.note_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("读取跟踪点失败：{e}"))?;
    for (i, item_id) in ids.iter().enumerate() {
        sqlx::query("UPDATE watch_note_items SET seq = ? WHERE id = ?")
            .bind(i as i64)
            .bind(item_id)
            .execute(pool)
            .await
            .map_err(|e| format!("重排跟踪点失败：{e}"))?;
    }

    sqlx::query("UPDATE watch_notes SET updated_at = CURRENT_TIMESTAMP WHERE id = ?")
        .bind(old.note_id)
        .execute(pool)
        .await
        .map_err(|e| format!("更新备忘录失败：{e}"))?;
    Ok(())
}

/// 把一个点挂到它升级出来的论点上
///
/// 与备忘级 `link_thesis` 同一条口径：只关联、不改状态、**不自动标已看**——
/// 判断刚立下时还没出结果，点通常还要继续跟。标不标已看由用户自己决定。
///
/// # 错误
/// 点或论点不存在、所属备忘已落幕或写入失败
pub async fn item_link_thesis(
    pool: &SqlitePool,
    id: i64,
    thesis_id: i64,
) -> Result<(), String> {
    let Some(old) = load_item(pool, id).await? else {
        return Err("这个跟踪点已不存在".into());
    };
    require_open_note(pool, old.note_id).await?;

    let exists: Option<i64> = sqlx::query_scalar("SELECT id FROM theses WHERE id = ?")
        .bind(thesis_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| format!("读取论点失败：{e}"))?;
    if exists.is_none() {
        return Err("那条论点已不存在".into());
    }

    sqlx::query(
        "UPDATE watch_note_items SET thesis_id = ?, updated_at = CURRENT_TIMESTAMP WHERE id = ?",
    )
    .bind(thesis_id)
    .bind(id)
    .execute(pool)
    .await
    .map_err(|e| format!("关联论点失败：{e}"))?;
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
            items: Vec::new(),
        }
    }

    /// 建一条带跟踪点的备忘，返回 (备忘 ID, 点 ID 列表)
    async fn note_with_items(pool: &SqlitePool, entity_id: i64, texts: &[&str]) -> (i64, Vec<i64>) {
        let id = create(
            pool,
            NewWatchNote {
                entity_id,
                title: "下季度财报出来看这几件事".into(),
                detail: String::new(),
                due_at: None,
                items: texts.iter().map(|t| t.to_string()).collect(),
            },
        )
        .await
        .unwrap();
        let items = list(pool, None)
            .await
            .unwrap()
            .into_iter()
            .find(|n| n.id == id)
            .map(|n| n.items)
            .unwrap_or_default();
        let ids = items.iter().map(|i| i.id).collect();
        (id, ids)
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
            items: vec![WatchItem {
                id: 7,
                note_id: 1,
                seq: 0,
                text: "毛利率守不守得住".into(),
                resolved_note: String::new(),
                resolved_at: None,
                thesis_id: None,
                created_at: "2026-12-10 00:00:00".into(),
                updated_at: "2026-12-10 00:00:00".into(),
            }],
        };
        let v = serde_json::to_value(&n).unwrap();
        assert_eq!(v["entityId"], 2);
        assert_eq!(v["dueAt"], "2026-12-31");
        assert_eq!(v["overdueDays"], 3);
        assert_eq!(v["items"][0]["noteId"], 1, "点也要 camelCase");
        assert_eq!(v["items"][0]["resolvedAt"], serde_json::Value::Null);
        assert!(v.get("entity_id").is_none(), "不该同时输出 snake_case");
    }

    /// 建备忘时一并写入跟踪点，按输入顺序排 `seq`
    #[tokio::test]
    async fn create_writes_items_in_order() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;
        let (id, ids) = note_with_items(&pool, eid, &["毛利率", "出货量", "海外占比"]).await;
        assert_eq!(ids.len(), 3);

        let note = load(&pool, id).await.unwrap().unwrap();
        assert_eq!(
            note.items.iter().map(|i| i.text.as_str()).collect::<Vec<_>>(),
            vec!["毛利率", "出货量", "海外占比"],
            "顺序必须与输入一致"
        );
        assert_eq!(
            note.items.iter().map(|i| i.seq).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        assert!(note.items.iter().all(|i| i.resolved_at.is_none()));
    }

    /// 表单里留了空行不该报错，空行直接丢掉
    #[tokio::test]
    async fn create_drops_blank_items() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;
        let id = create(
            &pool,
            NewWatchNote {
                entity_id: eid,
                title: "看几件事".into(),
                detail: String::new(),
                due_at: None,
                items: vec!["  ".into(), "毛利率".into(), String::new()],
            },
        )
        .await
        .expect("空行不该让整条建不出来");
        let note = load(&pool, id).await.unwrap().unwrap();
        assert_eq!(note.items.len(), 1);
        assert_eq!(note.items[0].text, "毛利率");
    }

    /// 没有点的备忘返回空数组而不是 null——前端按 length 决定渲染什么
    #[tokio::test]
    async fn note_without_items_yields_empty_vec() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;
        let id = create(&pool, new_note(eid, "等新厂投产", None)).await.unwrap();
        let note = load(&pool, id).await.unwrap().unwrap();
        assert!(note.items.is_empty());
        let v = serde_json::to_value(&note).unwrap();
        assert!(v["items"].is_array(), "必须是数组，不能是 null");
    }

    /// 标已看 / 取消已看：取消时结论必须一起清掉
    #[tokio::test]
    async fn item_resolve_toggles_and_clears_note() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;
        let (_, ids) = note_with_items(&pool, eid, &["毛利率"]).await;
        let item_id = ids[0];

        item_update(
            &pool,
            item_id,
            WatchItemPatch {
                resolved: Some(true),
                resolved_note: Some("守住了".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let item = load_item(&pool, item_id).await.unwrap().unwrap();
        assert!(item.resolved_at.is_some(), "标已看要落时间");
        assert_eq!(item.resolved_note, "守住了");

        item_update(&pool, item_id, WatchItemPatch { resolved: Some(false), ..Default::default() })
            .await
            .unwrap();
        let item = load_item(&pool, item_id).await.unwrap().unwrap();
        assert!(item.resolved_at.is_none(), "取消已看要清时间");
        assert_eq!(
            item.resolved_note, "",
            "取消已看必须清结论：留着会出现「没看过却带着一句结论」"
        );
    }

    /// 点级已看不等于备忘落幕：备忘仍是 open
    #[tokio::test]
    async fn resolving_items_does_not_close_note() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;
        let (id, ids) = note_with_items(&pool, eid, &["甲", "乙"]).await;
        for item_id in &ids {
            item_update(&pool, *item_id, WatchItemPatch { resolved: Some(true), ..Default::default() })
                .await
                .unwrap();
        }
        let note = load(&pool, id).await.unwrap().unwrap();
        assert_eq!(note.status, STATUS_OPEN, "点全看完了也不该自动落幕");
        assert!(note.items.iter().all(|i| i.resolved_at.is_some()));
    }

    /// 删一个点后剩下的重新编号，不留空档
    #[tokio::test]
    async fn item_delete_resequences() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;
        let (id, ids) = note_with_items(&pool, eid, &["甲", "乙", "丙"]).await;

        item_delete(&pool, ids[0]).await.unwrap();
        let note = load(&pool, id).await.unwrap().unwrap();
        assert_eq!(
            note.items.iter().map(|i| i.text.as_str()).collect::<Vec<_>>(),
            vec!["乙", "丙"]
        );
        assert_eq!(
            note.items.iter().map(|i| i.seq).collect::<Vec<_>>(),
            vec![0, 1],
            "删中间的点也要重排，不能留 0,2 这种空档"
        );
    }

    /// 点级升级成论点：三个点各升各的，互不牵连
    #[tokio::test]
    async fn items_link_theses_independently() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;
        let (note_id, ids) = note_with_items(&pool, eid, &["甲", "乙"]).await;

        let t1: i64 = sqlx::query_scalar(
            "INSERT INTO theses (statement, entity_id) VALUES ('判断甲', ?) RETURNING id",
        )
        .bind(eid)
        .fetch_one(&pool)
        .await
        .unwrap();

        item_link_thesis(&pool, ids[0], t1).await.unwrap();

        let note = load(&pool, note_id).await.unwrap().unwrap();
        assert_eq!(note.items[0].thesis_id, Some(t1));
        assert_eq!(note.items[1].thesis_id, None, "另一个点不该被牵连");
        assert_eq!(
            note.thesis_id, None,
            "点级升级不写备忘级 thesis_id：那是「整条就是一个观点」的旧路径"
        );
        assert!(
            note.items[0].resolved_at.is_none(),
            "升级不该顺手标已看：判断刚立下时还没出结果"
        );
        assert!(item_link_thesis(&pool, ids[1], 9999).await.is_err());
    }

    /// 落幕后点也冻结；重开后可改
    #[tokio::test]
    async fn items_frozen_while_note_closed() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;
        let (note_id, ids) = note_with_items(&pool, eid, &["甲"]).await;

        close(
            &pool,
            CloseInput { id: note_id, status: "done".into(), resolved_note: "看完了".into() },
        )
        .await
        .unwrap();

        assert!(
            item_update(&pool, ids[0], WatchItemPatch { text: Some("偷偷改".into()), ..Default::default() })
                .await
                .is_err(),
            "已落幕的条目不能改内容"
        );
        assert!(
            item_add(&pool, NewWatchItem { note_id, text: "补一个".into() }).await.is_err(),
            "已落幕的条目不能再加点"
        );
        assert!(item_delete(&pool, ids[0]).await.is_err());

        reopen(&pool, note_id).await.unwrap();
        item_update(&pool, ids[0], WatchItemPatch { text: Some("改回来了".into()), ..Default::default() })
            .await
            .expect("重开后应该能改");
    }

    /// 删备忘连带删点；别的备忘的点不受影响
    #[tokio::test]
    async fn delete_note_removes_its_items_only() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;
        let (keep, _) = note_with_items(&pool, eid, &["留着"]).await;
        let (drop_id, _) = note_with_items(&pool, eid, &["甲", "乙"]).await;

        delete(&pool, drop_id).await.unwrap();

        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM watch_note_items")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(left, 1, "删一条备忘只该带走它自己的点");
        let kept = load(&pool, keep).await.unwrap().unwrap();
        assert_eq!(kept.items.len(), 1);
        assert_eq!(kept.items[0].text, "留着");
    }

    /// 点数上限：超了要拒绝，不能悄悄截断
    #[tokio::test]
    async fn item_count_is_capped() {
        let pool = test_pool().await;
        let eid = seed_entity(&pool, "宁德时代").await;
        let texts: Vec<String> = (0..MAX_ITEMS_PER_NOTE).map(|i| format!("点 {i}")).collect();
        let id = create(
            &pool,
            NewWatchNote {
                entity_id: eid,
                title: "看很多事".into(),
                detail: String::new(),
                due_at: None,
                items: texts,
            },
        )
        .await
        .expect("正好到上限要放行");
        assert_eq!(load(&pool, id).await.unwrap().unwrap().items.len(), MAX_ITEMS_PER_NOTE);

        assert!(
            item_add(&pool, NewWatchItem { note_id: id, text: "多一个".into() }).await.is_err(),
            "超过上限要拒绝"
        );
        assert!(
            create(
                &pool,
                NewWatchNote {
                    entity_id: eid,
                    title: "一次给太多".into(),
                    detail: String::new(),
                    due_at: None,
                    items: (0..MAX_ITEMS_PER_NOTE + 1).map(|i| format!("点 {i}")).collect(),
                },
            )
            .await
            .is_err(),
            "建的时候超限也要拒绝"
        );
    }
}
