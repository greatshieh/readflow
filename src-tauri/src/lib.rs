//! Tauri 命令入口点 - 前端与 Rust 后端之间的 IPC 边界
//!
//! # 职责
//! 本模块是整个后端的**唯一对外 API 层**，[`tauri::generate_handler!`] 中共注册 **241 个命令**（当前数）。
//! 命令清单以 [`run`] 里的 `generate_handler!` 为准——那里按业务域分段并带注释，增删命令时只改那一处；
//! 本文件头不再复制一份清单，避免两处漂移。
//!
//! 覆盖的业务域：订阅与文件夹 / 文章与高亮标签 / AI / 研究事件与报告 / 实体与覆盖 / 论点 /
//! 笔记与文档（资料库）/ 数据管理 / 导出 / 窗口与应用控制。
//!
//! 另有 [`run`] 中的启动流程编排。
//!
//! # 设计意图
//! - **薄边界**：命令本身不做业务逻辑，只负责"取参数 → 取连接池 → 调 `db`/`rss`/`ai` 层 → 回结果"。
//!   所有 SQL 与算法细节都在下层模块，便于本文件保持可读。
//! - **共享全局连接池**：启动时由 `tauri::async_runtime::spawn` 异步调用 [`db::init_db`]，
//!   成功后把 `SqlitePool` 写入全局 [`DB_POOL`]；此后每个命令在入口调用 [`db_pool()`]
//!   克隆出同一个池使用（[`feeds_refresh`] 另有一条经 [`REFRESH_MANAGER`] 的路径，
//!   管理器尚未就绪时同样降级到 `db_pool()`）。原因有三：
//!   1) 初始化是异步的，命令可能早于它到达；`DB_POOL` 用 `Option` 表达"尚未就绪"，
//!      此时 `db_pool()` 返回「数据库尚未初始化，请稍后重试」交给前端重试，
//!      而不是让每个命令各自建连接、各自把库初始化一遍；
//!   2) 命令之间无需共享事务状态，各自从池里取连接，并发安全性更好推理；
//!   3) SQLite 连接池本身会复用底层连接，取池的开销可忽略，
//!      换来的是命令之间彻底解耦。
//! - **参数命名约定**：Rust 侧统一使用 snake_case（如 `feed_id`、`target_language`）。
//!   Tauri v2 会在反序列化 invoke 参数时自动把前端的 camelCase 键映射过来
//!   （前端传 `feedId`、`articleId`、`targetLanguage` 即可正确命中），
//!   因此这里**不需要** `#[serde(rename_all = "camelCase")]`；
//!   反过来，返回值中的字段名会原样（snake_case）序列化给前端。
//! - **错误扁平化**：所有命令返回 `Result<T, String>`，错误串直接展示给用户，
//!   因此下层错误信息应尽量保持人类可读。
//! - **局部失败容忍**：刷新这类批量操作对单个订阅源的失败只用 `eprintln!` 记录，
//!   不中断整体流程，避免一个坏源阻塞所有源的更新。

// 本 crate 的文档是**内部文档**：`//!` 写在 crate 根（即"公开文档"），而命令函数本身都是私有项，
// 于是正文里大量 intra-doc 链接会被 rustdoc 逐条报 `private_intra_doc_links`（此前累计 49 条）。
// 这些链接在 `cargo doc --document-private-items` 下能正常跳转，属有意为之，故只豁免这一个 lint。
// 注意**失效链接仍由 `broken_intra_doc_links` 单独把关**（本次已实测：命令清单里 66 个名字全部
// 解析成功），所以豁免不会掩盖"链接写错"这类真问题。
#![allow(rustdoc::private_intra_doc_links)]

mod audit;
mod db;
mod net;
mod rss;
mod scheduler;
mod ai;
mod opml;
mod grouping;
mod rsshub;
mod obsidian;
// 投影写入：所有把 Markdown 落到用户目录的路径都必须经它，否则重新生成会覆盖用户批注
mod projection;
// 本地 Markdown 笔记：文件是真源，索引只是缓存（见模块头）
mod notes;
// 笔记附件协议：`readflow-asset://` 只读放行笔记目录内的图片（见模块头）
mod asset;
mod documents;
mod research;
mod tray;
mod notify;
mod market;
// 今日待办聚合：跨域只读（论点/复盘/行情/覆盖），单向依赖其余模块
mod workbench;
mod sharecard;
// 主题层：跨实体研究对象（固态电池 / 低空经济），只在文章级归属（见模块头）
mod topics;
// 文章级来源等级：公告 > 大V > 报道 > 转述（四档有序，不是概率，见模块头）
mod grade;
// 本机资料：笔记与导入 PDF 物化成影子文章，复用同一条抽取/报告管线（见模块头）
mod local;
// 本地研究 Agent：工具抽象 + 有界自主循环 + 轨迹落库（见模块头）
mod agent;
mod util;

use tauri::{AppHandle, Emitter, Manager};
// DialogExt 为 `AppHandle` 提供 `.dialog()`，用于弹系统「另存为」对话框（见 [`pick_save_path`]）
use tauri_plugin_dialog::DialogExt;
pub use db::{
    Feed, Article, ArticleSort, Setting, FilterRule, Folder, Highlight, Entity, ResearchEvent,
    AutomationTask, EventWithContext, Tag, EntityGraph, GraphNode, GraphEdge, FeedAiConfig,
    EventSentiment, FinancialData,
};
use std::sync::LazyLock;
use chrono::Utc;
use sqlx::Row;
use tokio::sync::Mutex;
use std::sync::Arc;

/// 全局刷新管理器（应用级单例）
///
/// 由于 setup 里的初始化是异步的，这里用 `Option` 表达"尚未就绪"的中间态：
/// 命令到来时若为 `None`，就降级为直连方案而不是阻塞等待。
/// 内层再包 [`Arc`] 是为了能在持锁结束后克隆出一份句柄交给后台任务，
/// 避免整段持有锁。
static REFRESH_MANAGER: LazyLock<Mutex<Option<Arc<scheduler::RefreshManager>>>> =
    LazyLock::new(|| Mutex::new(None));

/// 全局自动化任务管理器（应用级单例）
///
/// 与 REFRESH_MANAGER 同模式：setup 异步初始化完成后写入；
/// 任务 CRUD 命令通过 [`trigger_automation_reload`] 触发重注册。
/// 初始化前（None）执行任务 CRUD 不会重注册，下次启动自然生效。
static AUTOMATION_MANAGER: LazyLock<Mutex<Option<Arc<scheduler::AutomationManager>>>> =
    LazyLock::new(|| Mutex::new(None));

/// 全局数据库连接池（应用级单例）
///
/// 由于 setup 里的初始化是异步的，这里用 `Option` 表达"尚未就绪"的中间态：
/// 命令到来时若为 `None`，则返回错误提示用户稍后重试。
/// 使用全局单例可避免每个命令都重新建立连接，提高性能和稳定性。
static DB_POOL: LazyLock<Mutex<Option<sqlx::SqlitePool>>> =
    LazyLock::new(|| Mutex::new(None));

/// 正在运行的自动化任务 ID 集合（并发防护）
///
/// 实现已移至 [`research::RUNNING_TASKS`]：cron 回调（scheduler 模块）与
/// 手动触发命令需共享同一份占位集合，而两者分属不同模块，
/// 因此防重入状态放在 research 模块统一定义，此处不再重复维护。


/// 一次性修复历史上"名称为 URL"的订阅源
///
/// # 背景
/// 早期版本的"添加订阅源"在用户未填名称时直接把 URL 存为 `name`，
/// 造成侧边栏显示一长串链接。本函数扫描 `name` 等于 `url`（或以 `http` 开头）的行，
/// 抓取该源并读取 channel 的真实 `<title>` 后回写。
///
/// # 设计取舍
/// - 单个源抓取失败（超时 / 源已失效）只跳过该行，不影响其它源；
/// - 整体失败只记日志，不阻塞应用启动——这是纯"美化"性质的修复，不应影响可用性。
///
/// # 参数
/// * `pool` - 数据库连接池
///
/// # 返回值
/// 无；修复条数通过 stderr 日志输出
///
/// # 错误
/// 数据库查询失败时返回错误信息（抓取失败不算错误）
async fn repair_url_named_feeds(pool: &sqlx::SqlitePool) -> Result<(), String> {
    // 找出所有"名称看起来就是链接"的订阅源
    let rows: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id, url FROM feeds WHERE name = url OR name LIKE 'http%'",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;

    if rows.is_empty() {
        return Ok(());
    }

    let mut fixed = 0usize;
    for (id, url) in rows {
        // 抓取失败（源失效 / 网络不通）直接跳过，保持原标题不变
        let parsed = match rss::fetch_feed(&url).await {
            Ok(p) => p,
            Err(_) => continue,
        };
        let title = parsed.title.trim().to_string();
        // 拿不到有效标题、或标题本身就是个链接时不做无意义覆盖
        if title.is_empty() || title.starts_with("http") {
            continue;
        }

        sqlx::query("UPDATE feeds SET name = ?, updated_at = CURRENT_TIMESTAMP WHERE id = ?")
            .bind(&title)
            .bind(id)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
        fixed += 1;
    }

    if fixed > 0 {
        eprintln!("已修复 {} 个订阅源的显示名称", fixed);
    }
    Ok(())
}

/// Tauri 应用入口：装配插件、异步初始化后台设施并注册全部命令
///
/// # 启动流程
/// 1. 注册 shell 插件；
/// 2. `setup` 中派生一个异步任务做重活（初始化数据库 → 创建刷新管理器 → 启动定时刷新），
///    因此 `setup` 本身立即返回，不会拖慢窗口显示；
/// 3. `invoke_handler` 注册命令清单，二者互不影响。
///
/// # 注意
/// 步骤 2 的失败只写 stderr、不影响 app 启动——应用会以"无后台刷新"的降级状态继续运行，
/// 这是刻意为之：本地优先的阅读器即使调度器不可用，也应允许用户读写已有数据。
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        // 文件对话框插件：仅由 Rust 侧调用（导出 OPML / 数据库备份时让用户选保存路径）。
        // 未在 capabilities 中授权，因此 WebView 不能自行弹框——这是有意的收敛。
        .plugin(tauri_plugin_dialog::init())
        // 系统通知插件：同样只在 Rust 侧调用（后台刷新 / 自动化任务完成时提醒，见 [`notify`]），
        // capabilities 不授权，WebView 无法自行弹通知。
        .plugin(tauri_plugin_notification::init())
        // 笔记附件协议：把 `readflow-asset://local/<相对路径>` 映射到笔记根目录下的图片。
        // 用自定义协议而不是 `assetProtocol`，是因为笔记根目录是运行时选的，而
        // assetProtocol 的 scope 是静态配置（见 `asset.rs` 模块头）。
        .register_asynchronous_uri_scheme_protocol(asset::SCHEME, |_app, request, responder| {
            tauri::async_runtime::spawn(async move {
                responder.respond(asset::respond(&request).await);
            });
        })
        .setup(|app| {
            // 注册系统托盘图标：左键切换窗口显隐，右键菜单含显示/隐藏/刷新/退出。
            // 失败只记日志不中断启动——无桌面环境（纯 headless）下没有托盘是正常的，
            // 不该因此让整个应用起不来。
            if let Err(e) = tray::setup(app) {
                eprintln!("注册托盘图标失败（不影响主功能）: {}", e);
            }

            // 异步初始化数据库并启动后台刷新。
            // AppHandle 需要保留：cron 回调与调度任务拿不到命令层的句柄，
            // 因此在这里注入 [`notify`] 的全局句柄（与 research::report::set_reports_dir
            // 同一思路），供后台完成时发送系统通知使用。
            let app_handle = app.handle().clone();
            notify::set_app_handle(app_handle.clone());
            tauri::async_runtime::spawn(async move {
                // 使用全局连接池来初始化数据库
                match db::init_db(&app_handle).await {
                    Ok(pool) => {
                        eprintln!("数据库初始化成功");

                        // 存储到全局变量供后续访问
                        {
                            let mut global_pool = DB_POOL.lock().await;
                            *global_pool = Some(pool.clone());
                        }

                        // 代理配置必须在任何网络请求之前生效：后台刷新紧接着就会
                        // 开始抓源，晚一步读就意味着第一轮全走直连（在需要代理的
                        // 网络下，那一轮的结果是一屏"连接失败"）。
                        // 读失败或值非法都只记日志、按直连跑：代理是增益项，
                        // 不该让一项配置拦住整个启动。
                        match Setting::get(&pool, "proxy_url").await {
                            Ok(Some(v)) if !v.trim().is_empty() => {
                                if let Err(e) = net::set_proxy(&v) {
                                    eprintln!("代理设置无效，已按直连处理: {}", e);
                                }
                            }
                            Ok(_) => {}
                            Err(e) => eprintln!("读取代理设置失败，按直连处理: {}", e),
                        }

                        // 收尾上次运行残留的「生成中」周期报告。
                        // 强杀应用会留下 status='generating' 的行，进程内的兜底拿不到，
                        // 只能在启动阶段统一标成失败，否则列表里会挂一个永不完成的条目。
                        if let Err(e) = research::period::recover_orphans(&pool).await {
                            eprintln!("收尾未完成的周期报告失败: {}", e);
                        }

                        // 回填证据来源身份（TASK-00）。放在报告收尾之后、后台刷新之前：
                        // 它只读本地库、不依赖网络与 AI，早跑完早安心。
                        // 失败只记日志、不阻断启动 —— 回填是增益，不是启动的前提。
                        //
                        // 为什么必须尽早：来源随文章保留期消失且**不可回填**，
                        // 而清理判据是 published_at（一篇旧文下次清理就没了），
                        // 每天都在丢一批，趁源还在多跑一次就多救一批。
                        if let Err(e) = research::review::backfill_evidence_sources(&pool).await {
                            eprintln!("回填证据来源身份失败: {}", e);
                        }

                        // 回填笔记全文索引（阶段四）。建表只建空索引，
                        // 所以升级后第一次启动要把存量高亮 / 论点 / 证据搬进去；
                        // 之后索引非空即跳过，不在每次启动都重新分词一遍。
                        // 失败只记日志：搜不到是降级，不该拦住用户打开应用。
                        match research::search::backfill_note_index(&pool).await {
                            Ok(0) => {}
                            Ok(n) => eprintln!("已重建 {} 个笔记索引", n),
                            Err(e) => eprintln!("回填笔记索引失败: {}", e),
                        }

                        // 一次性数据修复：补齐历史上"名称为 URL"的订阅源标题。
                        // 早期版本的"添加订阅源"在用户未填名称时直接把 URL 存为 name，
                        // 这里在后台静默抓取真实 channel 标题并回写；失败则保持原样。
                        {
                            let repair_pool = pool.clone();
                            tauri::async_runtime::spawn(async move {
                                if let Err(e) = repair_url_named_feeds(&repair_pool).await {
                                    eprintln!("修复订阅源名称失败: {}", e);
                                }
                            });
                        }

                        // 创建刷新管理器（pool 克隆一份给 AutomationManager 备用；
                        // AppHandle 一并注入，供逐源刷新进度事件广播使用）
                        match scheduler::RefreshManager::new(pool.clone(), app_handle.clone()).await {
                            Ok(manager) => {
                                let manager = Arc::new(manager);

                                // 存储到全局变量供后续访问。
                                // 用额外的块限制 MutexGuard 的作用域：guard 在块尾即释放，
                                // 后续耗时操作（manager.start()）不会一直占着锁。
                                {
                                    let mut global = REFRESH_MANAGER.lock().await;
                                    *global = Some(manager.clone());
                                }

                                // 启动后台定时刷新
                                if let Err(e) = manager.start().await {
                                    eprintln!("启动定时刷新失败: {}", e);
                                } else {
                                    eprintln!("后台刷新调度器已启动");
                                }
                            }
                            Err(e) => eprintln!("创建刷新管理器失败: {}", e),
                        }

                        // 报告输出目录：解析一次注入 research::report（cron 回调拿不到
                        // AppHandle，目录必须在启动阶段解析好）
                        research::report::set_reports_dir(
                            db::get_data_dir(&app_handle).join("reports"),
                        );

                        // 台账登记簿：与数据库同目录的独立文件（放同一个库里，
                        // 改库的人顺手就把链也改了）
                        audit::init(db::get_data_dir(&app_handle).join("audit"));

                        // 创建自动化任务管理器并按任务表完成初始注册
                        match scheduler::AutomationManager::new(pool).await {
                            Ok(auto_manager) => {
                                let auto_manager = Arc::new(auto_manager);
                                {
                                    let mut global = AUTOMATION_MANAGER.lock().await;
                                    *global = Some(auto_manager.clone());
                                }
                                if let Err(e) = auto_manager.start().await {
                                    eprintln!("启动自动化任务调度器失败: {}", e);
                                }
                            }
                            Err(e) => eprintln!("创建自动化任务管理器失败: {}", e),
                        }
                    }
                    Err(e) => {
                        eprintln!("数据库初始化失败: {}", e);
                    }
                }
            });

            Ok(())
        })
        // 拦截系统关窗路径（Alt+F4 / 任务栏右键 / DE 菜单）：这些不走前端 `win_close`
        // 命令，若不在此拦截，「关闭到托盘」设置对它们不生效。
        // 与 `win_close` 共用 `should_close_to_tray` 判定，保证两个入口行为一致。
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                // 阻断默认的销毁流程；注意这里不能直接 await（回调是同步上下文），
                // 判定是异步读库——用 spawn 把判定与隐藏甩到异步运行时里完成。
                let window = window.clone();
                tauri::async_runtime::spawn(async move {
                    if should_close_to_tray().await {
                        if let Err(e) = window.hide() {
                            eprintln!("隐藏窗口失败（退回直接关闭）: {}", e);
                        }
                    } else {
                        // 设置关闭：用 destroy 直接收尾——close() 会再次触发
                        // CloseRequested，若在这里再调 close 就成了无限循环。
                        if let Err(e) = window.destroy() {
                            eprintln!("销毁窗口失败: {}", e);
                        }
                    }
                });
                api.prevent_close();
            }
        })
        .invoke_handler(tauri::generate_handler![
            // Feed 相关命令
            feeds_list,
            feeds_add,
            feeds_delete,
            feeds_update,
            feeds_refresh,
            feeds_refresh_one,
            feeds_import_opml,
            feeds_export_opml,
            feeds_backfill_icons,
            feeds_set_folder,
            feeds_batch_set_folder,
            feeds_batch_delete,
            feeds_auto_group,
            // Feed AI 配置（配方系统）
            feed_ai_configs_list,
            feed_ai_config_get,
            feed_ai_config_save,
            feed_ai_config_delete,
            folders_list,
            folders_create,
            folders_update,
            folders_delete,
            // Article 相关命令
            articles_list,
            article_get,
            article_read,
            article_set_read,
            article_set_progress,
            articles_mark_all_read,
            article_bookmark,
            articles_unread_count,
            articles_search,
            articles_create_manual,
            article_preference_set,
            highlights_list,
            highlights_create,
            highlights_delete,
            highlights_update_note,
            highlights_annotated_articles,
            // 标签命令
            tags_list,
            tags_create,
            tags_update,
            tags_delete,
            article_tags_set,
            // AI 相关命令
            ai_generate_summary,
            ai_translate_article,
            ai_daily_brief,
            ai_article_chat,
            ai_cancel,
            ai_usage_summary,
            stats_daily_read,
            // 导出命令（Obsidian 笔记 / 通用文本另存为）
            article_export_obsidian,
            save_text_file,
            // 本地 Markdown 笔记
            notes_root,
            notes_pick_root,
            notes_save_root,
            notes_scan,
            notes_list,
            notes_titles_search,
            notes_read,
            notes_write,
            notes_create,
            notes_save_digest,
            notes_rename,
            notes_suggest_title,
            notes_delete,
            notes_save_attachment,
            notes_backlinks_article,
            notes_backlinks_note,
            notes_links,
            notes_compile_article,
            // 资料库（10）：资料的导入/读取 + 资料与笔记共用的高亮批注
            documents_import,
            documents_list,
            documents_delete,
            documents_read_bytes,
            documents_open_external,
            documents_save_pdf_text,
            doc_annotations_list,
            doc_annotation_add,
            doc_annotation_update_note,
            doc_annotation_delete,
            // 过滤规则命令
            filters_list,
            filters_create,
            filters_update,
            filters_delete,
            // Settings 相关命令
            settings_get_all,
            settings_set,
            // 数据管理命令
            db_stats,
            db_backup,
            db_restore,
            db_cleanup,
            db_disk_usage,
            db_vacuum,
            // 文章硬删除（单篇）
            article_delete,
            // 台账登记簿
            audit_verify,
            audit_export_head,
            // 应用控制：数据库恢复后重启进程以加载新库
            app_restart,
            // 外部链接
            open_external,
            // 窗口控制
            win_minimize,
            win_toggle_maximize,
            win_close,
            // 实体管理命令
            entities_list,
            entities_create,
            entities_delete,
            entities_impact,
            entities_blocked,
            entities_unblock,
            entities_toggle,
            entities_batch_set_enabled,
            entities_batch_delete,
            entities_get_alert_rules,
            entities_set_alert_rules,
            entities_merge,
            entities_set_aliases,
            entity_rename,
            entities_set_parent,
            entities_suggest_aliases,
            entities_suggest_merges,
            entity_graph,
            // 智能评分命令
            score_articles,
            high_score_articles,
            recommend_feed,
            today_stats,
            daily_counts,
            today_highlights,
            // 研究事件提取命令
            research_extract_article,
            research_extract_batch,
            // 自定义事件类型命令（预设领域 + 自定义类型，构成"生效事件类型枚举"）
            list_custom_event_types,
            add_custom_event_type,
            remove_custom_event_type,
            research_events_by_article,
            research_events_timeline,
            research_events_with_price,
            research_event_delete,
            event_sentiment_get,
            financial_data_list,
            financial_data_list_by_entity,
            entity_sentiment,
            entity_articles,
            research_reextract_entity,
            research_cross_reference,
            // 自动化任务命令
            automation_tasks_list,
            automation_tasks_create,
            automation_tasks_update,
            automation_tasks_delete,
            automation_tasks_set_enabled,
            automation_run_now,
            // 报告生成 / 读取命令（应用内查看器）
            research_report_generate,
            research_reports_list,
            research_report_read,
            // 周期报告命令（日报/周报/月报）+ 两类报告共用的导出
            report_period_list,
            report_period_coverage,
            report_period_generate,
            report_period_get,
            report_period_set_read,
            report_period_delete,
            report_period_cancel,
            report_followup_track,
            report_export_prepare,
            report_export_write,
            // 论点台账命令（判断 / 证据 / 变更留痕）
            thesis_list,
            thesis_get,
            thesis_compose,
            thesis_create,
            thesis_update,
            thesis_delete,
            thesis_add_evidence,
            thesis_remove_evidence,
            thesis_evidence_of,
            // 周复盘（阶段二）
            thesis_falsifier_save,
            thesis_falsifier_clear,
            thesis_falsifier_verdict,
            thesis_review_overview,
            thesis_review_start,
            thesis_review_mark,
            thesis_review_finish,
            // 判断校准、对抗审查与数据冲突（模块 17–19）
            thesis_calibration,
            thesis_challenge,
            thesis_debate,
            thesis_debate_history,
            research_data_conflicts,
            // 覆盖范围与组装（阶段三）
            coverage_list,
            coverage_upsert,
            coverage_remove,
            coverage_dossier,
            coverage_timeline,
            // 待跟踪备忘录（模块 21）
            watch_note_list,
            watch_note_create,
            watch_note_update,
            watch_note_close,
            watch_note_reopen,
            watch_note_link_thesis,
            watch_note_delete,
            watch_item_add,
            watch_item_update,
            watch_item_delete,
            watch_item_link_thesis,
            // 检索与分歧（阶段四）
            notes_search,
            research_palette_search,
            thesis_divergence,
            // 行情/财务数据层（金融升级 Phase 1）
            market_link_symbol,
            market_get_state,
            market_list_linked_entities,
            market_sync,
            market_get_quote,
            market_get_index_ticker,
            market_list_quotes,
            market_get_fundamentals,
            market_list_calendar,
            market_add_alert,
            market_list_alerts,
            market_check_alerts,
            // 今日待办（跨域只读聚合）
            workbench_today,
            todo_snooze,
            // 要闻速览图与行业标签
            share_card_generate,
            share_card_save,
            industries_list,
            feed_industries_get,
            feed_industries_set,
            // 主题层（跨实体研究对象）
            topics_list,
            topics_get,
            topics_create,
            topics_update,
            topics_set_status,
            topics_delete,
            topic_digest,
            article_topics_get,
            article_topics_set_manual,
            article_grade_set,
            // 本机资料（笔记 / PDF 物化为文章 + 分段抽取预览）
            local_note_ingest,
            local_document_ingest,
            local_note_detach,
            local_document_detach,
            local_list,
            local_note_status,
            local_document_status,
            local_preview,
            local_commit,
            // 本地研究 Agent（只读工具 + 有界循环 + 写侧提案）
            agent_ask,
            agent_trace_list,
            agent_trace_detail,
            agent_proposals_list,
            agent_proposal_decide,
        ])
        // 启动失败属于不可恢复错误，直接 panic 而不是静默退出，
        // 便于在日志里看到明确原因
        .run(tauri::generate_context!())
        .expect("运行 Tauri 应用时出错");
}

// ─── Feed Commands ─────────────────────────────────────────────────────────────

/// 获取所有订阅源列表
///
/// # 返回值
/// 全部订阅源（按名称排序，不含分页）
///
/// # 错误
/// 数据库连接失败或查询失败时返回错误信息
#[tauri::command]
async fn feeds_list() -> Result<Vec<Feed>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Feed::list_all(&pool).await
}

/// 添加新的订阅源
///
/// 支持 RSSHub 集成：当 `url` 不是以 `http://` / `https://` 开头时，
/// 视为 RSSHub **路由**（如 `/twitter/user/xxx` 或 `twitter/user/xxx`），
/// 由 [`normalize_feed_url`] 探测出可用实例后拼成完整 URL。
/// 实例地址缺省时回退官方实例 `rsshub.app`，因此不再要求用户先配置实例。
///
/// 名称自动补全：当 `name` 为空、或与 URL 相同时（用户在"添加订阅源"弹窗里没填名称），
/// 先用**域名兜底名**立即落库并返回 ID，真实标题交由后台任务抓取后回填。
/// 抓取失败（网络不可达 / 源格式错误）时保持兜底名，不阻塞添加入口。
///
/// 之所以不在命令内同步等待抓取：一次 `fetch_feed` 最坏要耗尽 30 秒超时，
/// 期间前端列表既没有新条目也没有任何反馈，用户会误以为添加失败
/// （只有等下一次手动刷新 `loadFeeds()` 才看得到）。先落库能让新源即时可见。
///
/// # 参数
/// * `name` - 订阅源名称（可为空，此时自动抓取）
/// * `url` - RSS/Atom URL，或 RSSHub 路由
/// * `folder_id` - 所属文件夹 ID（0 表示未分类）
///
/// # 返回值
/// 新订阅源的 ID
///
/// # 错误
/// URL 为空、与已有订阅源重复（违反 UNIQUE 约束）或数据库写入失败时返回错误信息
///
/// # 副作用
/// 传入裸路由时会探测 RSSHub 实例（可能在数秒内返回），并可能把选中的实例写回设置。
///
/// # 注意
/// 图标（`icon`）在添加时先落一个兜底值（源站点根路径的 `/favicon.ico`，见
/// [`rss::fallback_icon`]），保证新源立即可展示图标；channel 自带的更优图标
/// 交由后续刷新流程覆盖，避免为了取图标而阻塞添加操作。
/// 订阅源"后台补全"完成事件载荷（事件名 `feed-updated`）
///
/// 新增订阅源时命令只负责落库并返回 ID，真实标题 / 图标 / 首屏文章由后台任务
/// 抓取回填；回填结束后用本事件通知前端就地更新该条目（避免整表重载，
/// 也避免用户手动刷新才看到结果）。
///
/// 字段名用 camelCase 序列化，与前端 TypeScript 消费习惯一致。
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct FeedUpdated {
    /// 订阅源 ID
    feed_id: i64,
    /// 回填后的最终名称（抓不到标题时为域名兜底名）
    name: String,
    /// 回填后的图标地址
    icon: Option<String>,
    /// 首屏文章入库后的未读数
    unread_count: i64,
    /// 首屏入库的新增文章数
    new_count: i64,
    /// 后台抓取失败原因（成功时为 `None`）
    ///
    /// 由"修改订阅链接"场景驱动：用户把地址改错时后台抓取只会静默失败，
    /// 界面上没有任何反馈，故把错误一并广播出去让前端提示。
    /// 该字段非空时，`name` / `icon` / `unread_count` 均为占位值，前端不得采信。
    error: Option<String>,
}

