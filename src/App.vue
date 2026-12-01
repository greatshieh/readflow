<template>
  <!-- 根容器：专注模式下追加 focus-mode 类隐藏订阅栏与文章列表栏；
       mainView 为 graph 时追加 main-graph 类，隐藏订阅栏（见 styles.css），关系图独占整屏。
       实体仪表盘为弹窗（点实体后弹出），不在此处控制 -->
  <div
    class="app"
    :class="{
      'focus-mode': uiStore.focusMode,
      'main-graph': uiStore.mainView === 'graph',
      'main-workbench': isWorkbenchView
    }"
  >
    <!-- 顶部窗口栏：fixed 定位横跨全宽（含最小化/最大化/关闭、主题切换、设置入口） -->
    <TitleBar />
    <!-- 主体：NavRail（模式导航）| 订阅栏 | 文章列表栏 | 正文栏。
         NavRail 是桌面化改版的一等公民导航：今日 / 研究 / 图谱 / 推荐 / 行情 / 复盘
         都从这里进，不再藏在「···更多」菜单与弹窗后面。 -->
    <div class="app-body" :style="{ '--feed-w': colWidths.feed + 'px', '--article-w': colWidths.article + 'px' }">
      <!-- 最左：模式导航栏（常驻，任何视图下都可见） -->
      <NavRail />
      <!-- 左：订阅栏（FeedPanel，含"全部文章"入口与添加/刷新）；工作台与关系图视图下隐藏 -->
      <FeedPanel />
      <!-- 订阅栏 ↔ 右侧内容区 之间的可拖拽分隔条（对齐 Folo 的 PanelSplitter）；
           关系图视图下订阅栏右侧不再分列，分隔条随之隐藏 -->
      <!-- 订阅栏 ↔ 右侧内容区 之间的可拖拽分隔条（对齐 Folo 的 PanelSplitter）。
           显示条件从"articles 视图"改为"阅读空间"：推荐 / 复盘与订阅同属阅读空间，
           三个子页签的骨架一致（44 | 订阅栏 | 列表或页面 | 正文），分隔条自然也该在。 -->
      <div v-if="uiStore.space === 'read'" class="col-resizer col-resizer--feed" :class="{ active: resizing === 'feed' }" @mousedown="startResize('feed', $event)" @dblclick="resetColWidth('feed')" title="拖拽调整订阅栏宽度，双击复位"></div>
      <!-- 主屏内容：文章阅读（中栏列表 + 右栏正文）之外的全部视图互斥渲染，
           由 uiStore.mainView 驱动，入口见 NavRail（与既有的快捷键 / 菜单入口并行）。
           实体仪表盘为弹窗（点实体后弹出），不在此处渲染。 -->
      <GraphView v-if="uiStore.mainView === 'graph'" />
      <RecommendView v-else-if="uiStore.mainView === 'recommend'" />
      <ReviewView v-else-if="uiStore.mainView === 'review'" />
      <TodayView v-else-if="uiStore.mainView === 'today'" />
      <ResearchView v-else-if="uiStore.mainView === 'research'" />
      <MarketView v-else-if="uiStore.mainView === 'market'" />
      <template v-else>
        <!-- 中：文章列表栏（ArticleColumn，顶部固定操作条：当前源 / 搜索 / 仅未读 / 书签 / 刷新当前源 / 全部已读） -->
        <ArticleColumn />
        <!-- 文章列表栏 ↔ 正文栏 之间的可拖拽分隔条 -->
        <div class="col-resizer" :class="{ active: resizing === 'article' }" @mousedown="startResize('article', $event)" @dblclick="resetColWidth('article')" title="拖拽调整文章列表栏宽度，双击复位"></div>
        <!-- 右：正文栏（ContentColumn，顶部工具条：标记已读未读 / 收藏 / 译文 / 专注 / 导出 / 更多菜单） -->
        <ContentColumn />
      </template>
    </div>
    <!-- 底部状态栏：应用级常驻信息层（全库未读 / 今日新增 / 同步状态 / 快捷键入口）。
         与顶部 TitleBar 分工——顶部管"窗口与当前视图"，底部管"整体状态"。
         它是 .app 这个 flex 列的最后一个子元素，高度由 --sbbar-h 决定，
         .app-body 的 flex:1 会自动让位，无需在两侧硬减像素。 -->
    <StatusBar />
    <!-- 设置模态：由 window 事件 `open-settings` 控制显隐 -->
    <SettingsModal :open="showSettings" @close="showSettings = false" />
    <!-- 快捷键一览：由 `?` 键或命令面板底栏入口唤起，内容来自 utils/shortcuts.ts -->
    <ShortcutsModal :open="showShortcuts" @close="showShortcuts = false" />
    <!-- 命令面板：Ctrl/⌘K 唤起，挂在最外层以覆盖全部界面（含主屏关系图视图） -->
    <CommandPalette />
    <!-- 全局弹窗：confirm / prompt / alert 统一由 GlobalModal 渲染 -->
    <GlobalModal />
    <!-- 实体仪表盘弹窗：点实体后由 uiStore.entityDashboardOpen 控制显隐，叠在研究工作台之上 -->
    <EntityDashboardModal
      :open="uiStore.entityDashboardOpen"
      :entity-id="uiStore.entityDashboardId"
      @close="uiStore.closeEntityDashboard()"
    />
    <!-- 首启引导：首次启动（无 onboarded 标记）时弹出，完成 / 跳过后标记并关闭 -->
    <OnboardingModal :open="showOnboarding" @finish="onOnboardingFinish" />
    <!-- 全局轻提示：可撤销操作（取消订阅）的反悔入口，Teleport 到 body 以盖过弹窗 -->
    <ToastHost />
  </div>
