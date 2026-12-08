/**
 * 类型定义
 *
 * 所有类型与 Rust 后端 db.rs 中的数据模型保持对应。
 */

/** 订阅源 */
export interface Feed {
  /** 唯一标识符 */
  id: number
  /** 订阅源名称 */
  name: string
  /** RSS/Atom URL */
  url: string
  /** 图标 URL */
  icon?: string
  /** 所属文件夹 ID（0 表示未分类） */
  folder_id: number
  /** 未读文章数 */
  unread_count: number
  /**
   * 最近一次抓取失败的原因（成功时为 null / 缺失）
   *
   * 由后端刷新流程写入，前端据此在订阅源旁显示错误图标（hover 查看详情）。
   * 字段名与后端 `feeds.last_error` 列一致（snake_case 直出）。
   */
  last_error?: string | null
  /** 创建时间 */
  created_at: string
  /** 更新时间 */
  updated_at: string
}

/** 文章内容 */
export interface Article {
  /** 唯一标识符 */
  id: number
  /** 所属订阅源 ID */
  feed_id: number
  /** 文章标题 */
  title: string
  /** 原文链接 */
  link: string
  /** 摘要 */
  summary: string
  /** 正文内容（HTML） */
  content: string
  /** 作者 */
  author?: string
  /**
   * 来源名（用户自填，仅手动收录条目会有值）
   *
   * 空串表示"用订阅源名称"。手动收录的材料往往是公告、政策文件、访谈记录，
   * 其来源（哪个部门 / 哪家机构）与 RSS 源名不是一回事，故单独存一份。
   */
  source_name?: string
  /** 发布时间 */
  published_at: string
  /** 是否已读 */
  is_read: boolean
  /**
   * 阅读进度：正文滚动位置占「可滚高度」的比例，0.0–1.0
   *
   * 后端 `Article::set_progress` 负责 clamp，前端只负责上报与恢复。
   * 恢复到 `scrollTop` 前必须先等正文渲染完，否则 `scrollHeight` 偏小会把位置算歪。
   */
  read_progress: number
  /** 是否已收藏 */
  is_bookmarked: boolean
  /** 用户偏好标记：'like' = 喜欢，'skip' = 跳过，null = 未标记 */
  user_preference: 'like' | 'skip' | null
  /** 媒体附件 URL（播客音频 / 视频），无附件时为空 */
  enclosure_url?: string
  /** 附件 MIME 类型（audio/* 或 video/*），无附件时为空 */
  enclosure_type?: string
  /** 是否有 AI 摘要 */
  has_ai_summary: boolean
  /** 是否有翻译 */
  has_ai_translation: boolean
  /** 智能评分（基于实体匹配度，0-100） */
  entity_score: number
  /**
   * 研究提取的**尝试**时间（null / 缺省 = 从未提取过）
   *
   * 记录的是"尝试过"而非"抽到了事件"，因此它是阅读区判断
   * 「尚未提取」与「已提取但本文无事件」的唯一依据。
   */
  ai_extracted_at?: string | null
  /** AI 摘要内容 */
  ai_summary?: string
  /** 翻译内容 */
  ai_translation?: string
  /** 使用的 AI 模型 */
  ai_model?: string
  /**
   * 文章标签（多对多）
   *
   * 由后端在返回前批量挂载（`Tag::for_articles`），未挂载时为空数组。
   * 不是 `articles` 表的列，前端只读渲染 + 通过 `article_tags_set` 整组覆盖。
   */
  tags: Tag[]
  /** 创建时间 */
  created_at: string
}

/**
 * 标签
 *
 * 用户侧的整理维度：手工打标或由过滤规则（`action = "tag"`）自动打标。
 * 与「关注实体」（{@link Entity}）不同——实体服务于自动评分与研究提取，
 * 标签是给人看的分类，两者不要混用。
 */
export interface Tag {
  /** 唯一标识符 */
  id: number
  /** 标签名（ASCII 大小写不敏感去重） */
  name: string
  /** 标签颜色（空串表示使用界面默认色） */
  color: string
  /** 该标签下的文章数（由后端 LEFT JOIN 聚合得出） */
  article_count: number
  /** 创建时间 */
  created_at: string
}

