//! 主题层（模块 6）
//!
//! # 为什么需要主题
//! 现有的唯一整理单元是实体（公司 / 人物 / 产品）。行业研究的核心对象却常是
//! **跨实体主题**：固态电池、低空经济、关税、AI 资本开支。一个主题现在散在
//! N 个实体里，只能靠人肉拼——「上周固态电池有什么进展」这种问题，实体视图
//! 答不了，因为答案分散在宁德时代、丰田、清陶能源几条事件里。
//!
//! # 与行业的分工（两者不合并）
//! - **行业**是分类维度：少而稳定，挂在订阅源上，用于「今天各行业来了多少条」。
//! - **主题**是研究对象：可增可归档，挂在文章上，用于「这个题目最近发生了什么」。
//!
//! 一个主题可选归属一个行业（展示与筛选用），但行业不强制有主题，主题也能跨行业。
//!
//! # 归属只在文章级
//! 见 `db.rs` 里 `article_topics` 的注释：不建 `event_topics`，事件按文章继承。
//!
//! # 谁在写归属
//! - `ai`：抽取时由模型从**既有清单**里选（见 `research::extract`），重新抽取会整批替换。
//! - `manual`：用户手标，永不被 AI 覆盖。
//!
//! # 为什么模型不能新建主题
//! 让模型自由命名，同一件事会分裂成「固态电池 / 固态锂电池 / 全固态电池」三个主题，
//! 和实体别名分裂是同一类病。新主题只由人（或 Agent 提案 + 人确认）创建。

use serde::Serialize;
use sqlx::SqlitePool;

/// 主题名长度上限（字符数）
pub const NAME_MAX: usize = 30;
/// 主题定义长度上限（字符数）
pub const DEFINITION_MAX: usize = 200;
/// 注入抽取提示词的主题条数上限
///
/// 不是"库里有几个就注入几个"：主题会越攒越多，无上限注入等于每篇文章都付一次
/// 全量清单的 token。40 条约 600 token，实测够覆盖近期活跃主题；超出的靠
/// `updated_at` 排后面自然落选——不活跃的主题本来也不该抢归属。
pub const PROMPT_LIMIT: i64 = 40;

/// 主题行（带统计字段，列表界面直接用）
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct TopicRow {
    pub id: i64,
    pub name: String,
    /// 一句话边界（哪些算、哪些不算）
    pub definition: String,
    pub industry_id: Option<i64>,
    pub industry_name: Option<String>,
    /// active / archived
    pub status: String,
    /// 归属到该主题的文章数
    pub article_count: i64,
    /// 近 30 天事件数（按文章归属推出）
    pub event_count_30d: i64,
    pub created_at: String,
    pub updated_at: String,
}

/// 注入提示词用的主题简要信息
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct TopicRef {
    pub id: i64,
    pub name: String,
    pub definition: String,
}

/// 主题详情里的论点摘要
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct TopicThesisBrief {
    pub id: i64,
    pub statement: String,
    pub status: String,
    pub confidence: i64,
    pub updated_at: String,
}

/// 主题详情里的文章条目
///
/// 只要够点开原文的几个字段。不返回正文/摘要：主题详情是"看题目在哪几篇里出现"，
/// 一屏塞进几篇全文的摘要会让事件段被推到看不见的地方。
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct TopicArticleBrief {
    pub id: i64,
    pub title: String,
    pub link: String,
    /// 自填来源优先、订阅源名兜底（与列表/正文头同一口径）
    pub source_name: String,
    pub published_at: String,
    /// ai / manual——让人知道这条归属是模型标的还是自己勾的
    pub source: String,
}

/// 主题详情：一个主题能看到的三段
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TopicDigest {
    pub topic: TopicRow,
    /// 窗口内的事件（按文章归属推出，已按实体名与日期排序）
    pub events: Vec<crate::db::EventWithContext>,
    /// 关联论点（由证据链反查：证据指向该主题下任意文章 / 事件 / 高亮）
    pub theses: Vec<TopicThesisBrief>,
    /// 归属到该主题的文章（按发布时间倒序，上限见 [`ARTICLES_LIMIT`]）
    pub articles: Vec<TopicArticleBrief>,
}

