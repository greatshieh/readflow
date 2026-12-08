<template>
  <div class="pdfv">
    <!-- 顶部工具条：返回 / 标题 / 翻页 / 缩放 -->
    <header class="pdfv-toolbar">
      <button class="pdfv-tb-btn" type="button" title="返回资料库" @click="emit('close')">
        <IconChevronLeft class="pdfv-tb-icon" />
      </button>
      <div class="pdfv-title" :title="doc.file_name">{{ doc.title }}</div>
      <span v-if="store.indexing > 0" class="pdfv-indexing">正在建立全文索引…</span>

      <div class="pdfv-pager">
        <button
          class="pdfv-tb-btn"
          type="button"
          title="上一页（← / PageUp）"
          :disabled="!numPages || pageNum <= 1"
          @click="step(-1)"
        >
          <IconChevronLeft class="pdfv-tb-icon" />
        </button>
        <label class="pdfv-page-info">
          <span>第</span>
          <input
            class="pdfv-page-input"
            type="text"
            inputmode="numeric"
            autocomplete="off"
            aria-label="跳转到指定页"
            :disabled="!numPages"
            :value="pageInput"
            @input="onPageInput"
            @keydown.enter.prevent="commitPage"
            @blur="syncPageInput"
          />
          <span>/ {{ numPages }} 页</span>
        </label>
        <button
          class="pdfv-tb-btn"
          type="button"
          title="下一页（→ / PageDown）"
          :disabled="!numPages || pageNum >= numPages"
          @click="step(1)"
        >
          <IconChevronRight class="pdfv-tb-icon" />
        </button>
      </div>

      <div class="pdfv-zoom">
        <button class="pdfv-tb-btn" type="button" title="缩小" :disabled="!numPages" @click="zoom(-1)">
          <IconZoomOut class="pdfv-tb-icon" />
        </button>
        <!-- 自适应档位显示档位名；按钮 / 滚轮调出的任意比例显示百分比（走占位文案通道） -->
        <AppSelect
          class="pdfv-zoom-select"
          width="96px"
          :model-value="zoomMode"
          :options="ZOOM_OPTIONS"
          :placeholder="`${Math.round(scale * 100)}%`"
          :disabled="!numPages"
          @change="onZoomPreset"
        />
        <button
          class="pdfv-tb-btn"
          type="button"
          title="放大（Ctrl + 滚轮）"
          :disabled="!numPages"
          @click="zoom(1)"
        >
          <IconZoomIn class="pdfv-tb-icon" />
        </button>
      </div>

      <!-- 研究链路入口：这份 PDF 要不要进时间线、要不要分段抽事件 -->
      <LocalIngestToggle kind="document" :ref-key="String(doc.id)" :label="doc.title" />
    </header>

    <div class="pdfv-body">
      <!-- 主区：页面流。占位高由首页尺寸给出，实际渲染时按各页真实尺寸修正 -->
      <div class="pdfv-scroll" ref="scrollEl" @wheel="onWheel" @scroll.passive="onScroll">
        <div v-if="error" class="pdfv-error">
          <p>{{ error }}</p>
          <button class="pdfv-error-back" type="button" @click="emit('close')">返回资料库</button>
        </div>
        <div v-else-if="!numPages" class="pdfv-loading">正在加载 PDF…</div>
        <template v-else>
          <div
            v-for="p in numPages"
            :key="p"
            :ref="(el) => setPageEl(p, el)"
            class="pdfv-page-wrap"
            :data-page="p"
            :style="pageWrapStyle"
            @mouseup="onMouseUp"
          ></div>
        </template>
      </div>

      <!-- 右栏：批注列表（与笔记编辑器共用 AnnotationPanel） -->
      <AnnotationPanel
        :annotations="store.annotations"
        hint="划选文字即可高亮"
        :where="(ann) => `第 ${ann.page} 页`"
        empty="还没有批注。在页面上划选一段文字、选个颜色，它会出现在这里。"
        v-model:active-id="activeId"
        @locate="locateAnn"
        @remove="removeAnn"
      />
    </div>

    <!-- 调色板：划选后浮出（与文章正文高亮同一个组件、同一套交互） -->
    <HighlightPalette
      v-if="pending"
      :colors="HIGHLIGHT_COLORS"
      @pick="createHighlight"
      @annotate="(note) => createHighlight('yellow', note)"
      @cancel="cancelPending"
    />
  </div>