/** 应用设置项 */
export interface Setting {
  /** 设置键 */
  key: string
  /** 设置值 */
  value: string
}

/** 全库数据统计（对齐后端 `Stats`） */
export interface Stats {
  /** 订阅源总数 */
  feeds: number
  /** 文章总数 */
  articles: number
  /** 已读文章数 */
  read: number
  /** 未读文章数 */
  unread: number
  /** 收藏文章数 */
  bookmarks: number
  /** 今日已读文章数 */
  read_today: number
}

/** 文件夹（订阅源分组） */
export interface Folder {
  /** 文件夹 ID */
  id: number
  /** 文件夹名称 */
  name: string
  /** 侧边栏显示顺序 */
  position: number
}

/** 过滤规则（规则引擎） */
export interface FilterRule {
  /** 规则 ID */
  id: number
  /** 规则名称 */
  name: string
  /** 是否启用 */
  enabled: boolean
  /** 作用范围：all / feed / folder */
  scope: string
  /** 作用范围限定的 ID（feed 时为 feed_id，folder 时为 folder_id） */
  scope_id: number
  /** 匹配字段：title / content / author / feed */
  field: string
  /** 匹配方式：contains / not_contains / equals / not_equals */
  op: string
  /** 匹配值 */
  value: string
  /** 命中动作：mark_read / star / hide / tag */
  action: string
  /**
   * 动作参数
   *
   * 仅 `action === 'tag'`（自动打标签）时有意义，存标签名；标签不存在时后端会自动创建。
   * 其余动作恒为空串。标签被删除后，引用它的规则会被后端把本字段清空（规则保留）。
   */
  action_arg: string
  /** 优先级（大的先求值） */
  priority: number
  /** 创建时间 */
  created_at: string
}

/** 正文高亮片段 */
export interface Highlight {
  /** 高亮 ID */
  id: number
  /** 所属文章 ID */
  article_id: number
  /** 高亮原文 */
  text: string
  /** 批注 */
  note: string
  /** 高亮颜色 */
  color: string
  /** 文本起点偏移 */
  start_offset: number
  /** 文本终点偏移 */
  end_offset: number
  /** 创建时间 */
  created_at: string
}

/**
 * 一篇"有批注的文章"（资料库 → 批注档的左栏条目）
 *
 * 与 `Highlight` 的区别：这里是**文章维度**的摘要，用于先选文章再看批注；
 * 一篇长文可能划了十几处，平铺所有高亮会把别的文章挤出屏幕。
 */
export interface AnnotatedArticle {
  /** 文章 ID（点进去跳转要用） */
  articleId: number
  /** 文章标题 */
  title: string
  /** 来源名（订阅源已删时为空串） */
  feedName: string
  /** 高亮总数 */
  total: number
  /** 其中写了批注的条数（0 = 只划过线，没写字） */
  noted: number
  /** 最近一条批注的时间 */
  lastAt: string
}

/**
 * 智能摘要里的一个实体分组
 *
 * 后端 `high_score_articles` 的返回元素：命中判定（实体名出现在标题或摘要中）
 * 与 `entity_score` 的计算口径完全一致，因此前端只需渲染，不必再猜命中了谁。
 */
export interface EntityArticleGroup {
  /** 实体名（分组标题） */
  entity: string
  /** 实体类型：company / person / product / industry / other */
  entity_type: string
  /** 该实体命中的高分文章（评分倒序） */
  articles: Article[]
}

/**
 * 今日阅读统计（后端 `today_stats` 的返回）
 *
 * 口径在 SQL 侧完成（本地日历日切窗），前端只做展示；
 * "今日已读"由 todayNew − unreadToday 得出，不单独下发。
 */
export interface TodayStats {
  /** 全库待读数（与侧栏角标同源） */
  unreadTotal: number
  /** 今日新文数（发布时间落在本地日历日） */
  todayNew: number
  /** 今日新文中仍未读的条数 */
  unreadToday: number
}

/**
 * 每日新增文章数（后端 `daily_counts` 的返回元素）
 *
 * 序列恒为连续日期、升序、缺失日补 0——补零在 SQL 的递归 CTE 完成，
 * 前端直接按数组顺序绘制即可，不要自己再拼日期。
 */
