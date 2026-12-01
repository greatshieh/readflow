<template>
  <!-- 右侧参考栏：正文右侧常驻的第三段空间。
       1920 视口下正文两侧各约 300px 留白——那不是留白，是**闲置的位置**：
       产品本来就需要它（AI 追问现在只能以浮层压在正文上），只是此前没有归属。
       现在把它交给「目录 + 追问」，正文不再被浮层遮挡，宽屏也不再用白边填充。

       窄窗（< 1580）整体不渲染，追问退回右下角 FAB，见 ContentColumn 的 railShown。 -->
  <aside class="reading-rail" aria-label="阅读参考栏">
    <!-- 页签：两组内容互斥且都常驻，用页签而不是折叠面板——
         折叠面板每次切换都要先把上一组收起来，读长文时会被反复打断。 -->
    <div class="rr-tabs" role="tablist" aria-label="参考栏内容">
      <button
        v-for="t in TABS"
        :key="t.key"
        type="button"
        class="rr-tab"
        :class="{ on: tab === t.key }"
        role="tab"
        :aria-selected="tab === t.key"
        @click="tab = t.key"
      >
        {{ t.label }}
      </button>
    </div>

    <!-- 目录：复用正文工具栏里的 ArticleToc（自带 IntersectionObserver 跟踪当前章节、
         点击按相对位移滚 scrollTop）。这里只改它的尺寸约束，不复制一套实现。 -->
    <div class="rr-body" v-if="tab === 'toc'">
      <ArticleToc v-if="toc.length" class="rr-toc" :items="toc" :scroll-el="scrollEl" />
      <p v-else class="rr-empty">本文没有小标题，目录无从生成。</p>

      <!-- 本篇读数：终端界面里"这篇文章多长"是决定读不读的第一信息 -->
      <footer class="rr-foot" v-if="article">
        <span>{{ wordCount.toLocaleString('en-US') }} 字</span>
        <span class="rr-dot" aria-hidden="true"></span>
        <span>约 {{ readMinutes }} 分钟</span>
      </footer>
    </div>

    <!-- 追问：与右下角 FAB 共用同一份会话状态（stores/articleChat）。
         停靠而非浮层：面板不再遮挡正文，这是把 AI 从"旁路工具"变成"并排工作面"的关键一步。 -->
    <div class="rr-body rr-body--chat" v-else>
      <ArticleChatPanel :article="article" :open="true" docked @close="tab = 'toc'" />
    </div>
  </aside>
</template>

<script setup lang="ts">
/**
 * 阅读参考栏（ReadingRail）
 *
 * # 职责
 * 正文右侧的常驻辅助栏，两组内容：
 * - 目录：当前文章的小标题（复用 ArticleToc，含当前章节高亮与跳转）；
 * - 追问：文章 AI 对话（复用 ArticleChatPanel，`docked` 形态填满本栏）。
 *
 * # 为什么是absolute而不是 flex 子项
 * 正文栏 `.content` 的内部是"工具条 → 标题 → 正文"的纵向流，其中标题与正文
 * 都靠 `max-width: var(--read-max) + margin: auto` 居中。把参考栏塞进这条流里，
 * 会让标题的居中基准变成"扣掉参考栏之后的宽度"，与正文错开 150px。
 * 所以参考栏浮在 `.content-column` 上，正文一侧用 padding-right 让出等宽空间——
 * 居中基准自然变成同一块内容盒，两者对齐由布局引擎保证，不靠手算。
 *
 * # 数据来源
 * 全部由宿主传入（目录、文章、滚动容器）。本组件不拉任何数据，
 * 也不持有会话状态——追问的消息在 store 里，切页签 / 关栏都不丢。
 */
import { computed, ref } from 'vue'
import type { Article } from '@/types'
import type { TocItem } from '@/utils/articleToc'
import ArticleToc from './ArticleToc.vue'
import ArticleChatPanel from './ArticleChatPanel.vue'

const props = defineProps<{
  /** 目录条目（由 ContentColumn 从正文 DOM 提取） */
  toc: TocItem[]
  /** 当前文章 */
  article: Article | null
  /** 正文滚动容器（目录跳转目标与观察器 root） */
  scrollEl: HTMLElement | null
}>()

type TabKey = 'toc' | 'chat'

const TABS: { key: TabKey; label: string }[] = [
  { key: 'toc', label: '目录' },
  { key: 'chat', label: '追问' },
]

/** 当前页签：默认目录（进入一篇文章时，"它讲了哪几段"比"提问"更常用） */
const tab = ref<TabKey>('toc')

