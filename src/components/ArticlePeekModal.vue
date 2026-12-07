<template>
  <!-- 今日要闻速览弹窗：不离开首页就能读到「这篇讲了什么」。
       列表里只有两行摘要（160 字），回答不了"具体是哪家、哪些厂"；
       点开这里给全文 + AI 摘要，读完再决定要不要进阅读区深读。
       不直接跳转是有意的：扫读十条要闻时，跳走一次就得重新找回首页。 -->
  <BaseModal :open="open" :title="modalTitle" size="xl" @close="emit('close')">
    <!-- 顶栏：位置（第几条 / 共几条）+ 前后翻 + 关闭。
         翻页放在顶栏而不是底部，是因为读长文时人停在底部，但决定"下一条"往往发生在
         扫完标题的那一刻——两个位置都放会重复；顶栏还能顺手告诉用户"还剩几条"。 -->
    <div class="pk-bar">
      <span class="pk-kicker">
        <span class="pk-kicker-k">今日要闻</span>
        <span class="pk-kicker-n">{{ index + 1 }} / {{ items.length }}</span>
      </span>
      <span class="pk-spacer"></span>
      <button
        class="pk-nav"
        type="button"
        aria-label="上一条"
        title="上一条（←）"
        :disabled="index <= 0"
        @click="go(-1)"
      >
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
          <path d="M15 18l-6-6 6-6" />
        </svg>
      </button>
      <button
        class="pk-nav"
        type="button"
        aria-label="下一条"
        title="下一条（→）"
        :disabled="index >= items.length - 1"
        @click="go(1)"
      >
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
          <path d="M9 6l6 6-6 6" />
        </svg>
      </button>
      <button class="pk-nav pk-x" type="button" aria-label="关闭" title="关闭（Esc）" @click="emit('close')">
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round">
          <path d="M18 6L6 18M6 6l12 12" />
        </svg>
      </button>
    </div>

    <!-- 正文区带 tabindex：打开弹窗时焦点落在这里（BaseModal 支持 data-autofocus），
         而不是落在顶栏的翻页箭头上——那样一打开就有一个焦点环套在"上一条"上，
         看起来像被选中了。焦点在正文上，←/→ 也就能直接翻页。 -->
    <div ref="bodyEl" class="pk-body" tabindex="-1" data-autofocus>
      <!-- 加载：保留标题的位置，正文用两行骨架占位，数据回来不跳版 -->
      <template v-if="loading">
        <h2 class="pk-title">{{ current?.title || '正在取原文…' }}</h2>
        <p class="pk-meta">
          <span v-if="current">{{ current.feedName }}</span>
          <span v-if="current?.publishedAt" class="pk-dot" aria-hidden="true">·</span>
          <span v-if="current?.publishedAt">{{ formatDistance(current.publishedAt) }}</span>
        </p>
        <div class="pk-skel" aria-hidden="true">
          <span class="pk-skel-line w100"></span>
          <span class="pk-skel-line w96"></span>
          <span class="pk-skel-line w88"></span>
          <span class="pk-skel-line w100"></span>
          <span class="pk-skel-line w72"></span>
        </div>
      </template>

      <!-- 取原文失败：说明失败原因并给重试；标题、来源仍用列表里的那份，
           用户至少知道自己点的是哪条 -->
      <template v-else-if="error">
        <h2 class="pk-title">{{ current?.title || '这篇文章打不开' }}</h2>
        <div class="pk-state">
          <p>没能取到原文：{{ error }}</p>
          <button class="btn btn-default btn-sm" type="button" @click="loadArticle">重试</button>
        </div>
      </template>

      <template v-else-if="article">
        <h2 class="pk-title">{{ article.title || current?.title }}</h2>

        <div class="pk-meta">
          <span class="pk-src">{{ feedName }}</span>
          <span v-if="article.published_at" class="pk-dot" aria-hidden="true">·</span>
          <span v-if="article.published_at" :title="formatFullDate(article.published_at)">
            {{ formatDistance(article.published_at) }}
          </span>
          <span v-if="article.author" class="pk-dot" aria-hidden="true">·</span>
          <span v-if="article.author" class="pk-author">{{ article.author }}</span>
          <button v-if="article.link" class="pk-copy" type="button" title="复制原文链接" @click="copyLink">
            复制链接
          </button>
        </div>

        <!-- AI 摘要：有就展示，没有就给一个按钮。
             不在后台自动生成——首页是扫读场景，十条都自动生成就是十次模型调用；
             只有用户明确点"这篇我想看得更细"时才付这笔钱。 -->
        <section class="pk-ai" :class="{ on: !!aiText }" aria-label="AI 摘要">
          <div class="pk-ai-head">
            <span class="pk-ai-k">AI 摘要</span>
            <button
              v-if="aiText && !generating"
              class="pk-ai-redo"
              type="button"
              @click="generate"
            >
              重新生成
            </button>
          </div>
          <p v-if="aiText" class="pk-ai-text">{{ aiText }}</p>
          <p v-else-if="generating" class="pk-ai-text pending">
            {{ streamText || '正在读这篇稿子…' }}
          </p>
          <div v-else class="pk-ai-empty">
            <span v-if="aiEnabled">这篇还没有摘要，可以就地生成一段要点</span>
            <span v-else>AI 摘要在设置里被关掉了</span>
            <button v-if="aiEnabled" class="btn btn-default btn-sm" type="button" @click="generate">
              生成摘要
            </button>
            <button v-else class="pk-link" type="button" @click="gotoAiSettings">去设置开启</button>
          </div>
          <p v-if="genError" class="pk-err">{{ genError }}</p>
        </section>

        <!-- 正文：从同一份 content 里抽段落，只留文字不渲染富文本——
             弹窗的职责是"快速判断要不要读"，图片、内嵌视频留给阅读区。 -->
        <div class="pk-text">
          <p v-for="(para, i) in paragraphs" :key="i">{{ para }}</p>
          <p v-if="truncated" class="pk-trunc">
            正文较长，这里只显示前面一部分。要看完整版请用下面的「在阅读区打开」。
          </p>
          <p v-if="!paragraphs.length" class="pk-empty-body">
            这篇没有可显示的正文，点「在阅读区打开」可以看原文页面。
          </p>
        </div>
      </template>
    </div>

    <div class="pk-foot">
      <span class="pk-hint">
        <kbd>←</kbd><kbd>→</kbd> 切换上一条 / 下一条 · <kbd>Esc</kbd> 关闭
      </span>
      <span class="pk-spacer"></span>
      <button
        class="btn btn-primary btn-sm"
        type="button"
        :disabled="!article"
        @click="openInReader"
      >
        在阅读区打开 →
      </button>
    </div>
  </BaseModal>