</template>

<script setup lang="ts">
/**
 * PDF 查看器：应用内渲染 + 划选高亮 + 批注
 *
 * # 渲染策略
 * 连续页面流 + IntersectionObserver 惰性渲染：占位 div 先按首页尺寸站住高度
 * （滚动条长度稳定，不会随着渲染而跳动），滚到可视区才真正渲染 canvas 与文本层。
 * 研报动辄百页，全量渲染 canvas 会瞬间吃掉几个 GB 的显存，这是不可接受的。
 *
 * # 阅读交互
 * 打开默认「适应页面」（一屏一页）；缩放有适应页面 / 适应宽度 / 定值档，
 * 以及 Ctrl+滚轮以光标为锚缩放；翻页 = 在连续页面流里定位到某页顶部，
 * 本页没看完时先在本页内滚动。详见 step() 的注释。
 *
 * # 高亮的坐标口径
 * 选区矩形从 `Range.getClientRects()` 取屏幕坐标，除以页面画布的尺寸得到
 * **归一化坐标（0~1）**存库；渲染时乘回当前缩放下的页面尺寸。缩放与窗口
 * 变化都不需要重算——存像素才是错的做法。
 *
 * # 与文章高亮的关系
 * 交互（划选 → 浮出调色板 → 多色）、颜色键（yellow/green/blue/pink）、
 * CSS 变量（--hl-*）全部与正文高亮同一套，调色板直接复用 `HighlightPalette`；
 * 区别只在几何来源——文章高亮是文本偏移，PDF 是归一化矩形。
 * 批注表与笔记编辑器共用，侧栏（列表、跳转、补批注、删除）共用 `AnnotationPanel`。
 */
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import type { PDFDocumentProxy, PDFDocumentLoadingTask } from 'pdfjs-dist'
import { useDocumentsStore, type DocumentMeta, type DocAnnotation, type DocRect } from '@/stores/documents'
import { useModalStore } from '@/stores/modal'
import { HIGHLIGHT_COLORS } from '@/composables/useHighlights'
import { loadPdfJs, openPdf } from '@/utils/pdf'
import HighlightPalette from '@/components/HighlightPalette.vue'
import AppSelect, { type SelectOption } from '@/components/AppSelect.vue'
import AnnotationPanel from './AnnotationPanel.vue'
import LocalIngestToggle from './LocalIngestToggle.vue'
import IconChevronLeft from '~icons/lucide/chevron-left'
import IconChevronRight from '~icons/lucide/chevron-right'
import IconZoomIn from '~icons/lucide/zoom-in'
import IconZoomOut from '~icons/lucide/zoom-out'

const props = defineProps<{ doc: DocumentMeta }>()
const emit = defineEmits<{ close: [] }>()

const store = useDocumentsStore()
const modal = useModalStore()

/** 缩放上下限：0.4 是"能认出标题"的底线，4 倍以后像素化没有阅读价值 */
const SCALE_MIN = 0.4
const SCALE_MAX = 4
/** 单条高亮最多保存的矩形数（防超大选区） */
const MAX_RECTS = 40
/** 页面流的内边距（与 .pdfv-scroll 的 padding 保持一致） */
const PAD_X = 24
const PAD_TOP = 16
const PAD_BOTTOM = 48
/** 翻页时"本页内滚动"的步长占可视高度的比例 */
const PAGE_STEP_RATIO = 0.9

// ─── 加载状态 ────────────────────────────────────────────────────────────────

const scrollEl = ref<HTMLElement | null>(null)
const numPages = ref(0)
const pageNum = ref(1)
const scale = ref(1)
const error = ref('')
let pdfDoc: PDFDocumentProxy | null = null
/** 加载任务句柄：v6 的 PDFDocumentProxy 没有 destroy，释放 worker 资源要走它 */
let loadingTask: PDFDocumentLoadingTask | null = null

/** 首页在 scale=1 下的尺寸，作为全部占位块的统一尺寸 */
const basePage = ref<{ w: number; h: number } | null>(null)

