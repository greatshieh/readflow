<template>
  <!-- 右侧参考栏：正文右侧常驻的第三段空间。
       1920 视口下正文两侧各约 300px 留白——那不是留白，是**闲置的位置**：
       产品本来就需要它（AI 追问现在只能以浮层压在正文上），只是此前没有归属。
       现在把它交给「目录 + 追问」，正文不再被浮层遮挡，宽屏也不再用白边填充。

       窄窗（正文栏不足以容纳"栏宽 + 460 字正文"时）整体不渲染，追问退回右下角 FAB，
       见 ContentColumn 的 railShown。宽度本身可拖拽，见左缘分隔条。 -->
  <aside class="reading-rail" aria-label="阅读参考栏">
    <!-- 宽度分隔条：贴在本栏左缘，向左拖变宽。
         命中区 14px、视觉 2px（悬停才出现主色线）——与 App.vue 的三栏分隔条同一套
         语汇：2px 的线读作"分区边界"，14px 的命中区保证抓得住。 -->
    <div
      class="rr-resizer"
      :class="{ active: resizing }"
      title="拖拽调整参考栏宽度，双击复位"
      @mousedown="startResize"
      @dblclick="resetWidth"
    ></div>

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

    <!-- 笔记：本篇批注清单 + 引用了本篇的笔记（详见 ArticleNotesPanel） -->
    <div class="rr-body rr-body--notes" v-else-if="tab === 'notes'">
      <ArticleNotesPanel :article-id="article?.id ?? null" />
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
 * 正文右侧的常驻辅助栏，三组内容：
 * - 目录：当前文章的小标题（复用 ArticleToc，含当前章节高亮与跳转）；
 * - 笔记：本篇批注清单 + 引用了本篇的笔记（复用 ArticleNotesPanel）；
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
import { computed, onBeforeUnmount, ref } from 'vue'
import type { Article } from '@/types'
import type { TocItem } from '@/utils/articleToc'
import { useUiStore, RAIL_W_DEFAULT, RAIL_W_MIN, RAIL_W_MAX } from '@/stores/ui'
import ArticleToc from './ArticleToc.vue'
import ArticleChatPanel from './ArticleChatPanel.vue'
import ArticleNotesPanel from './ArticleNotesPanel.vue'

const props = defineProps<{
  /** 目录条目（由 ContentColumn 从正文 DOM 提取） */
  toc: TocItem[]
  /** 当前文章 */
  article: Article | null
  /** 正文滚动容器（目录跳转目标与观察器 root） */
  scrollEl: HTMLElement | null
}>()

type TabKey = 'toc' | 'notes' | 'chat'

const TABS: { key: TabKey; label: string }[] = [
  { key: 'toc', label: '目录' },
  // 「记」排在「问」之前：读完一段最常见的下一步是把想法写下来，
  // 追问是遇到疑问时才发生的事，频次低一档。
  { key: 'notes', label: '笔记' },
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

/* ─── 宽度拖拽 ────────────────────────────────────────────────────────────────
   与 App.vue 的 col-resizer 同一套约定：mousedown 里 preventDefault 阻断 WebView
   的原生文本选择；clientX 除以 `.app` 的 zoom 换算回布局像素——界面字体缩放开着时
   视觉像素 ≠ 布局像素，不换算会出现"手指移 1px、栏宽动 1.2px"的漂移。

   方向与本栏在右侧相符：指针左移（delta < 0）变宽，所以是 `startW - delta`。 */
const uiStore = useUiStore()
/** 是否正在拖拽（仅用于分隔条的激活态样式） */
const resizing = ref(false)
/** 拖拽起点快照：zoom 在开始时取一次，拖拽中途不会变 */
let resizeStart: { startX: number; startW: number; zoom: number } | null = null

/**
 * 按下左缘分隔条：开始拖拽
 *
 * @param e - 鼠标按下事件
 */
function startResize(e: MouseEvent): void {
  e.preventDefault()
  const appEl = document.querySelector('.app')
  resizeStart = {
    startX: e.clientX,
    startW: uiStore.railWidth,
    zoom: Number(appEl ? getComputedStyle(appEl).zoom : 1) || 1,
  }
  resizing.value = true
  document.body.style.cursor = 'col-resize'
  document.body.style.userSelect = 'none'
  window.addEventListener('mousemove', onResizeMove)
  window.addEventListener('mouseup', onResizeEnd)
}

/**
 * 拖拽中：实时写回宽度
 *
 * 实时而非"松手才落定"：与三栏分隔条手感一致，两套拖拽规则会让同一动作在
 * 不同位置表现不同。上下限与 store 导出的常量同一份，避免"拖到 400 显示 420"。
 *
 * @param e - 鼠标移动事件
 */
function onResizeMove(e: MouseEvent): void {
  if (!resizeStart) return
  const delta = (e.clientX - resizeStart.startX) / resizeStart.zoom
  uiStore.setRailWidth(Math.min(RAIL_W_MAX, Math.max(RAIL_W_MIN, resizeStart.startW - delta)))
}

/** 松手：卸载全局监听并恢复光标与文本选择 */
function onResizeEnd(): void {
  resizeStart = null
  resizing.value = false
  document.body.style.cursor = ''
  document.body.style.userSelect = ''
  window.removeEventListener('mousemove', onResizeMove)
  window.removeEventListener('mouseup', onResizeEnd)
}

/** 双击分隔条复位到默认宽度（拖窄之后没有别的回退路径） */
function resetWidth(): void {
  uiStore.setRailWidth(RAIL_W_DEFAULT)
}

// 拖拽中栏若因窗口变化被卸载（railShown 变假），全局监听会留在 window 上
onBeforeUnmount(onResizeEnd)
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

/* 左缘分隔条：命中区左右各 7px，跨在正文/参考栏的边界上。
   正文这一侧是 `.content.has-rail` 让出来的 padding，没有文字与可点内容，
   所以 14px 的命中区不会抢走正文的点击。 */
.rr-resizer {
  position: absolute;
  top: 0;
  bottom: 0;
  left: -7px;
  width: 14px;
  cursor: col-resize;
  z-index: 5;
}
/* 视觉线：常驻透明，只在悬停/拖拽时亮起。
   常驻会和本栏的 border-left 叠成两条线；而 hover 才出现的这条是"可以抓"的信号，
   与三栏分隔条同一语汇。 */
.rr-resizer::before {
  content: '';
  position: absolute;
  top: 0;
  bottom: 0;
  left: calc(50% - 1px);
  width: 2px;
  background: var(--cap-accent-line);
  opacity: 0;
  transition: opacity var(--dur) var(--ease);
}
.rr-resizer:hover::before,
.rr-resizer.active::before {
  opacity: 1;
}
/* 抓手：3px 圆角竖条，抓住时从 32px 长到 64px（同 .col-resizer） */
.rr-resizer::after {
  content: '';
  position: absolute;
  top: 50%;
  left: calc(50% - 1.5px);
  width: 3px;
  height: 32px;
  border-radius: var(--r-pill);
  background: var(--text-tertiary);
  opacity: 0;
  transform: translateY(-50%);
  transition:
    opacity var(--dur) var(--ease),
    height var(--dur) var(--ease);
}
.rr-resizer:hover::after,
.rr-resizer.active::after {
  opacity: 1;
  height: 64px;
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