</template>

<script setup lang="ts">
/**
 * 应用根组件
 *
 * # 职责
 * 负责整体"三栏并列"骨架布局，并承担应用级的一次性初始化：
 * - 顶部：TitleBar（自绘窗口栏）；
 * - 主体 `.app-body`：FeedPanel（订阅栏）| ArticleColumn（文章列表栏）| ContentColumn（正文栏），
 *   三列真正并列，各自顶部有独立操作条（对齐 Folo 的 SubscriptionColumn / Timeline / EntryContent）。
 * - 全局：SettingsModal（设置入口，由 TitleBar 齿轮按钮经 `open-settings` 事件唤起）。
 *
 * # 与 Pinia store 的关系
 * - 持有 `useFeedsStore()`，在 mounted 时调用一次 loadFeeds() 完成订阅源首次拉取；
 * - 持有 `useSettingsStore()`，在 mounted 时调用 loadSettings() 把 settings 表全量缓存到内存；
 * - 文章列表与正文数据分别由 ArticleColumn / ContentColumn 各自按需加载，根组件不再预取文章。
 */

import { ref, computed, onMounted, onUnmounted } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { useFeedsStore } from '@/stores/feeds'
import { useArticlesStore } from '@/stores/articles'
import { useSettingsStore } from '@/stores/settings'
import { useUiStore, FEED_W_DEFAULT, ARTICLE_W_DEFAULT, FEED_W_MIN, FEED_W_MAX, ARTICLE_W_MIN, ARTICLE_W_MAX } from '@/stores/ui'
import { useModalStore } from '@/stores/modal'
import { useOriginTrailStore } from '@/stores/originTrail'
import { useToastStore } from '@/stores/toast'
import { useWorkbenchStore } from '@/stores/workbench'
import { applyAppearance } from '@/utils/appearance'
import { anyDialogOpen } from '@/utils/dialogStack'
import { SHORTCUT_KEYS } from '@/utils/shortcuts'
import FeedPanel from './components/FeedPanel.vue'
import StatusBar from './components/StatusBar.vue'
import TitleBar from './components/TitleBar.vue'
import NavRail from './components/NavRail.vue'
import ArticleColumn from './components/ArticleColumn.vue'
import ContentColumn from './components/ContentColumn.vue'
import GraphView from './components/GraphView.vue'
import RecommendView from './components/RecommendView.vue'
import ReviewView from './components/review/ReviewView.vue'
import TodayView from './components/TodayView.vue'
import ResearchView from './components/ResearchView.vue'
import MarketView from './components/MarketView.vue'
import SettingsModal from './components/SettingsModal.vue'
import ShortcutsModal from './components/ShortcutsModal.vue'
import EntityDashboardModal from './components/EntityDashboardModal.vue'
import OnboardingModal from './components/OnboardingModal.vue'
import GlobalModal from './components/GlobalModal.vue'
import ToastHost from './components/ToastHost.vue'
import CommandPalette from './components/CommandPalette.vue'

/** 订阅源 store 实例：供 mounted 触发首次加载 */
const feedsStore = useFeedsStore()
/** 设置 store 实例：供 mounted 预加载，供设置模态与 AI 面板读取 */
const settingsStore = useSettingsStore()
/** UI 状态 store 实例：专注阅读模式开关，用于联动隐藏订阅栏与文章列表栏 */
const uiStore = useUiStore()

/**
 * 当前是否处于"工作台"视图（今日 / 研究 / 行情）
 *
 * 工作台铺满 NavRail 右侧整幅，订阅栏对它们没有意义（待办 / 实体 / 行情
 * 都不依赖当前选中的订阅源），故加 `main-workbench` 类隐藏订阅栏。
 * 复盘与推荐流保留订阅栏（维持既有行为），关系图沿用专有的 main-graph 类。
 */
const isWorkbenchView = computed(
  () =>
    uiStore.mainView === 'today' ||
    uiStore.mainView === 'research' ||
    uiStore.mainView === 'market',
)

/** 今日待办 store 实例：主屏「今天要处理」的数据源与展开状态 */
const workbenchStore = useWorkbenchStore()