</template>

<script setup lang="ts">
/**
 * 今日要闻速览弹窗
 *
 * # 职责
 * 从首页列表点开一条要闻后，就地给出三样东西：标题与来源、AI 摘要、正文（纯文本）。
 * 底部保留「在阅读区打开」作为深读出口。
 *
 * # 为什么按索引翻页而不是记住一个 id
 * 这个弹窗的上下文就是首页那十条要闻：`←/→` 走的是同一份列表，
 * 位置（3 / 10）才有意义。传单个 id 的话，翻页要么重新查一次列表、
 * 要么在弹窗里维持一份副本——两者都会在首页刷新后与列表对不上。
 *
 * # 为什么正文要用纯文本
 * 阅读区已经有一套完整的正文渲染（图片灯箱、高亮、目录、进度恢复）。
 * 在弹窗里再渲染一份富文本，等于让同一篇文章有两套排版与两套交互，
 * 而这里的用户只需要"扫一眼讲什么"。纯文本还顺带避免了 RSS 里
 * 复杂 HTML 在窄弹窗中溢出。
 *
 * # 打开即已读
 * 与阅读区一致：点开就算读过。标记失败不阻塞阅读（只影响角标）。
 *
 * # 参数
 * * `open` - 是否打开
 * * `items` - 首页要闻列表（翻页的数据源）
 * * `index` - 当前条目的下标
 *
 * # 事件
 * * `close` - 关闭弹窗
 * * `navigate` - 请求切换下标（负数或越界由父组件忽略）
 * * `read` - 本条刚被标记为已读（父组件据此更新列表与读数）
 * * `open-reader` - 请求在阅读区打开（携带文章 id）
 */