const pageWrapStyle = computed(() => {
  const base = basePage.value
  if (!base) return {}
  return {
    width: `${Math.round(base.w * scale.value)}px`,
    height: `${Math.round(base.h * scale.value)}px`,
  }
})

// ─── 页面注册与惰性渲染 ──────────────────────────────────────────────────────

/** 页码 → 占位元素（模板函数 ref 注册） */
const pageWraps = new Map<number, HTMLElement>()
/** 已经渲染过的页（防重复渲染；缩放变化时整组清空重建） */
const rendered = new Set<number>()
/** 当前在可视区的页（缩放变化后要立即重渲染的集合） */
const visible = new Set<number>()
let observer: IntersectionObserver | null = null
/** 监听滚动区尺寸变化（自适应缩放用） */
let resizeObserver: ResizeObserver | null = null

function setPageEl(p: number, el: unknown) {
  const el2 = el as HTMLElement | null
  if (el2) pageWraps.set(p, el2)
  else pageWraps.delete(p)
}

/** 清掉一页 wrap 里由渲染产生的内容（canvas / 文本层 / 高亮层） */
function clearPage(p: number) {
  const wrap = pageWraps.get(p)
  if (!wrap) return
  wrap.textContent = ''
  rendered.delete(p)
}

/** 渲染一页：canvas + 文本层 + 高亮覆盖层 */
async function renderPage(p: number): Promise<void> {
  if (!pdfDoc || !pageWraps.has(p) || rendered.has(p)) return
  rendered.add(p)
  const wrap = pageWraps.get(p)!
  const page = await pdfDoc.getPage(p)
  const viewport = page.getViewport({ scale: scale.value })
  // 占位是按首页尺寸估的，各页真实尺寸可能不同，渲染时修正一次
  wrap.style.width = `${Math.round(viewport.width)}px`
  wrap.style.height = `${Math.round(viewport.height)}px`
  wrap.textContent = ''

  const dpr = Math.min(window.devicePixelRatio || 1, 2)
  const canvas = document.createElement('canvas')
  canvas.width = Math.round(viewport.width * dpr)
  canvas.height = Math.round(viewport.height * dpr)
  canvas.className = 'pdfv-canvas'
  wrap.appendChild(canvas)

  const ctx = canvas.getContext('2d')!
  const task = page.render({
    canvas,
    canvasContext: ctx,
    viewport,
    transform: dpr !== 1 ? [dpr, 0, 0, dpr, 0, 0] : undefined,
  })
  // 渲染中途被清空（快速缩放/快速滚动）时任务会取消，吞掉取消错误
  try {
    await task.promise
  } catch (e) {
    if (!rendered.has(p) || !pageWraps.has(p)) return
    console.error('PDF 页面渲染失败:', e)
    return
  }

  // 文本层：v6 的 TextLayer 自己会把 --total-scale-factor 等尺寸变量写进容器
  const textContent = await page.getTextContent()
  const layer = document.createElement('div')
  layer.className = 'pdfv-text-layer'
  wrap.appendChild(layer)
  const textLayer = new (await loadPdfJs()).TextLayer({
    textContentSource: textContent,
    container: layer,
    viewport,
  })
  try {
    await textLayer.render()
  } catch (e) {
    console.error('PDF 文本层渲染失败:', e)
  }

  // 高亮覆盖层：常驻 div，批注变化时整体重画
  const overlay = document.createElement('div')
  overlay.className = 'pdfv-hl-overlay'
  overlay.dataset.page = String(p)
  wrap.appendChild(overlay)
  paintOverlay(p)
}

/** 把某页的批注画进覆盖层 */
function paintOverlay(p: number) {
  const wrap = pageWraps.get(p)
  const overlay = wrap?.querySelector<HTMLElement>('.pdfv-hl-overlay')
  if (!overlay) return
  overlay.textContent = ''
  for (const ann of store.annotations) {
    if (ann.page !== p) continue
    for (const rect of ann.rects) {
      const el = document.createElement('div')
      el.className = 'pdfv-hl'
      el.dataset.annId = String(ann.id)
      el.style.left = `${rect.x * 100}%`
      el.style.top = `${rect.y * 100}%`
      el.style.width = `${rect.w * 100}%`
      el.style.height = `${rect.h * 100}%`
      el.style.background = `var(--hl-${ann.color}, var(--hl-yellow))`
      if (ann.note.trim()) el.title = ann.note
      el.addEventListener('click', () => activateAnn(ann))
      overlay.appendChild(el)
    }
  }
}

