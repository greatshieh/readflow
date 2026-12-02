<template>
  <!-- 标题栏根容器：fixed 定位于窗口顶部，高度由全局 CSS 变量 --tb-h 统一控制。
       该变量同时被 FeedPanel（padding-top）与 ArticleColumn 移动端的 article-list（inset）复用，
       因此改动标题栏高度必须同步调整 --tb-h，否则会出现顶部遮挡。 -->
  <div class="titlebar">
    <!-- 左侧：应用标识区（Logo + 名称），仅做品牌展示。
         Logo 从 24 收到 20：状态条要放一排数据，品牌区必须先让出宽度 -->
    <div class="titlebar-app">
      <AppLogo :size="20" />
      <span class="titlebar-name">ReadFlow</span>
    </div>
    <span class="tb-sep" aria-hidden="true"></span>
    <!-- 当前视图名：紧跟在品牌区之后，作为"状态行"的第一段。
         设置 pointer-events:none 是为了让该区域不拦截鼠标事件，
         从而保留"拖动标题栏移动窗口"的原生窗口行为。 -->
    <!-- 当前空间 + 空间内二级视图：导航栏收缩到三个空间之后，这里是唯一的位置指示。
         放在标题栏而不是列表栏顶部，是因为列表栏本身会随子视图变化
         （订阅是列表、复盘是整幅页面），只有标题栏在任何子视图下都在同一个位置。
         切换页签时骨架不动——这正是把七项导航收敛成三个空间的收益。 -->
    <div class="tb-space">
      <!-- 空间名只在「没有二级页签」时出现（即图谱）。
           阅读 / 工作台两个空间里，页签本身就是空间的内容清单（订阅·推荐·复盘），
           再在前面补一个"阅读"，标题栏前 300px 会挤着 ReadFlow / 阅读 / 订阅 三个
           近义标签。空间归属由 NavRail 的激活态承担，这里只表达"空间内的哪一个"。 -->
      <span v-if="!subTabs.length" class="tb-space-name">{{ spaceLabel }}</span>
      <nav v-if="subTabs.length" class="tb-tabs" :aria-label="`${spaceLabel}内的视图`">
        <button
          v-for="t in subTabs"
          :key="t.view"
          type="button"
          class="tb-tab"
          :class="{ on: t.view === uiStore.mainView }"
          :aria-current="t.view === uiStore.mainView ? 'page' : undefined"
          @click="uiStore.setMainView(t.view)"
        >
          {{ t.label }}
        </button>
      </nav>
      <!-- 上下文：阅读空间里补一句"在看哪个源"，工作台/图谱不需要（页面标题已自述） -->
      <span v-if="uiStore.space === 'read'" class="tb-context" :title="currentView">
        {{ currentView }}
      </span>
    </div>
    <!-- 数据口径（未读/今日）已迁至底部 StatusBar（2026-12-01）；
         指数 ticker 现驻右侧（与窗口操作区同侧），拉取失败整条隐藏。
         拆分的依据是语义层级：窗口控制与"我在看什么"属于窗口级，留在顶部；
         全库口径的未读/今日、同步状态、快捷键入口属于应用级，收进底栏。
         同一组数字此前在顶栏与列表栏概览各说一遍，本轮去重：
         顶栏不再报数据，列表栏讲的"待读/待处理"是当前筛选范围口径，两者不冲突。 -->
    <div class="titlebar-spacer"></div>
    <!-- 指数 ticker：标题栏右侧的常驻行情条。
         数据来自 market_get_index_ticker（新浪三大 A 股指数，5 分钟一轮）；
         拉取失败 / 无网络时整条隐藏（v-if），标题栏保持安静，不显示占位骨架。
         窄窗口优先级低于页签与操作按钮，1120px 以下收起。 -->
    <div v-if="ticks.length" class="tb-ticker" aria-label="指数行情">
      <span class="tk" v-for="t in ticks" :key="t.name">
        <span class="tk-name">{{ t.name }}</span>
        <span class="tk-price">{{ fmt(t.price) }}</span>
        <span class="tk-chg" :class="t.changePct > 0 ? 'up' : t.changePct < 0 ? 'down' : ''">
          {{ fmtPct(t.changePct) }}
        </span>
      </span>
    </div>
    <!-- 右侧业务操作区：主题切换 / 刷新订阅源 / 打开设置 -->
    <div class="titlebar-actions">
      <button class="tb-btn" @click="toggleTheme" :title="isDark ? '切换浅色主题' : '切换深色主题'">
        <!-- 太阳（当前深色，点击切浅色）/ 月亮（当前浅色，点击切深色）图标 -->
        <svg v-if="isDark" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75">
          <circle cx="12" cy="12" r="4"></circle>
          <line x1="12" y1="2" x2="12" y2="4"></line>
          <line x1="12" y1="20" x2="12" y2="22"></line>
          <line x1="4.93" y1="4.93" x2="6.34" y2="6.34"></line>
          <line x1="17.66" y1="17.66" x2="19.07" y2="19.07"></line>
          <line x1="2" y1="12" x2="4" y2="12"></line>
          <line x1="20" y1="12" x2="22" y2="12"></line>
          <line x1="4.93" y1="19.07" x2="6.34" y2="17.66"></line>
          <line x1="17.66" y1="6.34" x2="19.07" y2="4.93"></line>
        </svg>
        <svg v-else viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75">
          <path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"></path>
        </svg>
      </button>
      <button class="tb-btn" @click="refreshFeeds" title="刷新">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75">
          <polyline points="23 4 23 10 17 10"></polyline>
          <polyline points="1 20 1 14 7 14"></polyline>
          <path d="M3.51 9a9 9 0 0 1 14.85-3.36L23 10M1 14l4.64 4.36A9 9 0 0 0 20.49 15"></path>
        </svg>
      </button>
      <button class="tb-btn" @click="openSettings" title="设置">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75">
          <circle cx="12" cy="12" r="3"></circle>
          <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1 0 2.83 2 2 0 0 1-2.83 0l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-2 2 2 2 0 0 1-2-2v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83 0 2 2 0 0 1 0-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1-2-2 2 2 0 0 1 2-2h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 0-2.83 2 2 0 0 1 2.83 0l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 2-2 2 2 0 0 1 2 2v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 0 2 2 0 0 1 0 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 2 2 2 2 0 0 1-2 2h-.09a1.65 1.65 0 0 0-1.51 1z"></path>
        </svg>
      </button>
    </div>
    <!-- 系统窗口控制区：最小化 / 最大化 / 关闭（自绘按钮，非系统原生标题栏） -->
    <div class="win-controls">
      <button class="win-btn" @click="minimize" title="最小化">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75">
          <line x1="5" y1="12" x2="19" y2="12"></line>
        </svg>
      </button>
      <button class="win-btn" @click="maximize" title="最大化">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75">
          <rect x="5" y="5" width="14" height="14" rx="2" ry="2"></rect>
        </svg>
      </button>
      <button class="win-btn close" @click="closeApp" title="关闭">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75">
          <line x1="18" y1="6" x2="6" y2="18"></line>
          <line x1="6" y1="6" x2="18" y2="18"></line>
        </svg>
      </button>
    </div>
  </div>