/// 主题详情里最多带出的文章数
///
/// 主题是"持续跟踪的问题"，文章会越攒越多；全量返回会让详情接口随时间线性变重，
/// 而界面上能用的只是"最近几篇"。更早的走时间线筛选，不在这里翻。
pub const ARTICLES_LIMIT: i64 = 30;

/// 全部主题（含统计），停用的按需带出
///
/// 排序：active 在前，再按近 30 天事件数降序——主题列表的读法是"哪个题目最近有动静"，
/// 按创建时间排会让刚建的空主题压住正在发酵的。
///
/// # 参数
/// * `pool` - 数据库连接池
/// * `include_archived` - 是否带出已归档主题（详情页回看历史时需要）
///
/// # 错误
/// 数据库查询失败时返回错误信息
pub async fn list(pool: &SqlitePool, include_archived: bool) -> Result<Vec<TopicRow>, String> {
    let where_clause = if include_archived {
        ""
    } else {
        "WHERE t.status = 'active'"
    };
    let sql = format!(
        r#"
        SELECT t.id, t.name, t.definition, t.industry_id,
               i.name AS industry_name, t.status,
               (SELECT COUNT(*) FROM article_topics at WHERE at.topic_id = t.id) AS article_count,
               (SELECT COUNT(*) FROM research_events r
                  JOIN article_topics at ON at.article_id = r.article_id
                 WHERE at.topic_id = t.id
                   AND r.created_at >= datetime('now', '-30 days')) AS event_count_30d,
               t.created_at, t.updated_at
        FROM topics t
        LEFT JOIN industries i ON i.id = t.industry_id
        {where_clause}
        ORDER BY CASE t.status WHEN 'active' THEN 0 ELSE 1 END ASC,
                 event_count_30d DESC, t.id ASC
        "#
    );
    sqlx::query_as::<_, TopicRow>(&sql)
        .fetch_all(pool)
        .await
        .map_err(|e| format!("读取主题列表失败：{e}"))
}

/// 按 id 取单个主题（不存在时报错）
pub async fn get(pool: &SqlitePool, id: i64) -> Result<TopicRow, String> {
    let rows = sqlx::query_as::<_, TopicRow>(
        r#"
        SELECT t.id, t.name, t.definition, t.industry_id,
               i.name AS industry_name, t.status,
               (SELECT COUNT(*) FROM article_topics at WHERE at.topic_id = t.id) AS article_count,
               (SELECT COUNT(*) FROM research_events r
                  JOIN article_topics at ON at.article_id = r.article_id
                 WHERE at.topic_id = t.id
                   AND r.created_at >= datetime('now', '-30 days')) AS event_count_30d,
               t.created_at, t.updated_at
        FROM topics t
        LEFT JOIN industries i ON i.id = t.industry_id
        WHERE t.id = ?
        "#,
    )
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("读取主题失败：{e}"))?
    .ok_or_else(|| "主题不存在".to_string())?;
    Ok(rows)
}

/// 校验名称与定义（创建与修改共用）
fn validate(name: &str, definition: &str) -> Result<(String, String), String> {
    let name = name.trim();
    let definition = definition.trim();
    if name.is_empty() {
        return Err("主题名不能为空".to_string());
    }
    if name.chars().count() > NAME_MAX {
        return Err(format!("主题名过长（上限 {NAME_MAX} 字）"));
    }
    if definition.chars().count() > DEFINITION_MAX {
        return Err(format!("定义过长（上限 {DEFINITION_MAX} 字）"));
    }
    // 定义不强制必填：一个名字足够清楚的题目（「关税」）写不出边界也不必卡住创建，
    // 但界面会提示「写清边界能显著减少模型归错」——那是引导，不是闸门。
    Ok((name.to_string(), definition.to_string()))
}

