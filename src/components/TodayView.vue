<template>
  <!-- 今日页：主屏形态的"今天"。
       不再只是复用列表栏顶部两个摘要条——今日页是桌面应用的"开机第一站"，
       必须永远有内容、口径自洽：日期标题 + 库级读数 + 待办（或设计过的空态）。 -->
  <div class="today-view">
    <div class="tv-inner">
      <!-- 日期标题：今天页的身份标识，替代被删掉的问候语——标题放事实，不放寒暄 -->
      <h2 class="tv-date">{{ dateLabel }}</h2>

      <!-- ── KPI 网格：今日页的"仪表盘"部分 ──
           三个数字是当天最该知道的量：进来多少、还剩多少、库里堆了多少。
           数字用 --font-num 等宽 + 32px，标签压到 11px 灰字——终端读数的层级
           是"数字大、标签小"，与正文页的"标题大、元信息小"不是同一套。 -->
      <section class="tv-kpi" v-if="stats" aria-label="今日读数">
        <div class="kpi-card" v-for="k in kpis" :key="k.key">
          <span class="kpi-k">{{ k.label }}</span>
          <span class="kpi-v" :class="k.tone">{{ formatNum(k.value) }}</span>
          <span class="kpi-sub">{{ k.sub }}</span>
        </div>
      </section>

      <!-- ── 主体两栏 ──
           左栏"此刻该做什么"（待办），右栏"整体什么状态"（趋势 + 库级读数）。
           原来这些全部纵向堆在 620px 单列里，1440 视口下只占 43% 宽度，
           读起来像一张没做完的页面。两栏铺开到 1080，并给出明确优先级：
           左宽右窄，视线先落在待办上，趋势与库级读数退为辅助。 -->
      <div class="tv-grid">
        <div class="tv-col">
          <TodayBar />

          <!-- 无待办：TodayBar 内部"零即不渲染"，这里补上设计过的空态——
               空白会被读成"功能坏了"，一句话 + 出口才是空态的正确形态 -->
          <div v-if="!workbenchStore.shouldRender" class="tv-empty-todo">
            <span class="tv-empty-dot" aria-hidden="true"></span>
            今天没有待办——覆盖清单、论点反证与价格预警都在掌握中
          </div>

          <p class="tv-hint">
            待办来自覆盖清单、论点反证与价格预警；
            <button class="tv-link" type="button" @click="gotoReview">去周复盘 →</button>
          </p>
        </div>

        <div class="tv-col">
          <!-- ── 近 7 日新增：柱状图 ──
               数据来自 daily_counts（SQL 递归 CTE 生成连续日序列并补 0），前端只画。
               今天那根用主色，其余走中性；柱高按最大值归一，最小 3px 保证"有 1 篇"
               也不会消失成一条线。 -->
          <section class="tv-spark" v-if="daily.length" aria-label="近 7 日新增文章">
            <header class="spark-head">
              <span class="spark-title">近 7 日新增</span>
              <span class="spark-stat">
                合计 <b>{{ formatNum(weekTotal) }}</b>
                <span class="spark-dot" aria-hidden="true"></span>
                日均 <b>{{ weekAvg }}</b>
              </span>
            </header>
            <div class="spark-bars">
              <div
                v-for="(d, i) in daily"
                :key="d.date"
                class="bar-col"
                :class="{ today: i === daily.length - 1 }"
                :title="`${d.date} · ${d.count} 篇`"
              >
                <span class="bar-val" v-if="i === daily.length - 1 || d.count > 0">{{ d.count }}</span>
                <span class="bar" :style="{ height: barHeight(d.count) }"></span>
                <span class="bar-label">{{ weekLabels[i] }}</span>
              </div>
            </div>
          </section>

          <!-- 库级读数：stats 来自 today_stats 命令（SQL 本地日切窗，口径归位数据层） -->
          <TodayOverview :stats="stats ?? undefined" zero-state />
        </div>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