</template>

<script setup lang="ts">
/**
 * 窗口标题栏组件
 *
 * # 职责
 * 自绘的窗口标题栏（应用已隐藏系统原生标题栏），承载两部分内容：
 * 1. 品牌标识与当前视图名称的展示；
 * 2. 刷新 / 设置等业务入口，以及最小化 / 最大化 / 关闭三个窗口控制按钮。
 *
 * # 在整体布局中的位置
 * 由 App.vue 渲染在 `.main` 容器内的最顶部，采用 `position: fixed` 覆盖窗口顶栏区域。
 * 高度依赖全局 CSS 变量 `--tb-h`，与 FeedPanel、ArticleColumn 移动端的 article-list 共享同一份避让值。
 *
 * # 窗口控制实现
 * 最小化 / 最大化 / 关闭通过 invoke 调用 Rust 后端命令（`win_minimize` /
 * `win_toggle_maximize` / `win_close`）实现，而非直接使用 Tauri 前端 API。
 * 好处：错误处理统一在后端，前端只负责调用和展示反馈。
 */

import { ref, computed, onMounted, onUnmounted } from 'vue'
import AppLogo from '@/components/AppLogo.vue'
import { invoke } from '@tauri-apps/api/core'
import { useSettingsStore } from '@/stores/settings'
import { useFeedsStore } from '@/stores/feeds'
import { useUiStore, type MainView, type Space } from '@/stores/ui'
import { applyAppearance } from '@/utils/appearance'