/// 校验行业 id 是否存在（None 表示不归属任何行业）
async fn check_industry(pool: &SqlitePool, industry_id: Option<i64>) -> Result<(), String> {
    let Some(id) = industry_id else { return Ok(()) };
    let exists: Option<i64> = sqlx::query_scalar("SELECT id FROM industries WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| format!("校验行业失败：{e}"))?;
    if exists.is_none() {
        return Err("所选行业不存在".to_string());
    }
    Ok(())
}

/// 新建主题
///
/// # 参数
/// * `name` - 主题名（去空白后必填，≤ 30 字，全局唯一）
/// * `definition` - 一句话边界（可空，≤ 200 字）
/// * `industry_id` - 可选归属行业
///
/// # 返回值
/// 新主题 id
///
/// # 错误
/// 参数非法、重名、行业不存在或写入失败时返回错误信息
pub async fn create(
    pool: &SqlitePool,
    name: &str,
    definition: &str,
    industry_id: Option<i64>,
) -> Result<i64, String> {
    let (name, definition) = validate(name, definition)?;
    check_industry(pool, industry_id).await?;
    let res = sqlx::query(
        "INSERT INTO topics (name, definition, industry_id) VALUES (?, ?, ?)",
    )
    .bind(&name)
    .bind(&definition)
    .bind(industry_id)
    .execute(pool)
    .await;
    match res {
        Ok(r) => Ok(r.last_insert_rowid()),
        // 重名是最常见的失败，单独给一句人话；其余错误原样带出
        Err(e) if e.to_string().contains("UNIQUE") => {
            Err(format!("已有同名主题：{name}"))
        }
        Err(e) => Err(format!("创建主题失败：{e}")),
    }
}

/// 修改主题（名称 / 定义 / 归属行业）
///
/// 改名不重建主题：主题 id 不变，文章归属与论点关联自动跟着走。
///
/// # 错误
/// 主题不存在、参数非法或重名时返回错误信息
pub async fn update(
    pool: &SqlitePool,
    id: i64,
    name: &str,
    definition: &str,
    industry_id: Option<i64>,
) -> Result<(), String> {
    let (name, definition) = validate(name, definition)?;
    check_industry(pool, industry_id).await?;
    let res = sqlx::query(
        "UPDATE topics SET name = ?, definition = ?, industry_id = ?, \
                updated_at = CURRENT_TIMESTAMP WHERE id = ?",
    )
    .bind(&name)
    .bind(&definition)
    .bind(industry_id)
    .bind(id)
    .execute(pool)
    .await;
    match res {
        Ok(r) if r.rows_affected() == 0 => Err("主题不存在".to_string()),
        Ok(_) => Ok(()),
        Err(e) if e.to_string().contains("UNIQUE") => Err(format!("已有同名主题：{name}")),
        Err(e) => Err(format!("修改主题失败：{e}")),
    }
}

/// 归档 / 恢复主题
///
/// 归档是**状态**而不是删除：历史归属留在文章上，时间线筛选默认不列它，
/// 详情页仍能回看。恢复就是把状态改回 active。
///
/// # 参数
/// * `status` - 只接受 `active` / `archived`
pub async fn set_status(pool: &SqlitePool, id: i64, status: &str) -> Result<(), String> {
    if status != "active" && status != "archived" {
        return Err("状态只能是 active 或 archived".to_string());
    }
    let res = sqlx::query("UPDATE topics SET status = ?, updated_at = CURRENT_TIMESTAMP WHERE id = ?")
        .bind(status)
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| format!("更新主题状态失败：{e}"))?;
    if res.rows_affected() == 0 {
        return Err("主题不存在".to_string());
    }
    Ok(())
}

