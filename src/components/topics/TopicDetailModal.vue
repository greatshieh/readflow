<template>
  <!-- 主题详情：一个主题能看到的全部三段——近 30 天事件 / 关联论点 / 文章。
       做成弹窗而不是页签内的第二栏：主题列表本身要占满宽度（定义可能很长），
       详情是"点开一个看"的偶发动作，把列表挤成 1/3 宽会牺牲日常扫视。 -->
  <BaseModal :open="open" :title="digest?.topic.name || '主题详情'" size="lg" @close="emit('close')">
    <div class="td-head">
      <div class="td-head-text">
        <span class="td-title">{{ digest?.topic.name || '主题详情' }}</span>
        <span v-if="digest?.topic.industryName" class="td-industry">{{ digest.topic.industryName }}</span>
      </div>
      <button class="td-close" type="button" aria-label="关闭" @click="emit('close')">×</button>
    </div>

    <div v-if="loading" class="td-loading">加载中…</div>
    <div v-else-if="error" class="td-error">
      <p>{{ error }}</p>
      <button class="btn btn-sm btn-quiet" type="button" @click="load(days)">重试</button>
    </div>

    <div v-else-if="digest" class="td-body">
      <!-- 定义放在最前：它是这个主题的"边界"，下面三段内容是否该在这里，
           全靠这句话解释。藏起来会让「为什么这篇算这个主题」无从判断。 -->
      <p v-if="digest.topic.definition" class="td-def">{{ digest.topic.definition }}</p>
      <div class="td-stats">
        <span>{{ digest.topic.articleCount }} 篇文章</span>
        <span>近 30 天 {{ digest.topic.eventCount30d }} 条事件</span>
        <span v-if="digest.topic.status === 'archived'" class="td-off">已归档</span>
      </div>

      <!-- 窗口切换：默认近 30 天，看历史时切到全部。0 = 全部，与时间线同一套语义 -->
      <div class="td-seg">
        <button
          v-for="opt in DAY_OPTIONS"
          :key="opt.value"
          class="td-seg-btn"
          :class="{ active: days === opt.value }"
          type="button"
          @click="load(opt.value)"
        >
          {{ opt.label }}
        </button>
      </div>

      <section class="td-sec">
        <h4 class="td-sec-title">事件 <span class="td-sec-count">{{ digest.events.length }}</span></h4>
        <p v-if="digest.events.length === 0" class="td-sec-empty">
          这个窗口内没有事件。可能是文章还没抽取，或这段时间确实没动静。
        </p>
        <ul v-else class="td-events">
          <li v-for="ev in digest.events" :key="ev.id" class="td-event">
            <span class="td-event-date">{{ ev.display_date || '日期未知' }}</span>
            <span class="td-event-entity">{{ ev.entity_name }}</span>
            <span class="td-event-fact">{{ ev.fact }}</span>
            <span v-if="ev.sentiment === 'negative'" class="td-chip bad">利空</span>
            <span v-else-if="ev.sentiment === 'positive'" class="td-chip good">利好</span>
          </li>
        </ul>
      </section>

      <section class="td-sec">
        <h4 class="td-sec-title">关联论点 <span class="td-sec-count">{{ digest.theses.length }}</span></h4>
        <p v-if="digest.theses.length === 0" class="td-sec-empty">
          还没有论点把证据挂到这个主题的文章上。在时间线或正文里挂一条，就会出现在这里。
        </p>
        <ul v-else class="td-theses">
          <li v-for="t in digest.theses" :key="t.id" class="td-thesis">
            <span class="td-thesis-text">{{ t.statement }}</span>
            <span class="td-thesis-meta">{{ statusLabel(t.status) }} · 置信 {{ t.confidence }}/5</span>
          </li>
        </ul>
      </section>

      <section class="td-sec">
        <h4 class="td-sec-title">文章 <span class="td-sec-count">{{ digest.articles.length }}</span></h4>
        <p v-if="digest.articles.length === 0" class="td-sec-empty">
          没有文章归属到这个主题。抽取只对新文章生效——建好主题后入库的文章才会被标上。
        </p>
        <ul v-else class="td-articles">
          <li v-for="a in digest.articles" :key="a.id" class="td-article">
            <div class="td-article-main">
              <span class="td-article-title" :title="a.title">{{ a.title }}</span>
              <span class="td-article-meta">
                {{ a.publishedAt.slice(0, 10) }}<template v-if="a.sourceName"> · {{ a.sourceName }}</template>
                <span class="td-chip" :class="a.source === 'manual' ? 'manual' : 'ai'">
                  {{ a.source === 'manual' ? '手标' : 'AI 标' }}
                </span>
              </span>
            </div>
            <button class="btn btn-sm btn-quiet" type="button" @click="emit('open-article', a.id)">
              打开
            </button>
          </li>
        </ul>
        <p v-if="digest.articles.length >= MAX_ARTICLES" class="td-more">
          只显示最近 {{ MAX_ARTICLES }} 篇。更早的到时间线按主题筛。
        </p>
      </section>
    </div>
  </BaseModal>