#[tauri::command]
async fn feeds_add(
    app: tauri::AppHandle,
    name: String,
    url: String,
    folder_id: i64,
) -> Result<i64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    // 裸路由（如 /bilibili/user/video/xx）在此拼上「设置 → 常规」里配置的 RSSHub 实例前缀
    let final_url = normalize_feed_url(&pool, &url).await?;

    // 名称缺失（空串或与 URL 相同）时先用域名兜底名落库，真实标题后台回填。
    // 这是"手动新增订阅显示链接而非名称"的修复点：此前直接把 URL 当名称落库。
    let needs_resolve = name.trim().is_empty() || name.trim() == final_url;
    let initial_name = if needs_resolve {
        domain_fallback_name(&final_url)
    } else {
        name.trim().to_string()
    };

    // 未拿到 channel 图标时先退回站点根路径 favicon，保证新源至少有个可见图标
    let icon = rss::fallback_icon(&final_url);
    let id = Feed::add(&pool, &initial_name, &final_url, icon.as_deref(), folder_id).await?;

    // 自动归组：同一来源（域名 / RSSHub 平台）的订阅源达到阈值时自动建组并归入新源。
    // 用户显式指定了文件夹（folder_id != 0）则不介入，尊重手工分类；
    // 设置项 `auto_group_by_source`（默认开）控制本行为，"0" 为关闭；
    // 键缺失或读取失败都按默认开启，保持既有行为不变。
    // 归组失败只记日志——它属于锦上添花，不能拖垮"添加订阅"这个主流程。
    let auto_group = match Setting::get(&pool, "auto_group_by_source").await {
        Ok(Some(v)) => v != "0",
        _ => true,
    };
    if folder_id == 0 && auto_group {
        if let Err(e) = grouping::assign_source_group(&pool, id, &final_url).await {
            eprintln!("订阅源 {} 自动归组失败: {}", id, e);
        }
    }

    // 后台补全：抓真实标题 / 图标 + 首屏文章入库，完成后广播 feed-updated。
    // 刻意不 await——添加动作必须立即返回，网络结果异步回填。
    spawn_feed_backfill(app, pool, id, final_url, initial_name, needs_resolve);

    Ok(id)
}

/// 从 URL 提取可读的兜底订阅源名称（去掉协议、路径、端口与 www 前缀）
///
/// 用于"真实标题尚未抓回来"的这几秒里先占位显示，比直接显示一长串 URL
/// 更符合侧边栏的视觉预期；解析不出域名时原样返回传入的 URL。
///
/// 切分规则**复用 [`crate::rsshub::split_host_path`]**（同一套"去协议 / userinfo /
/// 端口 / `www.`"逻辑，主机名按规范转小写），避免分组模块与本模块各维护一份、
/// 将来对畸形 URL 的判定口径漂移。
///
/// # 参数
/// * `url` - 订阅源完整 URL
///
/// # 返回值
/// 形如 `example.com` 的短名称；解析失败时返回原 URL
fn domain_fallback_name(url: &str) -> String {
    crate::rsshub::host_of(url).unwrap_or_else(|| url.to_string())
}

/// 删除订阅源
///
/// 级联删除该源下的所有文章（依赖 `feeds` → `articles` 的外键 ON DELETE CASCADE）
///
/// # 参数
/// * `id` - 订阅源 ID
///
/// # 错误
/// 数据库删除失败时返回错误信息
#[tauri::command]
async fn feeds_delete(id: i64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Feed::delete(&pool, id).await
}

/// 批量删除订阅源（订阅栏多选模式）
///
/// 单事务执行：要么全部删除，要么一条都不动。级联清理与 [`feeds_delete`] 一致。
///
/// # 参数
/// * `ids` - 订阅源 ID 列表
///
/// # 返回值
/// 实际删除的条数（不存在的 ID 不计入）
///
/// # 错误
/// 任一删除失败时整体回滚并返回错误信息
#[tauri::command]
async fn feeds_batch_delete(ids: Vec<i64>) -> Result<i64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Feed::batch_delete(&pool, &ids).await
}

/// 批量把订阅源移动到指定文件夹（订阅栏多选模式）
///
/// # 参数
/// * `ids` - 订阅源 ID 列表
/// * `folder_id` - 目标文件夹 ID（0 表示移出、归入"未分类"）
///
/// # 返回值
/// 实际更新的条数
///
/// # 错误
/// 任一写入失败时整体回滚并返回错误信息
#[tauri::command]
async fn feeds_batch_set_folder(ids: Vec<i64>, folder_id: i64) -> Result<i64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Feed::batch_set_folder(&pool, &ids, folder_id).await
}

/// 更新订阅源（重命名 / 移动文件夹 / 修改链接）
///
/// 链接变更时会解锁一次后台抓取，把新地址的真实标题、图标与文章拉回来；
/// 链接未变则只落库，不制造无谓的网络往返。
///
/// # 参数
/// * `app` - AppHandle，供后台抓取完成后广播 `feed-updated`
/// * `id` - 订阅源 ID
/// * `url` - 订阅源链接（支持裸 RSSHub 路由，见 [`normalize_feed_url`]）
/// * `name` - 新的名称；留空表示保持原名
/// * `folder_id` - 新的所属文件夹 ID（0 表示移出文件夹、归入"未分类"）
///
/// # 错误
/// - 链接为空
/// - 链接与其它订阅源重复（由 [`Feed::update`] 翻译成可读提示）
///
/// # 已抓取文章
/// 保留不变：旧文章按 `UNIQUE(feed_id, guid)` 留在原源下，新地址的文章去重追加，
/// 因此书签与已读状态不会因换链接而丢失。
#[tauri::command]
async fn feeds_update(
    app: tauri::AppHandle,
    id: i64,
    url: String,
    name: String,
    folder_id: i64,
) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let final_url = normalize_feed_url(&pool, &url).await?;

    // 取旧值：既用于判断"链接是否真的变了"，也用于"名称留空 = 保持原名"
    let old: Option<(String, String)> = sqlx::query_as("SELECT url, name FROM feeds WHERE id = ?")
        .bind(id)
        .fetch_optional(&pool)
        .await
        .map_err(|e| e.to_string())?;
    let (old_url, old_name) = old.ok_or_else(|| "订阅源不存在".to_string())?;

    let final_name = if name.trim().is_empty() {
        old_name.clone()
    } else {
        name.trim().to_string()
    };
    let url_changed = old_url != final_url;

    Feed::update(&pool, id, Some(&final_url), &final_name, folder_id).await?;

    // 仅链接变更才重抓：改名 / 换文件夹都不需要网络往返。
    // 名称未被用户改动（仍等于原名）时允许被新源真实标题回填，否则会出现
    // "地址已指向新站、名字还留在旧站"的错配。
    if url_changed {
        let resolve_name = final_name == old_name;
        spawn_feed_backfill(app, pool, id, final_url, final_name, resolve_name);
    }
    Ok(())
}

/// 把用户输入的订阅地址规范化为可直接抓取的完整 URL
///
/// 容忍两种输入形态：
/// - **完整 `http(s)://` 地址**：原样返回。用户给的就是最终地址，
///   因此既不补前缀，也不替换实例（哪怕它指向的是某个 RSSHub 实例）。
///   但仍会向**该地址所在的实例**确认一次这条路由跑不跑得动，见
///   [`rsshub::reject_unusable_route`]——"直接粘官网示例里的完整地址"是最常见的
///   添加方式，不覆盖它等于漏掉大多数情况；
/// - **裸路由**（如 `/bilibili/user/video/xx`）：交给 [`rsshub::resolve`]
///   按候选清单探测出可用实例，再拼成完整 URL。
///
/// 新增订阅与修改链接共用本函数，保证同一输入在两处的落库结果一致。
///
/// # 参数
/// * `pool` - 数据库连接池（读写设置项 `rsshub_base_url`）
/// * `url` - 用户输入的原始地址或路由
///
/// # 返回值
/// 规范化后的完整 URL
///
/// # 副作用
/// - 完整 URL 且落在已知 RSSHub 实例上时，发起一次路由探测；
/// - 裸路由场景下会发起实例探测请求（带进程内缓存，通常只探测一次），
///   并在选中实例与当前设置不同时把结果写回 `rsshub_base_url`——
///   这样「设置 → 常规」里显示的实例就是实际在用的那个，不必让用户自己排查。
///
/// # 错误
/// - 输入为空；
/// - **路由本身跑不了**：实例明确回答"这条路由不可用"
///   （需要浏览器渲染 / 路由不存在）。这类问题换实例也一样，
///   让订阅落库只会变成一个永远抓不到内容的空源，所以当场拒绝并给出原因。
///   注意：**"未配置实例地址"不是错误**，缺省时会回退到官方实例 `rsshub.app`；
///   **"实例探测不通"也不是错误**——那往往只是本地断网，拒绝添加反而挡住用户。
async fn normalize_feed_url(pool: &sqlx::SqlitePool, url: &str) -> Result<String, String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("订阅链接不能为空".to_string());
    }

    // 实例地址：键缺失或为空都视为未配置，由 rsshub 回退到官方实例。
    // 两条分支都要用它（完整 URL 需要用来自定义实例的识别），故提前读取。
    let configured = Setting::get(pool, "rsshub_base_url")
        .await?
        .unwrap_or_default();

    if url.starts_with("http://") || url.starts_with("https://") {
        rsshub::reject_unusable_route(url, &configured).await?;
        return Ok(url.to_string());
    }

    // 路由统一以 / 开头后拼接实例前缀，容忍用户漏写首斜杠
    let route = if url.starts_with('/') {
        url.to_string()
    } else {
        format!("/{}", url)
    };

    let instance = rsshub::resolve(&configured, &route).await?;

    // 探测结果与设置不一致时写回（如官方实例掉线后自动切到了备选实例）。
    // 写回失败不影响本次拼接——实例已经选好了，只是设置页的显示会滞后，故只记日志。
    if instance != rsshub::normalize_instance(&configured) {
        if let Err(e) = Setting::set(pool, "rsshub_base_url", &instance).await {
            eprintln!("RSSHub 实例地址写回设置失败: {}", e);
        }
    }

    Ok(format!("{}{}", instance, route))
}

/// 订阅源后台补全：抓取并回填标题 / 图标 / 首屏文章 / 未读数
///
/// 「新增订阅」与「修改链接」共用这一条链路——两者都是"地址已落库、需要把该地址的
/// 真实信息拉回来"的场景。刻意用 `tokio::spawn` 而非 `await`：命令必须立即返回，
/// 网络结果异步回填（同步等待会让 UI 卡满整个 30s 超时）。
///
/// # 参数
/// * `app` - AppHandle，用于广播 `feed-updated`
/// * `pool` - 数据库连接池
/// * `id` - 订阅源 ID
/// * `url` - 待抓取的订阅源地址
/// * `name` - 落库时的名称（同时作为文章所属源名写入）
/// * `resolve_name` - 是否允许用抓回的真实标题覆盖名称（用户手填过名称时为 `false`）
///
/// # 副作用
/// - 成功：回写名称 / 图标 / 文章 / 未读数，并广播 `feed-updated`
/// - 失败：广播带 `error` 的 `feed-updated`，让前端提示"链接可能填错了"——
///   这是修改链接场景下用户唯一可见的反馈
fn spawn_feed_backfill(
    app: tauri::AppHandle,
    pool: sqlx::SqlitePool,
    id: i64,
    url: String,
    name: String,
    resolve_name: bool,
) {
    tokio::spawn(async move {
        match rss::fetch_feed(&url).await {
            Ok(parsed) => {
                let mut final_name = name.clone();
                // 1. 真实标题：仅在名称是兜底值 / 用户没改过时覆盖，绝不覆盖用户手填的名称
                if resolve_name {
                    let title = parsed.title.trim().to_string();
                    if !title.is_empty() && title != final_name {
                        final_name = title;
                        if let Err(e) = sqlx::query("UPDATE feeds SET name = ? WHERE id = ?")
                            .bind(&final_name)
                            .bind(id)
                            .execute(&pool)
                            .await
                        {
                            eprintln!("后台更新订阅源 {} 的名称失败: {}", id, e);
                        }
                    }
                }
                // 2. 图标：channel 自带图标优先于落库时的 favicon 兜底
                if let Some(ic) = &parsed.icon {
                    if !ic.trim().is_empty() {
                        if let Err(e) = Feed::update_icon(&pool, id, ic).await {
                            eprintln!("后台更新订阅源 {} 的图标失败: {}", id, e);
                        }
                    }
                }
                // 3. 首屏文章入库。改链接场景下旧文章仍在，重复 guid 会被 OR IGNORE 跳过，
                //    因此这里得到的是"新地址带来的新增文章数"。
                let new_count =
                    match rss::store_items(&pool, id, &final_name, &parsed.items).await {
                        Ok(n) => n,
                        Err(e) => {
                            eprintln!("后台存储订阅源 {} 的文章失败: {}", id, e);
                            0
                        }
                    };
                // 4. 标记抓取时间（表达"尝试过"，避免失效源被高频重试）
                if let Err(e) =
                    sqlx::query("UPDATE feeds SET last_fetch_at = CURRENT_TIMESTAMP WHERE id = ?")
                        .bind(id)
                        .execute(&pool)
                        .await
                {
                    eprintln!("后台更新订阅源 {} 的抓取时间失败: {}", id, e);
                }
                // 5. 重算未读数并写回。
                //    这里不复用 scheduler::emit_feed_progress：那个函数会顺带广播
                //    refresh-progress（done=1/total=1），会让侧边栏刷新按钮在
                //    非刷新场景下闪出 "1/1" 进度文案。
                let unread: i64 = sqlx::query_scalar(
                    "SELECT COUNT(*) FROM articles WHERE feed_id = ? AND is_read = 0",
                )
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap_or(0);
                if let Err(e) = sqlx::query("UPDATE feeds SET unread_count = ? WHERE id = ?")
                    .bind(unread)
                    .bind(id)
                    .execute(&pool)
                    .await
                {
                    eprintln!("后台回写订阅源 {} 的未读数失败: {}", id, e);
                }
                // 6. 广播回填结果，前端就地更新条目（名称 / 图标 / 未读数）
                let payload = FeedUpdated {
                    feed_id: id,
                    name: final_name,
                    icon: parsed.icon.clone(),
                    unread_count: unread,
                    new_count,
                    error: None,
                };
                if let Err(e) = app.emit("feed-updated", payload) {
                    eprintln!("广播 feed-updated 事件失败: {}", e);
                }
            }
            // 抓取失败：条目已在库中，广播错误让前端提示。
            // 载荷里的 name 是库中现有名称，其余字段为占位值，前端见到 error 会跳过它们。
            Err(e) => {
                eprintln!("后台补全订阅源 {} 失败: {}", id, e);
                let payload = FeedUpdated {
                    feed_id: id,
                    name,
                    icon: None,
                    unread_count: 0,
                    new_count: 0,
                    error: Some(e),
                };
                if let Err(err) = app.emit("feed-updated", payload) {
                    eprintln!("广播 feed-updated 事件失败: {}", err);
                }
            }
        }
    });
}

/// 把订阅源移动到指定文件夹（folder_id=0 表示移出、归入"未分类"）
///
/// # 参数
/// * `feed_id` - 订阅源 ID
/// * `folder_id` - 目标文件夹 ID
///
/// # 错误
/// 数据库写入失败时返回错误信息
#[tauri::command]
async fn feeds_set_folder(feed_id: i64, folder_id: i64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Folder::set_feed_folder(&pool, feed_id, folder_id).await
}

/// 列出全部文件夹（侧边栏分组用）
///
/// # 返回值
/// 文件夹列表（按 position、id 升序）
#[tauri::command]
async fn folders_list() -> Result<Vec<Folder>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Folder::list_all(&pool).await
}

/// 新建文件夹
///
/// # 参数
/// * `name` - 文件夹名称
/// * `position` - 显示顺序
///
/// # 返回值
/// 新文件夹 ID
#[tauri::command]
async fn folders_create(name: String, position: i64) -> Result<i64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Folder::create(&pool, &name, position).await
}

/// 重命名 / 调整文件夹顺序
///
/// # 参数
/// * `id` - 文件夹 ID
/// * `name` - 新名称
/// * `position` - 新顺序
#[tauri::command]
async fn folders_update(id: i64, name: String, position: i64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Folder::update(&pool, id, &name, position).await
}

/// 删除文件夹（其下订阅源自动移回"未分类"）
///
/// # 参数
/// * `id` - 文件夹 ID
#[tauri::command]
async fn folders_delete(id: i64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Folder::delete(&pool, id).await
}

/// 按来源自动分组（一键整理存量订阅源）
///
/// 把 URL 指向同一来源（域名 / RSSHub 平台）且达到 2 个的未分类订阅源
/// 归入以该来源命名的分组；已手工归类到文件夹的源不受影响。详见 [`grouping`]。
///
/// # 返回值
/// 新建分组数、归入的源数与涉及的分组名，供前端提示"整理了几个分组"。
///
/// # 错误
/// 读取设置 / 查询 / 写入失败时返回错误信息
#[tauri::command]
async fn feeds_auto_group() -> Result<grouping::GroupResult, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    grouping::auto_group(&pool).await
}

// ─── Feed AI 配置命令（配方系统）────────────────────────────────────────────────

/// 列出全部订阅源的 AI 配置
///
/// # 返回值
/// 配置列表，按 feed_id 升序排列
#[tauri::command]
async fn feed_ai_configs_list() -> Result<Vec<db::FeedAiConfig>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::Feed::list_ai_configs(&pool).await
}

/// 获取单个订阅源的 AI 配置
///
/// 若该源尚未配置，返回空默认值（所有 prompt 字段为空串，language 为 "auto"）。
///
/// # 参数
/// * `feed_id` - 订阅源 ID
///
/// # 返回值
/// 配置对象
#[tauri::command]
async fn feed_ai_config_get(feed_id: i64) -> Result<db::FeedAiConfig, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::Feed::get_ai_config(&pool, feed_id).await
}

/// 保存（或新建）订阅源的 AI 配置
///
/// 采用 UPSERT 语义：已存在则更新，不存在则插入新行。
///
/// # 参数
/// * `config` - 完整配置对象（`id` 可传 0 表示新建）
///
/// # 返回值
/// 写入后的行 ID
#[tauri::command]
async fn feed_ai_config_save(config: db::FeedAiConfig) -> Result<i64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::Feed::save_ai_config(&pool, config.feed_id, &config).await
}

/// 删除订阅源的 AI 配置（恢复到全局默认）
///
/// 行不存在时静默成功（幂等）。
///
/// # 参数
/// * `feed_id` - 订阅源 ID
#[tauri::command]
async fn feed_ai_config_delete(feed_id: i64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::Feed::delete_ai_config(&pool, feed_id).await
}

// ─── Filter Commands ────────────────────────────────────────────────────────────

/// 列出全部过滤规则（设置页管理用）
///
/// # 返回值
/// 规则列表（按优先级、id 升序）
#[tauri::command]
async fn filters_list() -> Result<Vec<FilterRule>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    FilterRule::list_all(&pool).await
}

/// 新建过滤规则
///
/// # 参数
/// * `name` / `scope` / `scope_id` / `field` / `op` / `value` / `action` / `action_arg`
///   / `enabled` / `priority`
/// * `action_arg` - 动作参数，仅 `action = "tag"`（自动打标签）时有意义，存标签名
///
/// # 返回值
/// 新规则 ID
#[tauri::command]
async fn filters_create(
    name: String,
    scope: String,
    scope_id: i64,
    field: String,
    op: String,
    value: String,
    action: String,
    action_arg: String,
    enabled: bool,
    priority: i64,
) -> Result<i64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    FilterRule::create(&pool, &name, &scope, scope_id, &field, &op, &value, &action, &action_arg, enabled, priority).await
}

/// 更新过滤规则（按 id 全量覆盖可改字段）
#[tauri::command]
async fn filters_update(
    id: i64,
    name: String,
    scope: String,
    scope_id: i64,
    field: String,
    op: String,
    value: String,
    action: String,
    action_arg: String,
    enabled: bool,
    priority: i64,
) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    FilterRule::update(&pool, id, &name, &scope, scope_id, &field, &op, &value, &action, &action_arg, enabled, priority).await
}

/// 删除过滤规则
///
/// # 参数
/// * `id` - 规则 ID
#[tauri::command]
async fn filters_delete(id: i64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    FilterRule::delete(&pool, id).await
}

/// 列出某文章的全部高亮片段
///
/// # 参数
/// * `article_id` - 文章 ID
///
/// # 返回值
/// 高亮列表（按起点偏移升序）
#[tauri::command]
async fn highlights_list(article_id: i64) -> Result<Vec<Highlight>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Highlight::list_by_article(&pool, article_id).await
}

/// 新建高亮片段
///
/// # 参数
/// * `article_id` / `text` / `note` / `color` / `start_offset` / `end_offset`
///
/// # 返回值
/// 新高亮 ID
#[tauri::command]
async fn highlights_create(
    article_id: i64,
    text: String,
    note: String,
    color: String,
    start_offset: i64,
    end_offset: i64,
) -> Result<i64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Highlight::create(&pool, article_id, &text, &note, &color, start_offset, end_offset).await
}

/// 更新一条高亮的批注文本
///
/// # 参数
/// * `id` - 高亮 ID
/// * `note` - 批注正文（空串 = 清空批注，高亮保留）
#[tauri::command]
async fn highlights_update_note(id: i64, note: String) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Highlight::update_note(&pool, id, &note).await
}

/// 删除高亮片段
///
/// # 参数
/// * `id` - 高亮 ID
#[tauri::command]
async fn highlights_delete(id: i64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Highlight::delete(&pool, id).await
}

/// 有批注的文章列表（资料库 → 批注档）
///
/// # 参数
/// * `limit` - 最多返回多少篇；缺省 200（左栏是窄栏，再多也滚不过来）
///
/// # 返回值
/// 按最近一条批注时间倒序的文章摘要（标题 / 来源 / 高亮数 / 带批注数）
#[tauri::command]
async fn highlights_annotated_articles(limit: Option<i64>) -> Result<Vec<db::AnnotatedArticle>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Highlight::annotated_articles(&pool, limit.unwrap_or(200).clamp(1, 1000)).await
}

/// 列出全部标签（含各自文章数）
///
/// # 返回值
/// 标签列表，按名称升序；`article_count` 为该标签下的文章数
#[tauri::command]
async fn tags_list() -> Result<Vec<Tag>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Tag::list_all(&pool).await
}

/// 新建标签（同名标签已存在时复用，不报错）
///
/// # 参数
/// * `name` - 标签名（会 trim；空名报错）
/// * `color` - 颜色（仅新建时生效）
///
/// # 返回值
/// 标签 ID（新建的或既有的）
#[tauri::command]
async fn tags_create(name: String, color: String) -> Result<i64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Tag::create(&pool, &name, &color).await
}

/// 重命名 / 修改标签颜色
///
/// 重命名会同步把引用旧名的过滤规则改指新名（见 [`db::Tag::update`]）。
///
/// # 参数
/// * `id` - 标签 ID
/// * `name` - 新名称
/// * `color` - 新颜色
#[tauri::command]
async fn tags_update(id: i64, name: String, color: String) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Tag::update(&pool, id, &name, &color).await
}

/// 删除标签
///
/// 关联行由外键级联删除；引用该标签名的规则会被清空动作参数（规则本身保留）。
///
/// # 参数
/// * `id` - 标签 ID
#[tauri::command]
async fn tags_delete(id: i64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Tag::delete(&pool, id).await
}

/// 整组覆盖某篇文章的标签（打标面板提交入口）
///
/// # 参数
/// * `article_id` - 文章 ID
/// * `tag_ids` - 该文章最终应有的标签 ID 集合；传空数组表示清空全部标签
#[tauri::command]
async fn article_tags_set(article_id: i64, tag_ids: Vec<i64>) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Tag::set_for_article(&pool, article_id, &tag_ids).await
}

/// 全文搜索文章（标题 / 正文 / 摘要子串匹配，含中文）
///
/// # 参数
/// * `query` - 搜索词
/// * `limit` - 返回上限
///
/// # 返回值
/// 命中的文章列表（按相关度排序）
#[tauri::command]
async fn articles_search(query: String, limit: i64) -> Result<Vec<Article>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::search_articles(&pool, &query, limit).await
}

/// 手动收录一段文本为文章（模块 5）
///
/// 入库后与 RSS 文章同权：立刻按当前启用实体算一次 `entity_score`，
/// 之后的研究提取 / 周期报告不再需要任何特殊分支——它们只看评分与发布时间。
///
/// 刻意**不**跑过滤规则（`FilterRule`）：规则的语义是"自动进来的一堆内容里，
/// 哪些我暂时不想看"（按源、按关键词、按分组自动隐藏）。手动收录是用户主动、
/// 单条、有意识地把一份材料放进来，再让规则把它藏掉属于净损失。
///
/// # 参数
/// * `title` - 标题（必填）
/// * `body` - 正文纯文本（必填）
/// * `link` - 原文链接（可选，不抓取）
/// * `source_name` - 来源名（可选）
///
/// # 返回值
/// 文章 ID（同内容重复收录时返回既有 ID）
///
/// # 错误
/// 标题 / 正文为空或超长、数据库写入失败时返回错误信息
/// （评分失败不算错误：文章已经存下，评分是后台可重算的派生数据）
#[tauri::command]
async fn articles_create_manual(
    title: String,
    body: String,
    link: Option<String>,
    source_name: Option<String>,
) -> Result<i64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let id = db::Article::create_manual(
        &pool,
        &title,
        &body,
        link.as_deref().unwrap_or(""),
        source_name.as_deref().unwrap_or(""),
    )
    .await?;
    // 只对新增的这一条评分：全量重算在收录路径上没有必要（几条新文不能改变别人的分数，
    // 而实体增删改后的回退由既有的 `recommend_feed` / `score_articles` 全量路径负责）
    if let Err(e) = db::batch_score_entities(&pool, vec![id]).await {
        eprintln!("收录后评分失败（文章已入库，可稍后重算）: {e}");
    }
    Ok(id)
}

/// 为缺失图标的存量订阅源回填兜底图标
///
/// 历史数据的 `icon` 列为空（旧版本添加时尚未落图标），在应用启动时由前端调用一次：
/// 逐个为空图标源推导站点 `/favicon.ico` 地址并写库。只补空值、不覆盖已有图标，
/// channel 自带的更优图标仍由刷新流程负责。该操作纯本地推导，不发起任何网络请求。
///
/// # 返回值
/// 本次实际回填的订阅源数量
///
/// # 错误
/// 数据库连接、查询或写入失败时返回错误信息
#[tauri::command]
async fn feeds_backfill_icons() -> Result<usize, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let feeds = Feed::list_all(&pool).await?;
    let mut filled = 0usize;

    for feed in feeds {
        // 仅处理空图标（NULL 或空白串）的源，已有图标的源一律不动
        let missing = feed
            .icon
            .as_deref()
            .map(|s| s.trim().is_empty())
            .unwrap_or(true);
        if missing {
            if let Some(icon) = rss::fallback_icon(&feed.url) {
                Feed::update_icon(&pool, feed.id, &icon).await?;
                filled += 1;
            }
        }
    }

    Ok(filled)
}

/// 从 OPML 文件批量导入订阅源（文件由用户在系统对话框中选择）
///
/// **文件的选择与读取都在后端**：先弹系统「打开文件」对话框，用户取消则直接返回；
/// 选中后由 Rust 读盘、解析并入库。前端不做任何文件操作 —— 与 [`feeds_export_opml`] 对称，
/// 也免去了把文件内容经 IPC 传一遍的开销。
///
/// # 返回值
/// * `Ok(Some(ids))` - 新插入订阅源的 ID 列表；已存在（URL 重复）的源被自动忽略，不计入
/// * `Ok(None)` - 用户取消，未做任何改动
///
/// # 错误
/// 读取文件失败、OPML 格式损坏无法解析、或数据库写入失败时返回错误信息
#[tauri::command]
async fn feeds_import_opml(app: tauri::AppHandle) -> Result<Option<Vec<i64>>, String> {
    let Some(src) = pick_open_path(&app, "OPML 文件", &["opml", "xml"]).await? else {
        return Ok(None);
    };

    // 按字节读再用 lossy UTF-8 解码：与原前端 `file.text()` 的行为一致（非法字节替换而非报错），
    // 避免"以前能导入的 GBK/BOM 文件改后端后反而失败"
    let bytes = tokio::fs::read(&src)
        .await
        .map_err(|e| format!("读取 OPML 文件失败: {}", e))?;
    let content = String::from_utf8_lossy(&bytes);

    // 解析阶段与数据库无关，先单独解析，便于把格式错误尽早返回给用户
    let parsed = opml::parse_opml(&content)?;
    if parsed.is_empty() {
        // 空列表不算错误：可能是只含分类文件夹的 OPML，直接返回空结果
        return Ok(Some(Vec::new()));
    }

    let pool = db_pool().await.map_err(|e| e.to_string())?;
    // 名称缺失时回退为 URL，保证导入后条目可读
    let items: Vec<(String, String)> = parsed
        .into_iter()
        .map(|f| {
            let title = if f.title.is_empty() {
                f.xml_url.clone()
            } else {
                f.title
            };
            (title, f.xml_url)
        })
        .collect();

    let ids = Feed::import_batch(&pool, &items).await?;
    Ok(Some(ids))
}