import { computed, nextTick, onBeforeUnmount, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import BaseModal from './BaseModal.vue'
import { useArticlesStore } from '@/stores/articles'
import { useFeedsStore } from '@/stores/feeds'
import { useModalStore } from '@/stores/modal'
import { useSettingsStore } from '@/stores/settings'
import { useToastStore } from '@/stores/toast'
import type { Article, TodayHighlight } from '@/types'
import { formatDistance, formatFullDate } from '@/utils/format'

const props = defineProps<{
  /** 是否打开 */
  open: boolean
  /** 首页要闻（已排序） */
  items: TodayHighlight[]
  /** 当前条目下标 */
  index: number
}>()

const emit = defineEmits<{
  (e: 'close'): void
  (e: 'navigate', index: number): void
  (e: 'read', id: number): void
  (e: 'open-reader', id: number): void
}>()

const articlesStore = useArticlesStore()
const feedsStore = useFeedsStore()
const settingsStore = useSettingsStore()
const modalStore = useModalStore()
const toast = useToastStore()

/** 当前条目（列表里的那份，加载期间先用它撑住标题与来源） */
const current = computed<TodayHighlight | undefined>(() => props.items[props.index])

/** 完整的文章（含正文与 AI 摘要） */
const article = ref<Article | null>(null)
const loading = ref(false)
const error = ref('')

/** 本地生成状态：store 的 generating 是全局的，弹窗只关心自己这一篇 */
const generating = ref(false)
const genError = ref('')

/** 正文滚动容器：翻页后回到顶部 */
const bodyEl = ref<HTMLElement | null>(null)

/** 正文段落（纯文本） */
const paragraphs = ref<string[]>([])
/** 正文是否被截断（超长文章只显示前一段） */
const truncated = ref(false)

/** 弹窗标题（无障碍播报；视觉标题在正文里） */
const modalTitle = computed(() => article.value?.title || current.value?.title || '文章速览')

/** 来源名：自填来源优先（手动收录），其次按 feed_id 查订阅源，最后退回列表快照 */
const feedName = computed(() => {
  const own = (article.value?.source_name || '').trim()
  if (own) return own
  const id = article.value?.feed_id ?? current.value?.feedId
  const feed = feedsStore.feeds.find((f) => f.id === id)
  return feed?.name || current.value?.feedName || '来源未知'
})

/** AI 摘要：优先用文章自带的，生成中新产生的文本走后端回填 */
const aiText = computed(() => (article.value?.ai_summary || '').trim())

/** 设置里的 AI 摘要开关（缺省开启，与 seed 的 '1' 一致） */
const aiEnabled = computed(() => settingsStore.getSetting('ai_summary_enabled') !== '0')

/**
 * 流式增量文本
 *
 * 后端把模型输出逐块推给前端，store 累积在 `streamingText`。只有当前这篇
 * 正在生成时才读它，否则会读到上一篇的残余文本。
 */
const streamText = computed(() =>
  articlesStore.streamingArticleId === article.value?.id ? articlesStore.streamingText : '',
)

/**
 * 请求序号：防止快速翻页时，前一条的响应覆盖当前条
 *
 * 翻页会并发发出多次 `article_get`，网络/数据库返回顺序不保证。
 * 每次加载自增序号，回来时不是最新一次就丢弃。
 */
let loadToken = 0

/** 把 HTML 转成纯文本段落 */
function toParagraphs(html: string): string[] {
  if (!html) return []
  const doc = new DOMParser().parseFromString(html, 'text/html')
  doc.querySelectorAll('script, style, noscript, iframe, video, audio, svg').forEach((el) => el.remove())

  const blocks = Array.from(
    doc.querySelectorAll('p, li, h1, h2, h3, h4, h5, h6, blockquote, pre'),
  )
  let texts = blocks
    .map((el) => (el.textContent || '').replace(/\s+/g, ' ').trim())
    .filter((t) => t.length > 0)

  // 没有任何块级标签（部分源把正文塞进 div 或裸文本）：退回整体文本
  if (texts.length === 0) {
    const whole = (doc.body.textContent || '').replace(/\s+/g, ' ').trim()
    if (whole) texts = [whole]
  }

  // 相邻重复段落去重：不少聚合源会在正文开头再贴一遍摘要
  const out: string[] = []
  for (const t of texts) {
    if (out[out.length - 1] !== t) out.push(t)
  }
  return out
}

/** 正文展示上限（字符）：再长就该去阅读区了，弹窗里滚三屏没有意义 */
const MAX_BODY_CHARS = 4000

/**
 * 加载当前条目
 *
 * 先取详情再标已读：已读要写库，而写库不该挡着内容先出现。
 */
async function loadArticle() {
  const item = current.value
  if (!item) return
  const token = ++loadToken
  loading.value = true
  error.value = ''
  article.value = null
  paragraphs.value = []
  truncated.value = false
  genError.value = ''

  try {
    const detail = await invoke<Article | null>('article_get', { id: item.id })
    if (token !== loadToken) return
    if (!detail) {
      error.value = '这篇文章已不在库中（可能被清理任务删除）'
      return
    }
    article.value = detail

    const body = toParagraphs(detail.content || detail.summary || '')
    let used = 0
    const kept: string[] = []
    for (const p of body) {
      if (used + p.length > MAX_BODY_CHARS && kept.length > 0) {
        truncated.value = true
        break
      }
      kept.push(p)
      used += p.length
    }
    paragraphs.value = kept

    if (!detail.is_read) {
      // 已读写入失败不影响阅读：只影响角标，下一次刷新会自愈
      try {
        await invoke<void>('article_read', { id: detail.id })
        emit('read', detail.id)
      } catch (e) {
        console.warn('标记已读失败:', e)
      }
    }
  } catch (e) {
    if (token !== loadToken) return
    error.value = String(e)
  } finally {
    if (token === loadToken) loading.value = false
  }
}

/** 生成 AI 摘要（调用后端，前端只回填结果） */
async function generate() {
  if (!article.value || generating.value) return
  generating.value = true
  genError.value = ''
  try {
    const text = await articlesStore.generateSummary(article.value.id)
    if (article.value) {
      article.value.ai_summary = text
      article.value.has_ai_summary = true
    }
  } catch (e) {
    // 具体原因（没配模型 / 网络 / 额度）由后端给出，原样展示比"生成失败"有用
    genError.value = String(e)
  } finally {
    generating.value = false
  }
}

/** 复制原文链接：弹窗里不内嵌网页视图，复制出去在浏览器里打开 */
async function copyLink() {
  const link = article.value?.link
  if (!link) return
  try {
    await navigator.clipboard.writeText(link)
    toast.show('原文链接已复制')
  } catch {
    toast.show('复制失败，请手动选择链接')
  }
}

/** 去「设置 → AI」开启摘要 */
function gotoAiSettings() {
  window.dispatchEvent(new CustomEvent('open-settings'))
}

/** 前 / 后翻页（越界时不动作，按钮本身也 disabled） */
function go(delta: number) {
  const next = props.index + delta
  if (next < 0 || next >= props.items.length) return
  emit('navigate', next)
}

/** 在阅读区打开：关掉弹窗，把下一步交给父组件（它知道订阅源） */
function openInReader() {
  if (!article.value) return
  emit('open-reader', article.value.id)
}

/**
 * 左右方向键翻页
 *
 * 在 window 冒泡阶段监听：BaseModal 只接管 Esc 与 Tab，方向键留给内容区滚动。
 * 这里接管方向键，长文里想横向翻页比滚动更需要这个键。
 */
function onKeydown(e: KeyboardEvent) {
  if (!props.open) return
  // 全局确认框叠在上层时让路
  if (modalStore.activeModal) return
  const el = e.target as HTMLElement | null
  // 焦点不在本弹窗内（例如从弹窗里打开了设置）就不接管方向键：
  // 否则在上层弹窗里按方向键，会悄悄翻动被遮住的这一层
  if (!el?.closest('.pk-bar, .pk-body, .pk-foot')) return
  const tag = el.tagName
  if (tag === 'INPUT' || tag === 'TEXTAREA' || el.isContentEditable) return
  if (e.key === 'ArrowLeft') {
    e.preventDefault()
    go(-1)
  } else if (e.key === 'ArrowRight') {
    e.preventDefault()
    go(1)
  }
}

watch(
  () => [props.open, props.index] as const,
  ([open]) => {
    if (open) void loadArticle()
  },
  { immediate: true },
)

// 翻页后正文回到顶部：否则新的一条会停在上一篇的滚动位置，看着像内容丢了
watch(
  () => article.value?.id,
  () => {
    void nextTick(() => {
      if (bodyEl.value) bodyEl.value.scrollTop = 0
    })
  },
)

watch(
  () => props.open,
  (open) => {
    if (open) window.addEventListener('keydown', onKeydown)
    else window.removeEventListener('keydown', onKeydown)
  },
  { immediate: true },
)

onBeforeUnmount(() => window.removeEventListener('keydown', onKeydown))
</script>

<style scoped>
/* 顶栏：高度压到 36px，靠一条发丝线与正文分开；不用整块标题栏，
   因为真正的标题在正文里（它可能很长，放顶栏会挤掉翻页按钮）。 */
.pk-bar {
  display: flex;
  align-items: center;
  gap: 4px;
  padding: 10px 12px 8px 18px;
  border-bottom: 1px solid var(--shell-hair);
  flex: none;
}
.pk-kicker {
  display: inline-flex;
  align-items: baseline;
  gap: 6px;
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
}
.pk-kicker-n {
  font-family: var(--font-num);
  font-variant-numeric: tabular-nums;
  color: var(--text-secondary);
}
.pk-spacer {
  flex: 1 1 auto;
  min-width: 4px;
}
.pk-nav {
  width: 28px;
  height: 28px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: 1px solid transparent;
  border-radius: var(--r-sm);
  background: none;
  color: var(--text-secondary);
  cursor: pointer;
  transition:
    background var(--m-tap) var(--m-ease-out),
    color var(--m-tap) var(--m-ease-out);
}
.pk-nav:hover:not(:disabled) {
  background: var(--fill);
  color: var(--text-primary);
}
.pk-nav:disabled {
  opacity: 0.35;
  cursor: default;
}
.pk-x {
  margin-left: 2px;
}

/* 正文区：唯一可滚动的部分。顶栏与底栏固定，
   否则读长文时"在阅读区打开"会被滚出视野。 */
.pk-body {
  flex: 1 1 auto;
  min-height: 0;
  max-height: 58vh;
  overflow-y: auto;
  overscroll-behavior: contain;
  padding: 18px 22px 20px;
  display: flex;
  flex-direction: column;
  gap: 12px;
}
/* 程序化聚焦不画环：这一层只是按键的落点，不是可操作控件 */
.pk-body:focus,
.pk-body:focus-visible {
  outline: none;
}

.pk-title {
  margin: 0;
  font-size: var(--fs-modal-title);
  font-weight: 600;
  line-height: var(--lh-modal-title);
  color: var(--text-primary);
  letter-spacing: -0.01em;
}

.pk-meta {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
  margin: 0;
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
  font-variant-numeric: tabular-nums;
}
.pk-src {
  max-width: 260px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--text-secondary);
}
.pk-dot {
  opacity: 0.6;
}
.pk-copy {
  margin-left: auto;
  flex: none;
  border: none;
  background: none;
  padding: 0;
  font: inherit;
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
  cursor: pointer;
}
.pk-copy:hover {
  color: var(--primary);
  text-decoration: underline;
}