/**
 * 正文字数（不含 HTML 标签）
 *
 * 中日韩字符按字计，西文按词计——混排文章里两种口径混算会得到一个
 * 既不是字也不是词的数字。这里按"字符数 / 2 + 词数"近似，
 * 只用于"约几分钟"的量级判断，不追求精确。
 */
const wordCount = computed(() => {
  const text = (props.article?.content ?? '').replace(/<[^>]*>/g, ' ').trim()
  if (!text) return 0
  // 中日韩：一字一计；其余：按空白切词
  const cjk = (text.match(/[\u4e00-\u9fa5]/g) ?? []).length
  const words = text.replace(/[\u4e00-\u9fa5]/g, ' ').split(/\s+/).filter(Boolean).length
  return cjk + words
})

/** 预计阅读时长（分钟）：中文按 400 字/分钟，向下取整但最少 1 分钟 */
const readMinutes = computed(() => Math.max(1, Math.round(wordCount.value / 400)))
</script>

<style scoped>
/* 定位：贴住正文栏右缘，占满整列高度（含顶端工具条那一带，
   否则栏顶会缺一口，看起来像被正文挤下去的半截抽屉） */
.reading-rail {
  position: absolute;
  top: 0;
  right: 0;
  bottom: 0;
  width: var(--read-rail-w);
  display: flex;
  flex-direction: column;
  background: var(--surface-muted);
  /* 与正文之间只留一条发丝线：参考栏是"同层工具"，不是独立弹层，
     用阴影或更重的边框会把它推到正文之上，读长文时会一直在余光里抢注意力 */
  border-left: 1px solid var(--border);
  z-index: 4;
}

.rr-tabs {
  display: flex;
  align-items: center;
  gap: var(--sp-1);
  height: var(--colhead-h);
  padding: 0 var(--sp-3);
  flex-shrink: 0;
  border-bottom: 1px solid var(--border);
}

.rr-tab {
  height: 24px;
  padding: 0 var(--sp-15);
  border: none;
  background: none;
  border-radius: var(--r-sm);
  font-family: inherit;
  font-size: var(--fs-sm);
  color: var(--text-secondary);
  cursor: pointer;
  transition:
    background var(--m-tap) var(--m-ease-out),
    color var(--m-tap) var(--m-ease-out);
}
.rr-tab:hover {
  color: var(--text-primary);
}
/* 选中：主色字 + 淡底。参考栏里的页签比标题栏那组更轻——这里是常驻面板，
   不需要"浮起的白片"这种强选中态去争夺注意力 */
.rr-tab.on {
  color: var(--primary-text);
  background: var(--primary-tint);
  font-weight: 500;
}

.rr-body {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  padding: var(--sp-2) var(--sp-2) 0;
}

/* 目录：ArticleToc 原本是为浮层写的（max-width 280、列表 max-height 52vh），
   放进常驻栏要解除这两条，否则栏里会留一大片空白且列表提前截断 */
.rr-toc {
  flex: 1;
  min-height: 0;
  max-width: none;
}
.rr-toc :deep(.toc-body) {
  max-width: none;
  height: 100%;
  min-height: 0;
}
/* 栏自身的页签已经写了"目录"，浮层里的那一行标题在这里是重复的信息 */
.rr-toc :deep(.toc-head) {
  display: none;
}
.rr-toc :deep(.toc-list) {
  max-height: none;
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  /* 列表右缘补 4px：滚动条压在文字上还是压在空白上，长目录里一眼能看出差别 */
  padding-right: var(--sp-05);
}

.rr-empty {
  margin: 0;
  padding: var(--sp-2) var(--sp-15);
  font-size: var(--fs-sm);
  line-height: 1.6;
  color: var(--text-tertiary);
}

.rr-foot {
  display: flex;
  align-items: center;
  gap: var(--sp-15);
  flex-shrink: 0;
  padding: var(--sp-2) var(--sp-15);
  margin-top: var(--sp-2);
  border-top: 1px solid var(--border);
  font-family: var(--font-num);
  font-variant-numeric: tabular-nums;
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
}

.rr-dot {
  width: 2px;
  height: 2px;
  border-radius: 50%;
  background: currentColor;
  opacity: 0.6;
}

/* 追问页：面板自身的内边距归零，由 rr-body 统一给，
   否则栏内会出现"栏边距 + 面板边距"两层叠加 */
.rr-body--chat {
  padding: 0;
}
</style>
