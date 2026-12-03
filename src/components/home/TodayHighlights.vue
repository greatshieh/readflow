<template>
  <!-- 首页「今日要闻」：段一的主体。
       段一头上的数字只回答"进了多少"，这里回答"进了什么"——
       没有这一块，首页就只是一块读数面板，用户看完数字还得去别处找内容。 -->
  <div class="th">
    <!-- 加载态：五行骨架，高度与真实条目一致，数据回来时不会跳版 -->
    <ul v-if="loading" class="th-list" aria-hidden="true">
      <li v-for="n in 5" :key="n" class="th-skel">
        <span class="skel-line w90"></span>
        <span class="skel-line w100"></span>
        <span class="skel-line w35"></span>
      </li>
    </ul>

    <ul v-else-if="items.length" class="th-list">
      <li
        v-for="(it, i) in items"
        :key="it.id"
        class="th-item"
        :class="{ read: it.isRead }"
        role="button"
        tabindex="0"
        :title="`预览：${it.title}`"
        @click="emit('peek', i)"
        @keydown.enter.prevent="emit('peek', i)"
        @keydown.space.prevent="emit('peek', i)"
      >
        <h4 class="th-title">{{ it.title }}</h4>
        <p v-if="it.summary" class="th-sum">{{ it.summary }}</p>
        <p class="th-meta">
          <span class="th-src">{{ it.feedName }}</span>
          <template v-if="it.publishedAt">
            <span class="th-sep" aria-hidden="true">·</span>
            <span>{{ formatDistance(it.publishedAt) }}</span>
          </template>
          <span v-if="it.isRead" class="th-read">已读</span>
        </p>
      </li>
    </ul>

    <!-- 查询失败与"今天没有文章"必须分开：前者要重试，后者要加源 -->
    <div v-else-if="error" class="th-state">
      <span class="th-dot warn" aria-hidden="true"></span>
      <span>今日要闻没能加载出来：{{ error }}</span>
      <button class="th-retry" type="button" @click="emit('retry')">重试</button>
    </div>

    <div v-else class="th-state">
      <span class="th-dot" aria-hidden="true"></span>
      <span>今天还没有文章。添加订阅源或导入 OPML 后，这里会按相关度列出当天最该看的几条。</span>
    </div>

    <!-- 排序口径写在这里：不写的话，用户会以为列表漏了最新的一篇 -->
    <p v-if="items.length" class="th-foot">
      按相关度排序，同一来源最多 2 条 · 今日共 {{ total }} 篇 · 点开看全文
      <button class="th-link" type="button" @click="emit('open-all')">去列表看全部 →</button>
    </p>
  </div>
</template>

<script setup lang="ts">
/**
 * 首页今日要闻
 *
 * # 为什么由宿主传数据而不是自己取
 * 同一份 `today_highlights` 还要给右栏的来源分布用。组件各自 invoke 一次
 * 等于同一张表查两遍，而且两次结果可能落在不同的时间点（中间刚好刷新过），
 * 首屏会出现"要闻里 6 个源、来源分布里 7 个源"。一次取、分发下去。
 *
 * # 为什么点击是"预览"而不是直接跳到阅读区
 * 十条要闻是扫读场景：逐条点进去、再退回首页，等于把首页当成目录用。
 * 点开后由宿主的速览弹窗就地给出全文与 AI 摘要，想深读再从弹窗进阅读区。
 * 这里只负责报下标——弹窗需要知道"这是第几条"，才能用 ←/→ 继续往下翻。
 *
 * # 为什么摘要是两行而不是一行
 * 一行只够读标题的重复表述；两行能读到"谁、对谁、多少"。超过两行则整块
 * 变成正文预览，首屏放不下 10 条。
 */
import type { TodayHighlight } from '@/types'
import { formatDistance } from '@/utils/format'

defineProps<{
  /** 要闻条目（后端已排序、同源已去重） */
  items: TodayHighlight[]
  /** 是否加载中 */
  loading: boolean
  /** 加载失败原因（空串表示没失败） */
  error: string
  /** 今日文章总数，用于页脚的"共 N 篇" */
  total: number
}>()