// ─── 通用辅助：系统「另存为」对话框 ────────────────────────────────────────────

/// OPML 导出文件的默认名（仅作对话框初始值，用户可改）
const DEFAULT_OPML_FILENAME: &str = "readflow-subscriptions.opml";

/// 弹出系统「另存为」对话框，返回用户选定的绝对路径
///
/// 用 [`tokio::sync::oneshot`] 等待对话框的回调结果，而**不用** `blocking_save_file()`：
/// 命令跑在 tokio 工作线程上，阻塞该线程会挤占异步运行时。回调形式天然非阻塞，
/// 等待期间运行时仍能调度其它任务。
///
/// # 参数
/// * `app` - 应用句柄，用于取得对话框实例
/// * `default_name` - 对话框中预填的文件名（用户可改）
/// * `filter_name` - 文件类型过滤器的显示名（如「OPML 文件」）
/// * `extensions` - 允许的扩展名，不含点（如 `&["opml"]`）
///
/// # 返回值
/// * `Ok(Some(path))` - 用户选定的绝对路径
/// * `Ok(None)` - 用户取消；调用方应视为"什么都没发生"，不写盘也不报错
///
/// # 错误
/// 对话框异常关闭（回调未触发即断开），或所选路径无法解析为本地路径时返回错误信息
async fn pick_save_path(
    app: &tauri::AppHandle,
    default_name: &str,
    filter_name: &str,
    extensions: &[&str],
) -> Result<Option<String>, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_file_name(default_name)
        .add_filter(filter_name, extensions)
        .save_file(move |picked| {
            // 接收端可能已被丢弃（命令提前返回），发送失败无需处理
            let _ = tx.send(picked);
        });

    let picked = rx.await.map_err(|_| "保存对话框异常关闭".to_string())?;
    let Some(file_path) = picked else {
        return Ok(None);
    };
    let path = file_path
        .into_path()
        .map_err(|e| format!("无法解析所选保存路径: {}", e))?;
    Ok(Some(path.to_string_lossy().to_string()))
}

/// 弹出系统「打开文件」对话框，返回用户选定的绝对路径
///
/// 与 [`pick_save_path`] 对称：同样用 [`tokio::sync::oneshot`] 等待对话框回调结果，
/// 而**不用** `blocking_pick_file()` —— 命令跑在 tokio 工作线程上，阻塞它会挤占异步运行时。
///
/// 与「另存为」的唯一差别是不设置初始文件名（打开语义下无意义），只挂文件类型过滤器。
///
/// # 参数
/// * `app` - 应用句柄，用于取得对话框实例
/// * `filter_name` - 文件类型过滤器的显示名（如「SQLite 数据库」）
/// * `extensions` - 允许的扩展名，不含点（如 `&["db"]`）
///
/// # 返回值
/// * `Ok(Some(path))` - 用户选定的绝对路径
/// * `Ok(None)` - 用户取消；调用方应视为"什么都没发生"，不读文件也不报错
///
/// # 错误
/// 对话框异常关闭（回调未触发即断开），或所选路径无法解析为本地路径时返回错误信息
async fn pick_open_path(
    app: &tauri::AppHandle,
    filter_name: &str,
    extensions: &[&str],
) -> Result<Option<String>, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .add_filter(filter_name, extensions)
        .pick_file(move |picked| {
            // 接收端可能已被丢弃（命令提前返回），发送失败无需处理
            let _ = tx.send(picked);
        });

    let picked = rx.await.map_err(|_| "打开对话框异常关闭".to_string())?;
    let Some(file_path) = picked else {
        return Ok(None);
    };
    let path = file_path
        .into_path()
        .map_err(|e| format!("无法解析所选文件路径: {}", e))?;
    Ok(Some(path.to_string_lossy().to_string()))
}

/// 弹出系统「打开文件」对话框（**多选**），返回用户选定的全部绝对路径
///
/// 与 [`pick_open_path`] 同一套 oneshot 等待模式，差别只有回调形态：
/// `pick_files` 的回调给出 `Vec<FilePath>`，用户取消时是空 Vec（与"选了零个"
/// 不可区分，统一按取消处理）。
///
/// 文档导入是典型的多选场景——用户一次攒了一周的研报要一起入库，逐个选
/// 等于把复制粘贴的痛苦换了个形式。单文件上限不在此限制（单个大文件本身合法）。
async fn pick_open_paths(
    app: &tauri::AppHandle,
    filter_name: &str,
    extensions: &[&str],
) -> Result<Option<Vec<String>>, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .add_filter(filter_name, extensions)
        .pick_files(move |picked| {
            let _ = tx.send(picked);
        });

    let picked = rx.await.map_err(|_| "打开对话框异常关闭".to_string())?;
    let Some(files) = picked else {
        return Ok(None);
    };
    if files.is_empty() {
        return Ok(None);
    }
    let mut out = Vec::with_capacity(files.len());
    for file_path in files {
        let path = file_path
            .into_path()
            .map_err(|e| format!("无法解析所选文件路径: {}", e))?;
        out.push(path.to_string_lossy().to_string());
    }
    Ok(Some(out))
}

/// 导出全部订阅源为 OPML 文件（保存路径由用户在系统对话框中选择）
///
/// 刻意**先弹对话框再查库**：用户取消时直接返回，省掉一次读库与序列化。
///
/// OPML 的 `category` 属性由**文件夹名**填充（文件夹是本应用唯一的分组语义），
/// 未归入文件夹的源不写该属性。
///
/// # 返回值
/// * `Ok(Some(path))` - 已写入文件的绝对路径（前端据此提示"已导出到 …"）
/// * `Ok(None)` - 用户取消，未写任何文件
///
/// # 错误
/// 数据库连接或查询失败、文件写入失败时返回错误信息
#[tauri::command]
async fn feeds_export_opml(app: tauri::AppHandle) -> Result<Option<String>, String> {
    let Some(dest) =
        pick_save_path(&app, DEFAULT_OPML_FILENAME, "OPML 文件", &["opml"]).await?
    else {
        return Ok(None);
    };

    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let feeds = Feed::list_all(&pool).await?;
    let folders = Folder::list_all(&pool).await?;
    let xml = opml::export_opml(&feeds, &folders);

    // 用 tokio 的文件 API：命令跑在异步运行时里，同步写会短暂阻塞工作线程
    tokio::fs::write(&dest, xml)
        .await
        .map_err(|e| format!("写入 OPML 文件失败: {}", e))?;
    Ok(Some(dest))
}

/// 把一段前端生成的文本存成本地文件（保存路径由用户在系统对话框中选择）
///
/// 存在的意义是守住"**文件读写只在 Rust 侧**"这条边界：浏览器环境里的
/// `Blob` + `a.download` 在 Tauri 的 WebView 中行为不可靠（不会弹系统保存框，
/// 也可能被静默拦下），而让前端自己写盘则等于把任意路径写入能力暴露给渲染进程。
/// 统一走系统「另存为」对话框，用户显式选定路径——写入范围因此天然受限于用户意图。
///
/// 与 [`feeds_export_opml`] 是同一条通道、同一套语义，只是内容由调用方给定。
/// 典型用途：导出文章问答的对话记录为 Markdown。
///
/// # 参数
/// * `app` - 应用句柄，用于弹出系统保存对话框
/// * `default_name` - 对话框中预填的文件名（用户可改）
/// * `filter_name` - 文件类型过滤器的显示名（如「Markdown 文件」）
/// * `extensions` - 允许的扩展名，不含点（如 `&["md"]`）
/// * `content` - 待写入的完整文本
///
/// # 返回值
/// * `Ok(Some(path))` - 已写入文件的绝对路径（前端据此提示"已导出到 …"）
/// * `Ok(None)` - 用户取消，未写任何文件
///
/// # 错误
/// 对话框异常关闭、路径无法解析或文件写入失败时返回错误信息
#[tauri::command]
async fn save_text_file(
    app: tauri::AppHandle,
    default_name: String,
    filter_name: String,
    extensions: Vec<String>,
    content: String,
) -> Result<Option<String>, String> {
    // 先弹对话框再做事：用户取消时直接返回，不做任何多余工作
    let ext_refs: Vec<&str> = extensions.iter().map(|s| s.as_str()).collect();
    let Some(dest) = pick_save_path(&app, &default_name, &filter_name, &ext_refs).await? else {
        return Ok(None);
    };

    tokio::fs::write(&dest, content)
        .await
        .map_err(|e| format!("写入文件失败: {}", e))?;
    Ok(Some(dest))
}

/// 手动触发所有订阅源刷新
///
/// 优先复用全局刷新管理器（它持有调度所需的频率与时间戳状态），
/// 若管理器尚未就绪则退化为一次性直连刷新。
///
/// # 返回值
/// 本次刷新新增的文章数量
///
/// # 错误
/// 管理器可用时：返回管理器的刷新结果；
/// 降级路径下：数据库连接失败或源列表读取失败时返回错误信息
///
/// # 注意
/// 无论走哪条路径，刷新过程都会逐源广播 `refresh-progress` 事件，
/// 前端据此实时更新侧边栏未读数与 n/m 进度；单个源抓取或入库失败只打印日志并继续，
/// 否则一个失效的 RSS 源会让整体刷新无法完成。
#[tauri::command]
async fn feeds_refresh(app: tauri::AppHandle) -> Result<i64, String> {
    // 优先使用全局管理器
    //
    // 用块包裹是为了让 MutexGuard 在块结束时释放再进入后续 await，
    // 否则 guard 会跨越整个降级路径持有锁，阻塞其它可能访问该全局量的命令。
    {
        if let Some(manager) = REFRESH_MANAGER.lock().await.as_ref() {
            return manager.manual_refresh(&app).await;
        }
    }

    // 降级方案：直接刷新（复用调度器的统一实现，逐源进度广播行为与管理器路径一致）
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    scheduler::refresh_all_feeds(&pool, Some(&app)).await
}

// ─── Article Commands ──────────────────────────────────────────────────────────

/// 获取指定订阅源的文章列表（分页 + 排序）
///
/// # 参数
/// * `feed_id` - 订阅源 ID；`null` 表示全部订阅源（统一时间线）
/// * `tag_id` - 标签 ID；`null` 表示不按标签筛选（可与 `feed_id` 叠加）
/// * `bookmarked` - `true` 时只返回已收藏的文章（书签视图）；`null` / `false` 均不筛选。
///   该范围必须在后端过滤——前端每页只有 50 条，收藏散落在上千条历史里时
///   靠「加载更多」逐步露出既慢又会让 `hasMore` 失真
/// * `unread` - `true` 时只返回未读的文章（未读视图）；`null` / `false` 均不筛选。
///   理由同 `bookmarked`：未读同样会散落在上千条历史里
/// * `sort` - 排序方式：`latest`（默认，最新）/ `score`（重要，按实体评分）/ `title`（名称）；
///   无法识别的值回退 `latest`，前端无需先做白名单校验
/// * `limit` - 每页数量
/// * `offset` - 偏移量
///
/// # 返回值
/// 文章列表，按 `sort` 指定的顺序排列（缺少排序字段的条目排在末尾）；每篇的 `tags` 已挂载
///
/// # 错误
/// 数据库连接或查询失败时返回错误信息
#[tauri::command]
async fn articles_list(
    feed_id: Option<i64>,
    tag_id: Option<i64>,
    bookmarked: Option<bool>,
    unread: Option<bool>,
    sort: Option<String>,
    limit: i64,
    offset: i64,
    user_preference: Option<String>,
) -> Result<Vec<Article>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let sort = ArticleSort::from_key(sort.as_deref().unwrap_or("latest"));
    Article::list_by_feed(&pool, feed_id, tag_id, bookmarked, unread, sort, limit, offset, user_preference.as_deref()).await
}

/// 获取文章详情
///
/// # 参数
/// * `id` - 文章 ID
///
/// # 返回值
/// 文章存在时 `Some(article)`；不存在时 `None`（**不视为错误**，
/// 前端据此渲染空态，而非弹出错误提示）
///
/// # 错误
/// 数据库连接或查询失败时返回错误信息
#[tauri::command]
async fn article_get(id: i64) -> Result<Option<Article>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Article::get_by_id(&pool, id).await
}

/// 标记文章为已读
///
/// # 参数
/// * `id` - 文章 ID
///
/// # 注意
/// 此处不同步 `feeds.unread_count`，未读计数由刷新流程末尾的批量重算负责；
/// 前端的侧边栏数字因此可能存在短暂滞后，直到下次刷新。
///
/// # 错误
/// 数据库写入失败时返回错误信息
#[tauri::command]
async fn article_read(id: i64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Article::mark_as_read(&pool, id).await
}

/// 切换文章收藏状态
///
/// # 参数
/// * `id` - 文章 ID
///
/// # 返回值
/// 收藏后的状态（true=已收藏，false=已取消）
///
/// # 错误
/// 文章不存在或数据库写入失败时返回错误信息
#[tauri::command]
async fn article_bookmark(id: i64) -> Result<bool, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Article::toggle_bookmark(&pool, id).await
}

/// 设置文章的用户偏好标记（喜欢/跳过/取消）
///
/// 用户点击文章列表中的 👍/👎 按钮时触发，后端将结果写入 `articles.user_preference`。
/// 该字段参与列表过滤（`user_preference: Option<&str>`），`like` 文章会被**提升排序权重**，
/// `skip` 文章会被**降权或隐藏**，具体由前端 `viewFilter` 决定展示逻辑。
///
/// # 参数
/// * `id` - 文章 ID
/// * `preference` - `"like"`（喜欢）/ `"skip"`（跳过）/ `""`（取消标记）
///
/// # 错误
/// 文章不存在、数据库写入失败、或 preference 非法时返回错误信息
#[tauri::command]
async fn article_preference_set(id: i64, preference: String) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Article::set_user_preference(&pool, id, &preference).await
}

/// 统计未读文章数（可按订阅源 / 标签限定范围）
///
/// 供列表栏顶部「全部已读」按钮使用：单源 / 全部视图的未读数能从前端已有的
/// `feeds.unread_count` 直接拿到，但**标签视图没有预存数字**（标签横跨所有源），
/// 只能回后端数一次，否则按钮的计数会退化成"已加载那几页里的未读"。
///
/// # 参数
/// * `feed_id` - 订阅源 ID；`null` 表示不限源
/// * `tag_id` - 标签 ID；`null` 表示不限标签（两者可叠加）
///
/// # 返回值
/// 满足范围的未读文章条数
///
/// # 错误
/// 数据库连接或查询失败时返回错误信息
#[tauri::command]
async fn articles_unread_count(feed_id: Option<i64>, tag_id: Option<i64>) -> Result<i64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Article::count_unread(&pool, feed_id, tag_id).await
}

/// 将文章导出为 Markdown 笔记写入用户配置的 Obsidian Vault 目录
///
/// 委托 `obsidian::export_to_vault` 完成「读取文章 → 拼装 Markdown → 落盘」全流程，
/// 本命令只做"取参数 → 建连接 → 调下层"的薄边界职责（符合命令层不写业务逻辑的规则）。
///
/// 详细的导出策略（Vault 路径 / 导出目录 / 译文优先 / frontmatter 结构）见
/// [`obsidian::export_to_vault`] 文档。
///
/// # 参数
/// * `article_id` - 待导出的文章 ID
///
/// # 返回值
/// 成功时返回人类可读的提示（含相对路径），如 `已导出到 ReadFlow/标题.md`
///
/// # 错误
/// 文章不存在、Vault 路径未配置、目录不可写或写入失败时返回错误信息（字符串）
#[tauri::command]
async fn article_export_obsidian(article_id: i64) -> Result<String, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    obsidian::export_to_vault(&pool, article_id).await
}

// ─── 本地 Markdown 笔记 ─────────────────────────────────────────────────────
//
// 命令层只做「取参数 → 建连接 → 调下层」的薄边界，业务逻辑全在 `notes` 模块。
// 唯一多走一步的是 `notes_create` 带内容的情况：先建文件再写内容，而不是给
// `notes::create` 加一个"可空内容"参数——那会让"新建空白笔记"与"从草稿新建"
// 两条路径在同一个函数里分叉，读起来要一直记着"这个参数什么时候是 None"。

/// 读取当前笔记根目录（未配置或目录已不存在时返回 null）
#[tauri::command]
async fn notes_root() -> Result<Option<String>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Ok(notes::root(&pool)
        .await?
        .map(|p| p.to_string_lossy().to_string()))
}

/// 弹系统目录选择框，选中后保存为笔记根目录并全量重扫
///
/// 用户取消时返回 `None`（不是错误）——取消是正常操作。
#[tauri::command]
async fn notes_pick_root(app: AppHandle) -> Result<Option<notes::ScanReport>, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog().file().pick_folder(move |picked| {
        // 接收端可能已丢弃，发送失败无需处理
        let _ = tx.send(picked);
    });
    let picked = rx.await.map_err(|_| "选择目录的对话框异常关闭".to_string())?;
    let Some(file_path) = picked else {
        return Ok(None);
    };
    let path = file_path
        .into_path()
        .map_err(|e| format!("无法解析所选目录: {}", e))?;
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Setting::set(&pool, notes::KEY_ROOT, &path.to_string_lossy()).await?;
    // 换根目录必须全量重扫：旧索引里的相对路径在新根下指向别的东西
    let report = notes::scan(&pool, true).await?;
    Ok(Some(report))
}

/// 手动填写笔记根目录（设置页的输入框），保存后全量重扫
///
/// 传空串表示清除配置并清空索引——列表里不该留下"不存在的根目录下的笔记"。
#[tauri::command]
async fn notes_save_root(path: String) -> Result<notes::ScanReport, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let trimmed = path.trim();
    if trimmed.is_empty() {
        Setting::set(&pool, notes::KEY_ROOT, "").await?;
        notes::clear_index(&pool).await?;
        return Ok(notes::ScanReport {
            added: 0,
            updated: 0,
            removed: 0,
            total: 0,
        });
    }
    let dir = std::path::PathBuf::from(trimmed);
    if !dir.is_dir() {
        return Err(format!("目录不存在或不是文件夹：{}", trimmed));
    }
    Setting::set(&pool, notes::KEY_ROOT, trimmed).await?;
    notes::scan(&pool, true).await
}

/// 增量扫描笔记目录（`full = true` 时忽略 mtime 全量重解析）
#[tauri::command]
async fn notes_scan(full: bool) -> Result<notes::ScanReport, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    notes::scan(&pool, full).await
}

/// 从索引读笔记列表（`kind` 传空表示全部）
#[tauri::command]
async fn notes_list(kind: String, query: String) -> Result<Vec<notes::NoteMeta>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    notes::list(&pool, &kind, &query).await
}

/// 按标题搜索笔记（编辑器内 `[[` 内联引用用）
///
/// 名字带 `_titles` 是为了和 `research::search` 那个 `notes_search` 区分：那个是
/// "检索我写过的东西"（高亮/论点/证据），这个是"给内联引用找目标"。
#[tauri::command]
async fn notes_titles_search(query: String, limit: i64) -> Result<Vec<notes::NoteMeta>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    notes::search_titles(&pool, &query, limit.clamp(1, 50)).await
}

/// 读取一篇笔记的正文与 mtime
#[tauri::command]
async fn notes_read(rel_path: String) -> Result<notes::NoteFile, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    notes::read(&pool, &rel_path).await
}

/// 保存笔记（带 mtime 冲突检测，返回写入后的新 mtime）
#[tauri::command]
async fn notes_write(
    rel_path: String,
    content: String,
    expect_mtime: i64,
) -> Result<i64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    notes::write(&pool, &rel_path, &content, expect_mtime).await
}

/// 新建笔记；`content` 非空时用它覆盖默认骨架（汇编草稿走这条）
#[tauri::command]
async fn notes_create(
    title: String,
    folder: String,
    content: Option<String>,
) -> Result<String, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let rel = notes::create(&pool, &title, &folder).await?;
    if let Some(body) = content {
        notes::write(&pool, &rel, &body, 0).await?;
    }
    Ok(rel)
}

/// 把 Agent 的一轮问答存成笔记（正文接在骨架后，frontmatter 由后端生成）
///
/// 为什么不让前端传整篇内容：`readflow_id` 是笔记索引与批注的稳定身份，
/// 由前端自己编会让两边各自发明 ID 格式，日后改名 / 移动就对不上。
///
/// # 参数
/// * `title` - 笔记标题（前端默认取问题前 40 字，用户可改）
/// * `body` - Markdown 正文（问题 / 结论 / 引用）
///
/// # 返回值
/// 新笔记的相对路径
#[tauri::command]
async fn notes_save_digest(title: String, body: String) -> Result<String, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    notes::create_with_body(&pool, &title, &body).await
}

/// 重命名笔记：文件名 + frontmatter 的 `title:` + 正文首个 `# ` 一起改
///
/// 三处必须同步：只改文件名，Obsidian 里的标题还是旧的；只改 H1，列表排序不变。
/// 索引只改 `rel_path`，行 id 不变——批注与双链都挂在 id 上，删旧建新会断。
///
/// # 返回值
/// 新的相对路径（标题没变时与入参相同）
#[tauri::command]
async fn notes_rename(rel_path: String, new_title: String) -> Result<String, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    notes::rename(&pool, &rel_path, &new_title).await
}

/// 让模型根据正文起一个标题
///
/// 只返回标题字符串，不落盘：改不改、改成什么由用户在编辑器里确认。
#[tauri::command]
async fn notes_suggest_title(content: String) -> Result<String, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    notes::suggest_title(&pool, &content).await
}

/// 保存粘贴 / 拖入的图片到笔记的附件目录
///
/// # 参数
/// * `rel_path` - 当前笔记的相对路径（用来给附件起名，同时确定笔记根目录）
/// * `file_name` - 原始文件名（只用扩展名，主名由笔记名 + 时间戳生成）
/// * `data` - 图片字节。走字节而不是路径：剪贴板里的图片没有路径
///
/// # 返回值
/// 附件在笔记根目录下的相对路径（`附件/xxx.png`），前端拼进 `![](<路径>)`
#[tauri::command]
async fn notes_save_attachment(
    rel_path: String,
    file_name: String,
    data: Vec<u8>,
) -> Result<String, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    notes::save_attachment(&pool, &rel_path, &file_name, &data).await
}

/// 删除笔记（移进根目录下的回收目录，不真删）
#[tauri::command]
async fn notes_delete(rel_path: String) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    notes::delete(&pool, &rel_path).await
}

/// 哪些笔记引用了这篇文章（含只引用了其中某句高亮的）
#[tauri::command]
async fn notes_backlinks_article(article_id: i64) -> Result<Vec<notes::Backlink>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    notes::backlinks_of_article(&pool, article_id).await
}

/// 哪些笔记链到了这篇笔记
#[tauri::command]
async fn notes_backlinks_note(note_id: i64) -> Result<Vec<notes::Backlink>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    notes::backlinks_of_note(&pool, note_id).await
}

/// 一篇笔记引用了什么（正向出边）
#[tauri::command]
async fn notes_links(note_id: i64) -> Result<Vec<(String, i64, String)>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    notes::links_of_note(&pool, note_id).await
}

/// 把一篇文章的高亮与批注汇编成笔记草稿（只返回文本，不落盘）
#[tauri::command]
async fn notes_compile_article(article_id: i64) -> Result<notes::CompileDraft, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    notes::compile_article(&pool, article_id).await
}

// ─── 资料库：PDF 文档 + 高亮批注 ─────────────────────────────────────────────

/// 导入对话框接受的扩展名
///
/// Markdown 走笔记（[`notes::import_file`]），其余走资料库（[`documents::import`]）。
/// 这个顺序也是对话框里类型过滤的显示顺序。
const IMPORT_EXTS: &[&str] = &[
    "pdf", "md", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "csv", "png", "jpg", "jpeg", "webp",
    "gif", "bmp",
];

/// 这个路径是不是 Markdown（大小写不敏感的 `.md`）
fn is_markdown(path: &std::path::Path) -> bool {
    path.extension().map(|e| e.eq_ignore_ascii_case("md")).unwrap_or(false)
}

/// 导入资料：弹系统多选对话框 → 按类型分流 → 逐条返回结果
///
/// - **Markdown → 笔记**：复制进笔记目录的 `导入/` 子文件夹，成为一篇普通笔记。
///   它可编辑、可双链、可批注，所以不放进"只读原件"那一类；
/// - **其余 → 资料库**：复制进应用数据目录，应用只管归档与打开——PDF、图片能
///   直接在应用内看，Word / Excel / PowerPoint 交给系统里的软件。
///
/// 对话框在 Rust 侧弹出（与 [`pick_open_paths`] 同一条通道）：WebView 弹文件框
/// 需要 capabilities 授权，而本项目约定对话框类能力只在 Rust 侧调用、不给
/// WebView 授权。用户取消（未选任何文件）返回空列表。
///
/// # 返回值
/// 逐条导入结果，顺序与所选文件一致（成功带元数据或笔记路径、失败带原因）。
/// 单文件失败不影响其余文件——没配置笔记目录时 Markdown 逐个报错，同批的
/// PDF 照常入库。
#[tauri::command]
async fn documents_import(app: tauri::AppHandle) -> Result<Vec<documents::ImportResult>, String> {
    let Some(paths) = pick_open_paths(&app, "资料（文档、图片或 Markdown）", IMPORT_EXTS).await?
    else {
        return Ok(Vec::new());
    };
    let pool = db_pool().await.map_err(|e| e.to_string())?;

    let (md_paths, doc_paths): (Vec<String>, Vec<String>) =
        paths.iter().cloned().partition(|p| is_markdown(std::path::Path::new(p)));

    let mut doc_results = documents::import(&app, &pool, &doc_paths).await?.into_iter();
    // Markdown 逐个串行导入：一次导入也就几个文件，并发读盘换不来可感知的速度，
    // 却让"同名的两个文件谁拿到 (2)"变成竞态
    let mut md_results = Vec::with_capacity(md_paths.len());
    for p in &md_paths {
        let result = match notes::import_file(&pool, std::path::Path::new(p)).await {
            Ok(note_path) => documents::ImportResult {
                ok: true,
                document: None,
                note_path: Some(note_path),
                error: String::new(),
            },
            Err(error) => documents::ImportResult {
                ok: false,
                document: None,
                note_path: None,
                error,
            },
        };
        md_results.push(result);
    }
    let mut md_results = md_results.into_iter();

    // 结果按用户所选的原始顺序回传：前端按顺序提示、打开第一个成功的
    Ok(paths
        .iter()
        .map(|p| {
            if is_markdown(std::path::Path::new(p)) {
                md_results.next().expect("结果数与 Markdown 文件数一致")
            } else {
                doc_results.next().expect("结果数与资料文件数一致")
            }
        })
        .collect())
}

/// 全部 PDF 文档列表（按导入时间倒序）
#[tauri::command]
async fn documents_list() -> Result<Vec<documents::DocumentMeta>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    documents::list(&pool).await
}

/// 删除一份资料（删应用内副本 + 库行 + 批注；用户原文件不受影响）
#[tauri::command]
async fn documents_delete(app: tauri::AppHandle, id: i64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    documents::delete(&app, &pool, id).await
}

/// 读取资料副本字节（裸二进制 IPC，PDF 交给 pdf.js、图片转 blob URL）
#[tauri::command]
async fn documents_read_bytes(
    app: tauri::AppHandle,
    id: i64,
) -> Result<tauri::ipc::Response, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let bytes = documents::read_bytes(&app, &pool, id).await?;
    Ok(tauri::ipc::Response::new(bytes))
}