/* AI 摘要块：唯一带底色的块。它是"这篇讲了什么"的答案，
   与下面的原始正文要一眼分开。 */
.pk-ai {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 12px 14px;
  border: 1px solid var(--border);
  border-radius: var(--r-md);
  background: var(--fill);
}
.pk-ai.on {
  border-color: var(--primary-soft);
  background: var(--primary-soft);
}
.pk-ai-head {
  display: flex;
  align-items: center;
  gap: 8px;
}
.pk-ai-k {
  font-size: 10px;
  font-weight: 600;
  letter-spacing: var(--ls-wide);
  color: var(--text-tertiary);
}
.pk-ai-redo {
  margin-left: auto;
  border: none;
  background: none;
  padding: 0;
  font: inherit;
  font-size: var(--fs-modal-meta);
  color: var(--primary-text);
  cursor: pointer;
}
.pk-ai-redo:hover {
  text-decoration: underline;
}
.pk-ai-text {
  margin: 0;
  font-size: var(--fs-modal-body);
  line-height: var(--lh-modal-body);
  color: var(--text-primary);
  white-space: pre-wrap;
}
.pk-ai-text.pending {
  color: var(--text-tertiary);
}
.pk-ai-empty {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
  font-size: var(--fs-modal-label);
  color: var(--text-tertiary);
}
.pk-link {
  border: none;
  background: none;
  padding: 0;
  font: inherit;
  color: var(--primary);
  cursor: pointer;
}
.pk-link:hover {
  text-decoration: underline;
}
.pk-err {
  margin: 0;
  font-size: var(--fs-modal-meta);
  line-height: var(--lh-modal-body);
  color: var(--danger-text);
}