/** 批注列表变化后，把已渲染页的覆盖层全部重画（含批注文字的角标更新） */
watch(
  () => store.annotations,
  () => {
    for (const p of rendered) paintOverlay(p)
  },
  { deep: true },
)

/** 缩放变化：整组重建已渲染页（清空集合让 renderPage 可以重入） */
watch(scale, async () => {
  const targets = [...visible]
  for (const p of [...rendered]) clearPage(p)
  await nextTick()
  for (const p of targets) void renderPage(p)
})

// ─── 缩放 ────────────────────────────────────────────────────────────────────

/** 缩放档位：两个自适应档 + 定值比例（数字）+ `custom`（按钮 / 滚轮调出的任意比例） */
type ZoomMode = 'page' | 'width' | 'custom' | number

/**
 * 当前缩放档位
 *
 * `page` / `width` 是自适应档：滚动区尺寸变化时自动重算；数字是下拉里的定值档；
 * `custom` 是按钮 / 滚轮调出来的任意比例（此时下拉显示百分比占位文案）。
 */
const zoomMode = ref<ZoomMode>('page')

/** 缩放下拉的选项（定值档的 value 就是比例本身，无需解析） */
const ZOOM_OPTIONS: SelectOption[] = [
  { value: 'page', label: '适应页面' },
  { value: 'width', label: '适应宽度' },
  { value: 0.5, label: '50%' },
  { value: 0.75, label: '75%' },
  { value: 1, label: '100%' },
  { value: 1.25, label: '125%' },
  { value: 1.5, label: '150%' },
  { value: 2, label: '200%' },
  { value: 3, label: '300%' },
]

function clampScale(s: number): number {
  return Math.min(SCALE_MAX, Math.max(SCALE_MIN, s))
}

/** 适应宽度：页面横向撑满滚动区（左右各留呼吸边距） */
function fitWidth() {
  const el = scrollEl.value
  const base = basePage.value
  if (!el || !base) return
  zoomMode.value = 'width'
  scale.value = clampScale((el.clientWidth - PAD_X * 2) / base.w)
}

/** 适应页面：整页落在可视区内（打开时的默认档位，一屏一页） */
function fitPage() {
  const el = scrollEl.value
  const base = basePage.value
  if (!el || !base) return
  zoomMode.value = 'page'
  scale.value = clampScale(
    Math.min((el.clientWidth - PAD_X * 2) / base.w, (el.clientHeight - PAD_TOP - PAD_BOTTOM) / base.h),
  )
}

function zoom(direction: 1 | -1) {
  zoomMode.value = 'custom'
  scale.value = clampScale(scale.value * (direction > 0 ? 1.2 : 1 / 1.2))
}

/** 下拉选档：自适应档重算，定值档直接设比例 */
function onZoomPreset(v: string | number) {
  if (v === 'page') return fitPage()
  if (v === 'width') return fitWidth()
  if (typeof v !== 'number' || !Number.isFinite(v) || v <= 0) return
  zoomMode.value = v
  scale.value = clampScale(v)
}

/**
 * Ctrl / Cmd + 滚轮缩放，以鼠标所在点为锚
 *
 * 先记下光标下那一点的内容坐标，缩放后把同一坐标放回光标下——
 * 页面流各尺寸都与 scale 成正比，所以坐标直接按比例换算即可。
 */
async function onWheel(e: WheelEvent) {
  if (!e.ctrlKey && !e.metaKey) return
  e.preventDefault()
  const el = scrollEl.value
  if (!el || !basePage.value) return
  const prev = scale.value
  const delta = Math.max(-100, Math.min(100, e.deltaY))
  const next = clampScale(prev * Math.exp(-delta * 0.0015))
  if (next === prev) return

  const rect = el.getBoundingClientRect()
  const cs = getComputedStyle(el)
  const padX = Number.parseFloat(cs.paddingLeft) || 0
  const padY = Number.parseFloat(cs.paddingTop) || 0
  const ox = e.clientX - rect.left
  const oy = e.clientY - rect.top
  const contentX = el.scrollLeft + ox - padX
  const contentY = el.scrollTop + oy - padY

  zoomMode.value = 'custom'
  scale.value = next
  await nextTick()
  const ratio = next / prev
  el.scrollLeft = contentX * ratio + padX - ox
  el.scrollTop = contentY * ratio + padY - oy
}