/// 用系统里默认的程序打开一份资料（Word / Excel / PowerPoint 用）
#[tauri::command]
async fn documents_open_external(app: tauri::AppHandle, id: i64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    documents::open_with_system(&app, &pool, id).await
}

/// 回传 PDF 全文（前端 pdf.js 逐页抽取后调用），入库并进全文索引，返回最新元数据
#[tauri::command]
async fn documents_save_pdf_text(
    id: i64,
    pages_text: Vec<String>,
) -> Result<documents::DocumentMeta, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    documents::save_pdf_text(&pool, id, &pages_text).await
}

/// 从两个可选参数里解出批注归属：恰好传一个
///
/// 两个都不传或都传是前端的调用错误，直接报错而不是悄悄挑一个。
fn annotation_target(doc_id: Option<i64>, note_id: Option<i64>) -> Result<documents::Target, String> {
    match (doc_id, note_id) {
        (Some(id), None) if id > 0 => Ok(documents::Target::Doc(id)),
        (None, Some(id)) if id > 0 => Ok(documents::Target::Note(id)),
        _ => Err("批注必须且只能归属一份 PDF 文档或一篇笔记".to_string()),
    }
}

/// 某份 PDF / 某篇笔记的全部高亮批注（`docId` 与 `noteId` 二选一）
#[tauri::command]
async fn doc_annotations_list(
    doc_id: Option<i64>,
    note_id: Option<i64>,
) -> Result<Vec<documents::DocAnnotation>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    documents::annotations_list(&pool, annotation_target(doc_id, note_id)?).await
}

/// 新建一条高亮（可带批注），返回新 id
///
/// `docId` 与 `noteId` 二选一。`page` / `rects` 只有 PDF 用；`prefix` / `suffix`
/// 只有笔记用（引文锚点的前后文）。另一边不传即可。
#[tauri::command]
async fn doc_annotation_add(
    doc_id: Option<i64>,
    note_id: Option<i64>,
    page: Option<i64>,
    rects: Option<Vec<documents::HlRect>>,
    prefix: Option<String>,
    suffix: Option<String>,
    color: String,
    text: String,
    note: String,
) -> Result<i64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    documents::annotation_add(
        &pool,
        annotation_target(doc_id, note_id)?,
        page.unwrap_or(0),
        rects.unwrap_or_default(),
        prefix.as_deref().unwrap_or(""),
        suffix.as_deref().unwrap_or(""),
        &color,
        &text,
        &note,
    )
    .await
}

/// 更新批注文本（空串 = 清空批注，高亮保留）
#[tauri::command]
async fn doc_annotation_update_note(id: i64, note: String) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    documents::annotation_update_note(&pool, id, &note).await
}

/// 删除一条批注
#[tauri::command]
async fn doc_annotation_delete(id: i64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    documents::annotation_delete(&pool, id).await
}

/// 精确设置文章的已读 / 未读状态
///
/// 见 [`db::Article::set_read`]：写入状态并同步所属订阅源的 `unread_count`，
/// 使正文工具条的"标记为已读/未读"按钮可以双向切换，且侧边栏未读角标即时更新。
///
/// # 参数
/// * `id` - 文章 ID
/// * `is_read` - true=标记为已读，false=标记为未读
///
/// # 错误
/// 数据库写入失败或所属源未读数重算失败时返回错误信息
#[tauri::command]
async fn article_set_read(id: i64, is_read: bool) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Article::set_read(&pool, id, is_read).await
}

/// 记录文章的阅读进度（正文滚动比例）
///
/// 见 [`db::Article::set_progress`]：由前端在正文滚动时节流上报，
/// 供重开该文时恢复上次的阅读位置。
///
/// **刻意不做参数校验、也不返回内容**：进度不是关键路径，前端静默失败即可；
/// 越界与非有限值统一由 `set_progress` 内部 clamp，避免边界逻辑在两处各写一遍。
///
/// # 参数
/// * `id` - 文章 ID
/// * `progress` - 滚动比例，0.0 = 顶部，1.0 = 底部
///
/// # 错误
/// 数据库写入失败时返回错误信息（前端忽略，不打断阅读）
#[tauri::command]
async fn article_set_progress(id: i64, progress: f64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Article::set_progress(&pool, id, progress).await
}

/// 批量标记文章为已读（文章列表顶部"全部已读"按钮触发）
///
/// 见 [`db::Article::mark_all_read`]：按 `feed_id` / `tag_id` 范围一次性置已读，
/// 并统一重算所有订阅源的未读数，保证批量操作后侧边栏数字立即归零。
///
/// # 参数
/// * `feed_id` - 订阅源 ID；`null` 表示不按源限定
/// * `tag_id` - 标签 ID；`null` 表示不按标签限定。标签视图下必须传入，
///   否则"全部已读"会越界清空全库未读
///
/// # 返回值
/// 实际被更新的文章行数（已读的不重复计入）
///
/// # 错误
/// 数据库写入或重算未读数失败时返回错误信息
#[tauri::command]
async fn articles_mark_all_read(
    feed_id: Option<i64>,
    tag_id: Option<i64>,
) -> Result<u64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Article::mark_all_read(&pool, feed_id, tag_id).await
}

/// 只刷新指定的单个订阅源（文章列表顶部"刷新当前源"按钮触发）
///
/// 与 [`feeds_refresh`]（全量刷新所有源）不同，本命令只抓取传入的这一个源，
/// 适合"当前列表明明有新内容却没显示"时的局部重试，避免把时间花在无关的源上。
/// 流程与全量刷新一致：抓取 → 入库（去重更新）→ 同步图标 → 更新 last_fetch_at → 重算该源未读数，
/// 并广播一次 `refresh-progress` 事件（done=1/total=1），驱动前端未读数即时更新。
///
/// # 参数
/// * `feed_id` - 待刷新的订阅源 ID
/// * `app` - 发起本次刷新的应用句柄（透传给进度事件广播）
///
/// # 返回值
/// 本次新增的文章条数
///
/// # 错误
/// 源不存在、抓取失败或写入失败时返回错误信息
#[tauri::command]
async fn feeds_refresh_one(feed_id: i64, app: tauri::AppHandle) -> Result<i64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    // 先用 ID 取回该源的完整信息（url 等），源不存在时明确报错
    let feed = match Feed::get_by_id(&pool, feed_id).await? {
        Some(f) => f,
        None => return Err(format!("订阅源不存在: id={}", feed_id)),
    };

    // RSSHub 实例地址：迁移判断要用。手动刷新单源时额度就是 1——
    // 用户点一次刷新，换一次实例已经是极限，再多就变成"点了没反应".
    let rsshub_base = Setting::get(&pool, "rsshub_base_url")
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
    let (result, used_url, migrated) =
        scheduler::fetch_with_relocation(&feed.url, &rsshub_base, true).await;
    if migrated {
        // 地址变了就落库：否则下次刷新又回到那个死实例上，白换一次
        if let Err(e) = Feed::update(&pool, feed.id, Some(&used_url), &feed.name, feed.folder_id)
            .await
        {
            eprintln!("迁移后更新 {} 的地址失败: {}", feed.name, e);
        } else if let Some(origin) = rsshub::origin_of(&used_url) {
            if let Err(e) = Setting::set(&pool, "rsshub_base_url", &origin).await {
                eprintln!("迁移后写回实例地址失败: {}", e);
            }
        }
    }

    match result {
        Ok(parsed) => {
            // 入库：store_items 内部按 UNIQUE(feed_id, guid) 去重，返回实际新增条数
            let count = rss::store_items(&pool, feed.id, &feed.name, &parsed.items)
                .await
                .map_err(|e| format!("存储 {} 失败: {}", feed.name, e))?;
            // 图标同步：仅在值变化时写库（与 feeds_refresh 同一约定，避免每轮无谓 UPDATE）
            if let Some(icon) = &parsed.icon {
                if feed.icon.as_deref().unwrap_or("") != icon {
                    if let Err(e) = Feed::update_icon(&pool, feed.id, icon).await {
                        eprintln!("更新 {} 的图标失败: {}", feed.name, e);
                    }
                }
            }
            // 标记本次尝试时间并清空上一次的错误状态（"尝试过"而非"有新内容"，
            // 避免时效源被高频重试）；两条写操作合并为一条 UPDATE，少一次往返
            sqlx::query(
                "UPDATE feeds SET last_fetch_at = CURRENT_TIMESTAMP, last_error = NULL WHERE id = ?",
            )
            .bind(feed.id)
            .execute(&pool)
            .await
            .map_err(|e| e.to_string())?;
            // 重算该源未读数、写回 feeds 表并广播单源进度事件（done=1/total=1）。
            // 复用调度器的 emit_feed_progress，与全量刷新的载荷格式保持一致；
            // 该函数对 SQL/事件失败自带日志兜底，不影响本次刷新结果
            scheduler::emit_feed_progress(
                &pool,
                Some(&app),
                feed.id,
                &feed.name,
                count,
                1,
                1,
                None,
                migrated.then(|| used_url.clone()),
            )
            .await;
            Ok(count)
        }
        // 抓取失败：先把错误原因写入源级状态并广播（前端据此在源旁显示错误图标），
        // 再返回错误文案由前端提示——不静默吞掉，否则用户以为刷新成功
        Err(e) => {
            if let Err(werr) = sqlx::query("UPDATE feeds SET last_error = ? WHERE id = ?")
                .bind(&e)
                .bind(feed.id)
                .execute(&pool)
                .await
            {
                eprintln!("写入 {} 的错误状态失败: {}", feed.name, werr);
            }
            scheduler::emit_feed_progress(
                &pool,
                Some(&app),
                feed.id,
                &feed.name,
                0,
                1,
                1,
                Some(e.clone()),
                None,
            )
            .await;
            Err(format!("抓取 {} 失败: {}", feed.name, e))
        }
    }
}

// ─── Settings Commands ─────────────────────────────────────────────────────────

/// 获取所有设置
///
/// # 返回值
/// 全部 key-value 条目（`settings` 表的全量快照）
///
/// # 错误
/// 数据库连接或查询失败时返回错误信息
#[tauri::command]
async fn settings_get_all() -> Result<Vec<Setting>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    Setting::get_all(&pool).await
}

/// 设置或更新一个配置项
///
/// # 参数
/// * `key` - 设置键
/// * `value` - 设置值（原始字符串；复杂结构请由前端先序列化为 JSON 文本）
///
/// # 返回值
/// 实际落库的值。绝大多数情况与入参相同，但 `proxy_url` 会被归一化
/// （补全协议前缀），调用方应当用这个返回值回填本地缓存，否则界面显示的
/// 和库里存的是两份不一致的字符串，下次重启会"自己变了"。
///
/// # 错误
/// 数据库写入失败、或 `proxy_url` 格式不合法时返回错误信息
///
/// # 注意
/// 底层走 UPSERT，同一 key 重复写入是幂等的更新而非插入。
/// 由于值不加校验，API Key 等敏感项也以明文落库。
///
/// `proxy_url` 是唯一的例外，见下方注释——它写错会让全部网络请求一起失败。
#[tauri::command]
async fn settings_set(key: String, value: String) -> Result<String, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;

    // 代理地址先校验、再落库、最后才切换生效值。
    // 顺序是刻意的：写错的地址一旦进了库，下次启动会让**所有**订阅源、AI 请求、
    // 行情同步一起走一个连不上的代理，表现成"应用整体断网"——比不配代理难排查
    // 得多。落库存归一化后的值（补全协议前缀），否则下次回填会与用户输入不一致。
    if key == "proxy_url" {
        let normalized = net::normalize_proxy(&value)?;
        Setting::set(&pool, &key, &normalized).await?;
        net::set_proxy(&normalized)?;
        return Ok(normalized);
    }

    Setting::set(&pool, &key, &value).await?;
    Ok(value)
}

/// 获取全库数据统计
///
/// 委托 `db::get_stats` 一次性汇总订阅源数、文章总数、已读/未读/收藏分布，
/// 供前端"数据"标签页展示。结果只读、无副作用。
///
/// # 返回值
/// 包含各项计数的 [`db::Stats`] 快照
///
/// # 错误
/// 数据库查询失败时返回错误信息
#[tauri::command]
async fn db_stats() -> Result<db::Stats, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::get_stats(&pool).await
}

/// 数据库备份（把 SQLite 文件导出到用户选定的路径）
///
/// 与 OPML 导出同一套交互：先弹系统「另存为」对话框，再把数据库文件复制过去。
/// **不再经 Base64 走 IPC**——数据库可能达到数百 MB，Base64 会让体积膨胀约 1/3，
/// 还要在前后端之间多传一份；由 Rust 直接复制文件既省内存也省时间。
///
/// 直接复制主库文件成立的前提是**未启用 WAL**（本项目使用 SQLite 默认的 journal
/// 模式，所有数据都在主库文件内）；若将来改用 WAL，这里必须先做一次 checkpoint，
/// 否则会漏掉尚在 `-wal` 文件里的已提交数据。
///
/// # 返回值
/// * `Ok(Some(path))` - 已写入的备份文件绝对路径
/// * `Ok(None)` - 用户取消，未写任何文件
///
/// # 错误
/// 数据库文件读取或复制失败时返回错误信息
#[tauri::command]
async fn db_backup(app: tauri::AppHandle) -> Result<Option<String>, String> {
    let Some(dest) =
        pick_save_path(&app, &db::default_backup_file_name(), "SQLite 数据库", &["db"]).await?
    else {
        return Ok(None);
    };

    db::db_backup_to(&app, &dest).await?;
    Ok(Some(dest))
}

/// 数据库恢复（用指定的备份文件覆盖当前数据库）
///
/// **文件的选择与读取都在后端**：先弹系统「打开文件」对话框，用户取消则直接返回；
/// 选中后交给 [`db::db_restore_from`] 完成校验、留底与覆盖。与 [`db_backup`] 对称，
/// 不再把整个数据库 Base64 编码后经 IPC 传一遍（几百 MB 会膨胀约 1/3 并多占一份内存）。
///
/// 覆盖后已建立的连接池仍指向旧库，**必须重启应用**才能真正加载新数据；
/// 前端在展示完"已恢复"提示后调用 [`app_restart`] 完成重启。
///
/// # 返回值
/// * `Ok(Some(path))` - 实际用于恢复的备份文件绝对路径
/// * `Ok(None)` - 用户取消，未做任何改动
///
/// # 错误
/// 所选文件不是有效的 SQLite 数据库、所选文件就是当前库、留底或覆盖失败时返回错误信息
#[tauri::command]
async fn db_restore(app: tauri::AppHandle) -> Result<Option<String>, String> {
    let Some(src) = pick_open_path(&app, "SQLite 数据库", &["db"]).await? else {
        return Ok(None);
    };
    db::db_restore_from(&app, &src).await?;
    Ok(Some(src))
}

/// 重启应用进程
///
/// 数据库恢复后必须重启，才能让已建立的连接池（以及后台刷新调度器持有的长连接）
/// 切换到新库——否则旧连接可能把旧页缓存写回新文件，造成数据混杂。
///
/// 刻意**由前端在展示完提示之后再调用**，而不是在 [`db_restore`] 内部直接重启：
/// 命令的返回值需要先送达前端，否则用户看不到"已从 … 恢复"的反馈。
///
/// # 注意
/// 本命令不会正常返回：`AppHandle::restart` 的返回类型是 `!`，进程会被直接替换。
#[tauri::command]
fn app_restart(app: tauri::AppHandle) {
    app.restart();
}

/// 立即按保留策略清理旧文章
///
/// 前端把「已读保留天数 / 未读保留天数」传进来，与后台自动清理共用
/// [`db::cleanup_articles`] 的同一套判据。「被引用豁免」恒为开启（见 [`db::RetentionPolicy`]）。
///
/// # 参数
/// * `read_days` - 已读文章保留天数；`0` 表示不清理已读文章
/// * `unread_days` - 未读文章保留天数；`0` 表示未读永久保留
///
/// # 返回值
/// 被删除的文章条数（前端据此提示"已清理 N 篇"）
///
/// # 错误
/// 数据库删除或重算未读计数失败时返回错误信息
#[tauri::command]
async fn db_cleanup(read_days: i64, unread_days: i64) -> Result<u64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::cleanup_articles(
        &pool,
        db::RetentionPolicy {
            read_days,
            unread_days,
            keep_referenced: true,
        },
    )
    .await
}

/// 删除单篇文章（硬删除，不可撤销）
///
/// 走与批量清理相同的两阶段流程：先把引用表的 `article_id` 置空（保留标题 / 来源等
/// 快照），再删文章行。区别只在范围——用户明确要删的那一篇不必等保留策略到期。
///
/// # 参数
/// * `article_id` - 待删文章 id
///
/// # 错误
/// 文章不存在（可能已被清理）、脱钩或删除失败时返回错误
#[tauri::command]
async fn article_delete(article_id: i64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::delete_article(&pool, article_id).await
}

/// 读取数据库磁盘占用（总大小 + 可回收空间）
///
/// 数据管理页用它显示「现在 530 MB，其中 141 MB 可压缩」。两个数分开给，
/// 前端才能说清压缩能带来多少收益，而不是只报一个总数。
#[tauri::command]
async fn db_disk_usage(app: tauri::AppHandle) -> Result<db::DiskUsage, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::disk_usage(&app, &pool).await
}

/// 压缩数据库（VACUUM），压缩前自动备份
///
/// **会独占数据库**：执行期间其他读写全部阻塞，需要约 2 倍库大小的临时空间，
/// 因此只作为用户主动点击的按钮，不放进自动清理流程。返回压缩前后的字节数，
/// 前端据此提示「已释放 141 MB」。FTS 索引段合并由 [`db::vacuum`] 内部完成
/// （合并失败不阻断压缩，原因随报告返回）。
///
/// # 错误
/// 备份失败、完整性检查未通过、数据库正忙时返回错误
#[tauri::command]
async fn db_vacuum(app: tauri::AppHandle) -> Result<db::VacuumReport, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::vacuum(&app, &pool).await
}

// ─── 台账登记簿 ───────────────────────────────────────────────────────────────

/// 核对台账登记簿（哈希链）是否完整
///
/// 逐条重算哈希、检查序号连续与前后衔接。返回第一处断点与原因，界面据此说
/// "第 N 条之后对不上"，而不是笼统一句"校验失败"。
///
/// 能发现的是**绕开软件的改动**（直接改库、改文件），不能阻止改动——界面文案
/// 必须这么说，不能写"已保护"。
#[tauri::command]
async fn audit_verify() -> Result<audit::VerifyReport, String> {
    audit::verify()
}

/// 把当前链头另存一份
///
/// 链头（条数 + 最后一条的哈希）抄到别处之后，即使整份登记簿被重写，
/// 也能靠这份外部记录发现"这不是原来那条链"。没有可信第三方时，这是唯一可行的锚点。
#[tauri::command]
async fn audit_export_head(app: tauri::AppHandle) -> Result<String, String> {
    let dir = db::get_data_dir(&app).join("audit-heads");
    audit::export_head(&dir)
}

// ─── 外部链接 ─────────────────────────────────────────────────────────────────

/// 把目标（URL 或本地文件路径）交给系统默认程序
///
/// 两个入口共用：网页链接走 [`open_external`]，资料副本走
/// [`documents::open_with_system`]。差别只在"能不能打开"的判据上——前者卡协议
/// 白名单，后者卡路径必须落在文档存储目录内。
///
/// 用 `std::process::Command` 而不是 Tauri shell 插件的废弃 API。子进程的标准输出
/// 与错误全部接到 null：`open` / `xdg-open` 会把自身错误回显到终端，而应用没有
/// 终端可接，留在那里只会变成一句无主日志。
pub(crate) fn spawn_system_open(target: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(target)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| format!("打开失败: {}", e))?;
    }
    #[cfg(target_os = "windows")]
    {
        // 空字符串是 `start` 的窗口标题占位：省掉它，`start "路径"` 会把路径当标题
        std::process::Command::new("cmd")
            .args(["/C", "start", "", target])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| format!("打开失败: {}", e))?;
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(target)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| format!("打开失败: {}", e))?;
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        return Err("不支持的操作系统".to_string());
    }
    Ok(())
}

/// 在系统默认浏览器中打开外部链接
///
/// 出于安全考虑，应用内的 WebView 不应直接导航到外部站点（会污染应用上下文、
/// 可能绕过 CSP 并把用户带到不可控页面）。这里使用系统命令直接在独立浏览器进程中打开链接。
///
/// # 参数
/// * `url` - 待打开的外部链接，必须是 `http://` 或 `https://`
///
/// # 错误
/// - URL 协议不在白名单内（非 http/https）：返回 `只支持 http/https 链接`
/// - 系统命令执行失败（例如无默认浏览器）：返回底层错误信息
///
/// # 注意
/// 协议白名单是关键安全边界：只放行 http/https，可杜绝把 `javascript:`、
/// `file:` 等伪协议直接交给系统打开器执行的风险。
#[tauri::command]
async fn open_external(url: String) -> Result<(), String> {
    // 协议白名单：仅放行 http/https，避免任意字符串被交给系统打开器执行
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("只支持 http/https 链接".to_string());
    }
    spawn_system_open(&url)
}

// ─── AI Commands ───────────────────────────────────────────────────────────────

/// AI 流式增量事件的载荷（事件名 `ai-stream`）
///
/// 模型每吐出一批文本就广播一次，让摘要卡片与译文正文"逐字浮现"，
/// 而不是让界面在整段生成期间完全静止。
/// 字段名用 camelCase 序列化，与前端 TypeScript 消费习惯一致
/// （同 `refresh-progress` / `feed-updated` 的既有约定）。
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct AiStreamPayload<'a> {
    /// 前端生成并回传的请求标识，用于丢弃过期请求的迟到事件
    request_id: &'a str,
    /// 产物类型（`summary` / `translate`），界面据此决定渲染到哪块区域
    kind: &'a str,
    /// 文章 ID
    article_id: i64,
    /// 本批新增的文本（已按阈值合并过，不是逐 token）
    delta: &'a str,
}

/// 构造把流式增量转发为 `ai-stream` 事件的回调
///
/// 抽成函数而非在两个命令里各写一遍闭包：摘要与翻译的回调逻辑完全相同，
/// 只有 `kind` 不同，集中一处也便于统一"发送失败不致命"的处置。
/// 事件发送失败只记日志——界面拿不到增量最多是少了个逐字效果，
/// 而 `invoke` 的返回值里仍有完整文本，不该因此让整个生成流程失败。
///
/// # 参数
/// * `app_handle` - 应用句柄（Tauri 自动注入，不经 IPC 权限检查）
/// * `request_id` - 前端传来的请求标识，原样回传
/// * `kind` - 产物类型（`summary` / `translate`）
/// * `article_id` - 文章 ID
///
/// # 返回值
/// 可直接传给 [`ai::generate_summary_custom`] / [`ai::translate_article`] 的增量回调
fn delta_sink(
    app_handle: AppHandle,
    request_id: String,
    kind: &'static str,
    article_id: i64,
) -> impl Fn(&str) + Send + Sync {
    move |delta: &str| {
        let payload = AiStreamPayload {
            request_id: &request_id,
            kind,
            article_id,
            delta,
        };
        if let Err(e) = app_handle.emit("ai-stream", payload) {
            eprintln!("发送 AI 流式事件失败（不影响生成结果）: {}", e);
        }
    }
}

/// 生成文章 AI 摘要
///
/// 依据 `provider_id` 从 settings 表读取该供应商的 url / key / model，
/// 组装 [`ai::AIProvider`] 后调用 [`ai::generate_summary_custom`]。
/// 生成过程中模型吐出的每一批增量都会以 `ai-stream` 事件推给前端。
///
/// # 参数
/// * `article_id` - 文章 ID
/// * `provider_id` - AI 提供商标识，用于拼出三个配置键：
///   `ai_{provider_id}_url`、`ai_{provider_id}_key`、`ai_{provider_id}_model`
/// * `request_id` - 前端生成的请求标识，随每个流式事件回传
/// * `app_handle` - 应用句柄，用于发射流式事件
///
/// # 返回值
/// 生成的摘要文本（已同步写入 `articles.ai_summary`）
///
/// # 错误
/// - 任一项配置缺失：`AI provider URL/API key/model not configured`
/// - 下游 [`ai::generate_summary_custom`] 的各类错误（文章不存在、网络失败、落库失败）
#[tauri::command]
async fn ai_generate_summary(
    article_id: i64,
    provider_id: String,
    request_id: String,
    app_handle: AppHandle,
) -> Result<String, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;

    // 获取 AI 提供商配置
    //
    // 逐项取值而非一次性聚合查询：settings 是扁平的 key-value 结构，
    // 分别读取可以让"哪一项缺失"在错误信息中被精确定位，便于用户排查。
    // 任一项缺失即刻短路返回错误，避免带着不完整的凭据去打网络请求。
    // 空串同样按"未配置"处理：密钥的种子值现在是空串，而 `Setting::get` 对空串
    // 返回的是 `Some("")` 而非 `None`。不加这层过滤，"没填密钥"就会变成一次
    // 注定 401 的网络请求，用户看到的是服务端错误而不是"请先配置"。
    let api_url = Setting::get(&pool, &format!("ai_{}_url", provider_id))
        .await?
        .filter(|v| !v.trim().is_empty())
        .ok_or("AI provider URL not configured")?;
    let api_key = Setting::get(&pool, &format!("ai_{}_key", provider_id))
        .await?
        .filter(|v| !v.trim().is_empty())
        .ok_or("AI provider API key not configured")?;
    let model = Setting::get(&pool, &format!("ai_{}_model", provider_id))
        .await?
        .filter(|v| !v.trim().is_empty())
        .ok_or("AI provider model not configured")?;

    let provider = ai::AIProvider {
        api_url,
        api_key,
        model,
    };

    // 取完整文章：下面组装 prompt 要用 title / description / content 三件套。
    // （`ai::generate_summary_custom` 内部只做一次存在性校验，不回读字段。）
    let article = sqlx::query_as::<_, Article>(
        "SELECT * FROM articles WHERE id = ? LIMIT 1"
    )
    .bind(article_id)
    .fetch_optional(&pool)
    .await
    .map_err(|e| e.to_string())?
    .ok_or("Article not found")?;

    // 读取该订阅源的 AI 配置（若不存在则返回空默认，所有字段为空串意味着走全局默认）
    let feed_cfg = match db::Feed::get_ai_config(&pool, article.feed_id).await {
        Ok(cfg) => cfg,
        Err(e) => {
            eprintln!("读取 Feed AI 配置失败: {}", e);
            db::FeedAiConfig {
                id: 0,
                feed_id: article.feed_id,
                summary_prompt: String::new(),
                extract_prompt: String::new(),
                language: "auto".to_string(),
                created_at: Utc::now(),
                updated_at: Utc::now(),
            }
        }
    };

    // 把 HTML 正文剥成纯文本：RSS 入库时 content 是 HTML，
    // 直接送模型既浪费 token 又会让翻译把标签打乱
    let raw = format!("{}\n\n{}", article.summary, article.content);
    let content = ai::html_to_text(&raw);

    // 若该源配了自定义摘要 prompt，优先用它；否则沿用全局默认
    let summary_prompt = if !feed_cfg.summary_prompt.trim().is_empty() {
        format!("{}\n\n{}", feed_cfg.summary_prompt.trim(), content)
    } else {
        // 标题只作背景、素材取自正文：旧版 100 字指令太短且没传标题，
        // 模型最容易直接把标题扩写一遍（见 ai::build_summary_prompt）
        ai::build_summary_prompt(&article.title, &content)
    };

    // 把模型吐出的每一批增量转发成事件；requestId 由前端生成并回传，
    // 前端据此丢弃上一轮请求的迟到事件（例如连续点两次「重新生成」）
    let sink = delta_sink(app_handle, request_id, "summary", article_id);
    ai::generate_summary_custom(&pool, article_id, &provider, &summary_prompt, &sink).await
}