// ─── 「今天要处理」的刷新策略 ──────────────────────────────────────────────
//
// 待办是"此刻该做什么"，需要三个时机刷新，缺一不可：
// 1. 首屏（onMounted）——打开就能看见；
// 2. 窗口重新获得焦点——用户切走去查了资料再回来，价格与日程可能已变；
// 3. 定时（5 分钟）——程序常驻前台时也能跟上。
//
// 统一用节流闸 `lastWorkbenchLoadAt`：三处都可能同时触发，
// 没有闸门时一次切换窗口会连打三发同样的查询。

/** 上次实际加载时刻（毫秒）；0 = 从未加载 */
let lastWorkbenchLoadAt = 0
/** 最小加载间隔（毫秒）：任一触发早于此值则跳过 */
const WORKBENCH_MIN_INTERVAL = 30_000
/** 定时刷新间隔（毫秒） */
const WORKBENCH_TIMER_INTERVAL = 5 * 60_000
/** 定时器句柄（卸载时清理） */
let workbenchTimer: number | undefined

/**
 * 按节流规则加载一次待办
 *
 * @param force - 为 true 时忽略节流（首屏用）
 */
function refreshWorkbench(force = false) {
  const now = Date.now()
  if (!force && now - lastWorkbenchLoadAt < WORKBENCH_MIN_INTERVAL) return
  lastWorkbenchLoadAt = now
  void workbenchStore.load()
}

/** 窗口重新聚焦时刷新（标签页/Tauri 窗口都走 visibilitychange + focus 两条） */
function onWindowFocus() {
  refreshWorkbench()
}

/** 启动定时刷新与焦点监听 */
function startWorkbenchRefresh() {
  window.addEventListener('focus', onWindowFocus)
  workbenchTimer = window.setInterval(onWindowFocus, WORKBENCH_TIMER_INTERVAL)
}

/** 停止定时刷新并移除监听（卸载时调用，避免泄漏） */
function stopWorkbenchRefresh() {
  window.removeEventListener('focus', onWindowFocus)
  if (workbenchTimer !== undefined) {
    window.clearInterval(workbenchTimer)
    workbenchTimer = undefined
  }
}
/**
 * 文章 store 实例：全局快捷键要操作文章列表与选中文章
 *
 * 此前该文件直接引用了未声明的 `articlesStore`（既没 import 也没实例化），
 * 按任一快捷键都会抛 ReferenceError，快捷键实际处于完全不可用状态。
 */
const articlesStore = useArticlesStore()
/** 全局弹窗 store 实例：快捷键需要判断当前是否有弹窗抢占交互 */
const modalStore = useModalStore()
/**
 * 来源 store 实例：`Alt+←` / `Cmd+[` 要读来源快照判断能否"回到刚才那个来源"
 *
 * 只读 `current`、只调 `back()`——返回成败的判定在弹窗那边，这里不碰。
 * 生成期等临时故障由 `back()` 以 `{ ok: false, kind: 'transient' }` 回来，
 * 这里负责给一次 toast（与栏上按钮点了同一条反馈）。
 */
const originTrail = useOriginTrailStore()
/** toast：只为"返回暂时不行"这类需要解释的失败 */
const toast = useToastStore()

/** 设置模态显隐状态，由 `open-settings` 窗口事件置为 true */
const showSettings = ref(false)
/** 快捷键一览模态显隐状态，由 `?` 键或命令面板底栏入口置为 true */
const showShortcuts = ref(false)
/** 首启引导显隐状态：首次启动（settings 表无 `onboarded` 标记）时由 mounted 置为 true */
const showOnboarding = ref(false)

/**
 * 打开设置模态的回调（绑定到 window 的 `open-settings` 事件，由 TitleBar 齿轮按钮派发）
 * @returns 无返回值；副作用为把 showSettings 置为 true
 */
function handleOpenSettings() {
  showSettings.value = true
}

/**
 * 打开研究工作台的回调（绑定到 window 的 `open-research` 事件）
 *
 * 派发方：今日待办（TodayBar）、命令面板、首启引导、来源回跳（originTrail）、
 * 报告待开（reportPeriod）、论点跳转（thesisJump）。
 * 桌面化改版后研究工作台是主屏一等视图（NavRail「研究」），本回调把全部
 * 事件入口统一落到全屏视图，不再弹出模态弹窗——同一工作台只保留一种形态。
 *
 * # 返回凭据为什么仍然成立
 * originTrail 的返回凭据由 ResearchWorkbench 在变为可见时消费；
 * 全屏视图经 v-if 挂载，挂载即触发 active watch（immediate），
 * 与旧弹窗打开时的消费时机等价。
 *
 * @returns 无返回值；副作用为把主屏切到 research 视图
 */
function handleOpenResearch() {
  uiStore.setMainView('research')
}

/**
 * 打开快捷键一览模态的回调（由命令面板底栏入口经 `open-shortcuts` 事件派发）
 *
 * 与 `?` 键是同一件事的两个入口：键盘入口快但难发现，命令面板入口可被点到。
 *
 * @returns 无返回值；副作用为把 showShortcuts 置为 true
 */
