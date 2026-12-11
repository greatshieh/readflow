<template>
  <!-- 首页：主屏形态的"今天"。
       它不是一个仪表盘，而是**分流器**：只回答"今天先做什么"，然后把用户送进
       阅读 / 工作台 / 输出三个空间。三段式对应信息流：进来什么 → 推进什么 → 产出什么，
       每段都必须带一个明确出口，否则这一页就退化成"看看数字"的状态面板。 -->
  <div class="today-view">
    <div class="tv-inner">
      <!-- 日期标题：今天页的身份标识，替代被删掉的问候语——标题放事实，不放寒暄 -->
      <header class="tv-head">
        <h2 class="tv-date">{{ dateLabel }}</h2>
        <p class="tv-purpose">今天先做什么</p>
      </header>

      <!-- ── 段一：今天进来了什么 ── -->
      <section class="tv-sec" aria-labelledby="tv-sec-in">
        <div class="tv-sec-head">
          <span class="tv-step" aria-hidden="true">01</span>
          <h3 id="tv-sec-in" class="tv-sec-title">今天进来了什么</h3>
          <span class="tv-sec-note">按相关度排 · 同一来源最多 2 条</span>
          <button class="tv-go" type="button" @click="startReading">开始阅读 <span aria-hidden="true">→</span></button>
        </div>
        <!-- 读数压成一行：三个数字原本占三张大卡，占了首屏最贵的位置，
             却只回答"进了多少"。现在它们退到要闻列表上方当注脚，
             主位置交给"进了什么"。7 日趋势也缩成右侧一根迷你柱，
             保留"最近收得比往常多还是少"这一个信息，不再单占一块。 -->
        <div class="tv-figures" v-if="stats">
          <p class="tf-line">
            <span class="tf"><b class="accent">{{ formatInt(stats.todayNew) }}</b> 篇新文</span>
            <span class="tf-sep" aria-hidden="true">·</span>
            <span class="tf"><b>{{ formatInt(stats.unreadToday) }}</b> 篇未读</span>
            <span class="tf-sep" aria-hidden="true">·</span>
            <span class="tf"><b>{{ formatInt(stats.unreadTotal) }}</b> 篇全库待读</span>
          </p>
          <div v-if="daily.length" class="tf-spark" :title="`近 7 日共 ${weekTotal} 篇，日均 ${weekAvg} 篇`">
            <span
              v-for="(d, i) in daily"
              :key="d.date"
              class="tf-bar"
              :class="{ today: i === daily.length - 1 }"
              :style="{ height: miniHeight(d.count) }"
            ></span>
            <span class="tf-spark-label">近 7 日</span>
          </div>
        </div>
        <div class="tv-empty-todo" v-else>
          <span class="tv-empty-dot" aria-hidden="true"></span>
          还没有读到数据。先添加订阅源，或导入 OPML 把已有的订阅搬进来。
        </div>

        <TodayHighlights
          :items="highlights.items"
          :loading="hlLoading"
          :error="hlError"
          :total="highlights.total"
          @retry="loadHighlights"
          @open-all="startReading"
          @peek="openPeek"
        />
      </section>

      <!-- ── 段二：今天要推进什么 ── -->
      <section class="tv-sec" aria-labelledby="tv-sec-do">
        <div class="tv-sec-head">
          <span class="tv-step" aria-hidden="true">02</span>
          <h3 id="tv-sec-do" class="tv-sec-title">今天要推进什么</h3>
          <span class="tv-sec-note" v-if="workbenchStore.shouldRender">{{ workbenchStore.visibleTotal }} 项待处理</span>
          <button class="tv-go" type="button" @click="gotoWorkbench">研究工作台 <span aria-hidden="true">→</span></button>
        </div>

        <div class="tv-grid">
          <div class="tv-col">
            <TodayBar />

            <!-- 无待办：TodayBar 内部"零即不渲染"，这里补上设计过的空态——
                 空白会被读成"功能坏了"，一句话 + 出口才是空态的正确形态 -->
            <div v-if="!workbenchStore.shouldRender" class="tv-empty-todo">
              <span class="tv-empty-dot" aria-hidden="true"></span>
              今天没有待办——覆盖清单、论点反证、静默标的都在掌握中
            </div>

            <!-- 就地处理：判据到期 / 覆盖待定 / 静默标的，办完不必离开首页。
                 放在清单之下：先看"一共几件事"，再动手办其中最不需要翻原文的那几件。 -->
            <HomeActions />

            <p class="tv-hint">
              待办来自覆盖清单、论点反证、价格预警与长期无动静的标的；
              <button class="tv-link" type="button" @click="gotoReview">去周复盘 →</button>
            </p>
          </div>

          <div class="tv-col">
            <!-- 右栏换成来源分布：原来这里是 7 日柱 + 库级读数，
                 两者都在重复段一的数字（"最近收了多少""库里有多少"）。
                 换成一个段一没有回答的问题：今天的文章从哪儿来。 -->
            <SourcePulse :sources="highlights.sources" :loading="hlLoading" />

            <p class="tv-hint">
              行业标签要给信息源单独打；打标过半后，这一栏会自动从"按来源"切成"按行业"。
            </p>
          </div>
        </div>
      </section>

      <!-- ── 段三：今天产出什么 ── -->
      <section class="tv-sec" aria-labelledby="tv-sec-out">
        <div class="tv-sec-head">
          <span class="tv-step" aria-hidden="true">03</span>
          <h3 id="tv-sec-out" class="tv-sec-title">今天产出什么</h3>
          <span class="tv-sec-note">读了不算完，落到能拿出去的东西上</span>
        </div>

        <div class="tv-out">
          <button class="tv-out-card" type="button" @click="openReport">
            <span class="tv-out-k">今日报告</span>
            <!-- 有报告就露出导语：让"产出"有东西可看，而不是一个空动作 -->
            <span class="tv-out-v" :class="{ lead: !!todayReport?.lead }">{{ reportPreview }}</span>
            <span class="tv-out-go">{{ todayReport ? '查看 →' : '去生成 →' }}</span>
          </button>
          <button class="tv-out-card" type="button" @click="openShareCard">
            <span class="tv-out-k">要闻速览图</span>
            <span class="tv-out-v" :class="{ lead: !!shareCardStore.last }">{{ sharePreview }}</span>
            <span class="tv-out-go">{{ shareCardStore.last ? '查看 →' : '生成图片 →' }}</span>
          </button>
        </div>
      </section>
    </div>

    <!-- 要闻速览弹窗：挂在视图末尾而不是段一内部，
         因为它是一个覆盖层，与段的布局无关（Teleport 到 body 由 BaseModal 处理） -->
    <ArticlePeekModal
      :open="peekOpen"
      :items="highlights.items"
      :index="peekIndex"
      @close="peekOpen = false"
      @navigate="peekIndex = $event"
      @read="onPeekRead"
      @open-reader="openInReader"
    />
  </div>