/** 自适应档位下，滚动区尺寸变化（窗口缩放、批注栏开合）时重算 */
function onResize() {
  if (zoomMode.value === 'page') fitPage()
  else if (zoomMode.value === 'width') fitWidth()
}

// ─── 翻页 ────────────────────────────────────────────────────────────────────

/** 页码输入框里的文本（与 pageNum 分开存，输入过程中不回写） */
const pageInput = ref('1')
watch(pageNum, (p) => {
  pageInput.value = String(p)
})

function onPageInput(e: Event) {
  pageInput.value = (e.target as HTMLInputElement).value.replace(/\D/g, '').slice(0, 4)
}

/** 回车 / 失焦：合法页码跳转，否则还原 */
function commitPage() {
  const p = Number(pageInput.value)
  if (p >= 1) goTo(p)
  syncPageInput()
}

function syncPageInput() {
  pageInput.value = String(pageNum.value)
}

/** 视口垂直中点所在的那一页（都不命中时取最近的一页） */
function viewportPage(): number {
  const el = scrollEl.value
  if (!el || pageWraps.size === 0) return 0
  const mid = el.getBoundingClientRect().top + el.clientHeight / 2
  let nearest = 0
  let nearestDist = Infinity
  for (const [p, wrap] of pageWraps) {
    const r = wrap.getBoundingClientRect()
    if (mid >= r.top && mid <= r.bottom) return p
    const d = mid < r.top ? r.top - mid : mid - r.bottom
    if (d < nearestDist) {
      nearestDist = d
      nearest = p
    }
  }
  return nearest
}

/** 滚到某页顶部（页码夹到有效范围） */
function goTo(p: number) {
  const el = scrollEl.value
  if (!el || numPages.value === 0) return
  const target = Math.min(numPages.value, Math.max(1, p))
  const wrap = pageWraps.get(target)
  if (!wrap) return
  el.scrollTop += wrap.getBoundingClientRect().top - el.getBoundingClientRect().top - PAD_TOP
  pageNum.value = target
}

/**
 * 翻一页（← → PageUp PageDown 与工具条按钮共用）
 *
 * 页面流是连续滚动的，"翻页"按阅读位置决定：
 * - 本页下方还有没看到的内容 → 先在本页内往下走一屏；
 * - 本页已经看完 → 滚到下一页顶部（整页可见时就是整页翻）。
 * 往回看时对称处理。
 */
function step(direction: 1 | -1) {
  const el = scrollEl.value
  const cur = viewportPage()
  const wrap = cur ? pageWraps.get(cur) : undefined
  if (!el || !wrap) return
  const elRect = el.getBoundingClientRect()
  const wrapRect = wrap.getBoundingClientRect()
  const viewportH = el.clientHeight * PAGE_STEP_RATIO
  if (direction > 0) {
    const moreBelow = wrapRect.bottom - (elRect.top + el.clientHeight - PAD_BOTTOM) > 4
    if (moreBelow) el.scrollTop += viewportH
    else goTo(cur + 1)
  } else {
    const moreAbove = wrapRect.top - (elRect.top + PAD_TOP) < -4
    if (moreAbove) el.scrollTop -= viewportH
    else goTo(cur - 1)
  }
}

/** 滚动时同步页码（rAF 节流） */
let scrollRaf = 0
function onScroll() {
  if (scrollRaf) return
  scrollRaf = requestAnimationFrame(() => {
    scrollRaf = 0
    const p = viewportPage()
    if (p) pageNum.value = p
  })
}

/**
 * 快捷键：← → / PageUp PageDown 翻页，Home / End 首尾页
 *
 * 页面上的文字层不可聚焦，按键事件落在 body 上冒泡到 window，所以在这里监听。
 * 带修饰键的和输入框内的按键不接管（Alt+← 是应用级的"回到来源"）。
 */
