<template>
  <!-- 底部状态栏：应用级常驻信息层（26px）。
       与 TitleBar 的分工是「窗口级 vs 应用级」——窗口控制、当前视图在顶部；
       数据口径、同步状态、快捷键入口在底部。此前这些全挤在 TitleBar 的 44px 里，
       顶部既在报数据又在管窗口，读起来像仪表盘而不是标题栏。 -->
  <div class="statusbar">
    <!-- 左：运行状态。同步中显示琥珀点，空闲显示绿点；点不做动画，
         状态栏是"余光信息"，动起来会持续抢注意力。 -->
    <div class="sb-group">
      <span class="sb-dot" :class="feedsStore.loading ? 'is-busy' : 'is-ok'"></span>
      <span class="sb-text">{{ feedsStore.loading ? '同步中' : '已同步' }}</span>
      <span class="sb-div" aria-hidden="true"></span>
      <span class="sb-text">{{ feedsStore.feeds.length }} 个订阅源</span>
    </div>

    <!-- 右：数据口径 + 快捷键入口。
         未读取订阅源角标之和（已读即时联动），今日取 today_stats。
         状态栏不再重复「待读」——那是列表栏今日概览的职责，它讲的是
         "当前筛选范围内还剩多少"，与这里的全库口径不是一回事。 -->
    <div class="sb-group sb-group--right">
      <span class="sb-metric" :class="{ flashing }">
        <span class="sb-k">未读</span>
        <span class="sb-v">{{ formatNum(unreadTotal) }}</span>
      </span>
      <span class="sb-metric" :class="{ flashing }">
        <span class="sb-k">今日</span>
        <span class="sb-v sb-v--accent">+{{ formatNum(todayNew) }}</span>
      </span>
      <span class="sb-div" aria-hidden="true"></span>
      <button class="sb-btn" title="快捷键一览（?）" @click="openShortcuts">
        <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round">
          <rect x="2" y="5" width="20" height="14" rx="2"></rect>
          <path d="M6 9h.01M10 9h.01M14 9h.01M18 9h.01M6 13h.01M18 13h.01M9 13h6"></path>
          <path d="M8 17h8"></path>
        </svg>
        <span>快捷键</span>
      </button>
    </div>
  </div>
</template>

<script setup lang="ts">
/**
 * 底部状态栏
 *
 * # 为什么从 TitleBar 搬下来
 * 顶部 44px 同时承载窗口控制、视图名、三组数据、主题与设置按钮，四类东西
 * 语义层级不同却共用一行，结果是品牌名被数字挤到最左、数据像"标题的一部分"。
 * 拆开之后顶部只回答"我在哪个窗口、看什么"，底部只回答"整体是什么状态"。
 *
 * # 数据口径
 * - `未读`：订阅源角标之和。不用 today_stats.unread_total——后者是打开应用
 *   时的快照，标已读后不会变，而角标随每次已读即时更新。
 * - `今日 +N`：today_stats.todayNew（今日新增），由 unreadTotal 变化触发
 *   400ms 防抖重拉（读掉一篇会同时改变这两个数）。
 *
 * # 与列表栏的分工
 * 列表栏顶部的 TodayOverview 讲"当前筛选范围内"的待读与待处理；
 * 本状态栏讲全库口径。两者数字可以不同，这是有意的分层，不是重复。
 */

import { ref, computed, watch, onMounted, onUnmounted } from 'vue'
import { useFeedsStore } from '@/stores/feeds'
import type { TodayStats } from '@/types'

const feedsStore = useFeedsStore()

/** 今日统计缓存（today_stats） */
const todayStats = ref<TodayStats | null>(null)

/** 未读总量：订阅源角标之和 */
const unreadTotal = computed(() =>
  feedsStore.feeds.reduce((sum, f) => sum + (f.unread_count || 0), 0),
)

/** 今日新增数 */
const todayNew = computed(() => todayStats.value?.todayNew ?? 0)

/**
 * 千分位格式化
 * @param n - 原始数值
 * @returns 带千分位的字符串（1284 → 1,284）
 */
function formatNum(n: number): string {
  return n.toLocaleString('en-US')
}

/** 数字变化时的短促高亮：让"数字动了"被看见，否则状态栏是一张静态表 */
const flashing = ref(false)
let flashTimer: ReturnType<typeof setTimeout> | null = null

/**
 * 触发一次高亮闪动（420ms 后自动熄灭）
 * @returns 无返回值
 */