function handleOpenShortcuts() {
  showShortcuts.value = true
}

/**
 * 首启引导结束的回调（完成 / 跳过 / Esc / 点遮罩统一经 OnboardingModal 的 finish 事件）
 *
 * 写入 `onboarded=1` 标记避免下次启动再弹；`getSetting` 拿到的是字符串，与 `=== undefined`
 * 比较即可判断"从未设置过"。
 *
 * @returns 无返回值；副作用为写入设置项并隐藏引导弹窗
 */
async function onOnboardingFinish(): Promise<void> {
  await settingsStore.setSetting('onboarded', '1').catch((e) => console.error('写入引导标记失败:', e))
  showOnboarding.value = false
}

/**
 * 打开实体仪表盘的回调（由实体列表项 / 时间线分组头 / 关系图节点详情卡派发
 * `open-entity-dashboard` 事件，detail 携带 entityId）
 *
 * 以弹窗形态承载——调用 uiStore.openEntityDashboard 打开仪表盘弹窗
 * （区别于关系图的全屏视图），由 store 维护 entityDashboardOpen 与 entityDashboardId。
 *
 * @param e - 自定义事件，detail 为 `{ entityId: number }`
 * @returns 无返回值；副作用为调用 uiStore.openEntityDashboard(id)
 */
function handleOpenEntityDashboard(e: Event) {
  const detail = (e as CustomEvent<{ entityId: number }>).detail
  if (typeof detail?.entityId !== 'number') return
  uiStore.openEntityDashboard(detail.entityId)
}

/**
 * 派发「打开添加订阅弹窗」意图
 *
 * 弹窗本体挂在 `FeedPanel` 里、由它的局部状态 `showAdd` 控制，本组件够不着。
 * 走 window 事件而非把开关提升到 store：与既有的 `open-settings`（TitleBar 派发、
 * 本组件接收）完全同构，只是这里方向反过来。一个瞬时开关进全局 store 语义偏重。
 *
 * @returns 无返回值；副作用为派发 `open-add-feed` 事件
 */
function openAddFeed() {
  window.dispatchEvent(new CustomEvent('open-add-feed'))
}

/**
 * 加载更多文章（按当前列表长度继续向后取）
 *
 * @returns 无返回值
 */
function loadMoreArticles() {
  void articlesStore.loadArticles(
    feedsStore.selectedFeed?.id ?? null,
    20,
    articlesStore.articles.length
  )
}

/**
 * 回到列表顶部并重新加载第一页
 *
 * @returns 无返回值
 */
function reloadArticlesFromTop() {
  void articlesStore.loadArticles(feedsStore.selectedFeed?.id ?? null, 20, 0)
}

/**
 * 在系统浏览器中打开当前文章的原文
 *
 * @returns 无返回值；未选中文章时静默
 */
function openInBrowser() {
  const a = articlesStore.selectedArticle
  if (a) void invoke('open_external', { url: a.link })
}

/**
 * 把当前文章导出到 Obsidian
 *
 * @returns 无返回值；未选中文章时静默
 */
function exportToObsidian() {
  const a = articlesStore.selectedArticle
  if (a) void invoke('article_export_obsidian', { articleId: a.id })
}

/**
 * 切换当前文章的收藏状态
 *
 * @returns 无返回值；未选中文章时静默
 */
function toggleBookmarkCurrent() {
  const a = articlesStore.selectedArticle
  if (a) void articlesStore.toggleBookmark(a.id)
}

/**
 * 标记当前范围全部已读
 *
 * @returns 无返回值
 */
function markAllReadCurrent() {
  void articlesStore.markAllRead(feedsStore.selectedFeed?.id ?? null)
}

/**
 * 聚焦文章列表顶部的搜索框
 *
 * 选择器 `.tb-search input` 由 ArticleListToolbar 提供并被注释锁定，不可改名。
 *
 * @returns 无返回值
 */
function focusSearchBox() {
  document.querySelector<HTMLInputElement>('.tb-search input')?.focus()
}

/** 切换书签视图（`b` 的对称动作见 toggleUnreadView） */
function toggleBookmarkedView() {
  articlesStore.setViewFilter(
    articlesStore.viewFilter === 'bookmarked' ? 'all' : 'bookmarked'
  )
}

/** 切换未读视图（ViewFilter 现含 'unread'，与书签视图同为正反开关） */
function toggleUnreadView() {
  articlesStore.setViewFilter(articlesStore.viewFilter === 'unread' ? 'all' : 'unread')
}

/**
 * 回到全部文章视图
 *
 * 直接置空选中态即可：store 内部对 `selectedFeed` 的读写本就是 ref 语义。
 *
 * @returns 无返回值
 */
function gotoAllArticles() {
  // 回到全部文章时同步退出关系图 / 仪表盘全屏视图，否则会停在「全屏视图 + 旧列表」的错位态
  uiStore.setMainView('articles')
  feedsStore.selectedFeed = null
  void articlesStore.loadArticles(null, 20, 0)
}

