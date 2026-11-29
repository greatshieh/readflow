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
import { ref } from 'vue'

/**
 * 主屏视图标识
 *
 * 独立导出而不是内联在 `ref<>` 里：`App.vue` 的渲染分支、`setMainView` 的形参、
 * 快捷键动作都要用同一份联合类型。内联的写法会出现"改了 ref 忘了改形参"的漏改，
 * 而 TS 只在实参处报错、不在定义处提醒。新增视图时这里是唯一真源。
 *
 * 桌面化改版（左侧 NavRail 导航）后新增三个工作台视图：
 * - `today` 今日待办（复用 TodayOverview / TodayBar，全宽页面承载）
 * - `research` 研究工作台（ResearchWorkbench 的全屏形态，弹窗形态保留给 FAB）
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
     这类纯布局偏好不属于业务数据，故仅存 localStorage，不入 SQLite settings 表。 */
  const FEED_W_KEY = 'readflow:feedColWidth'
  const ARTICLE_W_KEY = 'readflow:articleColWidth'
  /** 订阅栏（左列）宽度，默认 260px */
  const feedColWidth = ref(Number(localStorage.getItem(FEED_W_KEY)) || 260)
  /** 文章列表栏（中列）宽度，默认 360px */
  const articleColWidth = ref(Number(localStorage.getItem(ARTICLE_W_KEY)) || 360)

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

  return { focusMode, toggleFocusMode, setFocusMode, mainView, setMainView, toggleGraphView, toggleRecommendView, toggleReviewView, entityDashboardOpen, entityDashboardId, openEntityDashboard, closeEntityDashboard, feedColWidth, articleColWidth, setFeedColWidth, setArticleColWidth }
})

// 开发期热更新：用新定义重建 Pinia 实例。
// 少了这段，Vite 热更新只重跑本模块，而 pinia 缓存里仍是旧实例的 action 集合，
// 于是新组件调用本轮新增的方法会拿到 undefined，TypeError 被事件处理器吞掉，
// 界面表现是「点了没反应」；生产构建不会进入本分支。
if (import.meta.hot) {
  import.meta.hot.accept(acceptHMRUpdate(useUiStore, import.meta.hot))
}
