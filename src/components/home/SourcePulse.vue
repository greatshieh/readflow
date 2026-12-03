<template>
  <!-- 首页右栏「来源分布」：回答"今天的文章从哪儿来"。
       原来这里是一根 7 日柱状图——它说的是"我最近几天收得多不多"，
       与"今天发生了什么"无关，而且和段一的三个数字重复。 -->
  <section class="sp" aria-label="今日来源分布">
    <header class="sp-head">
      <span class="sp-title">{{ byIndustry ? '今日行业分布' : '今日来源分布' }}</span>
      <span class="sp-note">按今日条数</span>
    </header>

    <ul v-if="rows.length" class="sp-list">
      <li v-for="row in rows" :key="row.key" class="sp-row">
        <div class="sp-line">
          <span class="sp-name">{{ row.name }}</span>
          <span class="sp-count">{{ row.count }}</span>
        </div>
        <!-- 占比用一条底纹条表达，宽度归一到最大那条：
             这是"相对量级"，不是精确比例，不需要坐标轴 -->
        <span class="sp-bar" aria-hidden="true">
          <span class="sp-fill" :style="{ width: barWidth(row.count) }"></span>
        </span>
        <p class="sp-latest" :title="row.latestTitle">{{ row.latestTitle }}</p>
      </li>
    </ul>

    <p v-else class="sp-empty">
      {{ loading ? '正在统计今天的来源…' : '今天还没有文章进来' }}
    </p>
  </section>
</template>

<script setup lang="ts">
/**
 * 首页今日来源分布
 *
 * # 为什么先按来源、有条件才按行业
 * 行业标签要用户手动给源打，刚装好时一个都没有。此时若强行按行业呈现，
 * 只会得到一行「其他」。所以默认按来源聚合——它永远有数据；一旦打过标签的
 * 源占到今日文章一半以上，自动切到行业维度，版面不变、含义升级。
 *
 * # 为什么"一半以上"而不是"有一条标签就切"
 * 一半源打了标、一半没打时，行业视图会出现"半导体 62 / 其他 88"这种
 * 失衡结果，读起来比按源更糊涂。等覆盖过半再切，切换那天的图才真的更有用。
 *
 * # 为什么每条要带最新标题
 * 只有"金融时报 12 篇"是一句统计；带上"12 篇里最新那篇讲什么"，
 * 这一栏才回答了"这个源今天在说什么"。截断到一行，读不完就悬停看全文。
 */
import { computed } from 'vue'
import type { TodaySource } from '@/types'

const props = defineProps<{
  /** 今日各源产出量（后端按条数降序，最多 8 条） */
  sources: TodaySource[]
  /** 是否加载中（决定空态文案） */
  loading: boolean
}>()

/** 最多铺几行：再多会让右栏比左栏长出一大截 */
const MAX_ROWS = 6
/** 已打标源的条数占今日总数多少时切到行业维度 */
const INDUSTRY_SWITCH_RATIO = 0.5

interface PulseRow {
  key: string
  name: string
  count: number
  latestTitle: string
}

/** 打过行业标签的源是否已占多数 */
const byIndustry = computed(() => {
  const tagged = props.sources.filter((s) => s.industry)
  const total = props.sources.reduce((n, s) => n + s.count, 0)
  if (tagged.length < 2 || total === 0) return false
  return tagged.reduce((n, s) => n + s.count, 0) / total >= INDUSTRY_SWITCH_RATIO
})

/** 实际渲染的行：按来源，或按行业合并 */
const rows = computed<PulseRow[]>(() => {
  if (!byIndustry.value) {
    return props.sources.slice(0, MAX_ROWS).map((s) => ({
      key: s.name,
      name: s.name,
      count: s.count,
      latestTitle: s.latestTitle,
    }))
  }

  // 行业维度：没打标的归「其他」。latestTitle 取该行业里第一条（即条数最多的源），
  // 不重新查库——首页不值得为一行小字多一次 IPC。
  const map = new Map<string, PulseRow>()
  for (const s of props.sources) {
    const name = s.industry || '其他'
    const hit = map.get(name)
    if (hit) hit.count += s.count
    else map.set(name, { key: name, name, count: s.count, latestTitle: s.latestTitle })
  }
  // 「其他」沉底：它是兜底桶，不该排在第一行
  return [...map.values()]
    .sort((a, b) => {
      if (a.name === '其他') return 1
      if (b.name === '其他') return -1
      return b.count - a.count
    })
    .slice(0, MAX_ROWS)
})

/** 条宽：归一到最大那条（最小 6%，否则 1 篇的源看起来像没有） */
const maxCount = computed(() => Math.max(1, ...rows.value.map((r) => r.count)))
function barWidth(count: number): string {
  return `${Math.max(6, Math.round((count / maxCount.value) * 100))}%`
}
</script>

<style scoped>
.sp {
  display: flex;
  flex-direction: column;
  gap: var(--sp-2);
  padding: var(--sp-3) var(--sp-35);
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: var(--r-lg);
  box-shadow: var(--shadow-xs), var(--hi-top);
  min-width: 0;
}

.sp-head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: var(--sp-2);
}
.sp-title {
  font-size: var(--fs-xs);
  font-weight: 500;
  color: var(--text-secondary);
}
.sp-note {
  font-size: 11px;
  color: var(--text-tertiary);
}

.sp-list {
  margin: 0;
  padding: 0;
  list-style: none;
  display: flex;
  flex-direction: column;
  gap: var(--sp-2);
}

.sp-row {
  display: flex;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
}
.sp-line {
  display: flex;
  align-items: baseline;
  gap: var(--sp-2);
}
.sp-name {
  flex: 1 1 auto;
  min-width: 0;
  font-size: var(--fs-sm);
  color: var(--text-primary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.sp-count {
  flex: none;
  font-family: var(--font-num);
  font-size: var(--fs-xs);
  font-variant-numeric: tabular-nums;
  color: var(--text-secondary);
}
.sp-bar {
  display: block;
  height: 3px;
  border-radius: var(--r-pill);
  background: var(--fill-secondary);
  overflow: hidden;
}
.sp-fill {
  display: block;
  height: 100%;
  border-radius: var(--r-pill);
  background: var(--primary);
  opacity: 0.75;
}

/* 最新标题：一行截断。它说明"这个源今天在说什么"，不是完整摘要 */
.sp-latest {
  margin: 0;
  font-size: 11px;
  line-height: 1.5;
  color: var(--text-tertiary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.sp-empty {
  margin: 0;
  padding: var(--sp-2) 0;
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
}
</style>