/**
 * 订阅源 store 实例（标题栏中部的数据来源）
 *
 * `selectedFeed` 是订阅源选中态的全局唯一事实来源（FeedPanel 写入、
 * ArticleColumn 消费），标题栏只做只读订阅：点击订阅源 / 重命名 / 删除后
 * Pinia 响应式更新会自动反映到这里，无需任何事件通信。
 */
const feedsStore = useFeedsStore()

/**
 * 标题栏中部展示的当前视图名称
 *
 * 选中订阅源时显示该源名称；未选中（统一时间线视图）时兜底为「全部文章」，
 * 与文章列表栏此前的展示文案保持一致。
 */
const currentView = computed(() => feedsStore.selectedFeed?.name || '全部文章')

/* ─── 空间与二级页签 ────────────────────────────────────────────────────────
   导航栏只承载三个空间（见 NavRail.vue）。空间内的内容分类在这里以页签表达：
   骨架不变，只有列表 / 页面的内容变。 */
const uiStore = useUiStore()

/** 空间名：标题栏里唯一的位置指示，替代原先的"当前订阅源名" */
const SPACE_LABEL: Record<Space, string> = {
  read: '阅读',
  workbench: '工作台',
  graph: '图谱',
}
const spaceLabel = computed(() => SPACE_LABEL[uiStore.space])

interface SubTab {
  view: MainView
  label: string
}

/** 阅读空间的三个子视图：结构同构（列表 + 正文），切换不动骨架 */
const READ_TABS: SubTab[] = [
  { view: 'articles', label: '订阅' },
  { view: 'recommend', label: '推荐' },
  { view: 'review', label: '复盘' },
]

/** 工作台空间的三个子视图：结构同构（整幅页面） */
const WORK_TABS: SubTab[] = [
  { view: 'today', label: '今日' },
  { view: 'research', label: '研究' },
  { view: 'market', label: '行情' },
]

/** 当前空间下的二级页签；图谱是单视图空间，没有页签 */
const subTabs = computed<SubTab[]>(() => {
  if (uiStore.space === 'read') return READ_TABS
  if (uiStore.space === 'workbench') return WORK_TABS
  return []
})

/* 数据口径（未读 / 今日 / 待读）与同步状态已整体迁至 StatusBar.vue，
   本组件不再持有 today_stats 缓存与闪动逻辑，只保留窗口控制与当前视图名。 */

/* ─── 指数 ticker ────────────────────────────────────────────────────────
   标题栏右侧的常驻行情条：三大 A 股指数（上证 / 深成 / 创业板）。
   后端一次新浪请求拿三条快照（现价 / 昨收 → 涨跌幅），5 分钟轮询一次；
   失败静默清空，整条隐藏——标题栏不因网络问题展示错误或占位。 */
interface IndexTick {
  /** 指数名（新浪原样返回，如「上证指数」） */
  name: string
  /** 现价 */
  price: number
  /** 涨跌幅（百分比，正涨负跌） */
  changePct: number
}

/** 当前 ticker 数据；空数组时整条隐藏 */
const ticks = ref<IndexTick[]>([])

/** 轮询定时器句柄（onUnmounted 清理，防止窗口级组件泄漏后仍发请求） */
let tickerTimer: ReturnType<typeof setInterval> | null = null

/** 后端原始行：字段名以 camelCase 为准，同时容忍 snake_case（旧二进制 / 回滚场景） */
interface RawIndexTick {
  name?: unknown
  price?: unknown
  changePct?: unknown
  change_pct?: unknown
}

/**
 * 把一行后端数据规整成可渲染的 IndexTick
 *
 * 字段名做过一次踩坑：后端 `IndexTick` 漏了 `rename_all = "camelCase"`，
 * 吐出的 `change_pct` 在前端读成 `changePct` 即 undefined，模板里
 * `.toFixed()` 抛错直接打断 Vue 的 flush 队列，表现为「点订阅源列表不动」。
 * 现在后端已修正，这里再兜一层：字段名两种都接、非有限数一律丢弃——
 * 单行脏数据最多让这一行消失，绝不进入模板做数值运算。
 *
 * @param raw - 后端返回的单行原始对象
 * @returns 规整后的行；缺名 / 价格或涨跌幅非有限数时返回 null（该行丢弃）
 */