/**
 * 跳到第 N 个订阅源（数字键 1–9）
 *
 * 序号按 `feedsStore.feeds` 的原始顺序，不做本地重排——它也是 store 的权威顺序。
 *
 * @param n - 1 起的序号
 * @returns 无返回值；越界时静默
 */
function selectFeedByIndex(n: number) {
  const target = feedsStore.feeds[n - 1]
  if (!target) return
  feedsStore.selectFeed(target)
}

/**
 * 把选中文章在列表里移动若干格（n / p 键）
 *
 * # 为什么走 displayArticles
 * 视图可能处在未读 / 书签 / 搜索过滤下，`articles` 是未经筛选的原始列表，
 * 在其中前后移动会让跳出来的文章与用户看到的列表不一致。
 *
 * # 边界策略
 * - 向上越界、向下且确无更多时**静默**，不循环回另一端——循环会导致连续按 n
 *   绕回第一篇重复标记，属于误读；
 * - 向下走到当前列表末尾但 `hasMore` 为真时先加载更多，加载成功再前进一格。
 *
 * # 已读标记无需本函数关心
 * `selectArticle` 内部已组合了 markAsRead，移动即自动落已读。
 *
 * @param delta - 位移：1 向下，-1 向上
 * @returns 无返回值
 */
async function moveSelection(delta: number) {
  const before = articlesStore.displayArticles
  if (before.length === 0) return

  const id = articlesStore.selectedArticle?.id
  const i = id === undefined ? -1 : before.findIndex((a) => a.id === id)

  if (delta < 0) {
    // 未选中任何文章时按 p 无处可去；已在首篇同样静默
    if (i <= 0) return
    await articlesStore.selectArticle(before[i - 1].id)
    return
  }

  if (i < 0) {
    // 还没选中：跳到当前列表的第一篇
    await articlesStore.selectArticle(before[0].id)
    return
  }
  if (i + 1 < before.length) {
    await articlesStore.selectArticle(before[i + 1].id)
    return
  }

  // 已在末尾：还有更多就先加载。加载后新列表的前半段仍是原来那些，
  // 故直接取新列表的第 before.length 项即原来末位的下一篇。
  if (!articlesStore.hasMore) return
  await articlesStore.loadMoreArticles(feedsStore.selectedFeed?.id ?? null)
  const grown = articlesStore.displayArticles
  if (grown.length > before.length) {
    await articlesStore.selectArticle(grown[before.length].id)
  }
}

/**
 * 快捷键动作注册表
 *
 * 键为单个字符，与 `KeyboardEvent.key.toLowerCase()` 对齐；值为对应动作。
 *
 * # 数字键为何在下方循环注入
 * 1–9 是同一个动作的九个变体，逐个手写既冗余也容易漏掉某个数字。
 *
 * # 与 utils/shortcuts.ts 的分工
 * 拦截集合取自那里的元数据而非本表的键：元数据是用户可见的"说明"，
 * 漏登元数据只会得到"按了没反应"这种**可见**的失败；反过来若以本表为准，
 * 漏登就会变成"能触发却不见说明"的隐形漂移。
 *
 * @see {@link file://./utils/shortcuts.ts} 展示用的键位说明
 */
const ACTIONS: Record<string, () => void> = {
  // ---- 订阅 ----
  o: openAddFeed,
  r: () => void feedsStore.refreshFeeds(),
  // ---- 文章 ----
  n: () => void moveSelection(1),
  p: () => void moveSelection(-1),
  j: loadMoreArticles,
  k: reloadArticlesFromTop,
  v: openInBrowser,
  e: exportToObsidian,
  s: toggleBookmarkCurrent,
  m: markAllReadCurrent,
  // ---- 视图 ----
  '/': focusSearchBox,
  b: toggleBookmarkedView,
  u: toggleUnreadView,
  g: gotoAllArticles,
  f: () => uiStore.toggleFocusMode(),
  d: () => uiStore.toggleGraphView(),
  t: () => uiStore.toggleRecommendView(),
  w: () => uiStore.toggleReviewView(),
  // ---- 应用 ----
  ',': () => {
    showSettings.value = true
  },
  '?': () => {
    showShortcuts.value = true
  },
}
// 数字键 1–9：跳到第 N 个订阅源
for (let n = 1; n <= 9; n += 1) {
  ACTIONS[String(n)] = () => selectFeedByIndex(n)
}

/**
 * 是否为「回到刚才读的报告」的组合键
 *
 * `Alt+←`（Win/Linux）与 `Cmd+[`（macOS）是同一次"后退"在两个平台上的写法。
 * 只认这两个，且要求另一个修饰键不同时按下——避免把 `Ctrl+Alt+←`（某些输入法/
 * 窗口管理器的组合）也吃进来。
 *
 * @param e - 键盘事件
 * @returns 命中时 true
 */
