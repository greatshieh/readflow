/**
 * UI 状态 store
 *
 * # 职责
 * 存放与"界面呈现"相关的临时状态，这类状态只影响当前会话的视图，
 * 不需要持久化，也不属于业务数据（订阅源 / 文章 / 设置），因此独立成 store，
 * 避免污染 feeds / articles / settings 三个业务 store。
 *
 * 目前承载：
 * - `focusMode`：专注阅读模式开关。开启时隐藏左侧订阅列表与文章列表，
 *   把正文区域加宽，减少视觉干扰、便于长文阅读。
 * - `mainView`：主屏当前展示哪一种内容——文章阅读（默认三栏）、实体关系图（全屏）或智能推荐流。
 *   关系图以全屏展示（覆盖订阅栏侧栏、独占整屏），入口为「···更多」菜单与 `D` 键；
 *   推荐流为右区卡片流（保留订阅栏），入口为「···更多」菜单与 `T` 键，二者均不占用主屏视图。
 *   实体仪表盘则改为弹窗形态（点实体后弹出，见 `entityDashboardOpen`），不再占用主屏视图。
 *
 * # 设计意图
 * 专注模式需要同时作用于两个不同层级的组件（App.vue 的 FeedPanel 与
 * ArticleColumn.vue 的文章列表），用 Pinia 全局单例比"逐层透传 props / 派发事件"
 * 更简洁，也避免组件间耦合。任何组件 `useUiStore()` 即可读写同一份状态。
 */

import { acceptHMRUpdate, defineStore } from 'pinia'
import { computed, ref, watch } from 'vue'

/**
 * 主屏视图标识
 *
 * 独立导出而不是内联在 `ref<>` 里：`App.vue` 的渲染分支、`setMainView` 的形参、
 * 快捷键动作都要用同一份联合类型。内联的写法会出现"改了 ref 忘了改形参"的漏改，
 * 而 TS 只在实参处报错、不在定义处提醒。新增视图时这里是唯一真源。
 *
 * 桌面化改版（左侧 NavRail 导航）后新增三个工作台视图：
 * - `today` 今日待办（复用 TodayOverview / TodayBar，全宽页面承载）
 * - `research` 研究工作台（ResearchWorkbench 的全屏视图，NavRail「研究」入口）
 * - `market` 行情（已关联标的列表 + MarketPanel）
 */
export type MainView =
  | 'articles'
  | 'graph'
  | 'recommend'
  | 'review'
  | 'today'
  | 'research'
  | 'market'
  | 'notes'

/**
 * 导航一级：空间
 *
 * # 为什么在 MainView 之上再加一层
 * MainView 各取值本质上是**内容分类**，但一次点击会改变整个空间骨架：
 * 三栏 / 两栏 / 整幅。导航栏回答"我要进入哪种空间"才成立，回答"我要看哪类内容"
 * 就变成了七个并列的按钮——其中推荐与复盘在结构上和阅读完全同构（列表 + 正文），
 * 却各自换了一套骨架，等于把同一件事造三遍。
 *
 * 收敛成空间后，骨架只剩两档（列表+正文 / 整幅），内容左边界只有两个位置；
 * 空间内的切换下沉到标题栏的二级页签，切换时骨架不动。
 *
 * # 2026-12 新增 home
 * 「今日」原先挤在工作台里作第一个页签，但它的职责和其他页签不同：它不分内容，
 * 只回答"今天先做什么"然后把用户送进阅读 / 研究 / 输出。这种跨空间的分流页
 * 不该藏在某个空间的二级页签里，否则首页永远见不到（默认落在 articles）。
 */
export type Space = 'home' | 'read' | 'notes' | 'workbench' | 'graph'

/** 首页空间（单视图，无二级页签） */
const HOME_VIEWS: readonly MainView[] = ['today']
/** 阅读空间的三个子视图（结构同构：列表 + 正文） */
export const READ_VIEWS: readonly MainView[] = ['articles', 'recommend', 'review']
/** 资料库空间（列表 + 笔记编辑器 / PDF 查看器，单视图） */
export const NOTE_VIEWS: readonly MainView[] = ['notes']
/** 工作台空间的子视图（结构同构：整幅页面）；今日已上提为独立空间 */
export const WORK_VIEWS: readonly MainView[] = ['research', 'market']

