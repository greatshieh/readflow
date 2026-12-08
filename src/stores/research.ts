/**
 * 研究流水线 Store（Pinia）
 *
 * # 职责
 * 管理结构化研究事件（行业/公司动态）与自动化任务（定时提取 / 定时报告）：
 * - 事件时间线查询（按时间窗 / 按实体筛选）
 * - 单篇 / 批量手动提取（补跑场景）
 * - 自动化任务的增删改查、启停、立即运行
 * - 应用内报告（日报 / 周报 Markdown）的**手动生成**、列表与读取
 *   （手动生成与定时任务共用后端实现，无需先创建任务）
 *
 * # 设计意图
 * - **数据落库在 Rust 侧**：所有读写通过 `invoke()` 调用后端命令，
 *   前端仅负责状态管理与 UI 交互（规则 1）。
 * - **任务状态回写展示**：任务的 last_status / last_message 由后端执行器维护，
 *   前端每次操作后重新拉取列表即可看到最新健康度。
 *
 * # Tauri invoke 参数约定
 * 前端传参一律使用 **camelCase**，Rust 端以 snake_case 接收，Tauri 自动转换。
 */

import { acceptHMRUpdate, defineStore } from 'pinia'
import { ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { readThemeSnapshot } from '@/utils/appearance'
import type {
  ResearchEvent,
  ResearchEventWithContext,
  EventReaction,
  AutomationTask,
  ReportMeta,
  ReportGenResult,
  EntityGraph,
  EventSentiment,
  FinancialData,
  CrossReferenceEntry,
  ArticlePreview
} from '@/types'

export const useResearchStore = defineStore('research', () => {
  // ─── 事件时间线 ────────────────────────────────────────────────────────────

  /** 带上下文的事件列表（含实体名与来源文章标题/链接） */
  const events = ref<ResearchEventWithContext[]>([])

  /**
   * 事件 ID → 市场反应
   *
   * 与 `events` 分开存而不是塞进行内对象：价格是可选附加层，
   * 拉取失败时清空本 Map 即可让整个时间线降级为"无价格列"，
   * 不需要重建事件列表，也不会因为缺字段让类型变成可选。
   */
  const priceReactions = ref<Map<number, EventReaction>>(new Map())

  /** 事件加载中 */
  const eventsLoading = ref(false)

  /**
   * 最近一次拉取事件的失败原因（空串 = 没有失败）
   *
   * 单独存而不是只留在 console：界面上必须能区分「查失败」与「确实没有数据」。
   * 只吞成空数组的话，后端报错会被渲染成「暂无研究事件」，用户会误以为
   * 之前提取的内容没保存——这正是时间线"每次打开都要重新提取"的错觉来源。
   */
  const eventsError = ref('')

  // ─── 自动化任务 ────────────────────────────────────────────────────────────

  /** 任务列表缓存 */
  const tasks = ref<AutomationTask[]>([])

  /** 任务加载中 */
  const tasksLoading = ref(false)

  /** 正在"立即运行"的任务 ID 集合（按钮 spinner 状态） */
  const runningTaskIds = ref<Set<number>>(new Set())

  // ─── 报告 ──────────────────────────────────────────────────────────────────

  /** 报告文件列表 */
  const reports = ref<ReportMeta[]>([])

  /** 当前打开的报告内容（空串 = 未打开任何报告） */
  const reportContent = ref('')

  /** 当前打开的报告文件名（用于高亮列表项） */
  const activeReportName = ref('')

  /**
   * 拉取事件时间线
   *
   * @param days - 时间窗口天数（0 = 全部）
   * @param entityId - 实体筛选（不传 = 全部实体）
   * @param filters - 可选筛选：eventType / sentiment / keyword / topicId / grade（空 = 不过滤）
   */
  async function loadEvents(
    days: number,
    entityId?: number,
    filters?: {
      eventType?: string
      sentiment?: string
      keyword?: string
      topicId?: number
      grade?: string
    }
  ) {
    eventsLoading.value = true
    eventsError.value = ''
    try {
      events.value = await invoke<ResearchEventWithContext[]>('research_events_timeline', {
        days,
        entityId: entityId ?? null,
        eventType: filters?.eventType || null,
        sentiment: filters?.sentiment || null,
        keyword: filters?.keyword || null,
        topicId: filters?.topicId ?? null,
        // `none` 是「未判定」的哨兵值：后端按空串筛，前端不需要知道这个细节
        grade: filters?.grade || null
      })
    } catch (e) {
      // 失败时清空列表：留着上一轮结果会让"有内容"和"出错"同时出现，
      // 用户看到的是**上一次筛选**的事件，比空着更容易误判。
      // 不向上抛：调用方（打开 watch / 筛选 watch）都在 UI 事件里，
      // 抛出只会变成无人处理的 rejection；错误统一由 `eventsError` 呈现。
      events.value = []
      eventsError.value = e instanceof Error ? e.message : String(e)
    } finally {
      eventsLoading.value = false
    }
  }

  /**
   * 拉取当前事件列表的市场反应（价格对齐层）
   *
   * # 为什么不并进 loadEvents 的 await 链
   * 价格是**附加层**：没关联证券代码、没同步行情、后端查询失败时，
   * 时间线必须照常显示。因此这里独立成一次调用，且**吞掉所有错误**——
   * 失败只留 console，`priceReactions` 保持空，前端显示 `—`。
   *
   * # 为什么按当前已渲染的 event id 精确取
   * 按 days 再查一遍全量会与 events 列表错位（两次查询之间可能入库新事件），
   * 出现"列表 50 条、反应 52 条"的串行。
   */
  async function loadPriceReactions(): Promise<void> {
    const ids = events.value.map((e) => e.id)
    if (ids.length === 0) {
      priceReactions.value = new Map()
      return
    }
    try {
      const map = await invoke<Record<string, EventReaction>>('research_events_with_price', {
        eventIds: ids
      })
      // Map 用字符串键返回，转成数字键供模板 ev.id 直接命中
      priceReactions.value = new Map(
        Object.entries(map ?? {}).map(([k, v]) => [Number(k), v])
      )
    } catch (e) {
      // 价格层失败不冒泡：时间线本身是主信息，不能因为行情没好就整块不显示
      console.warn('价格反应获取失败（已降级为不显示）：', e)
      priceReactions.value = new Map()
    }
  }

  /**
   * 获取某篇文章已提取的事件（阅读区展示用）
   *
   * @param articleId - 文章 ID
   * @returns 该文章的事件列表
   */
  async function loadEventsByArticle(articleId: number): Promise<ResearchEvent[]> {
    return invoke<ResearchEvent[]>('research_events_by_article', { articleId })
  }

  /**
   * 对单篇文章手动提取研究事件（阅读场景即时触发）
   *
   * @param articleId - 文章 ID
   * @returns 新增事件条数
   * @throws 后端失败时原样抛出
   */
  async function extractArticle(articleId: number): Promise<number> {
    return invoke<number>('research_extract_article', { articleId })
  }

  /**
   * 删除单条研究事件
   *
   * 后端做物理删除且幂等（事件不存在也返回成功），因此前端无需处理
   * "记录已被删掉"的分支。删除成功后就地从 `events` 中移除该条，
   * 而不是重新查询整个时间线——后者会让已展开的分组闪烁重排。
   *
   * @param id - 事件 ID
   * @throws 后端删除失败时原样抛出
   */
  async function deleteEvent(id: number) {
    await invoke('research_event_delete', { eventId: id })
    events.value = events.value.filter((e) => e.id !== id)
  }

  /**
   * 手动补跑一次批量提取（程序未全天运行时的补漏入口）
   *
   * @returns 结果描述（处理篇数与新增事件数）
   * @throws 后端失败时原样抛出
   */
  async function extractBatch(): Promise<string> {
    return invoke<string>('research_extract_batch')
  }

  /**
   * 拉取全部自动化任务（含最近运行状态）
   */
  async function loadTasks() {
    tasksLoading.value = true
    try {
      tasks.value = await invoke<AutomationTask[]>('automation_tasks_list')
    } finally {
      tasksLoading.value = false
    }
  }

  /**
   * 新建自动化任务
   *
   * @param name - 任务名称
   * @param taskType - 任务类型（batch_extract / period_report / daily_report / weekly_report）
   * @param cronExpr - cron 表达式
   * @param config - JSON 配置字符串
   * @param enabled - 是否启用
   */
  async function createTask(
    name: string,
    taskType: string,
    cronExpr: string,
    config: string,
    enabled: boolean
  ) {
    await invoke('automation_tasks_create', {
      name,
      taskType,
      cronExpr,
      config,
      enabled
    })
    await loadTasks()
  }

  /**
   * 更新任务的可编辑字段（None 的字段保持不变）
   *
   * @param id - 任务 ID
   * @param patch - 待更新字段（camelCase 键名）
   */
  async function updateTask(id: number, patch: { name?: string; cronExpr?: string; config?: string }) {
    await invoke('automation_tasks_update', { id, ...patch })
    await loadTasks()
  }

  /**
   * 删除任务
   *
   * @param id - 任务 ID
   */
  async function deleteTask(id: number) {
    await invoke('automation_tasks_delete', { id })
    await loadTasks()
  }

  /**
   * 启用 / 停用任务
   *
   * @param id - 任务 ID
   * @param enabled - 目标状态
   */
  async function setTaskEnabled(id: number, enabled: boolean) {
    await invoke('automation_tasks_set_enabled', { id, enabled })
    await loadTasks()
  }

  /**
   * 立即运行一个任务（手动触发，与 cron 走同一执行器）
   *
   * 运行中状态由 `runningTaskIds` 标记，供按钮显示 spinner；
   * 完成后重新拉取任务列表以刷新健康度徽标。
   *
   * @param id - 任务 ID
   * @returns 执行结果描述
   * @throws 后端失败时原样抛出（任务不存在 / 已在运行 / 执行失败）
   */
  async function runTaskNow(id: number): Promise<string> {
    runningTaskIds.value.add(id)
    // 用新 Set 触发响应式更新（Set 的 add 不被 Vue3 ref 深度侦测）
    runningTaskIds.value = new Set(runningTaskIds.value)
    try {
      const msg = await invoke<string>('automation_run_now', { taskId: id })
      return msg
    } finally {
      runningTaskIds.value.delete(id)
      runningTaskIds.value = new Set(runningTaskIds.value)
      await loadTasks()
    }
  }

  /**
   * 拉取应用内报告文件列表
   */
  async function loadReports() {
    reports.value = await invoke<ReportMeta[]>('research_reports_list')
  }

  /**
   * 读取指定报告的 Markdown 内容
   *
   * @param name - 报告文件名
   * @returns 报告全文
   */
  async function readReport(name: string): Promise<string> {
    const content = await invoke<string>('research_report_read', { name })
    reportContent.value = content
    activeReportName.value = name
    return content
  }

  /**
   * 手动生成一份研究报告（不依赖任何自动化任务）
   *
   * 后端与定时任务共用同一份生成逻辑，因此内容与格式和自动生成的报告一致。
   * 生成后刷新报告列表，并在报告落入应用目录时直接把内容读进查看器——
   * Obsidian 单通道的文件不在应用目录内，只刷新列表、不尝试读取。
   *
   * @param kind - 报告类型：daily / weekly
   * @param days - 覆盖天数（1-90）
   * @param channel - 输出通道：app（应用内）/ obsidian（仅 Vault）/
   *                  both（应用内 + Vault 双写）
   * @returns 后端的结果描述（含落盘位置与事件统计）
   * @throws 参数非法、Vault 未配置或生成失败时原样抛出
   */
  async function generateReport(
    kind: 'daily' | 'weekly',
    days: number,
    channel: 'app' | 'obsidian' | 'both'
  ): Promise<string> {
    const res = await invoke<ReportGenResult>('research_report_generate', {
      kind,
      days,
      channel,
      // 导出瞬间的界面主题（亮/暗 + 主色）。报告是离线单文件 HTML，
      // 读不到运行时的 data-theme 与 CSS 变量，故必须由前端把快照传下去，
      // 否则只能靠系统配色猜测，与用户看到的界面不一致。取不到时传 null，
      // 后端回退 prefers-color-scheme（定时任务等无前端上下文的路径同样走回退）。
      theme: readThemeSnapshot()
    })
    await loadReports()
    if (res.file_name) {
      await readReport(res.file_name)
    }
    return res.message
  }

  /** 关闭当前打开的报告 */
  function closeReport() {
    reportContent.value = ''
    activeReportName.value = ''
  }

  // ─── 实体关系图 ────────────────────────────────────────────────────────────

  /**
   * 当前关系图（null = 尚未加载过，用于区分「空图」与「还没查」）
   *
   * 空图（`nodes` 为空数组）也代表一次有效结果，界面应显示引导语而非骨架屏，
   * 所以这里用 `null` 而不是空数组表示未加载状态。
   */
  const graph = ref<EntityGraph | null>(null)

  /** 关系图加载中 */
  const graphLoading = ref(false)

  /**
   * 关系图时间窗（天数，0 = 全部文章），默认「全部」
   *
   * 参数放 store 而非组件本地：关系图虽只在主屏图视图渲染一处，但参数与数据
   * 仍需与「实体变更导致过期」的失效逻辑共享同一份真源，放组件本地会漂移。
   * 默认「全部」而不是 30 天：关系图的价值在于看长期结构，窗口太窄会让
   * 大部分实体失去共现对象，图上只剩零星几条线，反而看不出东西。
   */
  const graphDays = ref<number>(0)

  /** 关系图最小共现数（低于该值的边不画），默认 1 = 保留全部共现关系 */
  const graphMinWeight = ref<number>(1)

  /** 关系图计算错误消息（空串 = 无错误），写入方是 reloadGraph */
  const graphError = ref('')

  /** 关系图时间窗选项（主屏图视图的参数条使用） */
  const graphDayOptions: { value: number; label: string }[] = [
    { value: 7, label: '近 7 天' },
    { value: 30, label: '近 30 天' },
    { value: 90, label: '近 90 天' },
    { value: 0, label: '全部' },
  ]

  /** 关系图最小共现数选项（主屏图视图的参数条使用） */
  const graphWeightOptions: { value: number; label: string }[] = [
    { value: 1, label: '共现 ≥ 1 篇' },
    { value: 2, label: '共现 ≥ 2 篇' },
    { value: 3, label: '共现 ≥ 3 篇' },
    { value: 5, label: '共现 ≥ 5 篇' },
  ]

  /**
   * 拉取实体共现图
   *
   * @param days - 时间窗天数（0 = 全部文章）
   * @param minWeight - 最小共现数（1 = 保留全部共现关系）
   * @returns 无返回值；结果写入 `graph`
   * @throws 后端调用失败时向上抛出，由调用方提示（此处不吞异常，
   *         否则界面会停在旧图上，让人误以为"点了没反应"）
   */
  async function loadGraph(days: number, minWeight: number): Promise<void> {
    graphLoading.value = true
    try {
      graph.value = await invoke<EntityGraph>('entity_graph', { days, minWeight })
    } finally {
      graphLoading.value = false
    }
  }

  /**
   * 按当前共享参数重算关系图（主屏图视图唯一入口）
   *
   * 参数读 `graphDays` / `graphMinWeight`，失败信息写入 `graphError`——
   * 吞掉异常会让用户看到一张不动的旧图却不知为何。
   *
   * @returns 无返回值；成功刷新 `graph`，失败刷新 `graphError`
   */
  async function reloadGraph(): Promise<void> {
    graphError.value = ''
    try {
      await loadGraph(graphDays.value, graphMinWeight.value)
    } catch (e) {
      graphError.value = `关系图计算失败：${e instanceof Error ? e.message : String(e)}`
    }
  }

  /**
   * 作废已加载的关系图（置为 null），等下次进入主屏图视图时重算
   *
   * 关注实体集合变化（增删 / 启停 / 评分）后图即过期。若此刻图视图正可见，
   * 调用方应直接 `reloadGraph()` 让用户立即看到新图；若不可见，本方法的
   * 「作废」语义与之互补——`GraphView` 的 onMounted 只在 `graph === null`
   * 时拉数据，故置空即可把重算推迟到用户真正看图的那一刻，省掉一次看不见的
   * 全库扫描。
   *
   * @returns 无返回值；副作用为把 `graph` 置空
   */
  function invalidateGraph(): void {
    graph.value = null
  }

  // ─── 情感分析与财务数据 ──────────────────────────────────────────────────

  /**
   * 获取事件的情感分析数据
   *
   * @param eventId - 事件 ID
   * @returns 情感分析数据，不存在时返回 null
   */
  async function getEventSentiment(eventId: number): Promise<EventSentiment | null> {
    const result = await invoke<EventSentiment | null>('event_sentiment_get', { eventId })
    return result
  }

  /**
   * 获取文章关联的财务数据
   *
   * @param articleId - 文章 ID
   * @returns 财务指标列表
   */
  async function getFinancialData(articleId: number): Promise<FinancialData[]> {
    return invoke<FinancialData[]>('financial_data_list', { articleId })
  }

  /**
   * 获取实体关联的财务数据
   *
   * @param entityId - 实体 ID
   * @returns 财务指标列表（按时间倒序）
   */
  async function getFinancialDataByEntity(entityId: number): Promise<FinancialData[]> {
    return invoke<FinancialData[]>('financial_data_list_by_entity', { entityId })
  }

  /**
   * 获取实体的最新情感分析数据
   *
   * @param entityId - 实体 ID
   * @returns 情感分析数据，不存在时返回 null
   */
  async function getEntitySentiment(entityId: number): Promise<EventSentiment | null> {
    const result = await invoke<EventSentiment | null>('entity_sentiment', { entityId })
    return result
  }

  /**
   * 获取某实体的多源交叉验证条目（同一实体在不同订阅源中的报道）
   *
   * @param entityId - 实体 ID
   * @param days - 时间窗天数（0 = 全部）
   * @returns 按事件入库时间倒序的交叉验证条目列表
   */
  async function getCrossReference(
    entityId: number,
    days: number
  ): Promise<CrossReferenceEntry[]> {
    return invoke<CrossReferenceEntry[]>('research_cross_reference', { entityId, days })
  }

  /**
   * 获取实体关联的文章列表（仪表盘「关联文章」区用）
   *
   * 与 `loadEvents` 不同：本函数只取数、不污染全局 `events`，便于实体仪表盘
   * 在任意入口（实体列表 / 时间线 / 关系图）打开时独立聚合，而不会改动时间线页签的筛选态。
   *
   * @param entityId - 实体 ID
   * @returns 文章预览列表（标题 + 链接）
   */
  async function getEntityArticles(entityId: number): Promise<ArticlePreview[]> {
    return invoke<ArticlePreview[]>('entity_articles', { entityId })
  }

  /**
   * 为单个实体重抽历史事件（补齐既往未识别的 AI 事件）
   *
   * 与 `getEntityArticles` 的零成本名称匹配互补：名称匹配只解决「看得到文章」，
   * 本函数进一步对这些文章跑 AI 抽取，把漏掉的历史事件补进时间线。
   *
   * @param entityId - 实体 ID
   * @returns 结果描述（重抽篇数 + 新增事件数）
   * @throws 后端失败时原样抛出
   */
  async function reextractEntity(entityId: number): Promise<string> {
    return invoke<string>('research_reextract_entity', { entityId })
  }

  /**
   * 手动改一篇来源文章的档位
   *
   * 改的是**文章**：同一篇文章下的事件共用一次判断，所以调用方只需传文章 id。
   * 改完之后规则与模型都不会再覆盖它（后端 `grade::set_ai` 的 WHERE 守着这条）。
   *
   * @param articleId - 文章 ID（来自事件行的 `article_id`）
   * @param grade - 档位：announcement / kol / report / repost / local
   * @param reason - 可选理由，缺省记「手动改档」
   * @returns 改后的判定
   * @throws 后端失败时原样抛出
   */
  async function setArticleGrade(
    articleId: number,
    grade: string,
    reason?: string
  ): Promise<{ articleId: number; grade: string; decidedBy: string; reason: string }> {
    return invoke('article_grade_set', { articleId, grade, reason })
  }

  /**
   * 获取指定实体的近期事件（仪表盘「近期事件」区用）
   *
   * 复用 `research_events_timeline` 命令的实体筛选能力，但只取数、不写入全局
   * `events`，避免打开仪表盘时把时间线页签的「全部实体」视图偷偷切成单实体。
   *
   * @param entityId - 实体 ID
   * @param days - 时间窗口天数（0 = 全部）
   * @returns 带上下文的事件列表
   */
  async function getEntityEvents(
    entityId: number,
    days: number
  ): Promise<ResearchEventWithContext[]> {
    return invoke<ResearchEventWithContext[]>('research_events_timeline', {
      days,
      entityId
    })
  }

  return {
    events,
    eventsLoading,
    eventsError,
    tasks,
    tasksLoading,
    runningTaskIds,
    reports,
    reportContent,
    activeReportName,
    graph,
    graphLoading,
    graphDays,
    graphMinWeight,
    graphError,
    graphDayOptions,
    graphWeightOptions,
    loadEvents,
    loadEventsByArticle,
    extractArticle,
    extractBatch,
    deleteEvent,
    loadTasks,
    createTask,
    updateTask,
    deleteTask,
    setTaskEnabled,
    runTaskNow,
    loadReports,
    generateReport,
    readReport,
    closeReport,
    loadGraph,
    reloadGraph,
    invalidateGraph,
    loadPriceReactions,
    priceReactions,
    getEventSentiment,
    getFinancialData,
    getFinancialDataByEntity,
    getEntitySentiment,
    getCrossReference,
    getEntityArticles,
    reextractEntity,
    setArticleGrade,
    getEntityEvents
  }
})

// 开发期热更新：用新定义重建 Pinia 实例。
// 少了这段，Vite 热更新只重跑本模块，而 pinia 缓存里仍是旧实例的 action 集合，
// 于是新组件调用本轮新增的方法会拿到 undefined，TypeError 被事件处理器吞掉，
// 界面表现是「点了没反应」；生产构建不会进入本分支。
if (import.meta.hot) {
  import.meta.hot.accept(acceptHMRUpdate(useResearchStore, import.meta.hot))
}