/**
 * 今日页（主屏全屏形态）
 *
 * # 职责
 * 把"现在什么状态"（TodayOverview）与"现在要做什么"（TodayBar）从文章列表栏
 * 的顶部提升为一个独立视图（NavRail「今日」）。此前这两条信息挤在 360px 的
 * 中栏里，展开清单后挤压文章列表；独立成页后各得其所。
 *
 * # 数据自洽（本次修复的核心）
 * 此前整页只复用列表栏的两个"零即不渲染"摘要条：没进过文章视图直接点「今日」
 * 时 `displayArticles` 为空、待办也可能为零 → 整页只剩一行提示，看起来像坏了。
 * 现在这页自己负责三件事：
 * 1. 挂载时强制刷新 workbench 待办（App.vue 的定时刷新周期长，入口动作要即时）；
 * 2. 调后端 `today_stats` 命令拿统计口径（unreadTotal / todayNew / unreadToday，
 *    SQL 本地日切窗）传给 TodayOverview——不拉文章快照、不做前端日期计算；
 * 3. TodayBar 不渲染时显示设计过的空态。
 *
 * # 为什么统计走后端命令而不是前端拉快照计算
 * 早期实现是 `articles_list` 前 300 条 + JS 切窗计数：一是快照截断会漏数
 * （今日新文超过 300 条时统计偏低），二是"今日"这种业务口径属于数据层职责，
 * 放在前端会随展示形态漂移。后端一条 SQL 两个 COUNT 即可，语义也更准。
 *
 * # 为什么居中窄栏
 * 待办条与读数是短信息，不是仪表盘。全宽铺开只会制造"这是网站首页"的观感
 * （正是这次桌面化改版要消除的东西），中文舒适行宽（420–630px）内排版。
 */