function normalizeTick(raw: RawIndexTick): IndexTick | null {
  const name = typeof raw?.name === 'string' ? raw.name : ''
  const price = Number(raw?.price)
  const changePct = Number(raw?.changePct ?? raw?.change_pct)
  if (!name || !Number.isFinite(price) || !Number.isFinite(changePct)) return null
  return { name, price, changePct }
}

/**
 * 拉取指数 ticker
 *
 * 后端 `market_get_index_ticker` 一次新浪请求返回三条指数；任何失败
 * （无网络 / 接口 403 / 非响应格式）都静默清空，不弹错不打断。
 *
 * @returns 无返回值；结果写入 ticks
 */
async function loadTicker(): Promise<void> {
  try {
    const raw = await invoke<RawIndexTick[] | null>('market_get_index_ticker')
    ticks.value = (raw ?? [])
      .map(normalizeTick)
      .filter((t): t is IndexTick => t !== null)
  } catch {
    ticks.value = []
  }
}

/**
 * 千分位 + 两位小数的行情价格式化（3094.668 → 3,094.67）
 * @param n - 指数现价
 * @returns 格式化后的字符串；非有限数回退为占位符
 */
function fmt(n: number): string {
  if (!Number.isFinite(n)) return '—'
  return n.toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 })
}

/**
 * 涨跌幅格式化（正数带 + 号、保留两位、附 %）
 * @param n - 涨跌幅百分比
 * @returns 形如 `+1.23%` 的字符串；非有限数回退为占位符
 */
function fmtPct(n: number): string {
  if (!Number.isFinite(n)) return '—'
  return `${n > 0 ? '+' : ''}${n.toFixed(2)}%`
}

/**
 * 触发订阅源刷新
 *
 * 作为标题栏的全局刷新入口，委托 feedsStore.refreshFeeds()（内部
 * `invoke('feeds_refresh')`）统一拉取，与 FeedPanel 的刷新按钮共用同一条链路。
 *
 * @returns 无返回值（Promise 完成时 resolve）
 * @副作用 触发 store 刷新；失败仅打印日志
 */
async function refreshFeeds() {
  const { useFeedsStore } = await import('@/stores/feeds')
  try {
    await useFeedsStore().refreshFeeds()
  } catch (e) {
    console.error('刷新失败:', e)
  }
}

/**
 * 打开设置面板
 *
 * 通过 window 派发 `open-settings` 自定义事件，由 App.vue 监听并控制 SettingsModal 显隐。
 * 采用事件而非直接引用组件，是为了与 FeedPanel 的 `toggle-feed-panel` 事件保持同一套
 * 解耦通信风格（标题栏不持有模态组件实例）。
 *
 * @returns 无返回值
 * @副作用 触发 window 上的 `open-settings` 事件
 */
function openSettings() {
  window.dispatchEvent(new CustomEvent('open-settings'))
}

/** 设置 store 实例：主题值读取与写回（主题是持久化设置，不是临时 UI 态） */
const settingsStore = useSettingsStore()

/** 当前是否处于深色主题（由 html 的 data-theme 属性驱动按钮图标切换） */
const isDark = ref(document.documentElement.dataset.theme === 'dark')

/** 主题切换监听：data-theme 由 applyAppearance 写入，这里用 MutationObserver 跟踪其变化 */
let themeObserver: MutationObserver | null = null

onMounted(() => {
  themeObserver = new MutationObserver(() => {
    isDark.value = document.documentElement.dataset.theme === 'dark'
  })
  // 只观察 html 根节点自身的属性变化（data-theme 切换正是这种变化）
  themeObserver.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] })
  void loadTicker()
  // 5 分钟一轮：与后端价格预警的定时检查同量级，不再加密——ticker 是余光信息
  tickerTimer = setInterval(() => void loadTicker(), 300_000)
})

onUnmounted(() => {
  themeObserver?.disconnect()
  themeObserver = null
  if (tickerTimer) {
    clearInterval(tickerTimer)
    tickerTimer = null
  }
})