</template>

<script setup lang="ts">
/**
 * 主题详情弹窗
 *
 * # 三段各自的来路（决定了它们为什么会缺）
 * - 事件：按「该主题下的文章」从时间线那条统一查询里筛出来，所以窗口语义与时间线完全一致；
 * - 论点：由证据链**反查**（证据指向本主题的文章 / 事件 / 高亮）。论点本身没有 `topic_id`，
 *   存一份就是第二份真相——改证据时必然不同步；
 * - 文章：`article_topics` 的直接结果，带 `source` 区分 AI 标与手标。
 *
 * 三段都可能为空，且**空的原因各不相同**。所以每段都给一句针对性的空态说明，
 * 而不是统一写"暂无数据"——那句话对三种情况都不成立，等于什么都没说。
 */

import { ref, watch } from 'vue'
import BaseModal from '@/components/BaseModal.vue'
import { useTopicsStore, type TopicDigest } from '@/stores/topics'

const props = defineProps<{
  /** 是否打开 */
  open: boolean
  /** 要看的主题 id；null = 未指定（弹窗保持关闭态） */
  topicId: number | null
}>()

const emit = defineEmits<{
  (e: 'close'): void
  /** 点某篇文章的「打开」：由宿主先离开工作台，再走统一的文章编排 */
  (e: 'open-article', articleId: number): void
}>()

const store = useTopicsStore()

/** 与后端 `topics::ARTICLES_LIMIT` 一致；改一处必须改两处 */
const MAX_ARTICLES = 30

const DAY_OPTIONS = [
  { value: 30, label: '近 30 天' },
  { value: 0, label: '全部' },
] as const

const digest = ref<TopicDigest | null>(null)
const loading = ref(false)
const error = ref<string | null>(null)
/** 当前事件窗口（0 = 全部） */
const days = ref<number>(30)

/**
 * 拉取详情
 *
 * 失败时清空 digest 并把原因留在 `error`：留着旧数据配一条错误，
 * 用户会以为"这个主题就是这些内容，只是加载报了个错"，从而按旧内容做判断。
 *
 * @param d - 事件窗口天数（0 = 全部）
 */
async function load(d: number) {
  if (props.topicId === null) return
  days.value = d
  loading.value = true
  error.value = null
  try {
    digest.value = await store.digest(props.topicId, d)
  } catch (e) {
    digest.value = null
    error.value = e instanceof Error ? e.message : String(e)
  } finally {
    loading.value = false
  }
}

// 打开或换主题时重拉：弹窗常驻挂载，不重置会先显示上一个主题的内容
watch(
  () => [props.open, props.topicId] as const,
  ([open, id]) => {
    if (!open || id === null) return
    digest.value = null
    void load(30)
  },
  { immediate: true },
)

/** 论点状态的中文说法（与论点页签同一套，不在详情里另造一套词） */
function statusLabel(status: string): string {
  const map: Record<string, string> = {
    active: '跟踪中',
    confirmed: '已确认',
    refuted: '已被证伪',
    archived: '已归档',
  }
  return map[status] ?? status
}
</script>

<style scoped>
.td-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--sp-2);
  padding: var(--sp-35) var(--sp-4);
  border-bottom: 1px solid var(--border);
}
.td-head-text {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  min-width: 0;
}
.td-title {
  font-size: var(--fs-modal-title);
  font-weight: 600;
  line-height: var(--lh-modal-title);
  color: var(--text-primary);
}
.td-industry {
  font-size: 11px;
  padding: 1px 6px;
  border-radius: 999px;
  color: var(--text-secondary);
  background: var(--fill-secondary);
}
.td-close {
  border: none;
  background: none;
  cursor: pointer;
  font-size: var(--fs-xl);
  line-height: 1;
  min-width: 32px;
  min-height: 32px;
  display: grid;
  place-items: center;
  margin: -8px -8px -8px 0;
  color: var(--text-tertiary);
}
.td-close:hover {
  color: var(--text-primary);
}
.td-loading,
.td-error {
  padding: var(--sp-8) var(--sp-4);
  text-align: center;
  font-size: 12px;
  color: var(--text-secondary);
}
.td-error p {
  margin: 0 0 var(--sp-2);
  color: var(--text-primary);
}
/* 弹窗面板自身 overflow:hidden，滚动只能由内容区承担；
   min-height:0 是关键，否则 flex 子项不收缩、overflow 永远不生效 */