function isBackToReportKey(e: KeyboardEvent): boolean {
  if (e.key === 'ArrowLeft' && e.altKey && !e.metaKey && !e.ctrlKey) return true
  if (e.key === '[' && e.metaKey && !e.altKey && !e.ctrlKey) return true
  return false
}

/**
 * 事件目标是否为文本输入类元素（输入框 / 文本域 / contenteditable）
 *
 * @param target - 键盘事件的目标
 * @returns 是文本输入目标时 true
 */
function isTextEntryTarget(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null
  const tag = el?.tagName
  return tag === 'INPUT' || tag === 'TEXTAREA' || el?.isContentEditable === true
}

/**
 * 回到来源（正文栏「上下文栏」的键盘等价物）
 *
 * # 为什么单独判定、不进 `SHORTCUTS` 表
 * 那张表按 `KeyboardEvent.key` 逐字比较，`Alt+←` 的 `key` 是 `ArrowLeft`。
 * 一旦进表，主屏任何位置的 `←`（包括输入框里向左移光标）都会被 `preventDefault`
 * 吞掉——所以必须在下面 `if (e.metaKey || e.ctrlKey || e.altKey) return` **之前**处理。
 *
 * # 触发条件（须全部满足）
 * 1. 主屏在文章视图 —— 其他视图下正文栏本身不渲染，栏不可见；
 * 2. 有来源记录且未失效 —— 失效态没有可回的目标；
 * 3. 焦点不在输入类元素里 —— 与单字母快捷键同一条规矩；
 * 4. 没有弹窗打开 —— 与鼠标路径等价：栏被弹窗盖住时点不到，"看不见的入口不该响应"。
 *
 * # 返回是异步的
 * `back()` 要读一次 store（是否需要临时阻塞）再派发打开意图。这里不 await：
 * 键盘处理必须同步返回 `true`（调用方据此 `preventDefault` 与提前 return），
 * 失败原因在 then 里 toast。
 *
 * @param e - 键盘事件
 * @returns 命中并已处理时 true（调用方据此提前返回）
 */
function handleBackToOrigin(e: KeyboardEvent): boolean {
  if (!isBackToReportKey(e)) return false
  if (uiStore.mainView !== 'articles') return false
  const origin = originTrail.current
  if (!origin || origin.stale !== null) return false
  if (isTextEntryTarget(e.target)) return false
  if (anyDialogOpen.value || modalStore.activeModal) return false
  // 仅对真正接管的组合键阻止默认行为（Alt+← 在部分平台上等同"后退"）
  e.preventDefault()
  void originTrail.back().then(result => {
    if (!result.ok && result.kind === 'transient') toast.show(result.message)
  })
  return true
}

/**
 * 全局键盘快捷键处理
 *
 * # 响应条件（须全部满足）
 * 1. 未按下 Ctrl / Cmd / Alt —— 组合键一律留给系统与浏览器；
 * 2. 未按下 Shift（除 `?` 外）—— 否则 Shift+N 会被整体 `toLowerCase` 折成 `n` 而误触发；
 * 3. 事件目标不是输入类元素（input / textarea / contenteditable）—— 避免打字被当成命令；
 * 4. 没有弹窗打开 —— 否则弹窗里按 `m` 会在用户看不见列表的情况下触发"全部已读"。
 *
 * Esc 退出专注模式的判断放在最前，因为它不涉及修饰键冲突，且应当在任何情况下可用。
 * `Alt+←` / `Cmd+[`（回到来源）紧随其后、**在组合键放行之前**判定，
 * 理由见 {@link handleBackToOrigin}。
 *
 * # 弹窗判定为何读全局计数
 * `anyDialogOpen`（`utils/dialogStack`）由所有 `BaseModal` 弹窗在开合时登记，计数器
 * 覆盖了 RulesModal / DigestModal / ResearchModal / SettingsModal / FeedManageModal
 * 以及 `GlobalModal`（confirm / prompt / alert，BaseModal 的 `global` 变体）等全部模态弹窗；
 * `modalStore.activeModal` 与计数条件并列判断，作为语义上更直接的"全局确认框开着"表达。
 *
 * # 为何不再用 switch
 * 键位增至 20 个后 switch 会膨胀到 60 行以上。改为「守卫 + 查表」后本函数只负责
 * "该不该响应"，具体做什么由 `ACTIONS` 决定，新增键位是加一行而非加一个分支。
 *
 * @param e - 键盘事件
 * @returns 无返回值；命中接管范围内的按键时阻止默认行为并执行对应动作
 */