/**
 * 快捷切换浅色 / 深色主题
 *
 * 读取当前主题（system 时按 html 实际渲染态取反）写回 settings 表并立即应用；
 * 与「设置 → 常规 → 主题」共享同一持久化键（theme），两处状态始终一致。
 *
 * @returns 无返回值（Promise 在写库完成后 resolve）
 * @副作用 写 settings.theme 并触发 applyAppearance；失败仅打印日志
 */
async function toggleTheme() {
  try {
    const next = isDark.value ? 'light' : 'dark'
    await settingsStore.setSetting('theme', next)
    applyAppearance(settingsStore)
  } catch (e) {
    console.error('切换主题失败:', e)
  }
}

/**
 * 最小化窗口
 *
 * 调用后端命令 `win_minimize`。失败（如非 Tauri 环境）仅打印日志，不阻断 UI。
 *
 * @returns 无返回值
 */
async function minimize() {
  try {
    const { invoke } = await import('@tauri-apps/api/core')
    await invoke('win_minimize')
  } catch (e) {
    console.error('最小化窗口失败:', e)
  }
}

/**
 * 最大化 / 还原窗口切换
 *
 * 调用后端命令 `win_toggle_maximize`，后端自动判断当前状态并切换。
 *
 * @returns 无返回值
 */
async function maximize() {
  try {
    const { invoke } = await import('@tauri-apps/api/core')
    await invoke('win_toggle_maximize')
  } catch (e) {
    console.error('最大化窗口失败:', e)
  }
}

/**
 * 关闭应用窗口
 *
 * 调用后端命令 `win_close`。行为由后端「关闭到托盘」设置决定：开启时只隐藏
 * 窗口（应用驻留托盘继续后台刷新），关闭时真正退出。各 store 的写操作
 * （已读标记、收藏等）都是即时落库，因此关闭前无需额外等待持久化；
 * 若后续引入"未落盘的草稿"，应在此前先 flush。
 *
 * @returns 无返回值
 */
async function closeApp() {
  try {
    const { invoke } = await import('@tauri-apps/api/core')
    await invoke('win_close')
  } catch (e) {
    console.error('关闭窗口失败:', e)
  }
}
</script>

<style scoped>
/* 外框：与外壳同一片实底，满宽、无圆角、只留底边一道发丝线。
   ── 为什么不再玻璃化 ──
   标题栏底下没有可被折射的内容（它压着的是外壳本身），模糊它等于模糊一块纯色；
   之前靠「上边缘内白高光 + 左右内描边」做出玻璃厚度，代价是顶栏与下方之间
   出现一条 1px 的亮线，在深色主题下尤其像一条接缝。
   现在它就是一条普通的条：底色同外壳，底边一根线把它和内容分开。 */
.titlebar {
  position: fixed;
  top: 0;
  left: 0;
  right: 0;
  height: var(--tb-h);
  background: var(--shell-bg);
  border-bottom: 1px solid var(--shell-hair);
  display: flex;
  align-items: center;
  padding: 0 var(--sp-2) 0 var(--sp-3);
  gap: var(--sp-2);
  z-index: 500;
  user-select: none;
}

.titlebar-app {
  display: flex; align-items: center; gap: var(--sp-2);
  flex-shrink: 0;
}

.titlebar-name {
  font-size: var(--fs-sm);
  font-weight: 600;
  letter-spacing: 0.01em;
  color: var(--text-primary);
}

/* 品牌区与视图名之间的硬分隔：状态行的第一道刻度 */
.tb-sep {
  width: 1px;
  height: 16px;
  flex-shrink: 0;
  background: var(--hair-strong);
}

/* 当前视图名：小号次级字，靠左跟随品牌区，不再居中占一行视觉重心 */
/* ── 空间名 + 二级页签 ──────────────────────────────────────────────
   标题栏同时回答两件事：在哪个空间（15px 粗体，位置指示）、空间里的哪一段
   （22px 胶囊组）。原先这里只是一段 11px 的"当前订阅源名"，
   既不是位置指示，也和列表栏顶部的源名重复。 */
.tb-space {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  min-width: 0;
  flex-shrink: 1;
}
.tb-space-name {
  font-size: var(--fs-sm);
  font-weight: 600;
  color: var(--text-primary);
  white-space: nowrap;
  flex-shrink: 0;
}
/* 页签组：与设置面板的 .seg 同一套语言（凹槽底 + 选中浮起白片），
   但整组只有 26px 高——标题栏共 44px，用 30px 的控件会把上下留白吃光。 */