/// 翻译文章内容
///
/// 与 [`ai_generate_summary`] 共用同一套"读配置 → 组装 provider → 调用 `ai` 层"的流程，
/// 也同样把生成过程中的增量以 `ai-stream` 事件推出（译文更长，逐字效果的价值更大）。
///
/// # 参数
/// * `article_id` - 文章 ID
/// * `provider_id` - AI 提供商配置键（拼键规则同 [`ai_generate_summary`]）
/// * `target_language` - 目标语言，以自然语言串原样填入 prompt（例如 "中文"）
/// * `request_id` - 前端生成的请求标识，随每个流式事件回传
/// * `app_handle` - 应用句柄，用于发射流式事件
///
/// # 返回值
/// 生成的译文（已同步写入 `articles.ai_translation`）
///
/// # 错误
/// 配置缺失时返回 `AI provider URL/API key/model not configured`；
/// 其余错误由下游 [`ai::translate_article`] 透传
#[tauri::command]
async fn ai_translate_article(
    article_id: i64,
    provider_id: String,
    target_language: String,
    request_id: String,
    app_handle: AppHandle,
) -> Result<String, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;

    // 获取 AI 提供商配置
    //
    // 与 ai_generate_summary 中完全相同的取值逻辑，保持两条链路行为一致：
    // 用户只需配置一次，摘要与翻译即可同时可用。
    // 空串同样按"未配置"处理：密钥的种子值现在是空串，而 `Setting::get` 对空串
    // 返回的是 `Some("")` 而非 `None`。不加这层过滤，"没填密钥"就会变成一次
    // 注定 401 的网络请求，用户看到的是服务端错误而不是"请先配置"。
    let api_url = Setting::get(&pool, &format!("ai_{}_url", provider_id))
        .await?
        .filter(|v| !v.trim().is_empty())
        .ok_or("AI provider URL not configured")?;
    let api_key = Setting::get(&pool, &format!("ai_{}_key", provider_id))
        .await?
        .filter(|v| !v.trim().is_empty())
        .ok_or("AI provider API key not configured")?;
    let model = Setting::get(&pool, &format!("ai_{}_model", provider_id))
        .await?
        .filter(|v| !v.trim().is_empty())
        .ok_or("AI provider model not configured")?;

    let provider = ai::AIProvider {
        api_url,
        api_key,
        model,
    };

    // 与摘要同构：kind 换成 translate，前端据此把增量渲染到正文而非摘要卡
    let sink = delta_sink(app_handle, request_id, "translate", article_id);
    ai::translate_article(&pool, article_id, &provider, &target_language, &sink).await
}

/// 每日 AI 简报
///
/// 聚合指定时间窗口内（`days` 天）未读文章，按标题+摘要拼成 prompt 交给大模型生成要点概览，
/// 结果写回 `settings.ai_daily_brief_last`（避免短时间内重复生成）。
/// 调用方可选择立即返回文本（同步模式）或后台异步生成（返回任务 ID，前端轮询结果）。
///
/// # 参数
/// * `days` - 回溯天数（默认 1）
///
/// # 返回值
/// 生成的简报文本（同步模式），失败时返回错误信息
#[tauri::command]
async fn ai_daily_brief(days: i64) -> Result<String, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;

    // 读取 AI 配置（复用与 ai_generate_summary 相同的路径）
    // 与上面两个 AI 命令同一约定：空串视为未配置（密钥种子值为空串）
    let api_url = Setting::get(&pool, "ai_agnes_url")
        .await?
        .filter(|v| !v.trim().is_empty())
        .ok_or("AI 提供商 URL 未配置")?;
    let api_key = Setting::get(&pool, "ai_agnes_key")
        .await?
        .filter(|v| !v.trim().is_empty())
        .ok_or("AI 提供商 API Key 未配置")?;
    let model = Setting::get(&pool, "ai_agnes_model")
        .await?
        .filter(|v| !v.trim().is_empty())
        .ok_or("AI 提供商 Model 未配置")?;

    let provider = ai::AIProvider {
        api_url,
        api_key,
        model,
    };

    // 取最近 N 天的未读文章（最多 30 篇，避免 prompt 过长）
    let cutoff = Utc::now()
        - chrono::Duration::days(days);
    let articles = sqlx::query_as::<_, Article>(
        "SELECT * FROM articles WHERE is_read = 0 AND published_at >= ? \
         ORDER BY published_at DESC LIMIT 30",
    )
    .bind(cutoff)
    .fetch_all(&pool)
    .await
    .map_err(|e| e.to_string())?;

    if articles.is_empty() {
        return Ok("暂无未读文章，无需简报。".to_string());
    }

    // 拼 prompt：把每篇的标题 + 摘要组装成要点列表，让模型给出结构化概览
    let mut list = Vec::new();
    for a in &articles {
        let snippet = a.summary.chars().take(200).collect::<String>();
        list.push(format!("- 【{}】{}", a.title, snippet));
    }
    let prompt = format!(
        "你是一名智能资讯助手。请对以下最近 {} 天的未读 RSS 文章进行结构化摘要，\
         按主题分组输出要点，每条 1-2 句话。不要复述原文，给出结论与洞察。\n\n{}",
        days,
        list.join("\n")
    );

    // 复用 ai 模块的 `/chat/completions` 接口生成
    ai::generate_chat(&pool, &provider, &prompt).await
}

// ─── AI 用量统计 ──────────────────────────────────────────────────────────────

/// 一个场景的用量合计
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct AiUsageScene {
    /// 场景标签（中文，`ai::chat_*` 的 `scene` 参数原样落库）
    scene: String,
    /// 调用次数
    calls: i64,
    /// 输入 token 合计
    prompt_tokens: i64,
    /// 输出 token 合计
    completion_tokens: i64,
}

/// 本月 AI 用量
///
/// # 为什么把 Agent 的用量并进来
/// 研究 Agent 走自己的 HTTP 实现（`agent/llm.rs`），用量记在 `agent_traces`。
/// 设置页要回答的是"这个月花了多少"，分两张表各显示一半等于没回答，
/// 所以在这里合并成一个列表，Agent 作为其中一个场景。
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct AiUsageSummary {
    /// 统计月份，形如 `2026-12`
    month: String,
    /// 调用次数合计
    calls: i64,
    /// 输入 token 合计
    prompt_tokens: i64,
    /// 输出 token 合计
    completion_tokens: i64,
    /// 按场景分组的明细，调用次数降序
    by_scene: Vec<AiUsageScene>,
}

/// 本月 AI 用量（设置 → AI → 用量）
///
/// # 口径
/// - 只统计**本月**（本地时区月初零点起），跨月自动归零
/// - `created_at` 由 SQLite 以 UTC 写入，边界值在 Rust 侧换算后再比较
/// - 服务商不返回 usage 的调用**不入表**，因此"次数"是"有用量数据的调用次数"，
///   不是"发起过的调用次数"——这一点在界面文案里写明，不假装精确
#[tauri::command]
async fn ai_usage_summary() -> Result<AiUsageSummary, String> {
    use chrono::{Datelike, Local, TimeZone};

    let pool = db_pool().await?;
    let now = Local::now();
    // 本地月初零点 → UTC 字符串，与 SQLite 的 CURRENT_TIMESTAMP 同格式
    let month_start = now
        .date_naive()
        .with_day(1)
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .ok_or_else(|| "无法计算本月起点".to_string())?;
    let start = Local
        .from_local_datetime(&month_start)
        .single()
        .map(|dt| dt.with_timezone(&chrono::Utc))
        .unwrap_or_else(|| chrono::DateTime::from_naive_utc_and_offset(month_start, chrono::Utc))
        .format("%Y-%m-%d %H:%M:%S")
        .to_string();

    let rows = sqlx::query_as::<_, (String, i64, i64, i64)>(
        r#"SELECT scene, COUNT(*),
                  COALESCE(SUM(prompt_tokens), 0),
                  COALESCE(SUM(completion_tokens), 0)
           FROM ai_usage
           WHERE created_at >= ?
           GROUP BY scene
           ORDER BY 2 DESC"#,
    )
    .bind(&start)
    .fetch_all(&pool)
    .await
    .map_err(|e| e.to_string())?;

    let mut by_scene: Vec<AiUsageScene> = rows
        .into_iter()
        .map(|(scene, calls, prompt_tokens, completion_tokens)| AiUsageScene {
            scene,
            calls,
            prompt_tokens,
            completion_tokens,
        })
        .collect();

    // Agent 的用量另表存放，合并成同一个列表里的一个场景
    if let Ok(Some((calls, prompt, completion))) = sqlx::query_as::<_, (i64, i64, i64)>(
        r#"SELECT COUNT(*), COALESCE(SUM(prompt_tokens), 0), COALESCE(SUM(completion_tokens), 0)
           FROM agent_traces WHERE started_at >= ?"#,
    )
    .bind(&start)
    .fetch_optional(&pool)
    .await
    {
        if calls > 0 {
            by_scene.push(AiUsageScene {
                scene: "研究 Agent".to_string(),
                calls,
                prompt_tokens: prompt,
                completion_tokens: completion,
            });
        }
    }

    by_scene.sort_by(|a, b| b.calls.cmp(&a.calls));
    let calls = by_scene.iter().map(|s| s.calls).sum();
    let prompt_tokens = by_scene.iter().map(|s| s.prompt_tokens).sum();
    let completion_tokens = by_scene.iter().map(|s| s.completion_tokens).sum();

    Ok(AiUsageSummary {
        month: now.format("%Y-%m").to_string(),
        calls,
        prompt_tokens,
        completion_tokens,
        by_scene,
    })
}

// ─── 文章对话追问 ──────────────────────────────────────────────────────────────

/// 文章追问时送入模型的正文上限（字符数）
///
/// 取 6000 字符：中文大致折合数千 token，加上实体 / 事件与多轮历史后仍稳定落在
/// 主流模型的上下文窗口内。RSS 正文动辄数万字，不设上限会让单次追问直接超窗失败。
const ARTICLE_CHAT_MAX_CHARS: usize = 6000;

/// 文章追问最多回带的历史消息条数
///
/// 只回带最近 20 条（10 轮问答）：多轮上下文能让追问更连贯，但全量回带会让 prompt
/// 随轮次线性膨胀，既贵也更容易触发超窗。更早的内容在 `system` 的文章材料里本就有据
/// 可查，丢弃最早的几轮没有实质损失。
const ARTICLE_CHAT_MAX_HISTORY: usize = 20;

/// 单条对话消息（前端 → 后端）
///
/// 与 `ai::Message` 分开定义：后者同时承担"请求体序列化"与"响应反序列化"两个角色
/// 且字段全 `pub`；这里只作为命令的入参契约，独立结构体能把字段校验与命名转换收在
/// IPC 边界上，前端字段名调整也不会波及 AI 模块的内部结构。
#[derive(serde::Deserialize)]
struct ChatTurn {
    /// 角色：`user`（用户提问）或 `assistant`（模型回答）
    role: String,
    /// 消息正文
    content: String,
}

/// 就当前文章与模型进行多轮对话追问
///
/// 把"文章正文 + 该文章命中的关注实体 + 已提取的研究事件"组装成一条 `system` 消息，
/// 其后接前端回带的历史轮次，一并交给 [`ai::chat_with_messages`]。
///
/// # 为什么不写库
/// 摘要 / 翻译是**可复用产物**（生成一次就应长期复用），故落库缓存；追问的会话是
/// **私有草稿**，是否留痕应由用户决定——前端持有会话、按需导出 Markdown。
/// 因此本命令对数据库是只读的，没有任何副作用。
///
/// # 参数
/// * `article_id` - 文章 ID
/// * `history` - 历史轮次（含本轮提问，末条应为 `user`）；仅取最近
///   [`ARTICLE_CHAT_MAX_HISTORY`] 条
/// * `provider_id` - AI 提供商标识（拼键规则同 [`ai_generate_summary`]）
/// * `request_id` - 前端生成的请求标识，随每个流式事件回传（`kind` 为 `chat`）
/// * `app_handle` - 应用句柄，用于发射流式事件
///
/// # 返回值
/// 模型生成的回答文本
///
/// # 错误
/// - 文章不存在：`Article not found`
/// - AI 配置缺失：`AI provider URL/API key/model not configured`
/// - 网络失败 / HTTP 非 2xx / 响应结构异常 / 空结果（由 [`ai::chat_with_messages`] 透传）
#[tauri::command]
async fn ai_article_chat(
    article_id: i64,
    history: Vec<ChatTurn>,
    provider_id: String,
    request_id: String,
    app_handle: AppHandle,
) -> Result<String, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let provider = ai::load_provider(&pool, &provider_id).await?;

    // 取文章；取不到时保持与 ai_generate_summary 相同的错误文案
    let article = sqlx::query_as::<_, Article>("SELECT * FROM articles WHERE id = ? LIMIT 1")
        .bind(article_id)
        .fetch_optional(&pool)
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Article not found")?;

    // 正文是入库时经 ammonia 消毒的 HTML，带标签直接送模型会白耗大量 token
    let plain = ai::html_to_text(&article.content);
    let (text, truncated) = ai::truncate_chars(&plain, ARTICLE_CHAT_MAX_CHARS);

    // 命中实体：判定口径与 `batch_score_entities` 完全一致（实体名在「标题 + 摘要」
    // 中做子串匹配）。保持同口径很重要——否则界面上的"重要度"与追问时的"上下文"
    // 会各说各话，用户看到的实体列表和模型看到的对不上
    let entities = Entity::list_enabled(&pool).await?;
    let haystack = format!("{} {}", article.title, article.summary);
    let hit_entities: Vec<String> = entities
        .iter()
        .filter(|e| !e.name.trim().is_empty() && haystack.contains(&e.name))
        .map(|e| e.name.clone())
        .collect();

    // 研究事件：只取该文章的，并把 entity_id 映射回实体名（一次性建表，避免逐条回查）
    let events = ResearchEvent::list_by_article(&pool, article_id).await?;
    let name_by_id: std::collections::HashMap<i64, String> = Entity::list_all(&pool)
        .await?
        .into_iter()
        .map(|e| (e.id, e.name))
        .collect();
    let event_lines: Vec<String> = events
        .iter()
        .map(|ev| {
            let entity = name_by_id
                .get(&ev.entity_id)
                .map(|s| s.as_str())
                .unwrap_or("未知实体");
            // 日期可能为空（抽取时原文未给）：此时省略括号，而不是留一对空括号
            if ev.event_date.trim().is_empty() {
                format!("[{}] {}：{}", ev.event_type, entity, ev.fact)
            } else {
                format!(
                    "[{}] {}：{}（{}）",
                    ev.event_type, entity, ev.fact, ev.event_date
                )
            }
        })
        .collect();

    let prompt = ai::build_article_chat_prompt(&ai::ArticleChatContext {
        title: &article.title,
        text: &text,
        truncated,
        entities: &hit_entities,
        events: &event_lines,
    });

    // 组装完整消息数组：system 承载全部材料，其后是回带的历史（末条即本轮提问）。
    // 只保留最近 N 条，防止 prompt 随对话轮次无限膨胀
    let mut messages = Vec::with_capacity(history.len().min(ARTICLE_CHAT_MAX_HISTORY) + 1);
    messages.push(ai::Message {
        role: "system".to_string(),
        content: prompt,
    });
    for turn in &history[history.len().saturating_sub(ARTICLE_CHAT_MAX_HISTORY)..] {
        messages.push(ai::Message {
            role: turn.role.clone(),
            content: turn.content.clone(),
        });
    }

    // 温度 0.3：追问要"贴着材料说"，比创作更确定，但保留一点自然措辞的余地。
    // request_id 同时交给 delta_sink（事件过滤）与 chat_with_messages（取消检查），
    // 前者按值收编进闭包，后者只需借用，故先 clone 一份
    let sink = delta_sink(app_handle, request_id.clone(), "chat", article_id);
    ai::chat_with_messages(&provider, &messages, Some(0.3), &sink, Some(&request_id), "文章追问").await
}

/// 取消一次进行中的 AI 流式任务
///
/// 在 [`ai::CANCELLED`] 登记取消标记，SSE 循环逐块检查到即中断请求并返回
/// [`ai::CANCELLED_MSG`] 错误——服务端随即停止生成，真正省下未完成的 token。
/// 目前仅「文章追问」（[`ai_article_chat`]）接入了循环检查；对单轮链路
/// （摘要 / 翻译 / 简报 / 提取）登记标记无副作用，但也不会生效。
///
/// # 参数
/// * `request_id` - 要取消的请求 ID（发起追问时由前端 `newRequestId()` 生成）
#[tauri::command]
fn ai_cancel(request_id: String) {
    ai::cancel_request(&request_id);
}

/// 统计每日已读（用于阅读洞察）
///
/// 返回最近 N 天（默认 7 天）每天的已读数，供前端渲染折线图。
///
/// # 参数
/// * `days` - 天数（默认 7）
///
/// # 返回值
/// 每日已读数组，每项包含日期与数量
#[tauri::command]
async fn stats_daily_read(days: i64) -> Result<Vec<(String, i64)>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let start = Utc::now() - chrono::Duration::days(days - 1);
    let rows = sqlx::query(
        "SELECT DATE(created_at) as day, COUNT(*) as cnt \
         FROM articles WHERE is_read = 1 AND created_at >= ? \
         GROUP BY day ORDER BY day ASC",
    )
    .bind(start)
    .fetch_all(&pool)
    .await
    .map_err(|e| e.to_string())?;

    Ok(rows
        .into_iter()
        .map(|r| (r.get::<String, _>("day"), r.get::<i64, _>("cnt")))
        .collect())
}

// ─── 实体管理命令 ──────────────────────────────────────────────────────────────

/// 实体关系图的默认边数上限
///
/// 图的边数随"关注实体数"呈平方级增长，若不设上限，实体较多的库里一次查询
/// 就可能返回上千条边，前端 SVG 渲染与力导向迭代都会明显卡顿。取 300 是
/// "看得出全局结构"与"渲染不卡"之间的折中：当前全库实测仅 113 条边，
/// 远未触及上限，故该值不会悄悄截断用户的真实数据。
const DEFAULT_MAX_GRAPH_EDGES: i64 = 300;

/// 获取实体列表（**含已禁用的**）
///
/// # 为什么不再只返回启用的
/// 原先返回 `list_enabled`，于是用户点一下"禁用"，这个实体就从列表里彻底消失、
/// 再也没法启用回来——一个看起来可逆的开关实际不可逆。而它在数据层仍然存在
/// （归一化用的 `list_all` 里还有它，所以 AI 不会重建），只是界面上看不见了。
/// 列表必须给全部实体，由前端把禁用的灰显并保留"启用"入口。
///
/// # 返回值
/// 实体列表，按创建时间升序；`enabled` 字段区分启用/禁用
#[tauri::command]
async fn entities_list() -> Result<Vec<db::Entity>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::Entity::list_all(&pool).await
}

/// 新增实体：先解析命名，必要时并入已有实体，并自动补全别名
///
/// # 为什么 AI 要参与
/// 「Google」「谷歌」「Alphabet Inc.」是同一家，字符串层面永远认不出来。用户手动加
/// 「Google」时库里很可能已有「谷歌」，直接建行就是**第二次分裂**——而且这次是
/// 用户亲手造成的，比自动抽取造成的更难发现（列表里两个都像他加的）。
///
/// # 顺序（任何一步失败都往下退，绝不因为 AI 不可用就不让加）
/// 1. 本地匹配主名/别名，命中则并入该实体、把这次的名字记成别名；
/// 2. 问模型"这个名字是不是已有实体的另一种写法"，命中同样并入；
/// 3. 都不是 → 新建，并把模型给出的其他写法（中英文名、简称）作为初始别名。
///
/// 三种结局由返回值的 `created` / `merged_into` 区分，界面必须据此提示——
/// 否则用户点完「添加」发现列表没多出一行，会以为没生效。
///
/// # 参数
/// * `name` - 实体名称（如 "腾讯"、"Google"）
/// * `entity_type` - 实体类型（company/person/product/industry/other）
///
/// # 返回值
/// 命中或新建的实体 ID、是否新建、并入的目标名、完整别名表
#[tauri::command]
async fn entities_create(name: String, entity_type: String) -> Result<db::EntityCreateOutcome, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("实体名不能为空".to_string());
    }

    // 1. 本地匹配：主名或别名命中即并入。
    // 建完之后顺手解除同名屏蔽项：用户手动把这个名字加了回来，就说明他要它。
    // 不解的话会出现一种**不报错的不一致**——列表里明明有这个实体，
    // 归一化却因为屏蔽表而跳过它的事件，表现为"实体在、但永远收不到东西"。
    if let Some(existing) = db::Entity::find_by_name_or_alias(&pool, &name).await? {
        let aliases = db::Entity::add_aliases(&pool, existing.id, &[name.clone()]).await?;
        db::Entity::unblock(&pool, &name).await?;
        return Ok(db::EntityCreateOutcome {
            id: existing.id,
            name: existing.name.clone(),
            created: false,
            merged_into: Some(existing.name),
            aliases,
        });
    }

    // 2. 让模型判一次"是不是已有实体的另一种写法"。
    // 取不到提供商、网络失败、模型答非所问，一律当作"没有建议"往下走——
    // 加实体是纯本地操作，不该被一次外部调用挡住。
    let suggestion = match ai::load_provider(&pool, "agnes").await {
        Ok(provider) => match research::aliases::load_briefs(&pool).await {
            Ok(briefs) => research::aliases::resolve_names(&provider, &briefs, &[name.clone()])
                .await
                .ok()
                .and_then(|v| v.into_iter().next()),
            Err(_) => None,
        },
        Err(_) => None,
    };

    if let Some(res) = &suggestion {
        if let Some(canonical) = res.same_as.clone() {
            if let Some(existing) = db::Entity::find_by_name_or_alias(&pool, &canonical).await? {
                let mut names = vec![name.clone()];
                names.extend(res.aliases.iter().cloned());
                let aliases = db::Entity::add_aliases(&pool, existing.id, &names).await?;
                db::Entity::unblock(&pool, &name).await?;
                return Ok(db::EntityCreateOutcome {
                    id: existing.id,
                    name: existing.name.clone(),
                    created: false,
                    merged_into: Some(existing.name),
                    aliases,
                });
            }
        }
    }

    // 3. 确实是个新实体，带上模型给的写法
    let id = db::Entity::create(&pool, &name, &entity_type).await?;
    db::Entity::unblock(&pool, &name).await?;
    let aliases = match &suggestion {
        Some(res) if !res.aliases.is_empty() => {
            db::Entity::add_aliases(&pool, id, &res.aliases).await?
        }
        _ => Vec::new(),
    };
    // 4. 归属：判定那一次顺带认出的所属公司（模型只会返回清单里类型为 company 的名字）。
    // 写入失败不阻断新建——归属是展示层的附加信息，用户还能在「名称与合并」里手动改。
    if let Some(parent_name) = suggestion.as_ref().and_then(|r| r.parent.clone()) {
        match db::Entity::find_by_name_or_alias(&pool, &parent_name).await {
            Ok(Some(parent)) => {
                if let Err(e) = db::Entity::set_parent(&pool, id, Some(parent.id)).await {
                    eprintln!("[entities] 归属写入失败（{} → {}）: {}", name, parent.name, e);
                }
            }
            Ok(None) => {}
            Err(e) => eprintln!("[entities] 归属目标查询失败（{}）: {}", parent_name, e),
        }
    }
    Ok(db::EntityCreateOutcome {
        id,
        name,
        created: true,
        merged_into: None,
        aliases,
    })
}

/// 设置实体的归属（产品 / 子公司 / 人物 → 公司）
///
/// 归属只影响展示与聚合（列表分组、时间线的「属于 X」、仪表盘的旗下清单），
/// **不改变**评分、归一化与事件归属——产品的事件仍记在产品名下。
///
/// # 参数
/// * `entity_id` - 被设置的实体
/// * `parent_id` - 上级公司 ID；`None` 表示取消归属
///
/// # 错误
/// 实体不存在、挂到自己、上级不是公司、或形成环时返回错误信息
#[tauri::command]
async fn entities_set_parent(entity_id: i64, parent_id: Option<i64>) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::Entity::set_parent(&pool, entity_id, parent_id).await
}

/// 把一个实体并入另一个（不可逆）
///
/// 调用方必须先让用户看到影响面（两侧的 [`entities_impact`]）并确认：
/// 合并会搬七张表的引用，撞唯一约束的部分会被丢弃。
/// 规则与理由见 [`db::Entity::merge`]。
///
/// # 参数
/// * `keep_id` - 保留方实体 ID
/// * `merge_id` - 并入方实体 ID（完成后该行被删除，名字成为保留方的别名）
///
/// # 返回值
/// 搬家与丢弃的明细
#[tauri::command]
async fn entities_merge(keep_id: i64, merge_id: i64) -> Result<db::MergeReport, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::Entity::merge(&pool, keep_id, merge_id).await
}

/// 覆盖某个实体的别名表（人工编辑）
///
/// 与自动路径不同，这里**不做占用检查**：用户明确写下的别名就是他要的，
/// 静默丢一条比留着一条更让人困惑。
///
/// # 参数
/// * `entity_id` - 实体 ID
/// * `aliases` - 完整别名表（函数内部去空、去重、去掉与主名重复的项）
///
/// # 返回值
/// 实际写入的别名表
#[tauri::command]
async fn entities_set_aliases(entity_id: i64, aliases: Vec<String>) -> Result<Vec<String>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::Entity::set_aliases(&pool, entity_id, &aliases).await
}

/// 给实体改名（等价于把某个别名提升为主名）
///
/// 旧主名会自动留成别名，所以文章里继续出现旧写法仍会命中这一行；
/// 事件、论点、覆盖、财务全按 `entity_id` 关联，一条都不会搬。
///
/// # 参数
/// * `entity_id` - 实体 ID
/// * `name` - 新主名；为空、或已被其他实体（主名/别名）占用时被拒绝
///
/// # 返回值
/// 改名后的实体行
///
/// # 错误
/// 实体不存在、新名为空、新名撞别人的写法、写库失败
#[tauri::command]
async fn entity_rename(entity_id: i64, name: String) -> Result<db::Entity, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::Entity::rename(&pool, entity_id, &name).await
}

/// 让模型为某个实体补全别名（界面上「AI 补全」按钮）
///
/// 只返回建议，由用户点保存才落库——手动路径必须看得见再决定。
///
/// # 参数
/// * `entity_id` - 实体 ID
///
/// # 返回值
/// 建议新增的别名（已剔除与主名、现有别名重复的项）
///
/// # 错误
/// 实体不存在、AI 未配置或请求失败时返回错误信息
#[tauri::command]
async fn entities_suggest_aliases(entity_id: i64) -> Result<Vec<String>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let entity = db::Entity::get(&pool, entity_id)
        .await?
        .ok_or_else(|| format!("实体不存在: {}", entity_id))?;
    let provider = ai::load_provider(&pool, "agnes")
        .await
        .map_err(|e| format!("AI 提供商未配置：{}", e))?;
    let brief = research::aliases::EntityBrief::from_entity(&entity);
    research::aliases::suggest_aliases(&provider, &brief).await
}

/// 全库查重：找出可能指代同一实体的条目（只出候选，不落库）
///
/// 命中的组会带上实体 ID 与规范名，界面据此逐组显示影响面。
/// 合并不在这一步发生——见 [`entities_merge`]。
///
/// # 返回值
/// 候选组（每组至少两个实体）；没有可疑项时为空数组
///
/// # 错误
/// AI 未配置或请求失败时返回错误信息
#[tauri::command]
async fn entities_suggest_merges() -> Result<Vec<research::aliases::MergeCandidate>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let provider = ai::load_provider(&pool, "agnes")
        .await
        .map_err(|e| format!("AI 提供商未配置：{}", e))?;
    let briefs = research::aliases::load_briefs(&pool).await?;
    let groups = research::aliases::suggest_merge_groups(&provider, &briefs).await?;
    Ok(research::aliases::groups_to_candidates(&briefs, &groups))
}

/// 删除实体（同时把名字记入屏蔽表）
///
/// 删除会连带清除该实体的研究事件、论点、覆盖、市场标的与财务数据
/// （各表 `ON DELETE CASCADE`）。调用方应当先取 [`entities_impact`]
/// 把代价告知用户——这是不可逆操作。
///
/// 名字进屏蔽表后，归一化不再为它自动创建实体，所以删除是**持久**的，
/// 不会像以前那样在下一轮 AI 提取后"长回来"。
///
/// # 参数
/// * `id` - 实体 ID
#[tauri::command]
async fn entities_delete(id: i64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::Entity::delete(&pool, id).await
}

/// 统计删除某实体会连带清掉多少数据（删除确认框用）
///
/// # 参数
/// * `id` - 实体 ID
///
/// # 返回值
/// 各关联表的条数；实体不存在时全为 0
#[tauri::command]
async fn entities_impact(id: i64) -> Result<db::EntityImpact, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::Entity::impact(&pool, id).await
}

/// 列出被删除（屏蔽）的实体名
///
/// # 返回值
/// 按屏蔽时间倒序；空数组表示没删过任何实体
#[tauri::command]
async fn entities_blocked() -> Result<Vec<db::EntityBlock>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::Entity::list_blocked(&pool).await
}

/// 解除屏蔽（只取消拦截，不代为重建实体）
///
/// # 参数
/// * `name` - 实体名（后端归一化后匹配）
#[tauri::command]
async fn entities_unblock(name: String) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::Entity::unblock(&pool, &name).await
}