export interface DailyCount {
  /** 本地日期，YYYY-MM-DD */
  date: string
  /** 当日新增文章数 */
  count: number
}

/**
 * 今日要闻（后端 `today_highlights` 的 `items` 元素）
 *
 * 与文章列表的 `Article` 不同：这里只带首页列表需要的字段，摘要已去 HTML
 * 并截断到 160 字，不含正文——首页不该为了一条摘要把正文搬进内存。
 */
export interface TodayHighlight {
  /** 文章 ID（点击直接跳正文） */
  id: number
  /** 所属订阅源 ID：点击时把阅读区范围切到该源 */
  feedId: number
  /** 标题（不截断，两行 clamp 交给 CSS） */
  title: string
  /** 摘要纯文本（已去 HTML、截断到 160 字） */
  summary: string
  /** 来源名 */
  feedName: string
  /** 发布时间（UTC，前端换算相对时间） */
  publishedAt: string | null
  /** 是否已读 */
  isRead: boolean
  /** 实体匹配评分（排序依据） */
  score: number
}

/**
 * 今日某个信息源的产出量（后端 `today_highlights` 的 `sources` 元素）
 *
 * `industry` 只在**该源只有唯一行业标签**时有值：多标签的综合媒体留 NULL，
 * 让前端决定是否退回按源展示，而不是在这里随便挑一个标签。
 */
export interface TodaySource {
  /** 来源名 */
  name: string
  /** 今日条数 */
  count: number
  /** 该源今天最新一篇的标题 */
  latestTitle: string
  /** 唯一行业标签；无或多标签时为 null */
  industry: string | null
}

/** 首页要闻 + 来源分布（后端 `today_highlights` 的返回） */
export interface TodayHighlights {
  /** 要闻（已排序、同源已去重） */
  items: TodayHighlight[]
  /** 来源分布（按今日条数降序） */
  sources: TodaySource[]
  /** 今日文章总数（与 `today_stats.todayNew` 同口径） */
  total: number
}

/** 关注实体（用户关心的公司、人物、产品等） */
export interface Entity {
  /** 唯一标识符 */
  id: number
  /** 实体名称（如 "腾讯"、"GOOG"、"OpenAI"） */
  name: string
  /** 实体类型：company / person / product / industry / other */
  entity_type: string
  /** 别称列表（JSON 数组字符串，如 `["字节","ByteDance"]`），用于实体归一化 */
  aliases: string
  /** 是否启用 */
  enabled: boolean
  /**
   * 上级实体 ID（"它属于谁"）：产品→公司、子公司→母公司、人物→其公司
   *
   * 只表达归属，不影响评分与事件匹配；上级被删除时置空。
   */
  parent_id: number | null
  /** 创建时间 */
  created_at: string
  /** 告警规则 JSON（实体级告警 P1-F；未配置时为 undefined） */
  alert_rules?: string
}

/**
 * 删除一个实体会连带清掉多少数据
 *
 * 后端 `entities_impact` 的返回。`entities` 被 5 张表以 `ON DELETE CASCADE`
 * 引用，删除不可逆，所以确认框要先把这个代价摆给用户看。
 *
 * 字段名是 snake_case，与后端 `db::EntityImpact` **逐字对应**。
 * 两边界对不上不会报错、只表现为 `undefined`，故后端有
 * `entity_impact_serialize_as_snake_case` 断言钉住。
 */
export interface EntityImpact {
  /** 研究事件条数 */
  events: number
  /** 论点条数（其证据行随外键级联清除） */
  theses: number
  /** 覆盖记录条数 */
  coverage: number
  /** 市场标的映射条数 */
  market_symbols: number
  /** 财务数据条数 */
  financial: number
}

/**
 * 一条被屏蔽的实体名（用户删掉的实体）
 *
 * 后端 `entity_blocklist` 的一行。删除实体时名字被写入这张表，
 * 归一化遇到它就不再自动创建实体——这是"删除"真正生效的地方。
 */
export interface EntityBlock {
  /** 归一化后的名字（trim + 小写），即屏蔽的匹配键 */
  name: string
  /** 删除时的实体类型，仅用于展示 */
  entity_type: string
  /** 屏蔽时间 */
  created_at: string
}

