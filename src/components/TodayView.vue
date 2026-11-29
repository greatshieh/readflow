<template>
  <!-- 今日页：主屏形态的"今天"。
       不再只是复用列表栏顶部两个摘要条——今日页是桌面应用的"开机第一站"，
       必须永远有内容、口径自洽：日期标题 + 库级读数 + 待办（或设计过的空态）。 -->
  <div class="today-view">
    <div class="tv-inner">
      <!-- 日期标题：今天页的身份标识，替代被删掉的问候语——标题放事实，不放寒暄 -->
      <h2 class="tv-date">{{ dateLabel }}</h2>

      <!-- 库级读数：stats 来自 today_stats 命令（SQL 本地日切窗，口径归位数据层） -->
      <TodayOverview :stats="stats ?? undefined" zero-state />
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
import type { TodayStats } from '@/types'
import TodayOverview from './TodayOverview.vue'
import TodayBar from './TodayBar.vue'

const uiStore = useUiStore()
const workbenchStore = useWorkbenchStore()

/** 后端统计结果（失败时保持 null，Overview 自动回退旧的本地口径） */
const stats = ref<TodayStats | null>(null)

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
  // 统计口径：单次 today_stats，SQL 完成"本地今日"切窗（见组件头注释）。
  // 失败不阻塞页面（Overview 退回 displayArticles 口径）
  try {
    stats.value = await invoke<TodayStats>('today_stats')
  } catch (e) {
    console.error('今日页加载统计失败:', e)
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
  width: min(620px, 100%);
  padding: var(--sp-5);
  display: flex;
  flex-direction: column;
  gap: var(--sp-3);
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