/**
 * 从 MainView 推导所属空间
 *
 * @param view - 任一主屏视图
 * @returns 该视图所属空间；graph 是独立的单视图空间
 */
function spaceOf(view: MainView): Space {
  if (HOME_VIEWS.includes(view)) return 'home'
  if (READ_VIEWS.includes(view)) return 'read'
  if (NOTE_VIEWS.includes(view)) return 'notes'
  if (WORK_VIEWS.includes(view)) return 'workbench'
  return 'graph'
}

/* ─── 三栏列宽默认值 ────────────────────────────────────────────────────────
   导出而非内联：App.vue 的「双击分隔条复位」需要与初始化用同一个数，
   两处各写一遍 260 / 360 的话，改默认值时必漏一处。 */
/** 订阅栏默认宽度（px） */
export const FEED_W_DEFAULT = 260
/** 文章列表栏默认宽度（px） */
export const ARTICLE_W_DEFAULT = 360

/* ─── 两栏的拖拽上下限 ──────────────────────────────────────────────────────
   2026-12-01 收紧：原先是 200–460 / 280–620，上限明显过宽——460 的订阅栏会把
   正文挤到 600 以下，620 的列表栏在 1280 窗口下直接吃掉一半屏。定在
   220–340 / 320–560 之后，两栏同时拉到上限也只有 900，1280 窗口仍留给正文 380 以上。
   导出的原因同默认值：App.vue 的拖拽边界要用同一份，两处各写一遍必漂移。 */
/** 订阅栏最小宽度（px） */
export const FEED_W_MIN = 220
/** 订阅栏最大宽度（px） */
export const FEED_W_MAX = 340
/** 文章列表栏最小宽度（px） */
export const ARTICLE_W_MIN = 320
/** 文章列表栏最大宽度（px） */
export const ARTICLE_W_MAX = 560

/* ─── 阅读参考栏宽度（正文右侧：目录 / 笔记 / 追问）──────────────────────────
   此前写死在 styles.css 的 `--read-rail-w: 300px`：300 是按"默认列宽下正文正好
   600"倒推出来的常量，与正文行宽绑定得过于死——目录只有三行时它白占面积，
   追问面板想并排看两段回答时又太窄。改成可拖拽后 300 仍是默认值，视觉无跳变。

   240 下限：输入区左右各 12px 内边距，剩 216 仍容得下两行中文与发送按钮；
   420 上限：1580 视口下正文栏 912，扣掉 420 还剩 492，仍高于 460 的可读底线，
   再宽就只能是"看得见、读不下去"。 */
/** 参考栏默认宽度（px） */
export const RAIL_W_DEFAULT = 300
/** 参考栏最小宽度（px） */
export const RAIL_W_MIN = 240
/** 参考栏最大宽度（px） */
export const RAIL_W_MAX = 420

/**
 * 正文栏的最小可用宽度（px）
 *
 * 这是"能读"的底线：再窄每行不足 30 个汉字，属于能显示但读不下去。
 * 两处消费，必须是同一份数——App.vue 用它给三栏列宽让位，ContentColumn 用它
 * 判断参考栏放不放得下；各写一遍的话，调宽参考栏时会出现"栏还在、正文已经挤没了"。
 */
export const CONTENT_MIN_W = 460