/**
 * 新增实体的结果
 *
 * 后端 `entities_create` 的返回。"新增"有两种结局：真的建了一行，
 * 或者发现它是已有实体的另一种写法而并入（`merged_into` 有值）。
 * 界面必须区分——否则用户点完「添加」发现列表没多出一行，会以为没生效。
 */
export interface EntityCreateOutcome {
  /** 命中或新建的实体 ID */
  id: number
  /** 该实体的规范名（并入时是已有实体的名字，不是输入的那个） */
  name: string
  /** 是否真的新建了一行 */
  created: boolean
  /** 并入的已有实体名；null 表示确实新建 */
  merged_into: string | null
  /** 写入后的完整别名表 */
  aliases: string[]
}

/**
 * 两个实体合并会搬走什么、丢掉什么
 *
 * 后端 `entities_merge` 的返回。合并不是删除而是搬家，但撞唯一约束的那部分
 * 必须丢一侧——这些数字就是"到底丢了什么"。
 */
export interface MergeReport {
  /** 保留方名称 */
  keep_name: string
  /** 并入方名称（合并后成为保留方的别名） */
  merged_name: string
  /** 改挂到保留方的事件条数 */
  events_moved: number
  /** 因"同文同型同事实"被判重复而删掉的事件条数 */
  events_dropped: number
  /** 改挂到保留方的论点条数 */
  theses_moved: number
  /** 覆盖记录去向：keep 保留方原有 / merged 并入方被改挂 / none 两边都没有 */
  coverage_kept: 'keep' | 'merged' | 'none'
  /** 改挂到保留方的市场标的条数 */
  symbols_moved: number
  /** 因唯一约束冲突丢掉的财务数据条数 */
  financial_dropped: number
  /** 原本挂在并入方名下的下级（产品/子公司/人物）改挂到保留方的条数 */
  children_moved: number
  /** 因"已被其它实体占用"而没写进来的别名个数（意味着那个写法仍可能长回来） */
  aliases_skipped: number
}

/**
 * 一条「疑似同一实体」的候选组
 *
 * 后端 `entities_suggest_merges` 的返回。**未经人工确认**——
 * 模型只负责提出"这两行可能是一家"，是否合并由用户决定。
 */
export interface MergeCandidate {
  /** 组内实体 ID（与 `names` 一一对应） */
  entity_ids: number[]
  /** 组内实体的规范名 */
  names: string[]
  /** 判定理由（模型给出的一句中文） */
  reason: string
}

/**
 * 实体关系图的节点
 *
 * 后端 `entity_graph` 的返回元素。`article_count` 是**所选时间窗内**
 * 标题或摘要命中该实体名的文章数，前端据此决定节点半径。
 */
export interface GraphNode {
  /** 实体 ID（与 `GraphEdge` 的 source/target 对应） */
  id: number
  /** 实体名称（节点标签） */
  name: string
  /** 实体类型：company / person / product / industry / other（决定节点配色） */
  entity_type: string
  /** 命中文章数（时间窗内），用于决定节点大小 */
  article_count: number
  /** 聚合情感倾向（时间窗内主导情感：positive / negative / neutral），情感高亮模式使用；可选以兼容旧数据 */
  sentiment?: string
}

/**
 * 实体关系图的边
 *
 * 无向边，后端保证 `source < target`，因此前端可直接以 `${source}-${target}` 作键。
 */
export interface GraphEdge {
  /** 端点实体 ID（较小者） */
  source: number
  /** 端点实体 ID（较大者） */
  target: number
  /** 共现文章数（决定边的粗细） */
  weight: number
}

/** 实体共现图（一次请求返回完整图，前端不再二次查询） */
export interface EntityGraph {
  /** 节点（只含出现在边上的实体；孤立实体不返回） */
  nodes: GraphNode[]
  /** 边（按权重降序） */
  edges: GraphEdge[]
  /** 参与扫描的文章数，用于提示「已分析 N 篇」 */
  scanned_articles: number
  /** 边是否因超出上限被截断 */
  truncated: boolean
}