const emit = defineEmits<{
  (e: 'retry'): void
  (e: 'open-all'): void
  /** 请求预览第 index 条（弹窗由宿主渲染） */
  (e: 'peek', index: number): void
}>()
</script>

<style scoped>
.th {
  display: flex;
  flex-direction: column;
  min-width: 0;
}

.th-list {
  margin: 0;
  padding: 0;
  list-style: none;
  display: flex;
  flex-direction: column;
}

/* 条目之间只用一根发丝线：首屏要读的是标题，不是六张卡片 */
.th-item {
  display: flex;
  flex-direction: column;
  gap: 3px;
  padding: var(--sp-3) var(--sp-35);
  border-top: 1px solid var(--shell-hair);
  border-radius: var(--r-md);
  cursor: pointer;
  min-width: 0;
  transition: background var(--m-tap) var(--m-ease-out);
}
.th-item:hover {
  background: var(--fill);
}
.th-item:focus-visible {
  outline: 2px solid var(--primary);
  outline-offset: -2px;
}
/* 已读降权而不是隐藏：今天读过什么也是"今天发生了什么"的一部分 */
.th-item.read .th-title {
  color: var(--text-secondary);
}
.th-item.read .th-sum {
  color: var(--text-tertiary);
}

.th-title {
  margin: 0;
  font-size: var(--fs-md);
  font-weight: 500;
  line-height: 1.45;
  color: var(--text-primary);
  /* 两行 clamp：标题是入口，摘要才是展开；三行标题会把 10 条撑成三屏 */
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}

.th-sum {
  margin: 0;
  font-size: var(--fs-sm);
  line-height: 1.6;
  color: var(--text-secondary);
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}

.th-meta {
  display: flex;
  align-items: center;
  gap: 6px;
  margin: 0;
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
  font-variant-numeric: tabular-nums;
}
.th-src {
  color: var(--text-secondary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  max-width: 40%;
}
.th-sep {
  color: var(--text-tertiary);
}
.th-read {
  margin-left: auto;
  padding: 0 6px;
  border-radius: var(--r-sm);
  background: var(--surface-muted);
  color: var(--text-tertiary);
  font-size: 10px;
  line-height: 1.6;
}

/* 骨架：与真实条目同高，数据回来时首屏不跳 */
.th-skel {
  display: flex;
  flex-direction: column;
  gap: 7px;
  padding: var(--sp-3) var(--sp-35);
  border-top: 1px solid var(--shell-hair);
}
.skel-line {
  display: block;
  height: 10px;
  border-radius: var(--r-sm);
  background: var(--fill-secondary);
  animation: th-pulse 1.4s ease-in-out infinite;
}
.skel-line.w90 { width: 90%; }
.skel-line.w100 { width: 100%; height: 9px; }
.skel-line.w35 { width: 35%; height: 8px; }
@keyframes th-pulse {
  0%, 100% { opacity: 0.65; }
  50% { opacity: 1; }
}

.th-state {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: var(--sp-3) var(--sp-4);
  border: 1px solid var(--shell-hair);
  border-radius: var(--r-md);
  background: var(--fill);
  font-size: var(--fs-sm);
  line-height: var(--lh-modal-body);
  color: var(--text-tertiary);
}
.th-dot {
  width: 8px;
  height: 8px;
  flex-shrink: 0;
  border-radius: 50%;
  background: var(--tone-green);
}
.th-dot.warn {
  background: var(--warning);
}
.th-retry {
  margin-left: auto;
  flex: none;
  border: 1px solid var(--border);
  background: var(--surface);
  color: var(--text-secondary);
  font: inherit;
  font-size: var(--fs-xs);
  padding: 2px 10px;
  border-radius: var(--r-sm);
  cursor: pointer;
}
.th-retry:hover {
  border-color: var(--primary);
  color: var(--primary);
}

.th-foot {
  display: flex;
  align-items: center;
  gap: var(--sp-1);
  margin: 0;
  padding: var(--sp-2) var(--sp-35) 0;
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
}
.th-link {
  border: none;
  background: none;
  padding: 0;
  font: inherit;
  color: var(--primary);
  cursor: pointer;
}
.th-link:hover {
  text-decoration: underline;
}
</style>