</template>

<script setup lang="ts">
/**
 * 首页（主屏全屏形态）
 *
 * # 职责
 * 回答"今天先做什么"，并把人分流到阅读 / 工作台 / 输出。三段结构：
 * 1. 今天进来了什么 —— **今日要闻**（10 条，带来源与摘要，点开看全文）；
 * 2. 今天要推进什么 —— TodayBar 待办 + **就地处理**（HomeActions）+ 来源分布；
 * 3. 今天产出什么 —— 今日报告、要闻速览图两个出口（**各带内容预览**）。
 *
 * # 2026-12-02：从"读数面板"改成"编辑台"
 * 原版三段全是"关于信息的数字"和"动作"：进了 442 篇、还有 37 项待办、
 * 库里堆了 812 篇——打开首页知道有多少篇，看不到一篇的标题。这就是
 * "单薄"的来源，与留白无关。现在段一的主体是要闻列表，数字退成一行注脚；
 * 段二右栏的 7 日柱换成来源分布（前者与段一数字重复，后者回答新问题）。
 *
 * # 为什么第二段要能"就地办"，而不只是"跳过去"
 * 分流器的下一步永远是"切空间"，而日常推进里有一半动作不需要看原文：
 * 判据到期下结论、覆盖标的要不要继续盯、静默标的是不是源断了。
 * 这三件若都要先切到工作台，首页就退化成一个"路线图"——用户看完还得走。
 * 所以 2026-12-02 加了 HomeActions：能办的当场办掉，办不了的才给出口。
 *
 * # 为什么从工作台页签提升为独立空间（2026-12-02）
 * 原先它是工作台的第一个页签，但默认落点是 articles，所以"开机第一站"实际见不到。
 * 它不分内容、只做分流，属于跨空间页，不该藏在某个空间的二级页签里。
 *
 * # 数据自洽
 * 1. 挂载时强制刷新 workbench 待办（App.vue 的定时刷新周期长，入口动作要即时）；
 * 2. 调后端 `today_stats` / `daily_counts` / `today_highlights` 取统计与内容；
 * 3. 调 `report_period_list` 判断今天是否已有日报（`lead` 随列表返回，够用）。
 * 四者互不依赖、并发发出，任一失败只损失自己那一块。
 *
 * # 为什么统计走后端命令而不是前端拉快照计算
 * 早期实现是 `articles_list` 前 300 条 + JS 切窗计数：一是快照截断会漏数
 * （今日新文超过 300 条时统计偏低），二是"今日"这种业务口径属于数据层职责，
 * 放在前端会随展示形态漂移。后端一条 SQL 两个 COUNT 即可，语义也更准。
 */