function handleKeydown(e: KeyboardEvent) {
  // Esc 退出全屏视图放在最前：不涉及修饰键冲突，且应当在任何情况下可用。
  // 优先级：专注模式 > 关系图 / 推荐流 / 复盘页（任何非文章视图） > 否则交给后续逻辑（弹窗自行处理 Esc）。
  // mainView 非 articles 即视为"需要退出的视图"，统一回到 articles。
  //
  // ⚠ 对复盘页来说，"退出视图"**不等于"结束会话"**：复盘是有进行状态的（见 PRD-05 §4.1），
  // Esc 只把人带离页面，会话数据必须留在 store 里，下次按 W 回来还能接着看。
  // 所以这里只 setMainView，**不要**顺手清任何复盘状态——那会把"按 Esc 看一眼别处"
  // 变成"这次复盘作废"。
  if (e.key === 'Escape') {
    if (uiStore.focusMode) {
      uiStore.setFocusMode(false)
      return
    }
    if (uiStore.mainView !== 'articles') {
      uiStore.setMainView('articles')
      return
    }
  }
  // 回到来源（Alt+← / Cmd+[）：必须在下面「组合键直接放行」之前判定，
  // 否则会先被那条 `return` 放行掉（理由见 handleBackToOrigin 的注释）
  if (handleBackToOrigin(e)) return
  // 组合键直接放行（不拦截、也不阻止默认行为）
  if (e.metaKey || e.ctrlKey || e.altKey) return

  const key = e.key.toLowerCase()

  // Shift + 字母 / 数字同样放行：不带这条，Shift+N 会被上面的 toLowerCase 折成 'n'
  // 从而穿透守卫。'?' 是唯一例外——绝大多数键盘布局只能靠 Shift 打出它。
  if (e.shiftKey && key !== '?') return

  // 输入框 / 文本框内不响应快捷键，避免冲突
  if (isTextEntryTarget(e.target)) return
  // 弹窗打开时不响应：避免误触"全部已读"这类不可逆操作
  if (anyDialogOpen.value || modalStore.activeModal) return

  if (!SHORTCUT_KEYS.has(key)) return
  const action = ACTIONS[key]
  if (!action) return
  // 仅对真正接管的按键阻止默认行为（如 Firefox 下 "/" 是快速查找）
  e.preventDefault()
  action()
}

/**
 * 应用挂载后加载订阅源与设置
 * @returns 无返回值（Promise 在两路加载完成后 resolve）
 * @副作用 触发 feedsStore.loadFeeds() 与 settingsStore.loadSettings()、回填图标、应用外观
 */
/* ─── 分栏宽度：偏好值 vs 有效值 ────────────────────────────────────────────
   拖拽写入的是"用户偏好"，但偏好不能无条件执行：窗口收到 1100 时，260 + 360
   仍会硬占 620，正文栏只剩 460 出头，一行不足 30 个汉字，且再窄一点就抖动。
   所以这里把偏好值过一道「可用空间」约束，得出一组有效宽度交给 CSS。

   压缩顺序是有意为之：先压订阅栏（导航面，宽一点窄一点都能用），
   压到下限再压列表栏；正文的可用宽度是这次压缩里的硬底线，排在两者之后。 */
/** 导航栏宽度（px）：与 NavRail.vue 的 width 保持一致，作为可用空间的扣减项 */
const NAV_RAIL_W = 44
/** 正文栏最小可用宽度（px）：再窄就只剩 30 字/行，属于"能显示但没法读" */
const CONTENT_MIN_W = 460
/** 单条分隔条占位（px） */
const SPLITTER_W = 2

/** 视口宽度（px）：仅用于分栏约束，不参与其他布局计算 */
const viewportW = ref(window.innerWidth)

/** 窗口尺寸变化时同步视口宽度（听 resize 而非 ResizeObserver：这里只关心窗口级变化） */
function onViewportResize() {
  viewportW.value = window.innerWidth
}

/**
 * 两栏的有效宽度
 *
 * @returns `{ feed, article }`，单位 px，均已落在各自 min/max 区间内，
 *          且在窗口过窄时按「先订阅栏、后列表栏」的顺序让位
 */
const colWidths = computed(() => {
  // clamp 偏好值：localStorage 里可能存着旧版本的越界值（早期无上下限时可拖到 600+）
  let feed = Math.min(FEED_W_MAX, Math.max(FEED_W_MIN, uiStore.feedColWidth))
  let article = Math.min(ARTICLE_W_MAX, Math.max(ARTICLE_W_MIN, uiStore.articleColWidth))
  const available = viewportW.value - NAV_RAIL_W - CONTENT_MIN_W - SPLITTER_W * 2
  const over = feed + article - available
  if (over > 0) {
    const feedCut = Math.min(over, feed - FEED_W_MIN)
    feed -= feedCut
    article -= Math.min(over - feedCut, article - ARTICLE_W_MIN)
  }
  return { feed, article }
})

/**
 * 当前正在拖拽的列分隔条标识，用于高亮激活态（'feed' | 'article' | null）
 */
const resizing = ref<null | 'feed' | 'article'>(null)
/**
 * 拖拽起始信息
 *
 * `zoom` 是拖拽开始瞬间 `.app` 的 CSS zoom 系数（「界面字体大小」设置驱动）：
 * clientX 增量按视觉像素计，而列宽是未缩放的布局像素，二者相差 zoom 倍，
 * 必须在拖拽开始时快照一次（拖拽中途缩放不会变，逐帧 getComputedStyle 纯浪费）。
 */