/// 切换实体启用状态
///
/// # 参数
/// * `id` - 实体 ID
///
/// # 返回值
/// 切换后的启用状态（true = 已启用）
#[tauri::command]
async fn entities_toggle(id: i64) -> Result<bool, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::Entity::toggle_enabled(&pool, id).await
}

/// 批量设置实体启用状态（实体管理页签多选模式）
///
/// 与 [`entities_toggle`] 的区别：这里设的是**目标状态**，不是逐条取反。
/// 混选时逐条 toggle 会让一半开一半关，与用户点的"启用"无关。
///
/// # 参数
/// * `ids` - 实体 ID 列表
/// * `enabled` - 目标状态（true = 启用）
///
/// # 返回值
/// 实际更新的条数
///
/// # 错误
/// 任一写入失败时整体回滚并返回错误信息
#[tauri::command]
async fn entities_batch_set_enabled(ids: Vec<i64>, enabled: bool) -> Result<i64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::Entity::batch_set_enabled(&pool, &ids, enabled).await
}

/// 批量删除实体（实体管理页签多选模式）
///
/// 语义与 [`entities_delete`] 相同：删行 + 名字进屏蔽表 + 下级归属置空，
/// 连带清除同样靠各表 `ON DELETE CASCADE`；区别只是整体一个事务。
/// 调用方应先弹确认框说明代价——这是不可逆操作。
///
/// # 参数
/// * `ids` - 实体 ID 列表
///
/// # 返回值
/// 实际删除的条数
///
/// # 错误
/// 任一环节失败时整体回滚并返回错误信息
#[tauri::command]
async fn entities_batch_delete(ids: Vec<i64>) -> Result<i64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::Entity::batch_delete(&pool, &ids).await
}

/// 读取实体的告警规则 JSON（供实体管理页签的「告警规则」弹窗回显）
///
/// # 参数
/// * `entity_id` - 实体 ID
///
/// # 返回值
/// `alert_rules` 列的 JSON 字符串（无规则时返回 `None`）
#[tauri::command]
async fn entities_get_alert_rules(entity_id: i64) -> Result<Option<String>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::Entity::get_alert_rules(&pool, entity_id).await
}

/// 写入实体的告警规则 JSON（保存实体管理页签「告警规则」弹窗的编辑结果）
///
/// # 参数
/// * `entity_id` - 实体 ID
/// * `rules_json` - 规则 JSON 字符串（前端已校验结构，空串表示清空规则）
#[tauri::command]
async fn entities_set_alert_rules(entity_id: i64, rules_json: String) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::Entity::set_alert_rules(&pool, entity_id, &rules_json).await
}

/// 构建实体共现图（研究工作台「关系图」页签）
///
/// 见 [`db::Entity::graph`]：两个实体同时出现在同一篇文章的标题或摘要中即连边，
/// 权重为共现文章数。判定口径与 [`score_articles`]、智能摘要分组完全一致。
/// 纯内存计算、零 AI 依赖、不读写任何新表。
///
/// # 参数
/// * `days` - 时间窗（只看最近多少天的文章）；`null` 或 `<= 0` 表示不限时间
/// * `min_weight` - 最小共现数；`null` 取 1（保留全部共现关系）
/// * `max_edges` - 边数上限；`null` 取 300。超出时按权重降序截断，
///   返回体的 `truncated` 会置位，界面据此提示"仅显示最重要的 N 条关系"
///
/// # 返回值
/// [`db::EntityGraph`]：节点（含命中文章数）+ 边（按权重降序）+ 参与扫描的文章数
///
/// # 错误
/// 实体查询或文章查询失败时返回错误信息
#[tauri::command]
async fn entity_graph(
    days: Option<i64>,
    min_weight: Option<i64>,
    max_edges: Option<i64>,
) -> Result<db::EntityGraph, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    // 默认上限 300：即便库很大也不至于让前端一次渲染上千条线；
    // 置 0 表示显式不限制（前端当前不暴露该分支，仅供调试与测试使用）
    let limit = max_edges.unwrap_or(DEFAULT_MAX_GRAPH_EDGES);
    db::Entity::graph(&pool, days.unwrap_or(0), min_weight.unwrap_or(1), limit).await
}

// ─── 智能评分命令 ──────────────────────────────────────────────────────────────

/// 批量计算文章实体匹配评分
///
/// 遍历所有已启用实体，统计每篇文章标题+摘要中的命中数，
/// 映射到 0-100 分后写入 `entity_score`。
/// **按当前启用实体全量重算**：实体的增删改都会改变命中集合，若只补算未评分的文章，
/// 被删除/停用实体留下的旧分数会永久残留（详见 `db::batch_score_entities`）。
///
/// # 参数
/// * `article_ids` - 指定文章 ID 列表；为空时全库评分
///
/// # 返回值
/// 实际发生变化的文章条数（分数未变的文章不写库、不计入）
#[tauri::command]
async fn score_articles(article_ids: Option<Vec<i64>>) -> Result<u64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let ids = article_ids.unwrap_or_default();
    db::batch_score_entities(&pool, ids).await
}

/// 获取高分文章，按「关注实体」分组（智能摘要弹窗的数据源）
///
/// 分组在 Rust 侧完成：命中的判定规则与评分完全一致（实体名出现在标题或摘要中），
/// 前端拿到的就是可直接渲染的分组列表，无需再猜"这篇文章命中了谁"。
///
/// # 参数
/// * `days` - 回溯天数（默认 7）
/// * `threshold` - 最低评分阈值（默认 60）
///
/// # 返回值
/// 按文章数倒序排列的实体分组；没有已启用实体时返回空集合（前端显示引导语）
///
/// # 错误
/// 数据库查询失败时返回错误信息
#[tauri::command]
async fn high_score_articles(
    days: i64,
    threshold: i64,
) -> Result<Vec<db::EntityArticleGroup>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::get_high_score_articles_grouped(&pool, days, threshold).await
}

/// 推荐流聚合（推荐页唯一数据源）：评分 + 高分分组一步完成
///
/// 组合命令，把此前由前端编排的两步（`score_articles` → `high_score_articles`）
/// 收进后端：评分半途失败时旧版前端仍会拿旧分继续查询，两步之间没有一致性
/// 保证；且"先算分再筛选"是业务编排，不该泄漏到展示层。合并后前端一次 IPC
/// 即得可直接渲染的分组列表。
///
/// # 参数
/// * `days` - 回溯天数
/// * `threshold` - 最低评分阈值
///
/// # 返回值
/// 按文章数倒序的实体分组；组内文章已按 `entity_score DESC, published_at DESC`
/// 排序（SQL 保证，前端无需兜底重排）
///
/// # 错误
/// 评分或分组查询失败时返回错误信息（两者任一失败都整单失败，不做部分成功）
#[tauri::command]
async fn recommend_feed(days: i64, threshold: i64) -> Result<Vec<db::EntityArticleGroup>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    // 全量重算启用实体的评分（分数未变的文章不写库，幂等，可重复进入）
    db::batch_score_entities(&pool, Vec::new()).await?;
    db::get_high_score_articles_grouped(&pool, days, threshold).await
}

/// 今日阅读统计（今日页摘要条数据源）
///
/// 口径与前端此前的 JS 计算一致，但切窗在 SQL 完成（`date(published_at,
/// 'localtime') = date('now', 'localtime')`），不再依赖前端拉文章快照截断计数。
///
/// # 返回值
/// [`db::TodayStats`]：unreadTotal（全库待读）/ todayNew（今日新文）/
/// unreadToday（今日新文中未读）；"今日已读"由前端做 todayNew − unreadToday
/// 的一行减法，不值得单独一条查询。
#[tauri::command]
async fn today_stats() -> Result<db::TodayStats, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::today_stats(&pool).await
}

/// 最近 N 天每日新增文章数（今日页 7 日迷你柱）
///
/// # 参数
/// * `days` - 天数，后端钳制到 1..=90
///
/// # 返回值
/// [`db::DailyCount`] 数组，升序、长度恒为 `days`（无文章的日期补 0）。
/// 补零在 SQL 的递归 CTE 里完成，前端不再自行拼日期。
#[tauri::command]
async fn daily_counts(days: i64) -> Result<Vec<db::DailyCount>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::daily_counts(&pool, days).await
}

/// 今日要闻 + 来源分布（今日页首屏）
///
/// # 参数
/// * `limit` - 要闻条数，缺省 6（首页一屏放得下、不需要滚动的量）
/// * `per_feed` - 单个来源最多几条，缺省 2（防止一个综合媒体占满首屏）
///
/// # 返回值
/// [`db::TodayHighlights`]：`items`（已排序、同源已去重）、`sources`（今日各源
/// 产出量）、`total`（今日文章总数，与 `today_stats.today_new` 同口径）。
///
/// # 为什么不在这里调模型
/// 首页是启动第一站。要闻只需"哪几篇最相关"，`entity_score` 已经算过；
/// 再套一次模型会让打开首页变成一次网络等待。
#[tauri::command]
async fn today_highlights(
    limit: Option<i64>,
    per_feed: Option<i64>,
) -> Result<db::TodayHighlights, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::today_highlights(&pool, limit.unwrap_or(6), per_feed.unwrap_or(2)).await
}

// ─── 窗口控制命令 ─────────────────────────────────────────────────────────────
/// 最小化当前窗口
///
/// # 参数
/// * `_app` - Tauri 应用句柄（保留参数，便于后续扩展）
#[tauri::command]
async fn win_minimize(_app: tauri::AppHandle) -> Result<(), String> {
    let window = _app.get_webview_window("main").ok_or("主窗口未找到")?;
    window.minimize().map_err(|e| e.to_string())
}

/// 最大化 / 还原窗口切换
///
/// 查询当前窗口最大化状态，若已最大化则还原，否则最大化。
#[tauri::command]
async fn win_toggle_maximize(_app: tauri::AppHandle) -> Result<bool, String> {
    let window = _app.get_webview_window("main").ok_or("主窗口未找到")?;
    let is_max = window.is_maximized().map_err(|e| e.to_string())?;
    if is_max {
        window.unmaximize().map_err(|e| e.to_string())?;
        Ok(false)
    } else {
        window.maximize().map_err(|e| e.to_string())?;
        Ok(true)
    }
}

/// 判断「关闭到托盘」是否开启
///
/// 读设置项 `close_to_tray`，语义与 `notify_enabled` / `auto_group_by_source` 一致：
/// 「不等于 "0" 才算开」，键缺失或读取失败都按默认开启处理——RSS 阅读器的价值
/// 就在后台刷新，缺省宁可多隐藏一次，也不要在用户已选择后台运行时直接退出。
///
/// # 返回值
/// `true` 表示关闭按钮应隐藏到托盘，`false` 表示应真正退出。
async fn should_close_to_tray() -> bool {
    let pool = match db_pool().await {
        Ok(pool) => pool,
        Err(_) => return true,
    };
    match db::Setting::get(&pool, "close_to_tray").await {
        Ok(Some(v)) => v != "0",
        _ => true,
    }
}

/// 关闭当前窗口
///
/// 「关闭到托盘」开启时只隐藏主窗口（应用继续在后台刷新，托盘图标常驻，
/// 通过托盘菜单退出）；关闭时真正销毁窗口退出应用。
/// 与 `on_window_event` 里的 `CloseRequested` 拦截共用 [`should_close_to_tray`] 判定，
/// 保证自定义标题栏按钮与系统关窗路径（Alt+F4 / 任务栏右键）行为一致。
#[tauri::command]
async fn win_close(_app: tauri::AppHandle) -> Result<(), String> {
    let window = _app.get_webview_window("main").ok_or("主窗口未找到")?;
    if should_close_to_tray().await {
        window.hide().map_err(|e| e.to_string())
    } else {
        window.close().map_err(|e| e.to_string())
    }
}

// ─── 全局数据库连接池 ──────────────────────────────────────────────────────────
/// 获取全局数据库连接池
///
/// 在初始化完成后返回连接池；如果尚未就绪（如首次启动期间有命令抢先到达），
/// 则返回一个友好的错误提示，让前端稍后重试即可。
///
/// # 返回值
/// * `Ok(pool)` - 可用的连接池
/// * `Err(msg)` - 连接池尚未就绪
async fn db_pool() -> Result<sqlx::SqlitePool, String> {
    let guard = DB_POOL.lock().await;
    guard
        .clone()
        .ok_or_else(|| "数据库尚未初始化，请稍后重试".to_string())
}

// ─── 本地研究 Agent 命令 ──────────────────────────────────────────────────────

/// 向本地研究 Agent 提一个问题
///
/// 与既有的「文章追问」不同：这里**不预设上下文**，由模型自己决定查什么——
/// 它可以先用 `list_recent_articles` 看最近有什么，再用 `list_events` 查某个标的，
/// 然后基于查到的证据作答。循环的步数、token、墙钟都有硬上限，触顶时返回部分结论
/// 而不是报错（见 `agent::runner`）。
///
/// # 参数
/// * `question` - 用户问题（去空白后不能为空，上限 2000 字）
/// * `provider_id` - AI 提供商标识；缺省用 `agnes`
///
/// # 返回值
/// 运行报告：答案、步数、token、停止原因、trace_id
///
/// # 错误
/// 问题为空 / 过长、提供商未配置、模型服务重试后仍不可用时返回错误信息
///
/// # 副作用
/// 只读本地库；写入一张 trace 记录（失败不影响结果返回）。
#[tauri::command]
async fn agent_ask(
    question: String,
    provider_id: Option<String>,
) -> Result<agent::RunReport, String> {
    let question = question.trim().to_string();
    // 校验放在入口而不是循环里：空问题会白烧一次模型调用；超长问题会把首轮上下文
    // 直接顶穿预算——而预算检查发生在调用**之前**，那一次的钱已经付掉了
    if question.is_empty() {
        return Err("问题不能为空".to_string());
    }
    let chars = question.chars().count();
    if chars > 2000 {
        return Err(format!("问题过长（{chars} 字，上限 2000 字）"));
    }

    let pool = db_pool().await?;
    let provider_id = provider_id.unwrap_or_else(|| ai::DEFAULT_PROVIDER_ID.to_string());
    let provider = ai::load_provider(&pool, &provider_id)
        .await
        .map_err(|e| format!("AI 提供商「{provider_id}」未配置完整：{e}"))?;

    // 每次请求重建注册表：两个 Arc 的开销可忽略，换来的是工具集永远与代码同步，
    // 不会出现"初始化时快照了旧工具集"的僵尸状态
    let registry = agent::default_registry()?;

    agent::run(
        &pool,
        &provider,
        &registry,
        agent::DEFAULT_SYSTEM_PROMPT,
        &question,
        agent::Limits::default(),
    )
    .await
    .map_err(|e| e.to_string())
}

/// 列出最近的 Agent 运行记录
///
/// 只给界面看，不参与决策。落库是尽力而为的（见 `agent::trace` 模块头），
/// 所以这张表可能少记录，但不会出现"记了一半"的脏行——终态由一次 UPDATE 写入。
///
/// # 参数
/// * `limit` - 条数上限；缺省 30，内部夹到 1..=200
///
/// # 返回值
/// 按开始时间倒序的概要列表
///
/// # 错误
/// 数据库未初始化或查询失败时返回错误信息
#[tauri::command]
async fn agent_trace_list(limit: Option<u32>) -> Result<Vec<agent::history::TraceSummary>, String> {
    let pool = db_pool().await?;
    agent::history::list(&pool, limit.unwrap_or(30)).await
}

/// 读取一次 Agent 运行的完整轨迹
///
/// # 参数
/// * `trace_id` - 运行标识（`agent_ask` 返回值里的 `traceId`）
///
/// # 返回值
/// 概要 + 按步序排列的工具调用记录
///
/// # 错误
/// 记录不存在或查询失败时返回错误信息
#[tauri::command]
async fn agent_trace_detail(
    trace_id: String,
) -> Result<agent::history::TraceDetail, String> {
    let pool = db_pool().await?;
    agent::history::detail(&pool, &trace_id).await
}

/// 列出待确认的 Agent 提案
///
/// 顺带把超过 14 天仍未处理的提案置为 `expired`——过期只改状态，**不代用户落库**。
/// 清理放在读路径而不是启动钩子：用户打开面板的时刻才是需要列表干净的时刻。
///
/// # 参数
/// * `limit` - 最多返回条数，缺省 50（内部夹到 1–100）
///
/// # 返回值
/// 待确认提案，时间倒序
///
/// # 错误
/// 数据库查询失败
#[tauri::command]
async fn agent_proposals_list(
    limit: Option<u32>,
) -> Result<Vec<agent::proposal::ProposalRow>, String> {
    let pool = db_pool().await?;
    agent::proposal::list_pending(&pool, limit).await
}

/// 确认或拒绝一条 Agent 提案
///
/// # 参数
/// * `id` - 提案 ID
/// * `accept` - true 执行并落库；false 只标拒绝
///
/// # 返回值
/// `{ applied, targetId, message }`；`applied=false` 表示这条已处理过或已过期，
/// 不是错误
///
/// # 错误
/// 提案不存在、payload 损坏、业务命令执行失败（失败时状态回滚为 pending）
///
/// # 副作用
/// 接受时走 `research::thesis` / `research::coverage` 的既有函数，因此会自动
/// 获得数字校验与审计链留痕
#[tauri::command]
async fn agent_proposal_decide(
    id: i64,
    accept: bool,
) -> Result<agent::proposal::Decision, String> {
    let pool = db_pool().await?;
    agent::proposal::decide(&pool, id, accept).await
}

// ─── 研究事件提取命令 ─────────────────────────────────────────────────────────

/// 对单篇文章执行研究信息提取（阅读场景手动触发）
///
/// 提取 → 归一化 → 入库一条龙，返回新增事件数。
/// 入库成功后写 `ai_extracted_at`，与批量任务同一口径：否则这篇文章在下一轮
/// 批量提取里会被当成"没处理过"再问一次模型（白花一次 token）。
///
/// # 参数
/// * `article_id` - 文章 ID
/// * `provider_id` - AI 提供商标识；缺省用 agnes
///
/// # 返回值
/// 新增事件条数
///
/// # 错误
/// 提供商配置缺失、网络请求失败或入库失败时返回错误信息
#[tauri::command]
async fn research_extract_article(
    article_id: i64,
    provider_id: Option<String>,
) -> Result<u64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let provider_id = provider_id.unwrap_or_else(|| "agnes".to_string());
    let provider = ai::load_provider(&pool, &provider_id).await?;
    // 先取文章，拿到 feed_id 以便读取该源的 AI 配置
    let article = sqlx::query_as::<_, Article>("SELECT * FROM articles WHERE id = ? LIMIT 1")
        .bind(article_id)
        .fetch_optional(&pool)
        .await
        .map_err(|e| e.to_string())?
        .ok_or(format!("文章不存在: {}", article_id))?;
    // 读取该订阅源的 AI 配置，若配了自定义提取 prompt 则优先使用
    let feed_cfg = match db::Feed::get_ai_config(&pool, article.feed_id).await {
        Ok(cfg) => cfg,
        Err(_) => db::FeedAiConfig {
            id: 0,
            feed_id: article.feed_id,
            summary_prompt: String::new(),
            extract_prompt: String::new(),
            language: "auto".to_string(),
            created_at: Utc::now(),
            updated_at: Utc::now(),
        },
    };
    let custom_prompt = if !feed_cfg.extract_prompt.trim().is_empty() {
        Some(feed_cfg.extract_prompt.trim())
    } else {
        None
    };
    let effective = research::extract::effective_event_types(&pool).await?;
    // 已知实体清单：与批量任务同一口径——不注入的话，手动提取又是第二个分裂源
    let known = research::aliases::known_block(&pool).await?;
    // 主题清单同理：手动提取不写归属的话，"单篇补提取"会成为一个归属盲区
    let topic_block = topics::render_prompt_block(&topics::prompt_refs(&pool).await?);
    let outcome = research::extract::extract_article(
        &pool,
        article_id,
        &provider,
        custom_prompt,
        &effective,
        &known,
        &topic_block,
    )
    .await?;
    // 归属是附加信息，写失败只记日志：事件才是这次操作的主产物
    research::extract::attach_topics(&pool, article_id, &outcome.topics).await;
    let events = &outcome.events;
    let inserted = research::normalize::normalize_and_store_events(
        &pool,
        article_id,
        &events,
        &provider.model,
        Some(&provider),
    )
    .await?;
    // 置位失败不影响本次结果（事件已经入库），只提示一下
    if let Err(e) = research::extract::mark_extracted(&pool, article_id).await {
        eprintln!("标记文章 {} 提取时间失败: {}", article_id, e);
    }
    Ok(inserted)
}

/// 手动补跑一次批量提取（程序未全天运行时，用户可在任意时间触发）
///
/// 复用"智能提取"任务与 cron 完全相同的执行路径
/// （[`research::run_task_once`] → [`research::run_batch_task`]），
/// 参数来自任务 config，运行结果同样回写任务行——手动补跑等价于"提前跑一次 cron"。
///
/// # 返回值
/// 结果描述（处理篇数与新增事件数）
///
/// # 错误
/// 找不到批量提取任务、提供商未配置或提取失败时返回错误信息
#[tauri::command]
async fn research_extract_batch() -> Result<String, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let task = AutomationTask::list_all(&pool)
        .await?
        .into_iter()
        .find(|t| t.task_type == "batch_extract")
        .ok_or("未找到批量提取任务，请先在设置中创建")?;
    research::run_task_once(&pool, &task).await
}

// ─── 本机资料命令 ─────────────────────────────────────────────────────────────

/// 把一篇笔记纳入研究时间线（物化成影子文章）
///
/// 只物化、不抽取：一件事一次点击。抽不抽、抽几段由用户看完文档自己决定，
/// 纳入时静默跑 40 次模型调用是最坏的一种"顺手"。
///
/// # 参数
/// * `rel` - 笔记相对路径
///
/// # 返回值
/// 绑定状态（影子文章 id、是否过期、已有事件数）
#[tauri::command]
async fn local_note_ingest(rel: String) -> Result<local::LocalStatus, String> {
    let pool = db_pool().await?;
    local::ingest_note(&pool, &rel).await
}

/// 把一份导入文档（PDF）纳入研究时间线
///
/// # 参数
/// * `doc_id` - `documents.id`
///
/// # 返回值
/// 绑定状态
///
/// # 错误
/// 文档不存在，或 `body_text` 为空（PDF 还没被前端打开抽过文本）
#[tauri::command]
async fn local_document_ingest(doc_id: i64) -> Result<local::LocalStatus, String> {
    let pool = db_pool().await?;
    local::ingest_document(&pool, doc_id).await
}

/// 解除一篇笔记的纳入关系（影子文章与它的事件一并删除）
///
/// # 参数
/// * `rel` - 笔记相对路径
#[tauri::command]
async fn local_note_detach(rel: String) -> Result<(), String> {
    let pool = db_pool().await?;
    local::detach_note(&pool, &rel).await
}

/// 解除一份文档的纳入关系
///
/// # 参数
/// * `doc_id` - `documents.id`
#[tauri::command]
async fn local_document_detach(doc_id: i64) -> Result<(), String> {
    let pool = db_pool().await?;
    local::detach(&pool, local::KIND_DOC, &doc_id.to_string()).await?;
    Ok(())
}

/// 列出全部已纳入的本机资料
///
/// 列表里的 `stale` 恒为 `false`（逐项读文件比对不划算），真实判定走
/// [`local_note_status`] / [`local_document_status`]。
///
/// # 返回值
/// 绑定状态列表
#[tauri::command]
async fn local_list() -> Result<Vec<local::LocalStatus>, String> {
    let pool = db_pool().await?;
    local::list(&pool).await
}

/// 查一篇笔记的纳入状态（会真的读文件比对哈希）
///
/// # 参数
/// * `rel` - 笔记相对路径
///
/// # 返回值
/// 未纳入时为 `None`
#[tauri::command]
async fn local_note_status(rel: String) -> Result<Option<local::LocalStatus>, String> {
    let pool = db_pool().await?;
    local::note_status(&pool, &rel).await
}

/// 查一份文档的纳入状态
///
/// # 参数
/// * `doc_id` - `documents.id`
///
/// # 返回值
/// 未纳入时为 `None`
#[tauri::command]
async fn local_document_status(doc_id: i64) -> Result<Option<local::LocalStatus>, String> {
    let pool = db_pool().await?;
    local::document_status(&pool, doc_id).await
}

/// 分段抽取一份本机资料并返回预览（**不写库**）
///
/// 这是长文档唯一能抽全的路径：整篇抽取只看前 8000 字，一份 500 页的招股书
/// 等于只读了封面和目录。
///
/// # 参数
/// * `kind` - `note` / `document`
/// * `ref_key` - 笔记相对路径，或文档 id 的字符串形式
/// * `provider_id` - AI 提供商，缺省 agnes
///
/// # 返回值
/// 预览：段数、丢弃段数、失败段数、去重前后条数与逐条事件
///
/// # 错误
/// 未纳入、正文为空、全部段落失败
///
/// # 副作用
/// 会发起 N 次模型调用（N ≤ 40），不产生任何数据库写入
#[tauri::command]
async fn local_preview(
    kind: String,
    ref_key: String,
    provider_id: Option<String>,
) -> Result<local::Preview, String> {
    let pool = db_pool().await?;
    let provider_id = provider_id.unwrap_or_else(|| "agnes".to_string());
    let provider = ai::load_provider(&pool, &provider_id).await?;
    local::preview_local(&pool, &kind, &ref_key, &provider).await
}

/// 把预览里勾选的事件写进时间线
///
/// # 参数
/// * `token` - 预览凭据
/// * `keep` - 保留的事件下标（从 0 起）；缺省全保留
/// * `provider_id` - AI 提供商，缺省 agnes（仅用于别名兜底解析）
///
/// # 返回值
/// 实际写入条数
///
/// # 错误
/// 凭据过期、下标越界、入库失败
#[tauri::command]
async fn local_commit(
    token: String,
    keep: Option<Vec<usize>>,
    provider_id: Option<String>,
) -> Result<u64, String> {
    let pool = db_pool().await?;
    let provider_id = provider_id.unwrap_or_else(|| "agnes".to_string());
    let provider = ai::load_provider(&pool, &provider_id).await.ok();
    local::commit_preview(&pool, &token, keep, provider.as_ref()).await
}

/// 列出全部自定义事件类型（用户在预设领域之外自行定义的事件分类）
///
/// # 返回值
/// 自定义类型列表（可能为空）
///
/// # 错误
/// 数据库查询失败时返回错误信息
#[tauri::command]
async fn list_custom_event_types() -> Result<Vec<db::CustomEventType>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::CustomEventType::list(&pool).await
}

/// 新增或更新一个自定义事件类型
///
/// # 参数
/// * `value` - 事件类型取值（唯一，将落库到 research_events.event_type）
/// * `label` - 展示文案（可选，为空则取 value）
///
/// # 错误
/// 数据库写入失败时返回错误信息
#[tauri::command]
async fn add_custom_event_type(value: String, label: Option<String>) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let label = label
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| value.clone());
    db::CustomEventType::add(&pool, &value, &label).await
}

/// 删除一个自定义事件类型（按主键）
///
/// # 参数
/// * `id` - 类型主键
///
/// # 错误
/// 数据库删除失败时返回错误信息
#[tauri::command]
async fn remove_custom_event_type(id: i64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::CustomEventType::remove(&pool, id).await
}

/// 查询某篇文章已抽取的事件
///
/// # 参数
/// * `article_id` - 文章 ID
///
/// # 返回值
/// 该文章的事件列表
#[tauri::command]
async fn research_events_by_article(article_id: i64) -> Result<Vec<ResearchEvent>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    ResearchEvent::list_by_article(&pool, article_id).await
}