/** 研究事件（从文章中结构化提取的行业/公司动态） */
export interface ResearchEvent {
  /** 唯一标识符 */
  id: number
  /** 来源文章 ID */
  article_id: number
  /** 归一化后的实体 ID */
  entity_id: number
  /** 事件类型：product / executive / ma / regulatory / strategy / competition / industry_signal */
  event_type: string
  /** 事件发生日期（ISO 8601 字符串；空串表示未知） */
  event_date: string
  /** 客观事实一句话（非概括、非评价） */
  fact: string
  /** 原文片段（证据，用于溯源与反幻觉校验） */
  evidence: string
  /** 抽取所用模型 */
  source_model: string
  /** 入库时间 */
  created_at: string
}

/** 带上下文的研究事件行（JOIN 实体名与文章标题，时间线展示用） */
export interface ResearchEventWithContext extends ResearchEvent {
  /**
   * 展示用日期（`YYYY-MM-DD`）
   *
   * 事件发生日优先，为空时退回报道日（文章发布日 → 入库日），查询里已换算成本地时区。
   * 与 `event_date` 的区别只在"这个日期是不是原文写明的"：`event_date` 为空即表示
   * 这一列显示的是报道日，展示时淡化并给出说明。
   */
  display_date: string
  /** 实体规范名（如 "字节跳动"） */
  entity_name: string
  /** 来源文章标题（文章可能已被保留策略清理，此时为 null） */
  article_title: string | null
  /** 来源文章链接（同上） */
  article_link: string | null
  /** 情感倾向（positive / negative / neutral，可选） */
  sentiment?: string
  /** 情感置信度（0.0-1.0，可选） */
  sentiment_confidence?: number
  /**
   * 来源档（`announcement` / `kol` / `report` / `repost` / `local`）
   *
   * **空串表示未判定**，不是最低档。界面必须显示「未判」并允许手工补判——
   * 把"没人判过"显示成"新闻转述"会让用户以为系统给过结论。
   */
  source_grade: string
  /** 谁判的：`manual` / `rule` / `ai` / `system`（空串 = 没有判定行） */
  grade_by: string
  /** 判定理由（规则给具体信号，模型给的可能是空） */
  grade_reason: string
}

/**
 * 一条事件的市场反应（价格对齐层）
 *
 * **刻意与 `ResearchEventWithContext` 分开**，不做继承/合并：
 * 价格只在时间线视图需要，且依赖行情数据是否已同步。
 * 合成一个大接口会让"价格取不到"变成"整个事件列表取不到"，
 * 那是把可选的附加信息升级成了关键路径。
 *
 * 全部字段可为 `null`——没有关联代码、行情未同步、事件日无数据都会走到这里。
 * 前端必须显示 `—` 而不是 0%：**0% 与"没有数据"是两件事**。
 *
 * ⚠ **字段名是 camelCase**：Rust 侧带 `#[serde(rename_all = "camelCase")]`，
 * 这里写成 snake_case 不会报错，只会让模板里拿到 `undefined` 并静默显示 `—`。
 * 契约由 `market::tests::event_reaction_serializes_as_camel_case` 守护。
 */
export interface EventReaction {
  /** 对应事件 ID */
  eventId: number
  /** 事件日当天涨跌幅（%），空 = 无数据 */
  dayChange: number | null
  /** 事件后 5 个交易日累计涨跌幅（%），不足 5 天时为 null */
  window5d: number | null
  /** 基准收盘价（事件日前一交易日） */
  baseClose: number | null
  /** 该实体关联的证券代码；null = 未关联 */
  symbol: string | null
}

/** 自动化任务（任务即数据：定时提取 / 定时报告等） */
export interface AutomationTask {
  /** 唯一标识符 */
  id: number
  /** 任务名称（如"每日研究报告"） */
  name: string
  /**
   * 任务类型：
   * - `batch_extract` 批量提取
   * - `period_report` 周期报告（按时间汇总全部文章，日报/周报/月报）
   * - `daily_report` 每日研究报告（按实体分节，旧链路）
   * - `weekly_report` 每周研究报告（按实体分节，旧链路）
   */
  task_type: string
  /** cron 表达式（tokio-cron-scheduler 格式，如 "0 30 2 * * *"） */
  cron_expr: string
  /** 任务配置（JSON 字符串，结构随 task_type 不同） */
  config: string
  /** 是否启用（停用后不再参与调度，但仍可手动运行） */
  enabled: boolean
  /** 最近一次运行时间（ISO 8601 字符串；空串表示从未运行） */
  last_run_at: string
  /** 最近一次运行状态：success / failed / unconfigured；空串表示从未运行 */
  last_status: string
  /** 最近一次运行的结果消息或"缺什么配置"的提示 */
  last_message: string
  /** 创建时间 */
  created_at: string
}