/// 删除主题（仅当没有人挂上去）
///
/// 有归属时拒绝而不是级联删：主题行本身不值钱，值钱的是"这篇文章属于它"这件事。
/// 真要删就得先看那些文章，所以把解除关联的动作交回用户。
pub async fn delete(pool: &SqlitePool, id: i64) -> Result<(), String> {
    let used: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM article_topics WHERE topic_id = ?")
        .bind(id)
        .fetch_one(pool)
        .await
        .map_err(|e| format!("统计主题归属失败：{e}"))?;
    if used > 0 {
        return Err(format!("该主题下还有 {used} 篇文章，先移除归属再删除"));
    }
    let res = sqlx::query("DELETE FROM topics WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| format!("删除主题失败：{e}"))?;
    if res.rows_affected() == 0 {
        return Err("主题不存在".to_string());
    }
    Ok(())
}

/// 手动标记 / 取消标记一篇文章的主题
///
/// 手标优先于 AI：同一条归属若已有 `manual` 行，AI 重新抽取不会覆盖它
/// （见 [`attach_ai`] 只清 `source='ai'` 的行）。
///
/// # 参数
/// * `topic_ids` - 目标主题集合（整体覆盖式：不在其中的手动归属会被移除）
pub async fn set_manual(pool: &SqlitePool, article_id: i64, topic_ids: &[i64]) -> Result<(), String> {
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM article_topics WHERE article_id = ? AND source = 'manual'")
        .bind(article_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("清除手动归属失败：{e}"))?;
    for tid in topic_ids {
        sqlx::query(
            "INSERT OR IGNORE INTO article_topics (article_id, topic_id, source) \
             VALUES (?, ?, 'manual')",
        )
        .bind(article_id)
        .bind(tid)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("写入手动归属失败：{e}"))?;
    }
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(())
}

/// 写入 AI 判定的文章归属（整批替换 AI 行，保留手动行）
///
/// 重新抽取时若只增不删，模型这次没选的主题会永远留着——旧判定成了不可撤销的
/// 历史。故先清 `source='ai'` 再写；用户手标的不受影响。
///
/// # 参数
/// * `topic_ids` - 模型选中并经库内清单校验过的主题 id（空集表示这篇文章不属于任何主题）
///
/// # 返回值
/// 实际写入的条数
pub async fn attach_ai(pool: &SqlitePool, article_id: i64, topic_ids: &[i64]) -> Result<usize, String> {
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM article_topics WHERE article_id = ? AND source = 'ai'")
        .bind(article_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("清除旧归属失败：{e}"))?;
    let mut n = 0usize;
    for tid in topic_ids {
        let r = sqlx::query(
            "INSERT OR IGNORE INTO article_topics (article_id, topic_id, source) VALUES (?, ?, 'ai')",
        )
        .bind(article_id)
        .bind(tid)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("写入归属失败：{e}"))?;
        n += r.rows_affected() as usize;
    }
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(n)
}

/// 把模型给出的主题名解析成 id（只认清单内的名字）
///
/// 这是**唯一**的准入闸：模型输出里出现清单外的名字直接丢弃，不入库。
/// 丢掉而不是新建——新建会让模型每次抽取都顺手扩一个同义主题，
/// 三个月后主题列表里全是「固态电池 / 固态锂电池 / 全固态电池」。
///
/// # 参数
/// * `names` - 模型输出的主题名（原样，可能带空白或大小写差异）
///
/// # 返回值
/// 命中的主题 id（去重、保序）；一个都没命中时为空
pub async fn resolve_names(pool: &SqlitePool, names: &[String]) -> Result<Vec<i64>, String> {
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let rows = sqlx::query_as::<_, TopicRef>(
        "SELECT id, name, definition FROM topics WHERE status = 'active'",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| format!("读取主题清单失败：{e}"))?;
    let mut out: Vec<i64> = Vec::new();
    for raw in names {
        let want = raw.trim();
        if want.is_empty() {
            continue;
        }
        // 精确匹配优先；中文没有大小写问题，但英文主题名（"AI capex"）会带大小写抖动，
        // 故再做一次忽略大小写的兜底匹配
        let hit = rows
            .iter()
            .find(|r| r.name == want)
            .or_else(|| rows.iter().find(|r| r.name.eq_ignore_ascii_case(want)));
        if let Some(t) = hit {
            if !out.contains(&t.id) {
                out.push(t.id);
            }
        }
    }
    Ok(out)
}