import { computed, onMounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { useUiStore } from '@/stores/ui'
import { useArticlesStore } from '@/stores/articles'
import { useFeedsStore } from '@/stores/feeds'
import { useReaderReturnStore } from '@/stores/readerReturn'
import { useWorkbenchStore } from '@/stores/workbench'
import { useShareCardStore } from '@/stores/shareCard'
import type { DailyCount, TodayHighlights as TodayHighlightsPayload, TodayStats } from '@/types'
import { formatInt } from '@/utils/format'
import TodayBar from './TodayBar.vue'
import HomeActions from './home/HomeActions.vue'
import TodayHighlights from './home/TodayHighlights.vue'
import SourcePulse from './home/SourcePulse.vue'
import ArticlePeekModal from './ArticlePeekModal.vue'

const uiStore = useUiStore()
const articlesStore = useArticlesStore()
const feedsStore = useFeedsStore()
const workbenchStore = useWorkbenchStore()
const shareCardStore = useShareCardStore()
const readerReturn = useReaderReturnStore()

/** 后端统计结果（失败时保持 null，段一的读数行自动回退为空态文案） */
const stats = ref<TodayStats | null>(null)
/** 近 7 日每日新增（`daily_counts` 返回：连续日期、升序、缺失日已由 SQL 补 0） */
const daily = ref<DailyCount[]>([])
/** 今日要闻 + 来源分布（一次取，两段分发） */
const highlights = ref<TodayHighlightsPayload>({ items: [], sources: [], total: 0 })
/** 要闻加载中 */
const hlLoading = ref(true)
/** 要闻加载失败原因（空串 = 没失败；与空态区分开） */
const hlError = ref('')
/** 今天的日报（无则为 null）：产出段用它决定文案与出口动作 */
const todayReport = ref<{ id: number; lead: string } | null>(null)

/** 速览弹窗是否打开 */
const peekOpen = ref(false)
/** 速览弹窗当前条目下标（与要闻列表同一份顺序） */
const peekIndex = ref(0)

/**
 * 三张 KPI 卡
 *
 * 只放当天最该知道的三个量：进来多少、今天还剩多少、全库堆了多少。
 * 三者的口径全部来自 `today_stats`（同一条 SQL 的本地日切窗），
 * 不在前端做任何日期计算——否则"今日"的定义会随展示形态漂移。
 *
 * 2026-12-02 起不再渲染成三张大卡（见模板里的 `.tv-figures`）：数字本身
 * 没有变化，变化的是它在页面上的权重——首屏最贵的位置应该放内容。
 */

/** 7 日合计 */
const weekTotal = computed(() => daily.value.reduce((sum, d) => sum + d.count, 0))
/** 7 日日均（四舍五入到整数：这里是量级参考，不需要小数） */
const weekAvg = computed(() =>
  daily.value.length ? Math.round(weekTotal.value / daily.value.length) : 0,
)
/** 迷你柱的最大值；至少 1，避免全 0 时除零 */
const maxCount = computed(() => Math.max(1, ...daily.value.map((d) => d.count)))

/** 产出段的报告文案：有导语就露导语，没有再退回说明 */
const reportPreview = computed(() => {
  if (!todayReport.value) return '还没有今天的日报，覆盖当天全部信息源'
  return todayReport.value.lead || '今天的日报已生成，可直接阅读'
})

/**
 * 产出段的速览图文案
 *
 * 只在本会话生成过时才有预览（见 `stores/shareCard` 为什么不落库）：
 * 标题是这张图想说的话，主题名说明它讲了几块，一行读得完。
 * 优先露标题——速览图的标题本身就是一句结论；标题为空的降级版才退回主题名。
 */
const sharePreview = computed(() => {
  const last = shareCardStore.last
  if (!last) return '把昨天的要闻归纳成一张图文，导出可分享的长图'
  if (last.title) return `${last.coverage} · ${last.title}`
  const parts = last.topics.slice(0, 3).join(' / ')
  return parts ? `${last.coverage} · ${parts}` : `${last.coverage} 已生成`
})

/**
 * 迷你柱高（px）
 *
 * 上限 16px：它是数字旁边的一个注脚，不是图表。零值给 2px 而不是 0——
 * 一根"完全没有"的柱子读作缺失数据，2px 的残柱才读作"这天是 0"。
 */
function miniHeight(count: number): string {
  if (count <= 0) return '2px'
  return `${Math.max(3, Math.round((count / maxCount.value) * 16))}px`
}

/** 日期标题：事实性身份标识（不寒暄） */
const dateLabel = computed(() => {
  const d = new Date()
  const week = ['日', '一', '二', '三', '四', '五', '六'][d.getDay()]
  return `${d.getMonth() + 1} 月 ${d.getDate()} 日 · 星期${week}`
})

/** 今天的本地日期键，用于匹配日报窗口 */
function todayKey(): string {
  const d = new Date()
  const m = String(d.getMonth() + 1).padStart(2, '0')
  const day = String(d.getDate()).padStart(2, '0')
  return `${d.getFullYear()}-${m}-${day}`
}

interface PeriodSummaryLite {
  id: number
  periodStart: string
  lead: string
}

/** 读取今天的日报（只看最近 10 份，够覆盖同期补生成的情况） */
async function loadTodayReport() {
  try {
    const list = await invoke<PeriodSummaryLite[]>('report_period_list', {
      kind: 'daily',
      limit: 10,
    })
    const key = todayKey()
    const hit = list.find((r) => (r.periodStart || '').slice(0, 10) === key)
    // lead 随列表一起返回，不必为了一句话再取一次详情
    todayReport.value = hit ? { id: hit.id, lead: hit.lead || '' } : null
  } catch (e) {
    // 报告状态只是产出段的辅助信息，失败不影响其他两段
    console.warn('读取今日报告状态失败:', e)
  }
}

/**
 * 加载今日要闻与来源分布
 *
 * 一次 IPC 拿两段的数据：同一张表查两遍不仅多一次往返，两次结果还可能
 * 落在不同时间点（中间刚好刷新过），首屏会出现"要闻 6 个源、分布 7 个源"。
 */
async function loadHighlights() {
  hlLoading.value = true
  hlError.value = ''
  try {
    highlights.value = await invoke<TodayHighlightsPayload>('today_highlights', {
      limit: 10,
      perFeed: 2,
    })
  } catch (e) {
    // 失败要留原因：空列表和查询失败在界面上长得一样，不能都写成"今天没有文章"
    hlError.value = String(e)
    highlights.value = { items: [], sources: [], total: 0 }
  } finally {
    hlLoading.value = false
  }
}

onMounted(async () => {
  // 待办刷新：入口动作要即时，不等 App.vue 的窗口聚焦 / 定时周期
  try {
    await workbenchStore.load()
  } catch (e) {
    console.error('首页刷新待办失败:', e)
  }
  // 三块数据互不依赖，并发发出；任一失败只损失自己那一块
  const [statsRes, dailyRes] = await Promise.allSettled([
    invoke<TodayStats>('today_stats'),
    invoke<DailyCount[]>('daily_counts', { days: 7 }),
  ])
  if (statsRes.status === 'fulfilled') {
    stats.value = statsRes.value
  } else {
    console.error('首页加载统计失败:', statsRes.reason)
  }
  if (dailyRes.status === 'fulfilled') {
    daily.value = dailyRes.value
  } else {
    console.error('首页加载 7 日新增失败:', dailyRes.reason)
  }
  // 要闻与报告状态各自带错误处理，慢一点不影响读数行先出现
  //
  // 要闻必须 await：从阅读区返回时，下一步要按 articleId 在这份列表里找下标，
  // 列表还没回来就找只会白找一次（见 restorePeekReturn）。
  void loadTodayReport()
  await loadHighlights()
  restorePeekReturn()
})

/**
 * 打开要闻速览弹窗
 *
 * @param index - 要闻在列表中的下标（弹窗用 ←/→ 在此顺序上翻页）
 */
function openPeek(index: number) {
  peekIndex.value = index
  peekOpen.value = true
}

/**
 * 弹窗把某条标为已读后同步首屏
 *
 * 不只改列表里的圆点：上方读数行也在说「还有多少未读」，两处不同步的话，
 * 用户会看到「刚读完一条，未读数没动」。统计只减不加（重复打开不会重复减，
 * 因为弹窗只在未读→已读时发事件）。
 */
function onPeekRead(id: number) {
  const item = highlights.value.items.find((i) => i.id === id)
  if (item && !item.isRead) item.isRead = true
  if (stats.value) {
    stats.value.unreadToday = Math.max(0, stats.value.unreadToday - 1)
    stats.value.unreadTotal = Math.max(0, stats.value.unreadTotal - 1)
  }
}

/**
 * 从弹窗进阅读区深读
 *
 * 与原来点列表的行为一致：切视图 → 切到该源 → 选中（标题栏与列表同时到位）。
 * 只 `selectArticle` 的话正文换了、左侧列表还停在原来的源，用户会以为点错了。
 *
 * # 为什么最后要记落点、且必须在 await 之后
 * 这是一次跨视图跳转：本组件（连同弹窗、下标、滚动位置）会被卸载，用户读完
 * 没有"回去"的路，只能重新找那一条。所以把落点交给 `readerReturn`，阅读区
 * 工具条据此露出「← 今日要闻 3 / 10」。
 * 记在 await 之后是因为那个 store 里有一条"换篇即作废"的 watch：先记的话，
 * 阅读区挂载时手上还是上一篇（或空态），watcher 会立刻把刚落下的凭据清掉。
 *
 * @param id - 要在阅读区打开的文章 id
 */
async function openInReader(id: number) {
  const item = highlights.value.items.find((i) => i.id === id)
  // 记下"从第几条跳出去的"：弹窗可能已经用 ←/→ 翻过页，用当前下标而非点击时的下标
  const fromIndex = peekIndex.value
  peekOpen.value = false
  uiStore.setMainView('articles')
  if (item) {
    const feed = feedsStore.feeds.find((f) => f.id === item.feedId)
    if (feed) feedsStore.selectFeed(feed)
  }
  try {
    await articlesStore.selectArticle(id)
  } catch (e) {
    // 取详情失败：正文区会停在空态或上一篇。这里不记落点——没有"这一篇"可回，
    // 记下来只会让返回入口指向一条用户其实没打开过的要闻。
    console.error('从要闻打开文章失败:', e)
    return
  }
  readerReturn.push({ articleId: id, index: fromIndex, total: highlights.value.items.length })
}

/**
 * 从阅读区返回后把弹窗开回原位
 *
 * 按 articleId 找下标而不是信 `pending` 里那个位置：跳走期间可能同步进新文章、
 * 也可能有文章被清理，原下标早就不是同一篇了。找不到就停在首页——
 * 硬开一个错位的弹窗等于给用户看别人那一篇。
 *
 * @returns 无返回值；没有在途返回 / 目标已不在列表里时什么都不做
 */
function restorePeekReturn() {
  const req = readerReturn.consumePending()
  if (!req) return
  const i = highlights.value.items.findIndex((it) => it.id === req.articleId)
  if (i < 0) return
  openPeek(i)
}

/**
 * 开始阅读：直接进阅读空间的订阅页
 *
 * 用 setMainView 而不是 setSpace('read')：后者会恢复到"上次停留"的子视图
 * （可能停在推荐或复盘），而这里的语义是"我要开始读今天的文章"。
 */
function startReading() {
  uiStore.setMainView('articles')
}

/** 进研究工作台（落在研究页签；行情已降权，不再作为默认落点） */
function gotoWorkbench() {
  uiStore.setMainView('research')
}

/** 去周复盘：确定意图用 setMainView，不用 toggle（理由见 ResearchWorkbench.onGotoReview） */
function gotoReview() {
  uiStore.setMainView('review')
}

/** 打开今日报告：走既有的 `open-research` 事件，落点由工作台决定 */
function openReport() {
  window.dispatchEvent(new CustomEvent('open-research'))
}

/** 打开要闻速览图弹窗（由 App.vue 监听并渲染 ShareCardModal） */
function openShareCard() {
  window.dispatchEvent(new CustomEvent('open-share-card'))
}
</script>

<style scoped>
.today-view {
  flex: 1;
  min-width: 0;
  display: flex;
  justify-content: center;
  overflow-y: auto;
  background: var(--shell-bg);

  /* 排版尺度别名：与 BaseModal 同名定义一致——本视图不在弹窗里，
     那组变量拿不到，必须自带（与 ResearchWorkbench 同一处理） */
  --fs-modal-title: var(--fs-xl);
  --fs-modal-section: var(--fs-lg);
  --fs-modal-body: var(--fs-md);
  --fs-modal-label: var(--fs-sm);
  --fs-modal-meta: var(--fs-xs);
  --lh-modal-body: 1.65;
  --lh-modal-meta: 1.5;
}
.tv-inner {
  /* 1080 而非 620：620 是阅读区的测量值（--read-max 的量级），被误用到仪表盘上。
     1440 视口下 620 只占 43%，且顶部对齐、下方 500px 全空，读起来像一张
     没做完的页面。1080 让 KPI 三卡各约 330px、两栏各约 500px，都在合理区间。 */
  width: min(1080px, 100%);
  padding: var(--sp-5);
  display: flex;
  flex-direction: column;
  gap: var(--sp-5);
}

/* 标题区：日期是事实，副标题一句话说清这一页的职责 */
.tv-head {
  display: flex;
  align-items: baseline;
  gap: var(--sp-2);
  padding: 0 var(--sp-1);
}
.tv-date {
  margin: 0;
  font-size: var(--fs-modal-section);
  font-weight: 600;
  color: var(--text-primary);
  line-height: var(--lh-modal-section);
}
.tv-purpose {
  margin: 0;
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
}

/* ── 三段 ──
   每段一个序号 + 标题 + 一句注脚 + 右端出口。序号不是装饰：它把"三件事"
   的顺序钉住，让这一页读起来是流程而不是卡片堆。 */
.tv-sec {
  display: flex;
  flex-direction: column;
  gap: var(--sp-3);
}
.tv-sec-head {
  display: flex;
  align-items: baseline;
  gap: var(--sp-2);
  padding: 0 var(--sp-1);
}
.tv-step {
  font-family: var(--font-num);
  font-size: 11px;
  font-weight: 600;
  color: var(--primary-text);
  letter-spacing: var(--ls-wide);
  opacity: 0.85;
}
.tv-sec-title {
  margin: 0;
  font-size: var(--fs-md);
  font-weight: 600;
  color: var(--text-primary);
}
.tv-sec-note {
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.tv-go {
  margin-left: auto;
  flex: none;
  border: 1px solid var(--border);
  background: var(--surface);
  color: var(--text-secondary);
  font: inherit;
  font-size: var(--fs-xs);
  padding: 5px 12px;
  border-radius: var(--r-pill);
  cursor: pointer;
  transition:
    background var(--m-tap) var(--m-ease-out),
    border-color var(--m-tap) var(--m-ease-out),
    color var(--m-tap) var(--m-ease-out);
}
.tv-go:hover {
  border-color: var(--primary);
  color: var(--primary);
  background: var(--primary-soft);
}

/* ── 主体两栏 ──
   左宽右窄（1.3 : 0.9）：左栏是行动（今天要处理什么），右栏是状态（趋势 + 库级读数）。
   宽度差本身就在表达优先级，不再另加小标题去解释"这两栏是什么"。 */
.tv-grid {
  display: grid;
  grid-template-columns: minmax(0, 1.3fr) minmax(0, 0.9fr);
  gap: var(--sp-4);
  align-items: start;
}

.tv-col {
  display: flex;
  flex-direction: column;
  gap: var(--sp-3);
  min-width: 0;
}

/* 窄窗回退单列：900 以下右栏不足 400px，7 日柱会挤成 7 根细线，
   待办条目的标题会折成两行——此时纵向堆叠反而更易读。 */
@media (max-width: 900px) {
  .tv-grid { grid-template-columns: minmax(0, 1fr); }
}

/* ── 读数行 ──
   三个数字压成一行注脚：14px 数字 + 12px 单位，右端挂一根 7 日迷你柱。
   它们回答"进了多少"，是背景信息；首屏的注意力应该落在下面的要闻上。
   数字仍用等宽栈：同一行里三个不同位数的数字要能对齐个位。 */
.tv-figures {
  display: flex;
  align-items: center;
  gap: var(--sp-3);
  padding: 0 var(--sp-35) var(--sp-1);
  min-width: 0;
}
.tf-line {
  display: flex;
  align-items: baseline;
  gap: var(--sp-15);
  margin: 0;
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.tf {
  display: inline-flex;
  align-items: baseline;
  gap: 3px;
}
.tf b {
  font-family: var(--font-num);
  font-variant-numeric: tabular-nums;
  font-size: var(--fs-sm);
  font-weight: 600;
  color: var(--text-primary);
}
/* 今日新文是唯一带色的数字：它是"今天有东西进来"的信号 */
.tf b.accent {
  color: var(--primary-text);
}
.tf-sep {
  color: var(--text-tertiary);
  opacity: 0.6;
}

/* 迷你柱：7 根 3px 宽的小条，最高 16px。它不是图表，是数字旁边的量级参照——
   只回答"最近几天比今天多还是少"，所以既没有坐标轴也没有星期标签。 */
.tf-spark {
  margin-left: auto;
  flex: none;
  display: flex;
  align-items: flex-end;
  gap: 2px;
  height: 16px;
}
.tf-bar {
  width: 3px;
  border-radius: 1px;
  background: var(--fill-secondary);
  align-self: flex-end;
}
.tf-bar.today {
  background: var(--primary);
}
.tf-spark-label {
  margin-left: 4px;
  align-self: center;
  font-size: 10px;
  color: var(--text-tertiary);
  white-space: nowrap;
}

/* ── 产出段：两张并排的出口卡 ──
   做成整块可点的卡片而不是"标题 + 按钮"：这一段的动作只有一个，
   把可点区域扩到整卡，比再放一个小按钮更省一次瞄准。 */
.tv-out {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: var(--sp-2);
}
@media (max-width: 900px) {
  .tv-out { grid-template-columns: minmax(0, 1fr); }
}
.tv-out-card {
  display: flex;
  flex-direction: column;
  gap: 4px;
  align-items: flex-start;
  text-align: left;
  padding: var(--sp-3) var(--sp-35);
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: var(--r-lg);
  box-shadow: var(--shadow-xs), var(--hi-top);
  font: inherit;
  cursor: pointer;
  transition:
    border-color var(--m-tap) var(--m-ease-out),
    background var(--m-tap) var(--m-ease-out);
}
.tv-out-card:hover {
  border-color: var(--primary);
  background: var(--primary-soft);
}
.tv-out-k {
  font-size: 11px;
  letter-spacing: var(--ls-wide);
  color: var(--text-tertiary);
}
.tv-out-v {
  font-size: var(--fs-sm);
  line-height: 1.55;
  color: var(--text-secondary);
  /* 导语可能是一整句：最多两行，超出省略——卡片的职责是"让你想点开" */
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}
/* 有真实内容时（日报导语 / 速览图标题）用正文色：这不再是占位说明 */
.tv-out-v.lead {
  color: var(--text-primary);
}
.tv-out-go {
  margin-top: 2px;
  font-size: var(--fs-xs);
  font-weight: 500;
  color: var(--primary-text);
}

/* 无待办空态：一行轻提示，绿点表"正常"而非"错误"——空态的语气要跟内容一致 */
.tv-empty-todo {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: var(--sp-3) var(--sp-4);
  border: 1px solid var(--shell-hair);
  border-radius: var(--r-md);
  font-size: var(--fs-modal-body);
  line-height: var(--lh-modal-body);
  color: var(--text-tertiary);
  background: var(--fill);
}
.tv-empty-dot {
  width: 8px;
  height: 8px;
  flex-shrink: 0;
  border-radius: 50%;
  background: var(--tone-green);
}
.tv-hint {
  margin: 0;
  padding: 0 var(--sp-1);
  font-size: var(--fs-modal-label);
  color: var(--text-tertiary);
  line-height: var(--lh-modal-body);
}
.tv-link {
  border: none;
  background: none;
  padding: 0;
  cursor: pointer;
  font: inherit;
  color: var(--primary);
}
.tv-link:hover { text-decoration: underline; }
</style>