/** 应用内报告文件元信息 */
export interface ReportMeta {
  /** 文件名（不含路径，读取时回传作定位键） */
  name: string
  /** 文件大小（字节） */
  size: number
  /** 最后修改时间（展示用） */
  modified: string
}

/**
 * 手动生成报告的结果（对齐后端 `ReportGenResult`）
 *
 * 后端只在报告写入应用数据目录时回传文件名；Obsidian 通道的报告不在
 * 应用目录内，`file_name` 为 null，前端不应据此去读取。
 */
export interface ReportGenResult {
  /** 应用内可见的报告文件名（Obsidian 通道为 null） */
  file_name: string | null
  /** 结果描述（含落盘位置与事件统计） */
  message: string
}

/**
 * AI 流式增量事件载荷（事件名 `ai-stream`）
 *
 * 后端在生成摘要 / 翻译的过程中逐批推出，字段名与 Rust 侧 `AiStreamPayload`
 * 的 `rename_all = "camelCase"` 序列化一一对应（不是 snake_case）。
 */
export interface AiStreamPayload {
  /** 前端生成并回传的请求标识，用于丢弃过期请求的迟到事件 */
  requestId: string
  /**
   * 产物类型：界面据此决定把增量渲染到哪块区域
   *
   * - `summary`：AI 摘要卡片
   * - `translate`：正文译文
   * - `chat`：文章追问的回答气泡
   */
  kind: 'summary' | 'translate' | 'chat'
  /** 文章 ID */
  articleId: number
  /** 本批新增的文本（后端已按阈值合并，不是逐 token） */
  delta: string
}

/** 对话角色：用户提问 / 模型回答 */
type ChatRole = 'user' | 'assistant'

/**
 * 一条文章追问问答
 *
 * 会话只存在于内存（刻意不落库），因此这里既是 UI 的渲染结构，也是回传给后端的
 * 历史消息形态——`role` / `content` 与后端命令的 `ChatTurn` 入参一一对应。
 */
export interface ChatMessage {
  /** 角色 */
  role: ChatRole
  /** 消息正文 */
  content: string
  /**
   * 是否为一次失败的提问
   *
   * 失败时仍把消息留在列表里（而不是静默丢弃），用户才能看见自己问了什么、
   * 并据此重试；渲染时以错误样式区分。
   */
  error?: boolean
  /**
   * 是否是一次被用户中途停止的回答
   *
   * 停止时保留已经生成的部分（往往已经包含有效信息），但必须标注出来——
   * 否则用户会把一段被截断的话当成完整回答。
   */
  stopped?: boolean
}

/**
 * 订阅源 AI 配置（配方系统）
 *
 * 对应 `feed_ai_configs` 表。允许对特定订阅源设置专属的摘要/提取 prompt，
 * 实现"不同源用不同指令"的配方功能。
 */
export interface FeedAiConfig {
  /** 配置 ID */
  id: number
  /** 所属订阅源 ID */
  feed_id: number
  /** 摘要自定义指令（空串表示使用全局默认） */
  summary_prompt: string
  /** 提取自定义指令（空串表示使用全局默认） */
  extract_prompt: string
  /** 语言偏好：auto / zh / en */
  language: string
  /** 创建时间 */
  created_at: string
  /** 更新时间 */
  updated_at: string
}

/**
 * 事件情感分析数据
 *
 * 对应 `event_sentiments` 表。记录每条研究事件的情感倾向与置信度。
 */
export interface EventSentiment {
  /** 唯一标识符 */
  id: number
  /** 关联的事件 ID */
  event_id: number
  /** 情感倾向：positive / negative / neutral */
  sentiment: string
  /** 置信度（0.0-1.0） */
  confidence: number
  /** 入库时间 */
  created_at: string
}