/// 按名称查单个主题（含已归档）
///
/// 与 [`resolve_names`] 的差别在范围：那个只认 active（抽取归属只该落到活跃主题上），
/// 这个把归档的也算进来。原因是 `topics.name` 有唯一约束——拿一个已归档的名字去
/// 创建必然失败，而那句 UNIQUE 报错对模型没有任何指导价值。这里把 status 一并返回，
/// 调用方才能给出「已有同名主题（已归档），先恢复它」这种可执行的话。
///
/// # 返回值
/// 命中时返回（主题 id，status）；没有同名主题时返回 None
pub async fn find_by_name(
    pool: &SqlitePool,
    name: &str,
) -> Result<Option<(i64, String)>, String> {
    let want = name.trim();
    if want.is_empty() {
        return Ok(None);
    }
    let rows: Vec<(i64, String, String)> = sqlx::query_as("SELECT id, name, status FROM topics")
        .fetch_all(pool)
        .await
        .map_err(|e| format!("读取主题清单失败：{e}"))?;
    // 与 resolve_names 同一套匹配规则：精确优先，再忽略英文大小写兜底
    let hit = rows
        .iter()
        .find(|(_, n, _)| n == want)
        .or_else(|| rows.iter().find(|(_, n, _)| n.eq_ignore_ascii_case(want)));
    Ok(hit.map(|(id, _, status)| (*id, status.clone())))
}

/// 取注入提示词用的主题清单（只取 active，按最近更新排）
///
/// 按 `updated_at` 而不是 `event_count`：提示词的目的是压住同义扩张，
/// 最近被提起、刚被改过定义的主题更可能出现在今天的文章里。
pub async fn prompt_refs(pool: &SqlitePool) -> Result<Vec<TopicRef>, String> {
    sqlx::query_as::<_, TopicRef>(
        "SELECT id, name, definition FROM topics \
         WHERE status = 'active' ORDER BY updated_at DESC, id DESC LIMIT ?",
    )
    .bind(PROMPT_LIMIT)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("读取主题清单失败：{e}"))
}