/// 查询带上下文的事件时间线（JOIN 实体名与文章标题，供时间线面板展示）
///
/// # 参数
/// * `days` - 时间窗口天数（0 表示全部）
/// * `entity_id` - 实体筛选（None 表示全部实体）
/// * `topic_id` - 主题筛选（None 表示全部主题）
///
/// # 返回值
/// 带实体名与来源文章信息的事件列表
///
/// # 错误
/// 数据库查询失败时返回错误信息
#[tauri::command]
async fn research_events_timeline(
    days: i64,
    entity_id: Option<i64>,
    event_type: Option<String>,
    sentiment: Option<String>,
    keyword: Option<String>,
    topic_id: Option<i64>,
    grade: Option<String>,
) -> Result<Vec<EventWithContext>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let mut rows =
        ResearchEvent::list_with_context(&pool, days, event_type, sentiment, keyword).await?;
    // 实体筛选在应用层做：事件量级为百级，一次全量取回再过滤
    // 比为可选条件拼接两份 SQL 更简单且不影响索引使用
    if let Some(eid) = entity_id {
        rows.retain(|r| r.entity_id == eid);
    }
    // 来源档筛选同样在应用层。`none` 是「未判定」的哨兵值：它筛选的是
    // `source_grade` 为空串的行，而不是某一档——"没判过"本身是用户会想找的状态
    // （用来发现值得手工补判的文章）。
    if let Some(g) = grade.as_deref() {
        if !g.is_empty() {
            if g == "none" {
                rows.retain(|r| r.source_grade.is_empty());
            } else {
                rows.retain(|r| r.source_grade == g);
            }
        }
    }
    // 主题筛选同样在应用层：归属只在文章级，条件是「事件所属文章在该主题下」。
    // 先取该主题的文章集合（几百个 id），再按集合筛，比在 SQL 里多一次 JOIN 子查询
    // 更好读，也不改变 list_with_context 的参数面。
    if let Some(tid) = topic_id {
        let arts: std::collections::HashSet<i64> = topics::article_ids(&pool, tid)
            .await?
            .into_iter()
            .collect();
        rows.retain(|r| arts.contains(&r.article_id));
    }
    Ok(rows)
}

/// 手动改一篇来源文章的档位
///
/// 判的是**文章**不是事件：同一篇文章里的事件共用一次判断。
/// 人工改过的档位从此不会被规则或模型覆盖（见 `grade::set_ai` 的 WHERE）。
///
/// # 参数
/// * `article_id` - 文章 ID
/// * `grade` - `announcement` / `kol` / `report` / `repost` / `local`
/// * `reason` - 可选理由，缺省记「手动改档」
///
/// # 返回值
/// 改后的判定（含谁判的、何时判的）
///
/// # 错误
/// 档位非法、文章不存在（外键）、数据库故障
#[tauri::command]
async fn article_grade_set(
    article_id: i64,
    grade: String,
    reason: Option<String>,
) -> Result<grade::ArticleGrade, String> {
    let pool = db_pool().await?;
    let note = reason
        .filter(|r| !r.trim().is_empty())
        .unwrap_or_else(|| "手动改档".to_string());
    grade::set(&pool, article_id, &grade, grade::BY_MANUAL, &note, "").await?;
    grade::get(&pool, article_id)
        .await?
        .ok_or_else(|| "写入后读不到判定".to_string())
}

/// 取一批事件的市场反应（价格对齐）
///
/// # 为什么不塞进 `research_events_timeline`
/// 价格反应依赖 `market_quotes` / `market_symbols`，而时间线命令被报告模块
/// 与多个视图复用。把两者合并会让"没配行情"的用户也承担一次看似的
/// 空查询，更糟的是失败会连带把时间线一起弄挂。
/// 拆开后前端可以**并行调用、价格失败静默降级**（时间线照常显示，价格列显示 `—`）。
///
/// # 入参为什么是事件 id 列表而不是 days
/// 前端已经拿到事件列表，再按同样的 days 查一遍会重复取全量数据；
/// 更重要的是两次查询之间可能有新事件入库，导致"列表 50 条、反应 52 条"错位。
/// 按 ID 精确对齐，多出来的查不到就自然少一条，不会串行。
///
/// # 参数
/// * `event_ids` - 事件 ID 列表（前端传入当前已渲染的那一批）
///
/// # 返回值
/// 以 `eventId` 为键的反应映射；未关联证券代码的事件不在其中
///
/// # 错误
/// 数据库读写失败时返回错误信息
#[tauri::command]
async fn research_events_with_price(
    event_ids: Vec<i64>,
) -> Result<std::collections::HashMap<i64, market::EventReaction>, String> {
    if event_ids.is_empty() {
        return Ok(std::collections::HashMap::new());
    }
    let pool = db_pool().await.map_err(|e| e.to_string())?;

    // 一次取出这批事件的身份与日期：entity_id 用来找对应证券代码，
    // event_date 用作价格对齐的锚点（为空时回退文章发布日期）。
    let placeholders = vec!["?"; event_ids.len()].join(",");
    let sql = format!(
        "SELECT r.id, r.entity_id, \
                COALESCE(NULLIF(r.event_date, ''), substr(a.published_at, 1, 10), '') AS anchor \
         FROM research_events r \
         LEFT JOIN articles a ON a.id = r.article_id \
         WHERE r.id IN ({})",
        placeholders
    );
    let mut q = sqlx::query_as::<_, (i64, i64, String)>(&sql);
    for id in &event_ids {
        q = q.bind(id);
    }
    let rows = q.fetch_all(&pool).await.map_err(|e| e.to_string())?;

    market::event_reactions(&pool, &rows).await
}

/// 删除单条研究事件
///
/// 物理删除；事件不存在时静默成功（幂等），便于前端在删除后直接移出本地列表
/// 而无需处理"已被别人删掉"的分支。
///
/// # 参数
/// * `event_id` - 事件 ID
///
/// # 错误
/// 数据库删除失败时返回错误信息
#[tauri::command]
async fn research_event_delete(event_id: i64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    ResearchEvent::delete(&pool, event_id).await?;
    Ok(())
}

/// 查询单条事件的情感分析结果
///
/// # 参数
/// * `event_id` - 事件 ID
///
/// # 返回值
/// 情感分析数据；不存在时返回空 JSON 对象
#[tauri::command]
async fn event_sentiment_get(event_id: i64) -> Result<Option<EventSentiment>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    EventSentiment::get_by_event_id(&pool, event_id).await
}

/// 查询指定文章的所有财务数据
///
/// # 参数
/// * `article_id` - 文章 ID
///
/// # 返回值
/// 该文章的财务指标列表
#[tauri::command]
async fn financial_data_list(article_id: i64) -> Result<Vec<FinancialData>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    FinancialData::list_by_article(&pool, article_id).await
}

/// 查询指定实体的所有财务数据（按时间倒序）
///
/// # 参数
/// * `entity_id` - 实体 ID
///
/// # 返回值
/// 该实体的财务指标历史列表
#[tauri::command]
async fn financial_data_list_by_entity(entity_id: i64) -> Result<Vec<FinancialData>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    FinancialData::list_by_entity(&pool, entity_id).await
}

/// 查询指定实体的最新情感分析数据
///
/// # 参数
/// * `entity_id` - 实体 ID
///
/// # 返回值
/// 该实体关联事件的最新情感状态，不存在时返回 null
#[tauri::command]
async fn entity_sentiment(entity_id: i64) -> Result<Option<EventSentiment>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    EventSentiment::get_by_entity(&pool, entity_id).await
}

/// 查询指定实体的关联文章列表
///
/// # 参数
/// * `entity_id` - 实体 ID
///
/// # 返回值
/// 该实体关联的文章预览列表（标题 + 链接）
#[tauri::command]
async fn entity_articles(entity_id: i64) -> Result<Vec<db::ArticlePreview>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::ResearchEvent::list_articles_by_entity(&pool, entity_id, 50).await
}

// ─── 论点台账命令（8）──────────────────────────────────────────────────────────
//
// 这一层是"用户自己的判断"。与其它研究命令的区别：它们全在**生产**数据，
// 而这里第一次让用户**写下**判断，并把系统产出（事件/高亮/文章）挂上去。

/// 列出论点
///
/// # 参数
/// * `status` - 状态筛选：active / confirmed / refuted / archived / all；None 表示不筛选（归档仍隐藏）
/// * `entity_id` - 按标的实体筛选
#[tauri::command]
async fn thesis_list(
    status: Option<String>,
    entity_id: Option<i64>,
) -> Result<Vec<research::thesis::Thesis>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::thesis::list(&pool, status.as_deref(), entity_id).await
}

/// 取论点完整详情（本体 + 证据 + 变更记录）
#[tauri::command]
async fn thesis_get(id: i64) -> Result<research::thesis::ThesisDetail, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::thesis::get_detail(&pool, id).await
}

/// 把一条论点组装成一页 markdown（「组装」出口）
///
/// 返回的是 markdown **原文**而不是渲染后的 HTML：调用方要能"复制原文"，
/// 粘贴到 Obsidian 里还能继续按自己的习惯排版。渲染由前端
/// `utils/markdown.ts` 统一做，与周期报告共用同一套规则。
#[tauri::command]
async fn thesis_compose(id: i64) -> Result<String, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::thesis::compose_markdown(&pool, id).await
}

/// 新建论点，返回新行 ID
#[tauri::command]
async fn thesis_create(input: research::thesis::NewThesis) -> Result<i64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::thesis::create(&pool, input).await
}

/// 更新论点（只对真正变化的字段留痕）
#[tauri::command]
async fn thesis_update(id: i64, patch: research::thesis::ThesisPatch) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::thesis::update(&pool, id, patch).await
}

/// 删除论点（连同证据与变更记录）
#[tauri::command]
async fn thesis_delete(id: i64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::thesis::delete(&pool, id).await
}

/// 挂一条证据到论点，返回证据行 ID
#[tauri::command]
async fn thesis_add_evidence(input: research::thesis::NewEvidence) -> Result<i64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::thesis::add_evidence(&pool, input).await
}

/// 移除一条证据
#[tauri::command]
async fn thesis_remove_evidence(evidence_id: i64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::thesis::remove_evidence(&pool, evidence_id).await
}

/// 反查某条来源被挂到了哪些论点（阅读时判断"这条我评过没有"）
///
/// 返回 `[thesis_id, stance]` 二元组列表。
#[tauri::command]
async fn thesis_evidence_of(kind: String, ref_id: i64) -> Result<Vec<(i64, String)>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::thesis::evidence_theses_of(&pool, &kind, ref_id).await
}

// ─── 周复盘（阶段二）──────────────────────────────────────────────────────────
//
// 入参结构体的内层字段一律 snake_case（前端手写 thesis_id / window_kind），
// 出参结构体一律 camelCase。这套不对称约定见 review/mod.rs 的注释。

/// 保存判据（一个论点至多一条，已有则覆盖），返回判据行 ID
#[tauri::command]
async fn thesis_falsifier_save(input: research::review::FalsifierInput) -> Result<i64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::review::falsifier_save(&pool, input).await
}

/// 清空判据（幂等）
#[tauri::command]
async fn thesis_falsifier_clear(thesis_id: i64, reason: Option<String>) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::review::falsifier_clear(&pool, thesis_id, reason).await
}

/// 给判据下结论（verified = 判据成立 = 原判断错；refuted = 判断仍站得住）
///
/// 只写事实、不改 `theses.status`：人是裁判，判据只是辅助证据。
/// 最终对错口径仍以 `calibration::resolve_outcome` 为准（status 优先）。
#[tauri::command]
async fn thesis_falsifier_verdict(
    input: research::review::VerdictInput,
) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::review::falsifier_verdict(&pool, input).await
}

/// 四区总览。**必须先 `thesis_review_start`**，否则拿不到会话、已处置集合错位
#[tauri::command]
async fn thesis_review_overview() -> Result<research::review::ReviewOverview, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::review::overview(&pool).await
}

/// 开始（或继续）一次复盘会话。幂等：有进行中的会话就返回它
#[tauri::command]
async fn thesis_review_start() -> Result<research::review::ReviewSession, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::review::start_session(&pool).await
}

/// 判断校准：我的判断准不准、把握程度有没有信息量、哪些判断在漂移
///
/// 零模型调用，纯聚合。样本不足时返回的 `sample_warning` 为 true，
/// 前端必须据此显示提示，不允许只把比率摆出来。
#[tauri::command]
async fn thesis_calibration() -> Result<research::calibration::Calibration, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::calibration::compute(&pool).await
}

/// 对抗审查：为一条判断找反证（一次模型调用）
///
/// 与 Agent 里的 `challenge_thesis` 工具的区别：工具只聚合素材、由对话里的模型
/// 组织结论；本命令自己调一次模型并产出结构化的三类假设，供论点详情页
/// 「找反证」按钮使用。两条路径都不写业务表。
///
/// # 参数
/// * `thesis_id` - 论点 ID
/// * `provider_id` - 使用哪个 AI 提供商（与设置页里的 id 一致）
#[tauri::command]
async fn thesis_challenge(
    thesis_id: i64,
    provider_id: String,
) -> Result<research::challenge::ChallengeReport, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let provider = ai::load_provider(&pool, &provider_id)
        .await
        .map_err(|_| format!("AI 提供商「{}」未配置完整，请在「设置 → AI」中补齐 URL / Key / 模型", provider_id))?;
    research::challenge::run(&pool, &provider, thesis_id).await
}

/// 三席审查：立论 → 质疑 → 裁决
///
/// 三次模型调用，**不写业务表**（记录进 `thesis_debates` 旁路表）。
/// 任一席失败即整体失败，不返回半成品——只有裁决没有立论的结果
/// 会被用户误读成"已经审过了"。
#[tauri::command]
async fn thesis_debate(
    thesis_id: i64,
    provider_id: String,
) -> Result<research::debate::DebateReport, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let provider = ai::load_provider(&pool, &provider_id)
        .await
        .map_err(|_| format!("AI 提供商「{}」未配置完整，请在「设置 → AI」中补齐 URL / Key / 模型", provider_id))?;
    research::debate::run(&pool, &provider, thesis_id).await
}

/// 历史审查记录：用于对比"上次剩几条腿、这次剩几条"
#[tauri::command]
async fn thesis_debate_history(
    thesis_id: i64,
    limit: Option<u32>,
) -> Result<Vec<research::debate::DebateHistoryItem>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::debate::history(&pool, thesis_id, limit.unwrap_or(20)).await
}

/// 数字冲突：同一指标在不同来源里数值不一致
///
/// # 参数
/// * `days` - 只看最近 N 天入库的财务数据
/// * `min_gap_pct` - 相对差阈值（百分比）
/// * `limit` - 最多返回几处
#[tauri::command]
async fn research_data_conflicts(
    days: Option<i64>,
    min_gap_pct: Option<f64>,
    limit: Option<i64>,
) -> Result<Vec<research::conflicts::MetricConflict>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::conflicts::detect(
        &pool,
        days.unwrap_or(365).clamp(1, 3650),
        min_gap_pct.unwrap_or(research::conflicts::DEFAULT_GAP_PCT).clamp(0.0, 100.0),
        limit.unwrap_or(20).clamp(1, 200),
    )
    .await
}

/// 记录一次复盘处置
#[tauri::command]
async fn thesis_review_mark(input: research::review::ReviewMarkInput) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::review::mark(&pool, input).await
}

/// 结束复盘，返回摘要（幂等：重复调用读回既有摘要，不覆盖）
#[tauri::command]
async fn thesis_review_finish(review_id: i64) -> Result<research::review::ReviewSummary, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::review::finish(&pool, review_id).await
}

/// 读取覆盖清单（按档位排序）
///
/// 每行除覆盖内容外还带四个计数：在跟踪的论点数、未结案的判据数、
/// 最近一次被复盘处置的时间、近 30 天事件数。这四个数回答的是
/// "这条覆盖还活着吗"——只看档位与理由，清单会变成一份静态名单。
///
/// # 返回值
/// 覆盖条目列表（档位：核心 → 观察 → 本月退出）
///
/// # 错误
/// 查询失败
#[tauri::command]
async fn coverage_list() -> Result<Vec<research::coverage::CoverageRow>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::coverage::list(&pool).await
}

/// 新增或更新一条覆盖（同一个入口，避免同标的出现两行）
///
/// # 参数
/// * `input` - 覆盖内容（`tier` / `reason` / `exit_condition` / `position_note`）
///
/// # 返回值
/// 标的 ID
///
/// # 错误
/// 档位非法、标的已不存在、超长或写入失败
#[tauri::command]
async fn coverage_upsert(input: research::coverage::CoverageInput) -> Result<i64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::coverage::upsert(&pool, input).await
}

/// 把标的移出覆盖（只删覆盖行，不动实体与论点）
///
/// # 参数
/// * `entity_id` - 标的 ID
///
/// # 错误
/// 删除或写变更史失败
#[tauri::command]
async fn coverage_remove(entity_id: i64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::coverage::remove(&pool, entity_id).await
}

/// 生成「研究一页」（五节 markdown 骨架）
///
/// 返回 markdown 原文而不是渲染好的 HTML：复制与导出都用同一份原文，
/// 前端不再二次拼装——两处拼装迟早会不一致，而导出物是给外人看的。
///
/// # 参数
/// * `entity_id` - 标的 ID
///
/// # 返回值
/// `{ title, defaultName, markdown, thesisCount, evidenceCount }`
///
/// # 错误
/// 标的已不存在或查询失败
#[tauri::command]
async fn coverage_dossier(entity_id: i64) -> Result<research::coverage::Dossier, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::coverage::dossier(&pool, entity_id).await
}

/// 一个标的的判断编年史
///
/// 回答三个问题：什么时候开始关注的、期间怎么变化的、后来对了没有。
/// 移出覆盖后仍然查得到（`coverage_history` 还在），"上次为什么移出"正是
/// 这时候最想查的东西。
///
/// # 参数
/// * `entity_id` - 标的 ID
///
/// # 错误
/// 标的已不存在或查询失败
#[tauri::command]
async fn coverage_timeline(entity_id: i64) -> Result<research::coverage::Timeline, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::coverage::timeline(&pool, entity_id).await
}

// ─── 待跟踪备忘录（模块 21） ──────────────────────────────────────────────────
//
// 备忘录是"我接下来要等什么"，既不是判断也不是判据。生命周期只有一条方向：
// open → done（必须写结论）/ dropped；跟出结论时可升级成论点并回填 thesis_id。
// 反向不做——论点不会自动生成备忘录，那会造出同一件事的两份记录。

/// 备忘录列表（`entity_id` 为空 = 全部）
#[tauri::command]
async fn watch_note_list(
    entity_id: Option<i64>,
) -> Result<Vec<research::watch::WatchNote>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::watch::list(&pool, entity_id).await
}

/// 新建一条待跟踪
#[tauri::command]
async fn watch_note_create(input: research::watch::NewWatchNote) -> Result<i64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::watch::create(&pool, input).await
}

/// 改标题 / 正文 / 到期日（已落幕的条目拒绝改，要改先 `watch_note_reopen`）
#[tauri::command]
async fn watch_note_update(
    id: i64,
    patch: research::watch::WatchPatch,
) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::watch::update(&pool, id, patch).await
}

/// 落幕：跟完了（done，必须写结论）或不跟了（dropped）
#[tauri::command]
async fn watch_note_close(input: research::watch::CloseInput) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::watch::close(&pool, input).await
}

/// 重新打开一条已落幕的条目（结论清空）
#[tauri::command]
async fn watch_note_reopen(id: i64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::watch::reopen(&pool, id).await
}

/// 把备忘录挂到它升级出来的论点上（只关联，不改状态）
#[tauri::command]
async fn watch_note_link_thesis(id: i64, thesis_id: i64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::watch::link_thesis(&pool, id, thesis_id).await
}

/// 删除一条备忘录
#[tauri::command]
async fn watch_note_delete(id: i64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::watch::delete(&pool, id).await
}

// 跟踪点：一条备忘 = 一轮跟踪，点是"这轮要看的几件事"。
// 点级「已看」不等于备忘落幕，点级 thesis_id 独立于备忘级——三个点成熟一个升一个。

/// 给一轮跟踪加一个点
#[tauri::command]
async fn watch_item_add(input: research::watch::NewWatchItem) -> Result<i64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::watch::item_add(&pool, input).await
}

/// 改一个点：文字 / 结论 / 已看状态（所属备忘已落幕时拒绝，要改先 `watch_note_reopen`）
#[tauri::command]
async fn watch_item_update(
    id: i64,
    patch: research::watch::WatchItemPatch,
) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::watch::item_update(&pool, id, patch).await
}

/// 删掉一个点（剩下自动重排顺序）
#[tauri::command]
async fn watch_item_delete(id: i64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::watch::item_delete(&pool, id).await
}

/// 把一个点挂到它升级出来的论点上（只关联，不改状态、不自动标已看）
#[tauri::command]
async fn watch_item_link_thesis(id: i64, thesis_id: i64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::watch::item_link_thesis(&pool, id, thesis_id).await
}

/// 统一检索自己写的三类东西（高亮 / 论点 / 证据快照）
///
/// 不含文章：文章走既有的 `articles_search`（命令面板第一阶段已用它），
/// 这里只补"我写的东西"。也不含事件——`research_events` 随文章级联删除，
/// 30 天保留策略下不承诺可检索（ROADMAP §1.4 已划界）。
///
/// # 参数
/// * `query` - 关键词（至少 2 个字符，trigram 分词的下限）
/// * `limit` - 每类上限，缺省 12
///
/// # 返回值
/// 命中列表（高亮 → 论点 → 证据），每条带"被挂在哪个论点下"
///
/// # 错误
/// 查询失败
#[tauri::command]
async fn notes_search(
    query: String,
    limit: Option<i64>,
) -> Result<Vec<research::search::NoteHit>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::search::search_notes(&pool, &query, limit).await
}

/// 命令面板的补充检索：研究事件与周期报告
///
/// # 参数
/// * `query` - 关键词（原样传入，内部转义 LIKE 通配符）
/// * `limit` - 每类上限，缺省 8
///
/// # 返回值
/// `{ events, reports }`：事件带来源文章 id（点击跳原文），报告带 id（点击打开报告）
///
/// # 错误
/// 查询失败（面板会把它降级为"没有结果"，不打断已有结果）
#[tauri::command]
async fn research_palette_search(
    query: String,
    limit: Option<i64>,
) -> Result<research::palette::PaletteHits, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::palette::search(&pool, &query, limit.unwrap_or(8)).await
}

/// 统计一条判断的证据来自几家不同来源
///
/// 回答的是「这条事实是不是只有一家在说」。按**来源名去重**而不是按证据条数：
/// 5 条证据全来自同一家媒体不是互证，是同一句话说了五遍。
///
/// # 参数
/// * `thesis_id` - 论点 ID
///
/// # 返回值
/// `{ supportSources, opposeSources, sources, unrecorded }`
///
/// # 错误
/// 查询失败
#[tauri::command]
async fn thesis_divergence(thesis_id: i64) -> Result<research::search::Divergence, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::search::evidence_divergence(&pool, thesis_id).await
}

/// 为单个实体重抽历史事件：对库内文本命中该实体的文章逐篇补抽 AI 事件
///
/// 解决「手动新增实体后看不到既往关联」的问题——名称匹配的文章已由 `entity_articles`
/// 零成本展示，本命令进一步补齐这些文章里被漏掉的历史事件，并入时间线。
///
/// # 参数
/// * `entity_id` - 实体 ID
///
/// # 返回值
/// 结果描述（重抽篇数 + 新增事件数）
///
/// # 错误
/// 提供商未配置或查询失败时返回错误信息
#[tauri::command]
async fn research_reextract_entity(entity_id: i64) -> Result<String, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::extract::reextract_entity(&pool, entity_id).await
}

/// 多源交叉验证：查询某实体在不同订阅源中的报道（同一事件的来源差异并列展示）
///
/// 见 [`db::ResearchEvent::list_cross_reference`]：一次 JOIN 取回事件本体 +
/// 来源文章标题/链接 + 订阅源名称 + 情感倾向，前端据此并列对比各来源对
/// 同一实体的报道口径。
///
/// # 参数
/// * `entity_id` - 实体 ID
/// * `days` - 时间窗（按事件入库时间过滤）；`null` 或 `<= 0` 表示不限时间
///
/// # 返回值
/// 按事件入库时间倒序的 [`db::CrossReferenceEntry`] 列表（上限 50 条）
///
/// # 错误
/// 数据库查询失败时返回错误信息
#[tauri::command]
async fn research_cross_reference(
    entity_id: i64,
    days: Option<i64>,
) -> Result<Vec<db::CrossReferenceEntry>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    db::ResearchEvent::list_cross_reference(&pool, entity_id, days.unwrap_or(0), 50).await
}

// ─── 自动化任务命令 ───────────────────────────────────────────────────────────

/// 获取全部自动化任务
///
/// # 返回值
/// 全部任务列表（含最近运行状态）
#[tauri::command]
async fn automation_tasks_list() -> Result<Vec<AutomationTask>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    AutomationTask::list_all(&pool).await
}

/// 新建自动化任务
///
/// # 参数
/// * `name` - 任务名称
/// * `task_type` - 任务类型（batch_extract / daily_report / weekly_report）
/// * `cron_expr` - cron 表达式
/// * `config` - JSON 配置
/// * `enabled` - 是否启用
///
/// # 返回值
/// 新任务 ID
#[tauri::command]
async fn automation_tasks_create(
    name: String,
    task_type: String,
    cron_expr: String,
    config: String,
    enabled: bool,
) -> Result<i64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let id = AutomationTask::create(&pool, &name, &task_type, &cron_expr, &config, enabled).await?;
    // 写库成功后立即重注册调度，让新任务在本运行期内就生效
    trigger_automation_reload().await;
    Ok(id)
}

/// 更新自动化任务的可编辑字段
///
/// # 参数
/// * `id` - 任务 ID
/// * `name` / `cron_expr` / `config` - 可选的新值（None 表示保持不变）
#[tauri::command]
async fn automation_tasks_update(
    id: i64,
    name: Option<String>,
    cron_expr: Option<String>,
    config: Option<String>,
) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    AutomationTask::update(
        &pool,
        id,
        name.as_deref(),
        cron_expr.as_deref(),
        config.as_deref(),
    )
    .await?;
    trigger_automation_reload().await;
    Ok(())
}

/// 删除自动化任务
///
/// # 参数
/// * `id` - 任务 ID
#[tauri::command]
async fn automation_tasks_delete(id: i64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    AutomationTask::delete(&pool, id).await?;
    trigger_automation_reload().await;
    Ok(())
}

/// 启用 / 停用自动化任务
///
/// # 参数
/// * `id` - 任务 ID
/// * `enabled` - 目标状态
#[tauri::command]
async fn automation_tasks_set_enabled(id: i64, enabled: bool) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    AutomationTask::set_enabled(&pool, id, enabled).await?;
    trigger_automation_reload().await;
    Ok(())
}

/// 立即运行一个自动化任务（手动触发入口）
///
/// 与 cron 触发走同一执行器 [`research::run_task_once`]，运行结果同样回写任务行；
/// 通过共享的 [`research::RUNNING_TASKS`] 防重入——同一任务并发触发第二次直接报错返回。
///
/// # 参数
/// * `task_id` - 任务 ID
///
/// # 返回值
/// 执行结果描述
///
/// # 错误
/// 任务不存在、已在运行中或执行失败时返回错误信息
#[tauri::command]
async fn automation_run_now(task_id: i64) -> Result<String, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let task = AutomationTask::find_by_id(&pool, task_id)
        .await?
        .ok_or_else(|| format!("任务不存在: {}", task_id))?;

    // 防重入：先占位再执行；insert 返回 false 说明该任务正在运行
    {
        let mut running = research::RUNNING_TASKS.lock().await;
        if !running.insert(task_id) {
            return Err("该任务正在运行中，请等待完成".to_string());
        }
    }
    // 无论成败都释放占位（defer 风格：用变量记住执行结果，解锁后再回写状态）
    let result = research::run_task_once(&pool, &task).await;
    {
        let mut running = research::RUNNING_TASKS.lock().await;
        running.remove(&task_id);
    }
    result
}

/// 触发自动化任务的重注册（任务写库成功后调用）
///
/// 管理器尚未初始化（应用启动早期）时静默跳过：下次启动会按表重新注册，
/// 行为一致。reload 失败只记日志不返回错误——调度异常不应掩盖写库成功的事实。
async fn trigger_automation_reload() {
    let guard = AUTOMATION_MANAGER.lock().await;
    if let Some(manager) = guard.as_ref() {
        if let Err(e) = manager.reload().await {
            eprintln!("自动化任务重注册失败: {}", e);
        }
    }
}



// ─── 报告生成 / 读取命令（应用内查看器） ──────────────────────────────────────

/// 手动生成报告的结果
///
/// `file_name` 仅在报告写入应用数据目录（app 通道）时有值，供前端生成后
/// 直接打开；Obsidian 通道的报告落在用户 Vault 内，应用查看器读不到，取 `None`。
#[derive(serde::Serialize)]
struct ReportGenResult {
    /// 应用内可见的报告文件名（Obsidian 通道为 None）
    file_name: Option<String>,
    /// 结果描述（含落盘位置与事件统计）
    message: String,
}