function onKeydown(e: KeyboardEvent) {
  if (e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return
  const t = e.target as HTMLElement | null
  if (t && (t.tagName === 'INPUT' || t.tagName === 'TEXTAREA' || t.isContentEditable)) return
  switch (e.key) {
    case 'ArrowRight':
    case 'ArrowDown':
    case 'PageDown':
      e.preventDefault()
      step(1)
      break
    case 'ArrowLeft':
    case 'ArrowUp':
    case 'PageUp':
      e.preventDefault()
      step(-1)
      break
    case 'Home':
      e.preventDefault()
      goTo(1)
      break
    case 'End':
      e.preventDefault()
      goTo(numPages.value)
      break
  }
}

// ─── 选区捕获与调色板 ────────────────────────────────────────────────────────

/** 待高亮选区快照：页码 + 归一化矩形 + 摘录 */
const pending = ref<{
  page: number
  rects: DocRect[]
  text: string
} | null>(null)

function clamp01(v: number): number {
  return Math.min(1, Math.max(0, v))
}

/**
 * 正文松开鼠标：捕获选区并浮出调色板
 *
 * 只接受锚点落在某个页面内的选区——在工具条或批注栏划选不该建高亮。
 * 跨页选区只取起始页：一份选区横跨两页时，"哪页算"没有自然答案，
 * 截断到起始页是最可预期的行为。
 */
function onMouseUp(_e: MouseEvent) {
  const selection = window.getSelection()
  if (!selection || selection.isCollapsed || selection.rangeCount === 0) {
    cancelPending()
    return
  }
  const raw = selection.toString().trim()
  if (!raw) {
    cancelPending()
    return
  }
  const range = selection.getRangeAt(0)
  // 从锚点向上找页面容器
  let node: Node | null = range.startContainer
  let wrap: HTMLElement | null = null
  while (node) {
    const el: HTMLElement | null =
      node instanceof HTMLElement ? node : node.parentElement
    if (!el) break
    if (el.classList.contains('pdfv-page-wrap')) {
      wrap = el
      break
    }
    node = el.parentElement
  }
  if (!wrap) {
    cancelPending()
    return
  }
  const canvas = wrap.querySelector('canvas')
  const basis = (canvas ?? wrap).getBoundingClientRect()
  if (basis.width === 0 || basis.height === 0) {
    cancelPending()
    return
  }

  const rects: DocRect[] = []
  for (const r of range.getClientRects()) {
    if (r.width < 1 && r.height < 1) continue
    const w = clamp01(r.width / basis.width)
    const h = clamp01(r.height / basis.height)
    if (w <= 0 || h <= 0) continue
    rects.push({
      x: clamp01((r.left - basis.left) / basis.width),
      y: clamp01((r.top - basis.top) / basis.height),
      w,
      h,
    })
    if (rects.length >= MAX_RECTS) break
  }
  if (!rects.length) {
    cancelPending()
    return
  }

  pending.value = {
    page: Number(wrap.dataset.page),
    rects,
    text: raw,
  }
}

function cancelPending() {
  pending.value = null
}

/** 按所选颜色创建高亮（可带一句批注） */
async function createHighlight(color: string, note = ''): Promise<void> {
  const p = pending.value
  cancelPending()
  window.getSelection()?.removeAllRanges()
  if (!p) return
  await store.addAnnotation(props.doc.id, {
    page: p.page,
    rects: p.rects,
    color,
    text: p.text,
    note,
  })
}

// ─── 批注侧栏 ────────────────────────────────────────────────────────────────

/** 侧栏里正展开的批注 id（null = 都收起） */
const activeId = ref<number | null>(null)

/** 侧栏条目被点击：滚到所在页 */
function locateAnn(id: number): void {
  const ann = store.annotations.find((a) => a.id === id)
  if (!ann) return
  const wrap = pageWraps.get(ann.page)
  if (wrap) wrap.scrollIntoView({ behavior: 'smooth', block: 'center' })
}

/** 点覆盖层上的高亮块：侧栏展开对应条目并滚到所在页 */
function activateAnn(ann: DocAnnotation): void {
  activeId.value = ann.id
  locateAnn(ann.id)
}

async function removeAnn(ann: DocAnnotation): Promise<void> {
  const ok = await modal.showConfirm({
    title: '删除高亮',
    message: `确定删除第 ${ann.page} 页的这条高亮吗？批注会一并删除，此操作不可撤销。`,
  })
  if (!ok) return
  if (activeId.value === ann.id) activeId.value = null
  await store.deleteAnnotation(ann.id)
}

// ─── 生命周期 ────────────────────────────────────────────────────────────────

onMounted(async () => {
  // 快捷键同步挂上：放在 await 之后的话，加载途中卸载组件会留下一个解绑不掉的监听
  window.addEventListener('keydown', onKeydown)
  try {
    store.loadAnnotations(props.doc.id).catch((e) => console.error('加载批注失败:', e))
    const bytes = await invokeBytes()
    loadingTask = await openPdf(bytes)
    pdfDoc = await loadingTask.promise
    numPages.value = pdfDoc.numPages
    const first = await pdfDoc.getPage(1)
    const v1 = first.getViewport({ scale: 1 })
    basePage.value = { w: v1.width, h: v1.height }
    fitPage()

    observer = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          const p = Number((entry.target as HTMLElement).dataset.page)
          if (entry.isIntersecting) {
            visible.add(p)
            void renderPage(p)
          } else {
            visible.delete(p)
          }
        }
      },
      { root: scrollEl.value, threshold: [0, 0.5] },
    )
    await nextTick()
    for (const [, el] of pageWraps) observer.observe(el)

    // 滚动区尺寸变化（窗口缩放、批注栏开合）→ 自适应档位重算
    if (typeof ResizeObserver !== 'undefined' && scrollEl.value) {
      resizeObserver = new ResizeObserver(onResize)
      resizeObserver.observe(scrollEl.value)
    }
  } catch (e) {
    error.value = String(e)
  }
})