let resizeStart: {
  key: 'feed' | 'article'
  startX: number
  startW: number
  zoom: number
} | null = null

/**
 * 按下分隔条开始拖拽：记录起始位置并挂载全局鼠标监听
 * @param key - 被调整宽度的栏：'feed' = 订阅栏，'article' = 文章列表栏
 * @param e - 鼠标按下事件
 */
function startResize(key: 'feed' | 'article', e: MouseEvent) {
  // preventDefault：阻断 WebView 在拖拽起点触发的原生文本选择，避免光标闪变成 I-beam
  e.preventDefault()
  const appEl = document.querySelector('.app')
  resizeStart = {
    key,
    startX: e.clientX,
    startW: key === 'feed' ? uiStore.feedColWidth : uiStore.articleColWidth,
    zoom: Number(appEl ? getComputedStyle(appEl).zoom : 1) || 1,
  }
  resizing.value = key
  document.body.style.cursor = 'col-resize'
  document.body.style.userSelect = 'none'
  window.addEventListener('mousemove', onResizeMove)
  window.addEventListener('mouseup', onResizeEnd)
}

/**
 * 拖拽过程中实时计算新列宽并写入 store（带最小/最大约束，避免栏过窄或过宽）
 * @param e - 鼠标移动事件
 */
function onResizeMove(e: MouseEvent) {
  if (!resizeStart) return
  // clientX 是视觉像素，除以 zoom 换算回布局像素（zoom=1 时为恒等变换）
  const delta = (e.clientX - resizeStart.startX) / resizeStart.zoom
  // 上下限与 ui store 的导出常量同一份：拖拽边界改在这里、约束改在别处，
  // 会出现"拖到 400 却显示 340"这种说不清的错位
  const min = resizeStart.key === 'feed' ? FEED_W_MIN : ARTICLE_W_MIN
  const max = resizeStart.key === 'feed' ? FEED_W_MAX : ARTICLE_W_MAX
  const w = Math.min(max, Math.max(min, resizeStart.startW + delta))
  if (resizeStart.key === 'feed') uiStore.setFeedColWidth(w)
  else uiStore.setArticleColWidth(w)
}

/** 拖拽结束：卸载全局监听并恢复光标与文本选择，落定最终列宽 */
function onResizeEnd() {
  resizeStart = null
  resizing.value = null
  document.body.style.cursor = ''
  document.body.style.userSelect = ''
  window.removeEventListener('mousemove', onResizeMove)
  window.removeEventListener('mouseup', onResizeEnd)
}

/**
 * 双击分隔条复位列宽到默认值
 *
 * 拖拽只有单向动作没有回退路径：把栏拖窄之后想还原，只能靠手感拖回原位。
 * 双击复位是这类分隔条的通行的第二操作，成本一行，省掉"差 3px 反复微调"。
 *
 * @param key - 'feed' = 订阅栏，'article' = 文章列表栏
 */
function resetColWidth(key: 'feed' | 'article') {
  if (key === 'feed') uiStore.setFeedColWidth(FEED_W_DEFAULT)
  else uiStore.setArticleColWidth(ARTICLE_W_DEFAULT)
}

onMounted(async () => {
  window.addEventListener('open-settings', handleOpenSettings)
  window.addEventListener('open-research', handleOpenResearch)
  window.addEventListener('open-shortcuts', handleOpenShortcuts)
  window.addEventListener('open-entity-dashboard', handleOpenEntityDashboard)
  window.addEventListener('keydown', handleKeydown)
  window.addEventListener('resize', onViewportResize)
  // 回填存量订阅源的图标（站点 favicon 兜底，仅补空值）：必须在 loadFeeds 之前执行
  await invoke('feeds_backfill_icons').catch((e) => console.error('回填订阅源图标失败:', e))
  await feedsStore.loadFeeds()
  await settingsStore.loadSettings().catch((e) => console.error('加载设置失败:', e))
  // 首启引导：settings 表无 `onboarded` 标记即视为首次启动（含老用户升级场景，仅弹一次）
  if (settingsStore.getSetting('onboarded') === undefined) showOnboarding.value = true
  // 统一应用外观设置（主题 / 界面字号 / 阅读字号）
  applyAppearance(settingsStore)
  // 「今天要处理」：不 await，加载失败也不影响主流程（store 内部吞错并保留上次结果）
  refreshWorkbench(true)
  startWorkbenchRefresh()
})

/** 组件卸载时移除全局事件监听，避免泄漏 */
onUnmounted(() => {
  stopWorkbenchRefresh()
  window.removeEventListener('open-settings', handleOpenSettings)
  window.removeEventListener('open-research', handleOpenResearch)
  window.removeEventListener('open-shortcuts', handleOpenShortcuts)
  window.removeEventListener('open-entity-dashboard', handleOpenEntityDashboard)
  window.removeEventListener('keydown', handleKeydown)
  window.removeEventListener('resize', onViewportResize)
})
</script>