/**
 * 财务数据抽取结果
 *
 * 对应 `financial_data` 表。记录从文章中抽取的结构化财务指标。
 */
export interface FinancialData {
  /** 唯一标识符 */
  id: number
  /** 来源文章 ID */
  article_id: number
  /** 关联实体 ID */
  entity_id: number
  /** 指标键名（如 revenue, profit, growth_rate） */
  metric_key: string
  /** 指标值（原始文本，如 "100亿"） */
  metric_value: string
  /** 数值形式（便于排序比较，零值表示无法解析为数字） */
  metric_numeric: number
  /** 币种（如 CNY, USD, 空串表示无币种） */
  currency: string
  /** 时期（如 2026Q3） */
  period: string
  /** 原文证据片段 */
  evidence: string
  /** 抽取所用模型 */
  source_model: string
  /** 入库时间 */
  created_at: string
}

/**
 * 文章预览（不含正文，用于快速展示）
 */
export interface ArticlePreview {
  /** 文章 ID */
  id: number
  /** 文章标题 */
  title: string
  /** 原文链接 */
  link: string
  /** 匹配方式：event=已在研究事件中正式归类；name=标题/摘要文本命中实体名或别名（零 AI 成本） */
  match_type?: string
}

/**
 * 多源交叉验证条目（「来源验证」视图用）
 *
 * 后端 `research_cross_reference` 命令的返回行：某实体在不同订阅源中的
 * 报道事件，携带来源信息与情感倾向，供并列对比各来源的报道口径。
 */
export interface CrossReferenceEntry {
  /** 事件 ID */
  event_id: number
  /** 来源文章 ID */
  article_id: number
  /** 事件类型（product / executive / ma / regulatory / strategy / competition / industry_signal） */
  event_type: string
  /** 客观事实一句话 */
  fact: string
  /** 事件发生日期（空串表示未知） */
  event_date: string
  /** 事件入库时间 */
  created_at: string
  /** 来源文章标题（文章可能已被清理，此时为 null） */
  article_title: string | null
  /** 来源文章链接 */
  article_link: string | null
  /** 订阅源名称（文章无源时为 null） */
  source_name: string | null
  /** 事件情感倾向：positive / negative / neutral */
  sentiment: string
}

/* ─── 本地 Markdown 笔记 ───────────────────────────────────────────────────
   笔记的正文不在数据库里：文件是真源，下面这些类型描述的是**索引**与**一次读写**。
   字段名保持 snake_case，与 Rust 端原样序列化的结构一致（不做 camelCase 转换，
   免得每次改后端结构都要同步两套命名）。 */

/**
 * 一篇笔记的索引行（后端 `notes::NoteMeta`）
 *
 * `kind = article` 指文章导出件（`obsidian.rs` 投影出来的那些），在应用内只读：
 * 机器内容归导出流程所有，在应用里改块内内容，下次重导出必丢。
 */
export interface NoteMeta {
  id: number
  /** 相对笔记根目录的路径，`/` 分隔 */
  rel_path: string
  title: string
  /** `note` = 自己写的；`article` = 文章导出件 */
  kind: 'note' | 'article'
  /** kind = article 时归属的文章 id */
  article_id: number
  /** 正文开头摘要，用于列表预览与搜索 */
  excerpt: string
  words: number
  /** 文件修改时间（秒），用于判定外部改动 */
  mtime: number
  created_at: string
  updated_at: string
}

/** 读取单篇笔记的结果（后端 `notes::NoteFile`） */
export interface NoteFile {
  /** 索引行 id（0 = 尚未进索引），反链查询用 */
  id: number
  rel_path: string
  title: string
  kind: string
  content: string
  /** 打开时的 mtime：保存时原样带回，用于冲突检测 */
  mtime: number
}

/** 一次扫描的结果 */
export interface NoteScanReport {
  added: number
  updated: number
  removed: number
  total: number
}

/** 指向某篇笔记的一条反链（"谁引用了我"） */
export interface NoteBacklink {
  note_id: number
  title: string
  rel_path: string
  /** 引用方写下的那段引文 */
  excerpt: string
}

/** 汇编草稿（从文章的高亮/批注生成，尚未落盘） */
export interface NoteCompileDraft {
  title: string
  markdown: string
  highlight_count: number
}