/** 读 PDF 原始字节（裸二进制 IPC，直接得到 ArrayBuffer） */
async function invokeBytes(): Promise<Uint8Array> {
  const buf = await invoke<ArrayBuffer>('documents_read_bytes', { id: props.doc.id })
  return new Uint8Array(buf)
}

onUnmounted(() => {
  observer?.disconnect()
  observer = null
  resizeObserver?.disconnect()
  resizeObserver = null
  if (scrollRaf) cancelAnimationFrame(scrollRaf)
  window.removeEventListener('keydown', onKeydown)
  rendered.clear()
  visible.clear()
  pageWraps.clear()
  // 释放 worker 侧资源（v6 走 loadingTask.destroy，PDFDocumentProxy 上没有）
  loadingTask?.destroy().catch(() => {})
  loadingTask = null
  pdfDoc = null
})
</script>

<!-- 本组件的样式刻意不用 scoped：页面内的 canvas / 文本层 / 高亮层都是脚本动态
     创建的 DOM，拿不到 scoped 的 data-v 属性，scoped 选择器永远命中不了。
     类名全部带 pdfv- 前缀防冲突。 -->
<style>
.pdfv {
  /* position 只为给调色板（absolute，工具条下方居中）一个定位上下文 */
  position: relative;
  display: flex;
  flex-direction: column;
  /* .notes-view 是横向 flex，不声明则只占内容宽度 */
  flex: 1;
  min-width: 0;
  height: 100%;
  min-height: 0;
}

.pdfv-toolbar {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px 12px;
  border-bottom: 1px solid var(--shell-hair);
  background: var(--shell-bg);
}

.pdfv-title {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 13px;
  font-weight: 500;
  color: var(--text-primary);
}

.pdfv-indexing {
  font-size: 12px;
  color: var(--text-tertiary);
  white-space: nowrap;
}

.pdfv-tb-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: none;
  background: none;
  cursor: pointer;
  color: var(--text-secondary);
  border-radius: var(--r-md, 8px);
  padding: 4px;
}

.pdfv-tb-btn:hover:not(:disabled) {
  background: var(--fill);
  color: var(--text-primary);
}

.pdfv-tb-btn:disabled {
  opacity: 0.4;
  cursor: default;
}

.pdfv-tb-icon {
  width: 16px;
  height: 16px;
}

.pdfv-pager {
  display: flex;
  align-items: center;
  gap: 2px;
}