.tb-tabs {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 2px;
  border-radius: var(--r-md);
  background: var(--fill);
  flex-shrink: 0;
}
.tb-tab {
  height: 22px;
  padding: 0 var(--sp-2);
  border: none;
  background: none;
  border-radius: calc(var(--r-md) - 2px);
  font-family: inherit;
  font-size: var(--fs-xs);
  color: var(--text-secondary);
  cursor: pointer;
  white-space: nowrap;
  transition:
    background var(--m-tap) var(--m-ease-out),
    color var(--m-tap) var(--m-ease-out);
}
.tb-tab:hover {
  color: var(--text-primary);
}
/* 选中态：白片 + 极淡投影。只换字色在白底标题栏上读不出"选中"——
   凹槽底与白片的明度差才是这个控件的全部意义。 */
.tb-tab.on {
  background: var(--surface);
  color: var(--text-primary);
  font-weight: 600;
  box-shadow: var(--shadow-xs);
}
/* 上下文（阅读空间里显示当前订阅源名）：可被压缩，优先级低于页签 */
.tb-context {
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
  max-width: 180px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  min-width: 0;
}
/* 窄窗口先收上下文（页签是操作入口，源名只是附加信息） */
@media (max-width: 1120px) {
  .tb-context { display: none; }
}

/* 视图名之后的弹性空白：把右侧操作区推到窗口右端，同时作为可拖动窗口的
   空白命中区（TitleBar 的拖拽靠空白处原生行为实现，不能没有填充）。 */
.titlebar-spacer {
  flex: 1 1 auto;
  min-width: 0;
  align-self: stretch;
}

/* ── 指数 ticker：金融终端的身份信号 ────────────────────────────────
   只用字形与颜色，不加底色不加描边——它必须比页签与按钮安静，
   是"余光里知道大盘在哪一档"，不是"盯着看的仪表盘"。 */
.tb-ticker {
  display: flex;
  align-items: center;
  gap: var(--sp-3);
  flex-shrink: 0;
}
.tk {
  display: inline-flex;
  align-items: baseline;
  gap: 4px;
  white-space: nowrap;
}
.tk-name {
  font-size: 11px;
  color: var(--text-tertiary);
}
/* 价格与涨跌幅走等宽数字：三个指数并排时数字必须纵向成列 */
.tk-price,
.tk-chg {
  font-family: var(--font-num);
  font-variant-numeric: tabular-nums;
  font-size: 11px;
}
.tk-price { color: var(--text-secondary); }
/* 涨跌色：--up/--down 语义令牌（中国习惯红涨绿跌），与行情面板同源 */
.tk-chg.up { color: var(--up); }
.tk-chg.down { color: var(--down); }
/* 窄窗口先收 ticker（与 .tb-context 同一断点、同一优先级逻辑） */
@media (max-width: 1120px) {
  .tb-ticker { display: none; }
}

.titlebar-actions { display: flex; gap: var(--sp-1); align-items: center; margin-left: auto; }

.tb-btn {
  width: 32px; height: 32px;
  border-radius: var(--r-md);
  display: flex; align-items: center; justify-content: center;
  cursor: pointer; color: var(--text-tertiary);
  transition: background var(--dur) var(--ease), color var(--dur) var(--ease);
  border: none; background: none;
}

.tb-btn:hover { background: var(--fill); color: var(--text-primary); }
.tb-btn svg { width: 16px; height: 16px; }

.win-controls {
  /* margin-left 不再自持：右推由 .titlebar-actions 的 auto 承担，
     否则 ticker 与操作区之间会出现两段弹性空格，把图标甩到贴窗控件的位置 */
  display: flex; gap: var(--sp-2); align-items: center;
}

.win-btn {
  width: 24px; height: 24px;
  border-radius: 50%;
  display: flex; align-items: center; justify-content: center;
  cursor: pointer; color: var(--text-tertiary);
  transition: background var(--dur) var(--ease), color var(--dur) var(--ease);
  border: none; background: none;
}

.win-btn:hover { background: var(--fill); }
.win-btn.close:hover { background: var(--win-close); color: var(--tone-fg); }
.win-btn svg { width: 12px; height: 12px; }
</style>