import { computed, onMounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { useUiStore } from '@/stores/ui'
import { useWorkbenchStore } from '@/stores/workbench'
import type { DailyCount, TodayStats } from '@/types'
import TodayOverview from './TodayOverview.vue'
import TodayBar from './TodayBar.vue'

const uiStore = useUiStore()
const workbenchStore = useWorkbenchStore()

/** 后端统计结果（失败时保持 null，Overview 自动回退旧的本地口径） */
const stats = ref<TodayStats | null>(null)
/** 近 7 日每日新增（`daily_counts` 返回：连续日期、升序、缺失日已由 SQL 补 0） */
const daily = ref<DailyCount[]>([])

/** 千分位：KPI 数字要能一眼数位，1284 与 1,284 的读速差很远 */
function formatNum(n: number): string {
  return n.toLocaleString('zh-CN')
}

/**
 * 三张 KPI 卡
 *
 * 只放当天最该知道的三个量：进来多少、今天还剩多少、全库堆了多少。
 * 三者的口径全部来自 `today_stats`（同一条 SQL 的本地日切窗），
 * 不在前端做任何日期计算——否则"今日"的定义会随展示形态漂移。
 */
const kpis = computed(() => {
  const s = stats.value
  return [
    { key: 'new', label: '今日新增', value: s?.todayNew ?? 0, sub: '本地日历日', tone: 'accent' },
    { key: 'todo', label: '今日待读', value: s?.unreadToday ?? 0, sub: '今日新文未读', tone: '' },
    { key: 'unread', label: '全库待读', value: s?.unreadTotal ?? 0, sub: '与侧栏角标同源', tone: '' },
  ]
})

/** 7 日合计 */
const weekTotal = computed(() => daily.value.reduce((sum, d) => sum + d.count, 0))
/** 7 日日均（四舍五入到整数：这里是量级参考，不需要小数） */
const weekAvg = computed(() =>
  daily.value.length ? Math.round(weekTotal.value / daily.value.length) : 0,
)
/** 柱高归一化的分母；至少 1，避免全 0 时除零 */
const maxCount = computed(() => Math.max(1, ...daily.value.map((d) => d.count)))

/**
 * 柱高（px）
 *
 * 上限 56px 对应当日最大值。零值给 2px 而不是 0——一根"完全没有"的柱子
 * 读作缺失数据，2px 的残柱才读作"这天是 0"。有值最小 5px，保证只进 1 篇
 * 的那天不会消失成一条线。
 */
function barHeight(count: number): string {
  if (count <= 0) return '2px'
  return `${Math.max(5, Math.round((count / maxCount.value) * 56))}px`
}

/** 柱下方星期标签：后端给的是 YYYY-MM-DD，按本地日解析避免时区回退一天 */
const weekLabels = computed(() =>
  daily.value.map((d) => {
    const dt = new Date(`${d.date}T00:00:00`)
    return ['日', '一', '二', '三', '四', '五', '六'][dt.getDay()]
  }),
)

/** 日期标题：事实性身份标识（不寒暄） */
const dateLabel = computed(() => {
  const d = new Date()
  const week = ['日', '一', '二', '三', '四', '五', '六'][d.getDay()]
  return `${d.getMonth() + 1} 月 ${d.getDate()} 日 · 星期${week}`
})

onMounted(async () => {
  // 待办刷新：入口动作要即时，不等 App.vue 的窗口聚焦 / 定时周期
  try {
    await workbenchStore.load()
  } catch (e) {
    console.error('今日页刷新待办失败:', e)
  }
  // 统计口径：单次 today_stats + daily_counts，两个"本地今日"切窗都在 SQL 完成
  // （见组件头注释）。两者互不依赖，并发发出；任一失败只损失自己那一块，
  // 不阻塞另一块渲染——Overview 在 stats 缺失时会退回 displayArticles 口径。
  const [statsRes, dailyRes] = await Promise.allSettled([
    invoke<TodayStats>('today_stats'),
    invoke<DailyCount[]>('daily_counts', { days: 7 }),
  ])
  if (statsRes.status === 'fulfilled') {
    stats.value = statsRes.value
  } else {
    console.error('今日页加载统计失败:', statsRes.reason)
  }
  if (dailyRes.status === 'fulfilled') {
    daily.value = dailyRes.value
  } else {
    console.error('今日页加载 7 日新增失败:', dailyRes.reason)
  }
})

/** 去周复盘：确定意图用 setMainView，不用 toggle（理由见 ResearchWorkbench.onGotoReview） */
function gotoReview() {
  uiStore.setMainView('review')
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
  gap: var(--sp-4);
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
/* 日期标题：事实性、安静，不用渐变/大字号撑排场 */
.tv-date {
  margin: 0;
  padding: 0 var(--sp-1);
  font-size: var(--fs-modal-section);
  font-weight: 600;
  color: var(--text-primary);
  line-height: var(--lh-modal-section);
}
/* ── KPI 网格 ──
   三张等宽卡：数字 32px 等宽栈 + 收紧字距（--ls-tight），标签压到 11px。
   终端读数的层级是"数字大、标签小"，靠字号差 3 倍把注意力钉在数字上；
   卡片的 1px 描边 + 顶部内高光（--hi-top）让它在浅底上读作"一块面板"，
   而不是三段浮在空气里的文字。 */
.tv-kpi {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: var(--sp-2);
}
.kpi-card {
  display: flex;
  flex-direction: column;
  gap: 1px;
  padding: var(--sp-3) var(--sp-35);
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: var(--r-lg);
  box-shadow: var(--shadow-xs), var(--hi-top);
  min-width: 0;
}
.kpi-k {
  font-size: 11px;
  line-height: 1.4;
  color: var(--text-tertiary);
  /* 11px 的中文标签在默认字距下会糊，放一点点回去 */
  letter-spacing: var(--ls-wide);
}
.kpi-v {
  font-family: var(--font-num);
  font-variant-numeric: tabular-nums;
  font-size: 32px;
  font-weight: 600;
  line-height: 1.15;
  letter-spacing: var(--ls-tight);
  color: var(--text-primary);
}
/* 今日新增是唯一带色的数字：它是"今天有东西进来"的信号 */
.kpi-v.accent {
  color: var(--primary-text);
}
.kpi-sub {
  font-size: 11px;
  line-height: 1.4;
  color: var(--text-tertiary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* ── 近 7 日柱状 ──
   柱子用 flex 均分，今天那根走主色、其余走中性填充：颜色只用来回答
   "哪根是今天"，不承担"多与少"——多少由高度表达，两套编码不混用。 */
.tv-spark {
  padding: var(--sp-3) var(--sp-35) var(--sp-2);
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: var(--r-lg);
  box-shadow: var(--shadow-xs), var(--hi-top);
}
.spark-head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: var(--sp-2);
  margin-bottom: var(--sp-2);
}
.spark-title {
  font-size: var(--fs-xs);
  font-weight: 500;
  color: var(--text-secondary);
}
.spark-stat {
  font-size: 11px;
  color: var(--text-tertiary);
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}
.spark-stat b {
  font-family: var(--font-num);
  font-size: var(--fs-xs);
  font-weight: 600;
  color: var(--text-primary);
}
.spark-dot {
  display: inline-block;
  width: 3px;
  height: 3px;
  margin: 0 6px;
  border-radius: 50%;
  background: var(--text-tertiary);
  vertical-align: middle;
}
.spark-bars {
  display: flex;
  align-items: flex-end;
  gap: var(--sp-1);
  height: 84px;
}
.bar-col {
  flex: 1 1 0;
  min-width: 0;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: flex-end;
  gap: 3px;
}
.bar-val {
  font-family: var(--font-num);
  font-size: 10px;
  font-variant-numeric: tabular-nums;
  line-height: 1;
  color: var(--text-tertiary);
}
.bar {
  width: 100%;
  max-width: 26px;
  border-radius: 3px 3px 1px 1px;
  background: var(--fill-secondary);
  transition: background var(--m-state) var(--m-ease-out);
}
.bar-col:hover .bar {
  background: color-mix(in srgb, var(--primary) 26%, var(--fill-secondary));
}
.bar-col.today .bar {
  background: var(--primary);
}
.bar-label {
  font-size: 10px;
  line-height: 1;
  color: var(--text-tertiary);
}
.bar-col.today .bar-label {
  color: var(--primary-text);
  font-weight: 600;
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
  background: var(--tone-ok, var(--primary));
}
.tv-hint {
  margin: 0;
  padding: 0 var(--sp-1);
  font-size: var(--fs-modal-meta);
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