.td-body {
  padding: var(--sp-4);
  display: flex;
  flex-direction: column;
  gap: var(--sp-3);
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
}
.td-def {
  margin: 0;
  font-size: 12px;
  line-height: 1.7;
  color: var(--text-secondary);
}
.td-stats {
  display: flex;
  align-items: center;
  gap: var(--sp-3);
  font-size: 11px;
  color: var(--text-tertiary);
}
.td-off {
  padding: 1px 6px;
  border: 1px solid var(--border);
  border-radius: 999px;
}
.td-seg {
  display: inline-flex;
  gap: 2px;
  padding: 2px;
  background: var(--fill-secondary);
  border-radius: var(--r-md);
  align-self: flex-start;
}
.td-seg-btn {
  border: none;
  background: transparent;
  padding: 3px 10px;
  border-radius: calc(var(--r-md) - 2px);
  font-size: 11px;
  color: var(--text-secondary);
  cursor: pointer;
}
.td-seg-btn.active {
  background: var(--panel, #fff);
  color: var(--text-primary);
  box-shadow: var(--shadow-xs);
}
.td-sec {
  display: flex;
  flex-direction: column;
  gap: var(--sp-05);
}
.td-sec-title {
  margin: var(--sp-2) 0 0;
  font-size: 12px;
  font-weight: 600;
  color: var(--text-primary);
  display: flex;
  align-items: center;
  gap: var(--sp-1);
}
.td-sec-count {
  font-weight: 400;
  color: var(--text-tertiary);
}
.td-sec-empty {
  margin: 0;
  font-size: 12px;
  line-height: 1.7;
  color: var(--text-secondary);
}
.td-events,
.td-theses,
.td-articles {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
}
.td-event {
  display: flex;
  align-items: baseline;
  gap: var(--sp-2);
  padding: var(--sp-05) 0;
  border-bottom: 1px solid var(--border);
  font-size: 12px;
  line-height: 1.6;
}
.td-event:last-child {
  border-bottom: none;
}
.td-event-date {
  flex: 0 0 auto;
  font-variant-numeric: tabular-nums;
  color: var(--text-tertiary);
  font-size: 11px;
}
.td-event-entity {
  flex: 0 0 auto;
  color: var(--text-secondary);
}
.td-event-fact {
  flex: 1 1 auto;
  color: var(--text-primary);
  min-width: 0;
}
.td-chip {
  flex: 0 0 auto;
  font-size: 10px;
  padding: 0 5px;
  border-radius: 999px;
  line-height: 1.7;
}
.td-chip.bad {
  color: var(--danger, #d33);
  background: color-mix(in srgb, var(--danger, #d33) 10%, transparent);
}
.td-chip.good {
  color: var(--success, #2e9e5b);
  background: color-mix(in srgb, var(--success, #2e9e5b) 10%, transparent);
}
.td-chip.ai {
  color: var(--text-tertiary);
  border: 1px solid var(--border);
}
.td-chip.manual {
  color: var(--primary-text);
  background: var(--primary-tint);
}
.td-thesis {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: var(--sp-3);
  padding: var(--sp-05) 0;
  border-bottom: 1px solid var(--border);
  font-size: 12px;
  line-height: 1.6;
}
.td-thesis:last-child {
  border-bottom: none;
}
.td-thesis-text {
  color: var(--text-primary);
  min-width: 0;
}
.td-thesis-meta {
  flex: 0 0 auto;
  font-size: 11px;
  color: var(--text-tertiary);
}
.td-article {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  padding: var(--sp-05) 0;
  border-bottom: 1px solid var(--border);
}
.td-article:last-child {
  border-bottom: none;
}
.td-article-main {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 1px;
}
.td-article-title {
  font-size: 12px;
  color: var(--text-primary);
  /* 标题可能很长：单行收口，完整标题在 title 提示与原文里看 */
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.td-article-meta {
  font-size: 11px;
  color: var(--text-tertiary);
  display: flex;
  align-items: center;
  gap: var(--sp-1);
}
.td-more {
  margin: var(--sp-1) 0 0;
  font-size: 11px;
  color: var(--text-tertiary);
}
</style>