export const useUiStore = defineStore('ui', () => {
  /**
   * 专注阅读模式开关
   *
   * true = 进入专注模式：隐藏订阅列表与文章列表，正文区域占据全部宽度。
   * 初始为 false（正常三栏布局）。
   */
  const focusMode = ref(false)

  /**
   * 主屏内容类型：
   * - `articles` 文章列表 + 正文（默认三栏）
   * - `graph` 实体关系图（全屏）
   * - `recommend` 智能推荐卡片流（保留订阅栏）
   * - `review` 复盘页（保留订阅栏）
   * - `today` 今日待办（全宽页面，隐藏订阅栏）
   * - `research` 研究工作台全屏形态（隐藏订阅栏）
   * - `market` 行情页（隐藏订阅栏）
   * 实体仪表盘为弹窗，不在此枚举内。
   */
  const mainView = ref<MainView>('articles')

  /**
   * 资料库左栏当前展示哪一档（`notes` = 笔记与 PDF，`annotations` = 有批注的文章）
   *
   * 放在 store 而不是 NoteList 的局部状态：右栏（NotesView）要据此决定渲染
   * 笔记编辑器、PDF 查看器还是批注面板——两个组件是兄弟关系，共享状态只能往上放。
   */
  const libraryTab = ref<'notes' | 'annotations'>('notes')

  /**
   * 批注档当前选中的文章 ID（null = 还没选）
   *
   * 只存 ID 不存整篇文章：左栏列表会随批注增删刷新，存对象就会出现
   * "列表已经变了、右栏还拿着旧那份"的两份真值。
   */
  const annotationArticleId = ref<number | null>(null)

  /**
   * 切换主屏内容类型
   *
   * 由关系图的入口（侧栏「更多」菜单、全局 `D` 键）、推荐流入口
   * （侧栏「更多」菜单、全局 `T` 键）、复盘页入口（同上二者，快捷键 `W`）
   * 与主屏各视图的「返回文章」按钮调用。
   *
   * @param view - 目标视图
   * @returns 无返回值；副作用为覆盖 mainView，App.vue 据此切换渲染的栏组件
   */
  function setMainView(view: MainView) {
    mainView.value = view
  }

  /**
   * 当前所属空间（由 mainView 派生，不独立存储）
   *
   * 独立存一份 space 会立刻出现两份真值：快捷键 `T` 直接把 mainView 改成
   * recommend，space 若不同步就停在"阅读"——导航栏高亮与画面内容打架。
   * 派生之后，无论从哪个入口改 mainView，空间都自动跟上。
   */
  const space = computed<Space>(() => spaceOf(mainView.value))

  /**
   * 各空间最近停留的子视图
   *
   * 进「阅读」时恢复上次看的子视图（例如停在推荐），而不是一律回到订阅——
   * 空间是"工作方式"而不是"某个固定页面"，每次进入都重置等于丢失上下文。
   * 「图谱」只有一个视图，不需要记忆。
   */
  const lastReadView = ref<MainView>('articles')
  const lastWorkView = ref<MainView>('research')

  watch(mainView, (v) => {
    if (READ_VIEWS.includes(v)) lastReadView.value = v
    else if (WORK_VIEWS.includes(v)) lastWorkView.value = v
  })

  /**
   * 切换导航一级空间
   *
   * @param target - 目标空间
   * @returns 无返回值；副作用为把 mainView 置为该空间最近停留的子视图。
   *          再次点击当前空间回到该空间的默认子视图（订阅 / 今日），
   *          与原先"点当前图标即回文章"的 toggle 语义保持一致。
   */
  function setSpace(target: Space) {
    if (target === space.value) {
      mainView.value =
        target === 'workbench'
          ? 'research'
          : target === 'home'
            ? 'today'
            : target === 'notes'
              ? 'notes'
              : 'articles'
      return
    }
    if (target === 'read') mainView.value = lastReadView.value
    else if (target === 'notes') mainView.value = 'notes'
    else if (target === 'workbench') mainView.value = lastWorkView.value
    else if (target === 'home') mainView.value = 'today'
    else mainView.value = 'graph'
  }

  /* ─── 启动落点 ────────────────────────────────────────────────────────────
     规则（定稿 2026-12-02）：跨天首次启动进首页，同一天回来恢复上次视图。
     判定用本地日历日而非固定小时窗——首页的价值是"每天重新规划一次"，
     日历日边界正好对应这个节律；8 小时窗会让午休、晚上回来都跳首页，打断连续阅读。
     偏好存 settings 表（startup_page），会话痕迹存 localStorage（属于界面状态）。 */
  const LAST_VIEW_KEY = 'readflow:lastView'
  const LAST_SESSION_KEY = 'readflow:lastSessionDate'

  /** 本地日期键（YYYY-MM-DD），只用于同日判定 */
  function localDateKey(d = new Date()): string {
    const m = String(d.getMonth() + 1).padStart(2, '0')
    const day = String(d.getDate()).padStart(2, '0')
    return `${d.getFullYear()}-${m}-${day}`
  }

  /** 视图合法性：localStorage 里可能留有已删除视图的旧值 */
  const ALL_VIEWS: readonly MainView[] = ['articles', 'graph', 'recommend', 'review', 'today', 'research', 'market', 'notes']

  /**
   * 按启动偏好决定首屏视图
   *
   * @param startupPage - 'auto'（跨天进首页）/ 'home'（每次进首页）/ 'last'（每次恢复上次）
   * @returns 无返回值；副作用为覆盖 mainView 并写入本次会话日期
   */
  function applyStartup(startupPage: string) {
    const today = localDateKey()
    const lastDate = localStorage.getItem(LAST_SESSION_KEY)
    const lastView = localStorage.getItem(LAST_VIEW_KEY) as MainView | null
    const sameDay = lastDate === today
    localStorage.setItem(LAST_SESSION_KEY, today)

    const canRestore = lastView && ALL_VIEWS.includes(lastView) && lastView !== 'market'
    if (startupPage === 'last' && canRestore) {
      mainView.value = lastView
      return
    }
    if (startupPage === 'home' || !sameDay || !canRestore) {
      mainView.value = 'today'
      return
    }
    mainView.value = lastView
  }

  /** 每次视图变化落盘，供「同日恢复上次」使用 */
  watch(mainView, (v) => localStorage.setItem(LAST_VIEW_KEY, v))

  /** 实体仪表盘弹窗当前展示的实体 ID（null = 未指定；弹窗关闭时一并清空） */
  const entityDashboardId = ref<number | null>(null)
  /** 实体仪表盘弹窗是否打开 */
  const entityDashboardOpen = ref(false)

  /**
   * 打开实体仪表盘弹窗
   *
   * 由点实体的三处入口（实体列表项 / 时间线分组头 / 关系图节点）经
   * `open-entity-dashboard` 事件触发：设置目标实体 ID 并打开弹窗。
   * 仪表盘以弹窗形态呈现（区别于关系图的全屏视图），不占用主屏、不隐藏订阅栏。
   *
   * @param id - 目标实体 ID
   * @returns 无返回值；副作用为设置 entityDashboardId 并置 entityDashboardOpen
   */
  function openEntityDashboard(id: number) {
    entityDashboardId.value = id
    entityDashboardOpen.value = true
  }

  /**
   * 关闭实体仪表盘弹窗
   *
   * @returns 无返回值；副作用为置 entityDashboardOpen 为 false 并清空 entityDashboardId
   */
  function closeEntityDashboard() {
    entityDashboardOpen.value = false
    entityDashboardId.value = null
  }

  /**
   * 在「文章阅读」与「实体关系图」之间来回切换主屏内容
   *
   * 关系图的两个入口（「···更多」菜单、`D` 键）共用本方法，避免两处
   * 各写一遍三元判断而漂移；语义与快捷键一致。
   *
   * @returns 无返回值；副作用为翻转 mainView
   */
  function toggleGraphView() {
    mainView.value = mainView.value === 'graph' ? 'articles' : 'graph'
  }

  /**
   * 在「文章阅读」与「智能推荐流」之间来回切换主屏内容
   *
   * 推荐流的两个入口（「···更多」菜单、`T` 键）共用本方法，与 `toggleGraphView`
   * 对称，避免两处各写一遍三元判断而漂移；语义与快捷键一致。
   *
   * @returns 无返回值；副作用为翻转 mainView（仅在 articles/recommend 之间）
   */
  function toggleRecommendView() {
    mainView.value = mainView.value === 'recommend' ? 'articles' : 'recommend'
  }

  /**
   * 在「复盘页」与「文章阅读」之间切换主屏内容
   *
   * # 为什么不复用上面两个的写法
   * `toggleGraphView` / `toggleRecommendView` 是"二元 toggle"：不在自己那一支时
   * 一律落到 `articles`。对它们没问题（图/推荐都是"看一眼就走"），但复盘页有会话状态，
   * 从关系图或推荐流按 `W` 应当**直接进复盘**，而不是先绕回文章栏再进——
   * 绕一下会让用户看到一次多余的画面闪动，且"我明明在图上按的 W"这个预期落空。
   *
   * 所以这里写"真 toggle"：在复盘就回文章，不在复盘就进复盘。
   *
   * @returns 无返回值；副作用为翻转 mainView（review ↔ articles，其余情况进 review）
   */
  function toggleReviewView() {
    mainView.value = mainView.value === 'review' ? 'articles' : 'review'
  }

  /**
   * 切换专注模式
   *
   * 用于正文区域的专注按钮点击：在"正常 / 专注"两种布局间来回切换。
   *
   * @returns 无返回值；副作用为翻转 focusMode
   */
  function toggleFocusMode() {
    focusMode.value = !focusMode.value
  }

  /**
   * 强制设置专注模式
   *
   * 用于全局快捷键（如 Esc 退出专注模式）等需要明确置位的场景。
   *
   * @param value - 目标状态：true 进入专注，false 退出专注
   * @returns 无返回值；副作用为覆盖 focusMode
   */
  function setFocusMode(value: boolean) {
    focusMode.value = value
  }

  /* ─── 三栏列宽（持久化到 localStorage，对齐 Folo 的 feedColWidth / entryColWidth）───
     订阅栏与文章列表栏的宽度可由分隔条拖拽调整，会话间保持；正文栏始终 flex:1 自适应。
     阅读参考栏（正文右侧）的宽度同样可拖，但它不参与三栏的宽度分配（浮在正文之上、
     正文用 padding 让位），因此单独一个键，上下限见本文件顶部的 RAIL_W_*。
     这类纯布局偏好不属于业务数据，故仅存 localStorage，不入 SQLite settings 表。 */
  const FEED_W_KEY = 'readflow:feedColWidth'
  const ARTICLE_W_KEY = 'readflow:articleColWidth'
  const RAIL_W_KEY = 'readflow:railWidth'

  /**
   * 读取并夹紧持久化的列宽
   *
   * localStorage 里可能存着旧版本写入的越界值（上限从 460/620 收紧到 340/560 之前
   * 用户拖过 500 的订阅栏）。夹紧后不回写：用户没再拖就不该悄悄改动他的存储，
   * 下次拖拽自然落盘。
   *
   * @param key - localStorage 键
   * @param fallback - 缺失或非法时的默认值
   * @param min - 下限
   * @param max - 上限
   * @returns 落在 [min, max] 内的宽度
   */
  function readColWidth(key: string, fallback: number, min: number, max: number): number {
    const raw = Number(localStorage.getItem(key))
    if (!Number.isFinite(raw) || raw <= 0) return fallback
    return Math.min(max, Math.max(min, raw))
  }

  /** 订阅栏（左列）宽度，默认 260px */
  const feedColWidth = ref(readColWidth(FEED_W_KEY, FEED_W_DEFAULT, FEED_W_MIN, FEED_W_MAX))
  /** 文章列表栏（中列）宽度，默认 360px */
  const articleColWidth = ref(
    readColWidth(ARTICLE_W_KEY, ARTICLE_W_DEFAULT, ARTICLE_W_MIN, ARTICLE_W_MAX),
  )
  /** 阅读参考栏宽度，默认 300px */
  const railWidth = ref(readColWidth(RAIL_W_KEY, RAIL_W_DEFAULT, RAIL_W_MIN, RAIL_W_MAX))

  /** 设置并持久化订阅栏宽度，拖拽分隔条时实时调用 */
  function setFeedColWidth(w: number) {
    feedColWidth.value = w
    localStorage.setItem(FEED_W_KEY, String(w))
  }
  /** 设置并持久化文章列表栏宽度，拖拽分隔条时实时调用 */
  function setArticleColWidth(w: number) {
    articleColWidth.value = w
    localStorage.setItem(ARTICLE_W_KEY, String(w))
  }
  /** 设置并持久化参考栏宽度，拖拽其左缘分隔条时实时调用 */
  function setRailWidth(w: number) {
    railWidth.value = w
    localStorage.setItem(RAIL_W_KEY, String(w))
  }

  return { focusMode, toggleFocusMode, setFocusMode, mainView, setMainView, space, setSpace, applyStartup, localDateKey, lastReadView, lastWorkView, toggleGraphView, toggleRecommendView, toggleReviewView, entityDashboardOpen, entityDashboardId, openEntityDashboard, closeEntityDashboard, feedColWidth, articleColWidth, railWidth, setFeedColWidth, setArticleColWidth, setRailWidth, libraryTab, annotationArticleId }
})

// 开发期热更新：用新定义重建 Pinia 实例。
// 少了这段，Vite 热更新只重跑本模块，而 pinia 缓存里仍是旧实例的 action 集合，
// 于是新组件调用本轮新增的方法会拿到 undefined，TypeError 被事件处理器吞掉，
// 界面表现是「点了没反应」；生产构建不会进入本分支。
if (import.meta.hot) {
  import.meta.hot.accept(acceptHMRUpdate(useUiStore, import.meta.hot))
}