function flash(): void {
  flashing.value = true
  if (flashTimer) clearTimeout(flashTimer)
  flashTimer = setTimeout(() => (flashing.value = false), 420)
}

/** 今日统计的重拉定时器（已读会同时改变未读总数与今日新增） */
let statsTimer: ReturnType<typeof setTimeout> | null = null

/**
 * 拉取今日统计
 *
 * 失败静默：非 Tauri 环境（浏览器预览）下状态栏退化为只显示未读总量，
 * 不该因为一个附加指标就在控制台刷错误。
 *
 * @returns 无返回值；结果写入 todayStats
 */
async function loadStats(): Promise<void> {
  try {
    const { invoke } = await import('@tauri-apps/api/core')
    todayStats.value = await invoke<TodayStats>('today_stats')
  } catch (e) {
    console.warn('读取今日统计失败:', e)
  }
}

/** 未读总数变化 ⇒ 用户刚读了一篇，防抖后重拉今日口径并闪一次 */
watch(unreadTotal, () => {
  flash()
  if (statsTimer) clearTimeout(statsTimer)
  statsTimer = setTimeout(() => void loadStats(), 400)
})

/**
 * 唤起快捷键一览
 *
 * 与 TitleBar 唤起设置同一套做法：派发 window 事件，由 App.vue 控制模态显隐，
 * 状态栏不持有模态组件实例。
 *
 * @returns 无返回值
 */
function openShortcuts(): void {
  window.dispatchEvent(new CustomEvent('open-shortcuts'))
}

onMounted(() => {
  void loadStats()
})

onUnmounted(() => {
  if (flashTimer) clearTimeout(flashTimer)
  if (statsTimer) clearTimeout(statsTimer)
})
</script>

<style scoped>
.statusbar {
  flex-shrink: 0;
  height: var(--sbbar-h);
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--sp-3);
  padding: 0 var(--sp-3);
  /* 与订阅栏、列表栏同材质：状态栏属于"导航面"而非"纸面"，
     它不该比正文纸色更亮，否则视线会被底部拉走。 */
  background: var(--surface-muted);
  border-top: 1px solid var(--shell-hair);
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
  user-select: none;
}

.sb-group {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  min-width: 0;
}

/* 同步状态点：4px 足够，状态栏里不需要更大的信号 */
.sb-dot {
  width: 5px;
  height: 5px;
  border-radius: 50%;
  flex-shrink: 0;
}
.sb-dot.is-ok { background: var(--success); }
.sb-dot.is-busy { background: var(--warning); }

.sb-text {
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

/* 组内分隔：1px × 10px，比整条竖线轻，只做"这两段不是一件事"的提示 */
.sb-div {
  width: 1px;
  height: 10px;
  background: var(--shell-hair);
  flex-shrink: 0;
}

.sb-metric {
  display: inline-flex;
  align-items: baseline;
  gap: var(--sp-05);
  transition: color var(--m-state) var(--m-ease-out);
}

/* 标签 11px / 数值等宽：一排数字要能纵向对齐成列 */
.sb-k {
  font-size: 11px;
  color: var(--text-tertiary);
}

.sb-v {
  font-family: var(--font-num);
  font-variant-numeric: tabular-nums;
  font-size: var(--fs-xs);
  color: var(--text-secondary);
}

.sb-v--accent { color: var(--text-secondary); }

/* 变化闪动：只提亮数值，不动布局 */
.sb-metric.flashing .sb-v { color: var(--primary-text); }

.sb-btn {
  display: inline-flex;
  align-items: center;
  gap: var(--sp-05);
  height: 18px;
  padding: 0 var(--sp-1);
  border: none;
  border-radius: var(--r-sm);
  background: none;
  color: var(--text-tertiary);
  font-family: inherit;
  font-size: 11px;
  cursor: pointer;
  transition: background var(--m-tap) var(--m-ease-out), color var(--m-tap) var(--m-ease-out);
}
.sb-btn:hover {
  background: var(--fill);
  color: var(--text-secondary);
}

/* 窄窗口先收附加信息，与 TitleBar ticker 同一策略：
   1024 以下只留未读，快捷键入口隐去（`?` 键仍然可用）。 */
@media (max-width: 1024px) {
  .sb-btn span { display: none; }
  .sb-group:first-child .sb-text:nth-of-type(2),
  .sb-group:first-child .sb-div { display: none; }
}
</style>