.pdfv-page-info {
  display: flex;
  align-items: center;
  gap: 4px;
  font-size: 12px;
  color: var(--text-secondary);
  white-space: nowrap;
}

/* 页码输入框：平时与周围文字无异，悬停 / 聚焦才露出输入框的样子 */
.pdfv-page-input {
  width: 3.5em;
  height: 22px;
  padding: 0 4px;
  border: 1px solid transparent;
  border-radius: 6px;
  background: none;
  color: var(--text-primary);
  font-family: inherit;
  font-size: 12px;
  text-align: center;
}

.pdfv-page-input:hover:not(:disabled),
.pdfv-page-input:focus {
  background: var(--fill);
  border-color: var(--shell-hair);
  outline: none;
}

.pdfv-page-input:disabled {
  opacity: 0.4;
}

.pdfv-zoom {
  display: flex;
  align-items: center;
  gap: 2px;
}

/* 缩放下拉：沿用 AppSelect 的交互，触发器收成工具条里的轻量按钮样式 */
.pdfv-toolbar .pdfv-zoom-select {
  min-width: 0;
}

.pdfv-toolbar .pdfv-zoom-select .as-trigger {
  height: 24px;
  padding: 0 22px 0 6px;
  border-color: transparent;
  background: none;
  font-size: 12px;
  text-align: center;
}

.pdfv-toolbar .pdfv-zoom-select .as-trigger:hover:not(:disabled),
.pdfv-toolbar .pdfv-zoom-select .as-trigger.open {
  background: var(--fill);
  border-color: transparent;
  box-shadow: none;
  color: var(--text-primary);
}

.pdfv-toolbar .pdfv-zoom-select .as-chevron {
  right: 6px;
}

/* 任意比例走占位文案通道，颜色不按占位处理 */
.pdfv-toolbar .pdfv-zoom-select .as-value.is-placeholder {
  color: var(--text-primary);
}

.pdfv-body {
  flex: 1;
  display: flex;
  min-height: 0;
}

.pdfv-scroll {
  flex: 1;
  min-width: 0;
  overflow-y: auto;
  background: var(--bg-tertiary, var(--shell-bg));
  padding: 16px 24px 48px; /* 与 PAD_X / PAD_TOP / PAD_BOTTOM 保持一致 */
}

.pdfv-error {
  padding: 40px;
  text-align: center;
  font-size: 13px;
  color: var(--text-secondary);
}

.pdfv-error-back {
  margin-top: 12px;
  padding: 6px 14px;
  border: 1px solid var(--shell-hair);
  border-radius: 8px;
  background: none;
  cursor: pointer;
  font-size: 13px;
  color: var(--text-primary);
  font-family: inherit;
}

.pdfv-loading {
  padding: 40px;
  text-align: center;
  font-size: 13px;
  color: var(--text-tertiary);
}

/* 页面容器：占位块，canvas 与层都绝对定位在它内部 */
.pdfv-page-wrap {
  position: relative;
  margin: 0 auto 16px;
  background: #fff;
  box-shadow: 0 1px 4px rgba(0, 0, 0, 0.18);
  overflow: hidden;
}

.pdfv-canvas {
  position: absolute;
  inset: 0;
  display: block;
  width: 100%;
  height: 100%;
}

/* 文本层：让文字可选中；span 定位与字号由 pdf.js 的 TextLayer 内联给出 */
.pdfv-text-layer {
  position: absolute;
  inset: 0;
  overflow: hidden;
  line-height: 1;
  text-size-adjust: none;
  forced-color-adjust: none;
  transform-origin: 0 0;
  z-index: 2;
}

.pdfv-text-layer span {
  position: absolute;
  white-space: pre;
  color: transparent;
  cursor: text;
  transform-origin: 0% 0%;
}

.pdfv-text-layer ::selection {
  background: rgba(59, 130, 246, 0.3);
}

/* 高亮覆盖层：常驻顶层但 pointer-events 只给高亮块本身，
   否则会挡住文本层的选区捕获 */
.pdfv-hl-overlay {
  position: absolute;
  inset: 0;
  z-index: 3;
  pointer-events: none;
}

.pdfv-hl {
  position: absolute;
  pointer-events: auto;
  cursor: pointer;
  mix-blend-mode: multiply;
}
</style>