/// 渲染提示词里的「已有主题」段落
///
/// 空清单时返回空串：一个空的候选集合只会诱导模型自己编名字，那正是本模块
/// 最想避免的事。
///
/// # 参数
/// * `refs` - 主题清单（可为空）
///
/// # 返回值
/// 以换行开头的段落，可直接拼进提示词；清单为空时为空串
pub fn render_prompt_block(refs: &[TopicRef]) -> String {
    if refs.is_empty() {
        return String::new();
    }
    let lines = refs
        .iter()
        .map(|t| {
            let definition = t.definition.trim();
            if definition.is_empty() {
                format!("- {}", t.name)
            } else {
                // 定义截断到 60 字：提示词里它只是"边界提示"，完整定义去库里看
                let short: String = definition.chars().take(60).collect();
                format!("- {}：{}", t.name, short)
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "\n已有主题清单（只能从这里选，**不得新建**）：\n{lines}\n"
    )
}

/// 主题详情：事件 + 关联论点 + 统计
///
/// # 参数
/// * `id` - 主题 id
/// * `days` - 事件窗口天数（0 表示全部）
///
/// # 返回值
/// 主题行 + 窗口内事件 + 关联论点
///
/// # 错误
/// 主题不存在或查询失败时返回错误信息
pub async fn digest(pool: &SqlitePool, id: i64, days: i64) -> Result<TopicDigest, String> {
    let topic = get(pool, id).await?;

    // 事件：复用时间线那条统一查询，再按「该主题下的文章」过滤。
    // 事件量级是百级，一次全量取回再在内存里筛，比为可选条件拼两份 SQL 简单，
    // 也不会让 topic 条件破坏原查询的索引路径。
    let arts = article_ids(pool, id).await?;
    let mut events = crate::db::ResearchEvent::list_with_context(pool, days, None, None, None).await?;
    events.retain(|e| arts.contains(&e.article_id));

    // 关联论点：三条证据路径（文章 / 事件 / 高亮）任一指向该主题下的文章即算。
    // 不给 theses 加 topic_id 字段：论点与主题的关系本来就是"证据落在哪个题目里"，
    // 存一份就是第二份真相，改证据时必然不同步。
    let theses = sqlx::query_as::<_, TopicThesisBrief>(
        r#"
        SELECT DISTINCT t.id, t.statement, t.status, t.confidence, t.updated_at
        FROM theses t
        JOIN thesis_evidence ev ON ev.thesis_id = t.id
        WHERE (ev.kind = 'article'
               AND ev.ref_id IN (SELECT article_id FROM article_topics WHERE topic_id = ?))
           OR (ev.kind = 'event'
               AND ev.ref_id IN (SELECT r.id FROM research_events r
                                   JOIN article_topics at ON at.article_id = r.article_id
                                  WHERE at.topic_id = ?))
           OR (ev.kind = 'highlight'
               AND ev.ref_id IN (SELECT h.id FROM highlights h
                                   JOIN article_topics at ON at.article_id = h.article_id
                                  WHERE at.topic_id = ?))
        ORDER BY t.updated_at DESC, t.id DESC
        LIMIT 20
        "#,
    )
    .bind(id)
    .bind(id)
    .bind(id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("读取关联论点失败：{e}"))?;

    let articles = sqlx::query_as::<_, TopicArticleBrief>(
        r#"
        SELECT a.id, a.title, a.link,
               COALESCE(NULLIF(a.source_name, ''), NULLIF(f.name, ''), '') AS source_name,
               COALESCE(a.published_at, '') AS published_at,
               at.source
        FROM article_topics at
        JOIN articles a ON a.id = at.article_id
        LEFT JOIN feeds f ON f.id = a.feed_id
        WHERE at.topic_id = ?
        ORDER BY a.published_at DESC, a.id DESC
        LIMIT ?
        "#,
    )
    .bind(id)
    .bind(ARTICLES_LIMIT)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("读取主题文章失败：{e}"))?;

    Ok(TopicDigest {
        topic,
        events,
        theses,
        articles,
    })
}

/// 取一篇文章的主题 id 集合（前端详情 / 手动编辑回显用）
pub async fn topics_of_article(pool: &SqlitePool, article_id: i64) -> Result<Vec<i64>, String> {
    sqlx::query_scalar("SELECT topic_id FROM article_topics WHERE article_id = ? ORDER BY topic_id")
        .bind(article_id)
        .fetch_all(pool)
        .await
        .map_err(|e| format!("读取文章主题失败：{e}"))
}

/// 按主题 id 取文章 id 集合（时间线筛选、主题详情与 Agent 工具共用）
pub async fn article_ids(pool: &SqlitePool, id: i64) -> Result<Vec<i64>, String> {
    sqlx::query_scalar("SELECT article_id FROM article_topics WHERE topic_id = ? ORDER BY article_id")
        .bind(id)
        .fetch_all(pool)
        .await
        .map_err(|e| format!("读取主题文章失败：{e}"))
}

// ─── 测试 ──────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    /// 建内存库（全量建表，含行业种子），再插一个订阅源 + 两篇文章供归属用
    async fn setup() -> (SqlitePool, i64, i64) {
        let pool = SqlitePool::connect("sqlite::memory:")
            .await
            .expect("建内存库失败");
        crate::db::create_tables(&pool).await.expect("建表失败");
        sqlx::query("INSERT INTO feeds (name, url) VALUES ('测试源', 'https://e.com/f')")
            .execute(&pool)
            .await
            .expect("插订阅源失败");
        let feed_id: i64 = sqlx::query_scalar("SELECT id FROM feeds WHERE url = 'https://e.com/f'")
            .fetch_one(&pool)
            .await
            .expect("读订阅源失败");
        let mut ids = Vec::new();
        for (i, title) in ["固态电池量产进展", "关税调整影响"].iter().enumerate() {
            let id: i64 = sqlx::query_scalar(
                "INSERT INTO articles (feed_id, guid, link, title, published_at) \
                 VALUES (?, ?, ?, ?, '2026-12-01T00:00:00+00:00') RETURNING id",
            )
            .bind(feed_id)
            .bind(format!("g{i}"))
            .bind(format!("https://e.com/a{i}"))
            .bind(*title)
            .fetch_one(&pool)
            .await
            .expect("插文章失败");
            ids.push(id);
        }
        (pool, ids[0], ids[1])
    }

    #[tokio::test]
    async fn create_rejects_empty_and_duplicate_name() {
        let (pool, _, _) = setup().await;
        assert!(create(&pool, "  ", "", None).await.is_err(), "空名应拒绝");
        let id = create(&pool, "固态电池", "电解质与量产线相关", None)
            .await
            .expect("创建失败");
        assert!(id > 0);
        // 重名给的是人话，不是 SQL 原文
        let err = create(&pool, "固态电池", "", None).await.unwrap_err();
        assert!(err.contains("已有同名主题"), "重名提示不对：{err}");
        let long = "主".repeat(NAME_MAX + 1);
        assert!(create(&pool, &long, "", None).await.is_err(), "超长应拒绝");
    }

    #[tokio::test]
    async fn archived_hidden_by_default_and_restorable() {
        let (pool, _, _) = setup().await;
        let id = create(&pool, "低空经济", "", None).await.expect("创建失败");
        set_status(&pool, id, "archived").await.expect("归档失败");
        assert!(
            list(&pool, false).await.expect("列表失败").is_empty(),
            "归档后默认列表应为空"
        );
        let all = list(&pool, true).await.expect("列表失败");
        assert_eq!(all.len(), 1, "带归档时应看到 1 条");
        assert_eq!(all[0].status, "archived");
        assert!(set_status(&pool, id, "deleted").await.is_err());
        set_status(&pool, id, "active").await.expect("恢复失败");
        assert_eq!(list(&pool, false).await.expect("列表失败").len(), 1);
    }

    #[tokio::test]
    async fn delete_refused_while_articles_attached() {
        let (pool, a1, _) = setup().await;
        let id = create(&pool, "关税", "", None).await.expect("创建失败");
        attach_ai(&pool, a1, &[id]).await.expect("归属失败");
        let err = delete(&pool, id).await.unwrap_err();
        assert!(err.contains("先移除归属"), "拒绝理由应可操作：{err}");
        // 手动清空只清 manual 行，AI 行还在——仍不能删，这正是设计意图
        set_manual(&pool, a1, &[]).await.expect("清空失败");
        assert!(delete(&pool, id).await.is_err(), "AI 归属仍在，不该删掉");
        sqlx::query("DELETE FROM article_topics WHERE article_id = ?")
            .bind(a1)
            .execute(&pool)
            .await
            .expect("清表失败");
        delete(&pool, id).await.expect("无归属后应能删");
    }

    #[tokio::test]
    async fn resolve_names_only_accepts_known_topics() {
        let (pool, _, _) = setup().await;
        let id = create(&pool, "固态电池", "", None).await.expect("创建失败");
        let got = resolve_names(
            &pool,
            &[
                "固态电池".to_string(),
                "  固态电池 ".to_string(),
                "全固态电池".to_string(),
                String::new(),
            ],
        )
        .await
        .expect("解析失败");
        assert_eq!(got, vec![id], "只认清单内的名字且去重");
        set_status(&pool, id, "archived").await.expect("归档失败");
        assert!(
            resolve_names(&pool, &["固态电池".to_string()])
                .await
                .expect("解析失败")
                .is_empty(),
            "归档主题不该再被选中"
        );
    }

    #[tokio::test]
    async fn attach_ai_replaces_ai_rows_but_keeps_manual() {
        let (pool, a1, _) = setup().await;
        let t1 = create(&pool, "固态电池", "", None).await.expect("创建失败");
        let t2 = create(&pool, "低空经济", "", None).await.expect("创建失败");
        set_manual(&pool, a1, &[t1]).await.expect("手标失败");
        attach_ai(&pool, a1, &[t2]).await.expect("AI 归属失败");
        let mut got = topics_of_article(&pool, a1).await.expect("读取失败");
        got.sort();
        let mut want = vec![t1, t2];
        want.sort();
        assert_eq!(got, want, "手标与 AI 归属应共存");
        attach_ai(&pool, a1, &[]).await.expect("重写失败");
        assert_eq!(
            topics_of_article(&pool, a1).await.expect("读取失败"),
            vec![t1],
            "AI 行被替换，手标行必须留下"
        );
    }

    #[tokio::test]
    async fn digest_collects_events_and_related_theses() {
        let (pool, a1, a2) = setup().await;
        let tid = create(&pool, "固态电池", "", None).await.expect("创建失败");
        attach_ai(&pool, a1, &[tid]).await.expect("归属失败");
        // a1 上一篇事件；a2 未归属，其事件不该出现在该主题详情里。
        // 实体只插一条：`entities` 有 (name, entity_type) 唯一约束，循环里重复插会撞。
        let eid: i64 = sqlx::query_scalar("INSERT INTO entities (name) VALUES ('宁德时代') RETURNING id")
            .fetch_one(&pool)
            .await
            .expect("插实体失败");
        for (aid, fact) in [(a1, "固态电池中试线投产"), (a2, "某关税调整")] {
            sqlx::query(
                "INSERT INTO research_events (article_id, entity_id, event_type, event_date, fact, evidence) \
                 VALUES (?, ?, 'product', '2026-12-01', ?, ?)",
            )
            .bind(aid)
            .bind(eid)
            .bind(fact)
            .bind(fact)
            .execute(&pool)
            .await
            .expect("插事件失败");
        }
        let thesis_id: i64 = sqlx::query_scalar(
            "INSERT INTO theses (statement, entity_id, confidence) VALUES ('固态电池 2027 年量产', ?, 3) RETURNING id",
        )
        .bind(eid)
        .fetch_one(&pool)
        .await
        .expect("插论点失败");
        sqlx::query(
            "INSERT INTO thesis_evidence (thesis_id, kind, ref_id, stance) VALUES (?, 'article', ?, 'support')",
        )
        .bind(thesis_id)
        .bind(a1)
        .execute(&pool)
        .await
        .expect("插证据失败");

        let d = digest(&pool, tid, 0).await.expect("详情失败");
        assert_eq!(d.topic.id, tid);
        assert_eq!(d.events.len(), 1, "只该带出本主题文章下的事件");
        assert_eq!(d.events[0].fact, "固态电池中试线投产");
        assert_eq!(d.theses.len(), 1, "证据指向本主题文章，应反查到论点");
        assert_eq!(d.theses[0].statement, "固态电池 2027 年量产");
        // 文章数走 TopicRow 的统计字段，不再单留一个只给测试用的函数
        assert_eq!(d.topic.article_count, 1);

        // 文章段：只带本主题下的，来源名走"自填优先、订阅源名兜底"，
        // 未填自填来源时必须是订阅源名而不是空串（空串在界面上会变成"来源未知"）
        assert_eq!(d.articles.len(), 1, "只该带出归属本主题的文章");
        assert_eq!(d.articles[0].id, a1);
        assert_eq!(d.articles[0].source_name, "测试源", "没有自填来源时退回订阅源名");
        assert_eq!(d.articles[0].source, "ai", "抽取链路写入的归属应标为 ai");
    }

    #[tokio::test]
    async fn prompt_block_lists_definitions_and_skips_empty() {
        let (pool, _, _) = setup().await;
        assert!(
            render_prompt_block(&prompt_refs(&pool).await.expect("读取失败")).is_empty(),
            "空清单不该产出提示词段落"
        );
        create(&pool, "固态电池", "电解质、量产线、装车", None)
            .await
            .expect("创建失败");
        let block = render_prompt_block(&prompt_refs(&pool).await.expect("读取失败"));
        assert!(block.contains("固态电池：电解质"), "应带定义：{block}");
        assert!(block.contains("不得新建"), "必须写明禁止新建");
    }
}