/* 正文：行宽与行距按阅读区的取值（1.75 / 段落间距 12px）。
   窄弹窗里行宽本来就短，行距再紧会挤成一坨。 */
.pk-text {
  display: flex;
  flex-direction: column;
  gap: 12px;
  font-size: var(--fs-modal-body);
  line-height: 1.78;
  color: var(--text-secondary);
}
.pk-text p {
  margin: 0;
}
.pk-trunc,
.pk-empty-body {
  font-size: var(--fs-modal-meta);
  line-height: var(--lh-modal-body);
  color: var(--text-tertiary);
}
.pk-empty-body {
  padding: 4px 0;
}

/* 骨架：与正文同样行宽，减少"加载完猛一跳" */
.pk-skel {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.pk-skel-line {
  display: block;
  height: 11px;
  border-radius: var(--r-sm);
  background: var(--fill-secondary);
  animation: pk-pulse 1.4s ease-in-out infinite;
}
.pk-skel-line.w100 { width: 100%; }
.pk-skel-line.w96 { width: 96%; }
.pk-skel-line.w88 { width: 88%; }
.pk-skel-line.w72 { width: 72%; }
@keyframes pk-pulse {
  0%, 100% { opacity: 0.6; }
  50% { opacity: 1; }
}

.pk-state {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 12px 14px;
  border: 1px solid var(--border);
  border-radius: var(--r-md);
  background: var(--fill);
  font-size: var(--fs-modal-label);
  line-height: var(--lh-modal-body);
  color: var(--text-secondary);
}
.pk-state p {
  margin: 0;
}

/* 底栏：左侧是键盘说明（扫读时最有用），右侧是唯一的主按钮 */
.pk-foot {
  display: flex;
  align-items: center;
  gap: 8px;
  flex: none;
  padding: 10px 14px 12px 18px;
  border-top: 1px solid var(--shell-hair);
}
.pk-hint {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
}
.pk-hint kbd {
  font-family: var(--font-num);
  font-size: 10px;
  line-height: 1;
  padding: 3px 5px;
  border: 1px solid var(--border);
  border-radius: var(--r-sm);
  background: var(--surface);
  color: var(--text-secondary);
}
</style>