/// 手动生成一份研究报告（不需要任何自动化任务）
///
/// 与自动化任务共用 [`research::report::generate_report`] 核心实现，区别只在
/// 配置来源（前端参数而非任务行）且不回写任务运行状态——因此"程序不常驻"
/// 的场景不必为了出一份报告而先去建任务。
///
/// 文件名按类型与日期生成，同一时间窗口重复生成会**覆盖**同名文件
/// （日报按日期、周报按 ISO 周号），同一天只保留最新一份。
///
/// # 参数
/// * `kind` - 报告类型：`daily` / `weekly`
/// * `days` - 覆盖天数（1..=90）
/// * `channel` - 输出通道：`app`（应用内目录）/ `obsidian`（仅 Vault）/
///   `both`（应用内 + Vault 双写）
///
/// # 返回值
/// 生成结果（文件名 + 描述）
///
/// # 错误
/// 参数非法、Obsidian Vault 未配置或生成失败时返回错误信息
#[tauri::command]
async fn research_report_generate(
    kind: String,
    days: i64,
    channel: String,
) -> Result<ReportGenResult, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;

    // 参数校验前置于生成：非法值直接拒绝，避免产出一份语义不明的报告
    let report_kind = research::report::ReportKind::parse(&kind)
        .ok_or_else(|| format!("未知报告类型: {}（支持 daily / weekly）", kind))?;
    if !(1..=90).contains(&days) {
        return Err(format!("覆盖天数须在 1-90 之间，当前为 {}", days));
    }
    let channel = channel.trim().to_ascii_lowercase();
    if !matches!(channel.as_str(), "app" | "obsidian" | "both") {
        return Err(format!(
            "未知输出通道: {}（支持 app / obsidian / both）",
            channel
        ));
    }
    // Obsidian 通道的报告只落在 Vault 里，应用内查看器读不到该文件；
    // app 与 both 都有应用内那一份，因此都回传文件名供查看器打开
    let in_app_dir = channel != "obsidian";

    let config = serde_json::json!({
        "channel": channel.as_str(),
        "days": days,
    })
    .to_string();
    let (file_name, message) =
        research::report::generate_report(&pool, &config, report_kind).await?;

    Ok(ReportGenResult {
        file_name: in_app_dir.then_some(file_name),
        message,
    })
}

/// 应用内可见的单份报告元信息
///
/// 只含列表展示所需字段，内容经 [`research_report_read`] 按需读取，
/// 避免"列表一次拉全部正文"的无谓开销。
#[derive(serde::Serialize)]
struct ReportMeta {
    /// 文件名（不含路径，读取时回传作定位键）
    name: String,
    /// 文件大小（字节）
    size: u64,
    /// 最后修改时间（本地时区，展示用）
    modified: String,
}

/// 列出应用数据目录 reports/ 下的全部报告文件
///
/// 只认 `.md` 文件并按修改时间倒序（最新在前）；目录不存在视为"暂无报告"
/// 而非错误——首次启动尚未生成任何报告是正常状态。
///
/// # 返回值
/// 报告元信息列表（倒序）
///
/// # 错误
/// 目录读取失败（非不存在）时返回错误信息
#[tauri::command]
async fn research_reports_list() -> Result<Vec<ReportMeta>, String> {
    // 目录不存在 = 还没有报告，返回空列表而不是报错
    let dir = match research::report::reports_dir() {
        Some(d) => d,
        None => return Ok(Vec::new()),
    };
    if !dir.exists() {
        return Ok(Vec::new());
    }

    let mut metas: Vec<ReportMeta> = Vec::new();
    let entries = std::fs::read_dir(&dir).map_err(|e| format!("读取报告目录失败: {}", e))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("遍历报告目录失败: {}", e))?;
        let path = entry.path();
        // 只收录 .md 文件，跳过子目录与临时文件
        if path.extension().and_then(|e| e.to_str()) != Some("md") {
            continue;
        }
        let meta = entry
            .metadata()
            .map_err(|e| format!("读取报告元信息失败: {}", e))?;
        let modified = meta
            .modified()
            .ok()
            .map(|t| {
                chrono::DateTime::<chrono::Local>::from(t)
                    .format("%Y-%m-%d %H:%M")
                    .to_string()
            })
            .unwrap_or_default();
        metas.push(ReportMeta {
            name: path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default(),
            size: meta.len(),
            modified,
        });
    }
    // 修改时间倒序：最新生成的报告排在最前
    metas.sort_by(|a, b| b.modified.cmp(&a.modified));
    Ok(metas)
}

/// 读取指定报告的 Markdown 内容
///
/// # 参数
/// * `name` - 报告文件名（来自 [`research_reports_list`]，不含路径）
///
/// # 返回值
/// 报告全文（UTF-8 Markdown）
///
/// # 错误
/// 文件名含路径分隔符（防目录穿越）、报告目录未初始化或读取失败时返回错误信息
#[tauri::command]
async fn research_report_read(name: String) -> Result<String, String> {
    // 安全校验：拒绝任何路径分隔符，确保只能读 reports/ 下的直接子文件
    if name.contains('/') || name.contains('\\') || name.contains("..") {
        return Err("非法的报告文件名".to_string());
    }
    let dir = research::report::reports_dir().ok_or("报告目录未初始化，请重启应用")?;
    let path = dir.join(&name);
    std::fs::read_to_string(&path).map_err(|e| format!("读取报告失败: {}", e))
}

// ─── 周期报告命令（日报 / 周报 / 月报；正文只入库，导出时才写文件）─────────────
//
// 与上面三个 `research_report_*` 命令完全独立：那一组是事件驱动、按实体分节、
// 生成期落盘的研究报告，本组是时间驱动、汇总全部文章的周期报告。
// 唯一被两类报告共用的是导出管线（[`report_export_prepare`] / [`report_export_write`]）。

/// 生成进度事件的名称（前端 `listen` 同名事件）
const PERIOD_PROGRESS_EVENT: &str = "report:progress";

/// 列出某一粒度的周期报告
///
/// # 参数
/// * `kind` - 周期粒度：`daily` / `weekly` / `monthly`
/// * `limit` - 最多返回条数（缺省 50）
///
/// # 错误
/// 粒度非法或查询失败时返回错误信息
#[tauri::command]
async fn report_period_list(
    kind: String,
    limit: Option<i64>,
) -> Result<Vec<research::period::PeriodSummary>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let kind = research::period::PeriodKind::parse(&kind)
        .ok_or_else(|| format!("未知周期粒度: {}（支持 daily / weekly / monthly）", kind))?;
    research::period::list(&pool, kind, limit.unwrap_or(50)).await
}

/// 查询某周期的素材量（空态用：先告诉用户"这一天有多少文章"）
///
/// # 参数
/// * `kind` - 周期粒度（决定自然窗口跨度，仅在没有起止时使用）
/// * `start` / `end` - 起止（RFC3339，`end` 排他）；都为空时按自然周期推算
/// * `windowMode` - `natural` / `custom`
///
/// # 错误
/// 窗口非法或查询失败时返回错误信息
#[tauri::command]
async fn report_period_coverage(
    kind: String,
    window_mode: Option<String>,
    start: Option<String>,
    end: Option<String>,
) -> Result<research::period::Coverage, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let kind = research::period::PeriodKind::parse(&kind)
        .ok_or_else(|| format!("未知周期粒度: {}", kind))?;
    let mode = research::period::WindowMode::parse(window_mode.as_deref().unwrap_or("natural"))
        .ok_or_else(|| "未知窗口口径（支持 natural / custom）".to_string())?;
    let window = research::period::resolve_window(
        kind,
        mode,
        start.as_deref(),
        end.as_deref(),
        chrono::Local::now(),
    )?;
    research::period::coverage(&pool, window).await
}

/// 生成一份周期报告（同步等待模型，约 30–60 秒）
///
/// 生成期间按阶段 emit `report:progress`，前端只渲染真实进度、不做假进度条。
/// 同一期重复生成会**覆盖**上一份（`UNIQUE` 约束），UI 必须先确认。
///
/// # 参数
/// * `kind` - 周期粒度
/// * `windowMode` - 窗口口径
/// * `start` / `end` - 起止（RFC3339，`end` 排他）
/// * `providerId` - AI 提供商标识；空串用默认值
/// * `requestId` - 本次生成的取消键（前端生成，用于「取消生成」）
/// * `force` - 忽略已定稿的同期报告重新归纳；默认 false（命中即直接返回原报告）
///
/// # 返回值
/// 新报告的 ID
///
/// # 错误
/// 窗口非法、周期内没有文章、AI 未配置、模型调用失败或被取消时返回错误信息
#[tauri::command]
async fn report_period_generate(
    app: AppHandle,
    kind: String,
    window_mode: Option<String>,
    start: Option<String>,
    end: Option<String>,
    provider_id: Option<String>,
    request_id: Option<String>,
    force: Option<bool>,
) -> Result<i64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let kind = research::period::PeriodKind::parse(&kind)
        .ok_or_else(|| format!("未知周期粒度: {}", kind))?;
    let mode = research::period::WindowMode::parse(window_mode.as_deref().unwrap_or("natural"))
        .ok_or_else(|| "未知窗口口径（支持 natural / custom）".to_string())?;

    // 进度回调把三元素直接发给前端；emit 失败不影响生成（窗口可能已关）
    let sink = move |stage: &str, done: usize, total: usize| {
        let payload = serde_json::json!({ "stage": stage, "done": done, "total": total });
        let _ = app.emit(PERIOD_PROGRESS_EVENT, payload);
    };

    research::period::generate(
        &pool,
        kind,
        mode,
        start.as_deref(),
        end.as_deref(),
        provider_id.as_deref().unwrap_or(""),
        request_id.as_deref().filter(|s| !s.is_empty()),
        force.unwrap_or(false),
        &sink,
    )
    .await
}

/// 读取一份周期报告（正文 + 引用源一次取全）
///
/// # 参数
/// * `id` - 报告 ID
#[tauri::command]
async fn report_period_get(id: i64) -> Result<research::period::PeriodDetail, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::period::get(&pool, id).await
}

/// 设置周期报告的已读状态
#[tauri::command]
async fn report_period_set_read(id: i64, read: bool) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::period::set_read(&pool, id, read).await
}

/// 把周期报告里的一条「值得跟进」落成实体（用户点了跟踪）
///
/// 只处理用户点过的那一条：自动把模型提到的所有公司都加成实体，
/// 会让实体库退化成第二份文章列表，失去"我已经筛过"的价值。
///
/// # 参数
/// * `followup_id` - `report_followups` 行 ID
///
/// # 返回值
/// 实体 ID（已存在则返回既有 ID，幂等）
#[tauri::command]
async fn report_followup_track(followup_id: i64) -> Result<i64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::period::track_followup(&pool, followup_id).await
}

/// 删除一份周期报告（只删库行，正文从不落盘）
#[tauri::command]
async fn report_period_delete(id: i64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    research::period::delete(&pool, id).await
}

/// 取消一次进行中的生成
///
/// 取消键由前端生成（`newRequestId()`）并随 generate 一起传入：报告 ID 要等
/// 后端落占位行才存在，而用户点「取消」时那次调用还在飞，只有请求 ID 能提前对上。
#[tauri::command]
async fn report_period_cancel(request_id: String) -> Result<(), String> {
    ai::cancel_request(&request_id);
    Ok(())
}

/// 导出载荷（两类报告共用）：只取源正文 + 默认文件名，不做任何渲染
///
/// # 参数
/// * `kind` - `period`（周期报告，走库）或 `research`（研究报告，走文件）
/// * `id` - 周期报告 ID（`kind=period` 时必填）
/// * `name` - 研究报告文件名（`kind=research` 时必填）
///
/// # 返回值
/// `{ markdown, defaultName }`；`defaultName` 不含扩展名
///
/// # 错误
/// 参数不匹配、报告不存在或文件读取失败时返回错误信息
#[tauri::command]
async fn report_export_prepare(
    kind: String,
    id: Option<i64>,
    name: Option<String>,
) -> Result<serde_json::Value, String> {
    match kind.trim().to_ascii_lowercase().as_str() {
        "period" => {
            let id = id.ok_or("导出周期报告需要报告 ID")?;
            let pool = db_pool().await.map_err(|e| e.to_string())?;
            let payload = research::period::export_payload(&pool, id).await?;
            Ok(serde_json::json!({
                "markdown": payload.markdown,
                "document": payload.document,
                "defaultName": payload.default_name,
            }))
        }
        "research" => {
            let name = name.ok_or("导出研究报告需要文件名")?;
            let markdown = research_report_read(name.clone()).await?;
            // 文件名本身就是人读标题（如「研究日报-2026-10-30.md」），去掉扩展名即默认名
            let default_name = name
                .rsplit_once('.')
                .map(|(stem, _)| stem.to_string())
                .unwrap_or(name);
            Ok(serde_json::json!({
                "document": markdown,
                "markdown": markdown,
                "defaultName": default_name,
            }))
        }
        other => Err(format!("未知的报告来源: {}（支持 period / research）", other)),
    }
}

/// 落盘导出内容（两类报告共用：md 与 html 都走这里）
///
/// 由后端弹系统「另存为」对话框而不是前端传路径：文件类型过滤器、默认文件名与
/// 扩展名补全都在这里统一处理，避免前端各写一遍。
///
/// # 参数
/// * `default_name` - 对话框预填名（不含扩展名）
/// * `content` - 文件内容（md 原文或已渲染好的 html）
/// * `format` - `md` / `html`
///
/// # 返回值
/// * `Ok(Some(path))` - 已写入的绝对路径
/// * `Ok(None)` - 用户取消
///
/// # 错误
/// 格式非法或写入失败时返回错误信息
#[tauri::command]
async fn report_export_write(
    app: AppHandle,
    default_name: String,
    content: String,
    format: String,
) -> Result<Option<String>, String> {
    let (filter_name, ext) = match format.trim().to_ascii_lowercase().as_str() {
        "md" | "markdown" => ("Markdown 文件", "md"),
        "html" | "htm" => ("HTML 文件", "html"),
        other => return Err(format!("未知的导出格式: {}（支持 md / html）", other)),
    };
    let suggested = format!("{}.{}", default_name.trim(), ext);
    let Some(mut path) = pick_save_path(&app, &suggested, filter_name, &[ext]).await? else {
        return Ok(None);
    };
    // 用户可能把扩展名删掉：补回去，否则双击打不开
    if !path.to_ascii_lowercase().ends_with(&format!(".{}", ext)) {
        path.push('.');
        path.push_str(ext);
    }
    // Markdown 且是投影文档 → 走块级合并，保住用户在上一次导出里写的批注。
    //
    // 这里是「另存为」：路径是用户自己选的、覆盖也是他自己确认的，所以传 Overwrite
    // ——目标文件没有标记时按他的选择整篇写，不再拦一次（拦了就是不听他刚点的确认）。
    // 定时任务那边的自动落盘走的是 project_document（Protect），两者不能混。
    if ext == "md" && content.contains(projection::BEGIN_PREFIX) {
        projection::project_document_with(
            std::path::Path::new(&path),
            &content,
            projection::ExistingFilePolicy::Overwrite,
        )?;
    } else {
        std::fs::write(&path, content).map_err(|e| format!("写入导出文件失败: {}", e))?;
    }
    Ok(Some(path))
}

// ─── 行情/财务数据层（金融升级 Phase 1；铁律 #2：HTTP 全在 Rust 后端 market 模块）───
// 数据源分层：新浪免 token 默认（实时快照/价格预警）；Tushare/东财按设置凭据启用（历史/财务/日历）。
// 前端仅渲染，未配置源时由 `market_get_state` 返回的状态决定占位符（见 `MarketPanel.vue`）。

/// 关联实体 ↔ 证券代码（同一实体+代码幂等）
#[tauri::command]
async fn market_link_symbol(entity_id: i64, symbol: String, market: String) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    market::upsert_symbol(&pool, entity_id, &symbol, &market).await
}

/// 取实体行情面板状态（前端据此决定占位符）：已关联代码 / Tushare 是否已配置 / 东财是否已配置
#[tauri::command]
async fn market_get_state(entity_id: i64) -> Result<market::MarketState, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let symbol = market::get_symbol_for_entity(&pool, entity_id).await;
    let tushare = Setting::get(&pool, "tushare_token")
        .await
        .ok()
        .flatten()
        .filter(|s| !s.is_empty())
        .is_some();
    let em = Setting::get(&pool, "emapi_key")
        .await
        .ok()
        .flatten()
        .filter(|s| !s.is_empty())
        .is_some();
    Ok(market::MarketState {
        symbol,
        tushare_configured: tushare,
        em_configured: em,
    })
}

/// 行情总览左列的数据行：一个已关联证券代码的实体
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketLinkedEntity {
    /// 实体 ID（前端据此请求该实体的行情面板）
    pub entity_id: i64,
    /// 实体名（列表展示）
    pub name: String,
    /// 已关联的最新证券代码（与 `get_symbol_for_entity` 同口径：每实体取最近一条）
    pub symbol: String,
}

/// 列出所有已关联证券代码的实体（行情页左列）
///
/// # 口径
/// 每个实体只取**最新**一条关联代码（`MAX(id)`），与 `get_symbol_for_entity`
/// 的"取最近一条"一致——右列 MarketPanel 显示的就是这条代码的行情，
/// 两列数据不能各说各话。只列启用中的实体（停用实体不值得占行情页位置）。
///
/// # 错误
/// 数据库连接失败或查询失败时返回错误信息
#[tauri::command]
async fn market_list_linked_entities() -> Result<Vec<MarketLinkedEntity>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let rows = sqlx::query_as::<_, (i64, String, String)>(
        "SELECT ms.entity_id, e.name, ms.symbol \
         FROM market_symbols ms \
         JOIN entities e ON e.id = ms.entity_id \
         WHERE e.enabled = 1 \
           AND ms.id IN (SELECT MAX(id) FROM market_symbols GROUP BY entity_id) \
         ORDER BY e.name COLLATE NOCASE",
    )
    .fetch_all(&pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|(entity_id, name, symbol)| MarketLinkedEntity {
            entity_id,
            name,
            symbol,
        })
        .collect())
}

/// 用 Tushare token 同步某实体的历史行情 / 财务 / 财报日历并落库
///
/// # 错误
/// 未配置 Tushare token、或该实体尚未关联证券代码时返回可读错误
#[tauri::command]
async fn market_sync(entity_id: i64) -> Result<market::SyncSummary, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let token = Setting::get(&pool, "tushare_token")
        .await
        .map_err(|e| e.to_string())?
        .filter(|s| !s.is_empty())
        .ok_or("未配置 Tushare token：请在「设置 → 数据源」填入后重试")?;
    let symbol = market::get_symbol_for_entity(&pool, entity_id)
        .await
        .ok_or("该实体尚未关联证券代码")?;
    market::sync_entity(&pool, entity_id, &symbol, &token).await
}

/// 拉取实时快照（新浪免 token 默认源）；失败返回 None（前端渲染占位）
#[tauri::command]
async fn market_get_quote(symbol: String) -> Result<Option<market::Quote>, String> {
    Ok(market::sina::fetch_snapshot(&symbol).await)
}

/// 拉取标题栏指数 ticker（新浪一次请求三大 A 股指数）
///
/// 纯展示数据、不落库：现价与涨跌幅直接来自快照的现价 / 昨收两字段。
/// 失败返回 `None`，前端据此整条隐藏 ticker，不显示占位骨架——
/// 标题栏是常驻 UI，网络不可达时保持安静比展示错误更合适。
#[tauri::command]
async fn market_get_index_ticker() -> Result<Option<Vec<market::sina::IndexTick>>, String> {
    Ok(market::sina::fetch_index_ticker().await)
}

/// 取最近 N 条日线（来自本地库；需先经 `market_sync` 用 Tushare 拉取）
#[tauri::command]
async fn market_list_quotes(symbol: String, limit: i64) -> Result<Vec<market::Quote>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    market::list_quotes(&pool, &symbol, limit).await
}

/// 取最新财务快照（来自本地库）
#[tauri::command]
async fn market_get_fundamentals(symbol: String) -> Result<Option<market::Fundamental>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    market::get_fundamental(&pool, &symbol).await
}

/// 取某实体最近财报日历（来自本地库）
#[tauri::command]
async fn market_list_calendar(entity_id: i64) -> Result<Vec<market::EarningsCalendarItem>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    market::list_calendar(&pool, entity_id).await
}

/// 新增价格预警规则
#[tauri::command]
async fn market_add_alert(symbol: String, op: String, price: f64, note: String) -> Result<i64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    market::add_alert(&pool, &symbol, &op, price, &note).await
}

/// 列出全部价格预警规则
#[tauri::command]
async fn market_list_alerts() -> Result<Vec<market::MarketAlert>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    market::list_alerts(&pool).await
}

/// 立即执行一次价格预警检查（供前端「测试」按钮使用）
///
/// # 为什么需要手动触发
/// 定时检查每 5 分钟跑一次，且在没有规则、非交易时段、数据源故障时都会静默返回空。
/// 用户加完规则后无法区分「规则已在工作、只是还没到点」与「功能根本没生效」。
/// 有了手动触发，一次点击就能验证：命中数会如实返回，通知则按门控照常发送。
///
/// # 行为
/// 命中则发通知并回写触发时间（与定时任务完全同一条路径，不另写一套逻辑），
/// 返回本次命中条数。**返回空不等于出错**——可能是价格没到阈值，也可能是
/// 当前不在交易时段，调用方据此给中性文案即可。
///
/// # 返回
/// 本次命中的规则条数
///
/// # 错误
/// 读取规则或写回触发时间失败时返回错误信息
#[tauri::command]
async fn market_check_alerts() -> Result<i64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    let hits = market::check_alerts(&pool).await?;
    if !hits.is_empty() {
        // 顺序与定时任务一致：先发通知，再写触发时间
        notify::price_alert(&pool, &hits).await;
        let ids: Vec<i64> = hits.iter().map(|h| h.alert_id).collect();
        market::mark_triggered(&pool, &ids).await?;
    }
    Ok(hits.len() as i64)
}

// ─── 今日待办（跨域只读聚合）──────────────────────────────────────────────

/// 取「今天要处理」清单
///
/// 聚合判据到期 / 结构有偏的论点、一周内的财报、24 小时内触发的价格预警、
/// 该重新定夺的覆盖标的。排序与文案都在 `workbench` 模块内完成，本命令只做取池转发。
///
/// # 返回
/// 排好序的汇总；没有任何待办时 `total` 为 0
///
/// # 错误
/// 任一数据源查询失败即返回错误（**不做部分成功**：少了任何一类的待办清单
/// 都会误导用户，比整块不显示更危险）
#[tauri::command]
async fn workbench_today() -> Result<workbench::TodaySummary, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    workbench::today(&pool).await
}

/// 静默一条待办（顺延 N 天，到期自动恢复）
///
/// 与「忽略」的区别：忽略只存在本次会话（前端 sessionStorage），
/// 本命令落库、跨天有效，因此它是首页就地处理的唯一合法出口——
/// 用户点「知道了」的意思是"这两周别再提醒我"，不是"我这次不想看"。
///
/// # 参数
/// * `kind` - 待办类别（silence / coverage_exit / ...）
/// * `target_id` - 该条目的 target_id（目前两类都是实体 ID）
/// * `days` - 静默天数，1–90
///
/// # 错误
/// 类别未知、天数越界、写库失败
#[tauri::command]
async fn todo_snooze(kind: String, target_id: i64, days: i64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    workbench::snooze(&pool, &kind, target_id, days).await
}

// ─── 要闻速览图 ─────────────────────────────────────────────────────────────

/// 生成要闻速览图的数据（标题 + 导语 + 要点 + 主题）
///
/// 窗口固定为**昨天整日**（与日报同口径，见 `sharecard` 模块文档）。
/// 渲染在前端完成，这里只给数据。模型不可用时返回降级结果而不是错误：
/// `aiUsed = false` + `fallbackReason` 说明原因，图仍然可出。
///
/// # 参数
/// * `force` - 忽略存档重新归纳。默认 `false`：同一覆盖日期已生成过就直接返回
///   存档，不调模型——同一期的图每次打开必须一样，这是硬要求
#[tauri::command]
async fn share_card_generate(force: Option<bool>) -> Result<sharecard::ShareCard, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    sharecard::generate(&pool, force.unwrap_or(false)).await
}

/// 保存速览图 PNG
///
/// 前端用 Canvas 画出 1080 宽长图后以 base64 传上来，这里负责选路径与写盘。
/// 为什么不在前端写文件：Tauri 前端没有任意路径写权限，且保存对话框已在
/// Rust 侧封装（[`pick_save_path`]），复用比新引一个 fs 插件更省。
///
/// # 返回值
/// * `Ok(Some(path))` - 已写入的绝对路径
/// * `Ok(None)` - 用户取消
#[tauri::command]
async fn share_card_save(
    app: AppHandle,
    default_name: String,
    png_base64: String,
) -> Result<Option<String>, String> {
    let bytes = sharecard::decode_base64(png_base64.trim())?;
    let suggested = format!("{}.png", default_name.trim());
    let Some(mut path) = pick_save_path(&app, &suggested, "PNG 图片", &["png"]).await? else {
        return Ok(None);
    };
    if !path.to_ascii_lowercase().ends_with(".png") {
        path.push_str(".png");
    }
    std::fs::write(&path, bytes).map_err(|e| format!("写入图片失败: {e}"))?;
    Ok(Some(path))
}

/// 行业清单（含每个行业的订阅源数），供订阅源管理打标签与首页「源活跃度」聚合
#[tauri::command]
async fn industries_list() -> Result<Vec<sharecard::IndustryRow>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    sharecard::list_industries(&pool).await
}

/// 给订阅源设置行业（整体替换，空数组 = 清空）
#[tauri::command]
async fn feed_industries_set(feed_id: i64, industry_ids: Vec<i64>) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    sharecard::set_feed_industries(&pool, feed_id, &industry_ids).await
}

/// 读某订阅源已设置的行业 ID
#[tauri::command]
async fn feed_industries_get(feed_id: i64) -> Result<Vec<i64>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    sharecard::feed_industries(&pool, feed_id).await
}

// ─── Topic Commands（主题层，模块 6）──────────────────────────────────────────

/// 主题列表（含文章数与近 30 天事件数）
///
/// # 参数
/// * `include_archived` - 是否带出已归档主题
#[tauri::command]
async fn topics_list(include_archived: Option<bool>) -> Result<Vec<topics::TopicRow>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    topics::list(&pool, include_archived.unwrap_or(false)).await
}

/// 单个主题（带统计）
#[tauri::command]
async fn topics_get(id: i64) -> Result<topics::TopicRow, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    topics::get(&pool, id).await
}

/// 新建主题
///
/// # 参数
/// * `name` - 主题名（必填，≤ 30 字，唯一）
/// * `definition` - 一句话边界（可选，≤ 200 字）
/// * `industry_id` - 可选归属行业
#[tauri::command]
async fn topics_create(
    name: String,
    definition: Option<String>,
    industry_id: Option<i64>,
) -> Result<i64, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    topics::create(&pool, &name, definition.as_deref().unwrap_or(""), industry_id).await
}

/// 修改主题（改名不重建，文章归属与论点关联自动跟着走）
#[tauri::command]
async fn topics_update(
    id: i64,
    name: String,
    definition: Option<String>,
    industry_id: Option<i64>,
) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    topics::update(&pool, id, &name, definition.as_deref().unwrap_or(""), industry_id).await
}

/// 归档 / 恢复主题
///
/// # 参数
/// * `status` - 只接受 `active` / `archived`
#[tauri::command]
async fn topics_set_status(id: i64, status: String) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    topics::set_status(&pool, id, &status).await
}

/// 删除主题（有文章归属时拒绝）
#[tauri::command]
async fn topics_delete(id: i64) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    topics::delete(&pool, id).await
}

/// 主题详情：窗口内事件 + 关联论点 + 统计
///
/// # 参数
/// * `days` - 事件窗口天数（0 = 全部）
#[tauri::command]
async fn topic_digest(id: i64, days: Option<i64>) -> Result<topics::TopicDigest, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    topics::digest(&pool, id, days.unwrap_or(30)).await
}

/// 读某篇文章已归属的主题 ID
#[tauri::command]
async fn article_topics_get(article_id: i64) -> Result<Vec<i64>, String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    topics::topics_of_article(&pool, article_id).await
}

/// 手动设置某篇文章的主题归属（整体替换手动归属，AI 归属不受影响）
#[tauri::command]
async fn article_topics_set_manual(article_id: i64, topic_ids: Vec<i64>) -> Result<(), String> {
    let pool = db_pool().await.map_err(|e| e.to_string())?;
    topics::set_manual(&pool, article_id, &topic_ids).await
}

