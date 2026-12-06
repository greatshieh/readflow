<template>
  <div ref="host" class="md-ed" :class="{ 'is-readonly': readonly }"></div>
</template>

<script setup lang="ts">
/**
 * CodeMirror 6 封装：源码 / Live Preview 两档共用同一个实例
 *
 * # 为什么组件不自己判断"实时预览"
 * `live` 只是一个 Compartment：关掉它，同一个实例退化成纯源码编辑器。这样切模式
 * 不重建文档、不丢撤销栈、不丢光标位置——这是把模式做成"开关"而不是"两套组件"
 * 的唯一理由。`preview` 档根本不用这个组件（走 `renderMarkdown` 的 DOM）。
 *
 * # 对外只暴露编辑器语义，不暴露 CodeMirror 类型
 * 父组件需要的能力就四个：写入一段文本、替换一段区间、读光标、把批注滚进视野。
 * 让 `NoteEditor.vue` 拿 `EditorView` 会让 CM 的类型渗进业务组件，以后换实现
 * 要改两处。
 */
import { onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { Compartment, EditorState } from '@codemirror/state'
import { EditorView, drawSelection, keymap, placeholder } from '@codemirror/view'
import { defaultKeymap, history, historyKeymap } from '@codemirror/commands'
import { markdown, markdownLanguage } from '@codemirror/lang-markdown'
import { livePreview } from '@/utils/livePreview'
import {
  anchorFromSource,
  annotationMarks,
  setActiveAnn,
  setAnnotations,
  type AnnMark,
} from '@/utils/annotationMarks'

const props = withDefaults(
  defineProps<{
    modelValue: string
    readonly?: boolean
    /** 是否启用 Live Preview 装饰（关掉就是纯源码） */
    live?: boolean
    /** 已存批注：在源码上画底色 */
    annotations?: AnnMark[]
    /** 侧栏展开的批注 id */
    activeAnnId?: number | null
  }>(),
  { readonly: false, live: true, annotations: () => [], activeAnnId: null },
)

const emit = defineEmits<{
  'update:modelValue': [value: string]
  save: []
  /** 刚输入了 `[[`：pos 是两个左括号之后的位置 */
  wikilink: [pos: number]
  'wikilink-open': [title: string]
  'article-open': [articleId: number]
  /** 划选了一段可做批注的文字 */
  'ann-request': [anchor: { text: string; prefix: string; suffix: string }]
  'ann-select': [id: number]
  /** 定位失败的批注 id */
  lost: [ids: Set<number>]
}>()

/** 引文锚点前后文各取的字符数（与 Rust 侧 ANCHOR_CONTEXT_CHARS 一致） */
const ANCHOR_CHARS = 32

const host = ref<HTMLElement | null>(null)
let view: EditorView | null = null

/** Live Preview 开关：切换时只重配扩展，不重建文档 */
const liveComp = new Compartment()

/** 定位成功的批注区间，供侧栏点条目时滚动 */
const annRanges = new Map<number, { from: number; to: number }>()

/** Tab 插入两个空格：Markdown 里缩进是语法，不是焦点切换 */
function insertIndent(v: EditorView): boolean {
  v.dispatch(v.state.replaceSelection('  '))
  return true
}

/** 从编辑器当前状态造一条引文锚点（给父组件建批注用） */
function selectionAnchor(): { text: string; prefix: string; suffix: string } | null {
  if (!view) return null
  const r = view.state.selection.main
  if (r.empty) return null
  return anchorFromSource(view.state, r.from, r.to, ANCHOR_CHARS)
}

/** 点高亮块 → 展开侧栏对应条目 */
const annClick = EditorView.domEventHandlers({
  mousedown(event) {
    const el = (event.target as HTMLElement | null)?.closest<HTMLElement>('.cm-ann')
    const id = Number(el?.dataset.annId ?? NaN)
    if (!Number.isFinite(id)) return false
    emit('ann-select', id)
    return false
  },
})

/** 划选结束 → 请父组件决定是否浮出调色板 */
const annSelect = EditorView.domEventHandlers({
  mouseup() {
    const anchor = selectionAnchor()
    if (anchor) emit('ann-request', anchor)
    return false
  },
})

/** 文档变更：回写 v-model，并识别刚输入的 `[[` */
const sync = EditorView.updateListener.of((u) => {
  if (!u.docChanged) return
  emit('update:modelValue', u.state.doc.toString())
  const head = u.state.selection.main.head
  if (head >= 2 && u.state.sliceDoc(head - 2, head) === '[[') emit('wikilink', head)
})

function buildExtensions(live: boolean) {
  return [
    history(),
    drawSelection(),
    EditorView.lineWrapping,
    EditorState.tabSize.of(2),
    EditorView.contentAttributes.of({ spellcheck: 'false' }),
    placeholder('从这里开始写……'),
    markdown({ base: markdownLanguage }),
    keymap.of([
      { key: 'Tab', run: insertIndent, preventDefault: true },
      { key: 'Mod-s', run: () => (emit('save'), true), preventDefault: true },
      ...defaultKeymap,
      ...historyKeymap,
    ]),
    annotationMarks(
      (lost) => emit('lost', lost),
      (ranges) => {
        annRanges.clear()
        for (const [id, span] of ranges) annRanges.set(id, span)
      },
    ),
    liveComp.of(
      live
        ? livePreview({
            onWikilink: (title) => emit('wikilink-open', title),
            onArticleRef: (id) => emit('article-open', id),
          })
        : [],
    ),
    annClick,
    annSelect,
    sync,
  ]
}

onMounted(() => {
  if (!host.value) return
  view = new EditorView({
    state: EditorState.create({
      doc: props.modelValue,
      extensions: buildExtensions(props.live),
    }),
    parent: host.value,
  })
  // 初始批注：挂载后再灌一次，避免把 extensions 写成依赖 props 的工厂
  if (props.annotations.length) {
    view.dispatch({ effects: setAnnotations.of(props.annotations) })
  }
  if (props.activeAnnId != null) {
    view.dispatch({ effects: setActiveAnn.of(props.activeAnnId) })
  }
})

onBeforeUnmount(() => {
  view?.destroy()
  view = null
})

/** 外部改正文（解决冲突、切笔记）：整篇替换，光标夹在合法范围内 */
watch(
  () => props.modelValue,
  (v) => {
    if (!view || v === view.state.doc.toString()) return
    const head = Math.min(view.state.selection.main.head, v.length)
    view.dispatch({
      changes: { from: 0, to: view.state.doc.length, insert: v },
      selection: { anchor: head },
    })
  },
)

watch(
  () => props.live,
  (on) => {
    view?.dispatch({
      effects: liveComp.reconfigure(
        on
          ? livePreview({
              onWikilink: (title) => emit('wikilink-open', title),
              onArticleRef: (id) => emit('article-open', id),
            })
          : [],
      ),
    })
  },
)

watch(
  () => props.annotations,
  (items) => view?.dispatch({ effects: setAnnotations.of(items) }),
  { deep: true },
)

watch(
  () => props.activeAnnId,
  (id) => view?.dispatch({ effects: setActiveAnn.of(id) }),
)

/* ─── 对外能力 ──────────────────────────────────────────────────────────── */

/** 在光标处插入文本，光标落到插入内容之后 */
function insertText(text: string): void {
  if (!view) return
  const r = view.state.selection.main
  view.dispatch({
    changes: { from: r.from, to: r.to, insert: text },
    selection: { anchor: r.from + text.length },
    scrollIntoView: true,
  })
  view.focus()
}

/** 替换 [from, to) 区间（引用选择器把 `[[` 换掉） */
function replaceRange(from: number, to: number, text: string): void {
  if (!view) return
  const docLen = view.state.doc.length
  const s = Math.max(0, Math.min(from, docLen))
  const e = Math.max(s, Math.min(to, docLen))
  view.dispatch({
    changes: { from: s, to: e, insert: text },
    selection: { anchor: s + text.length },
    scrollIntoView: true,
  })
  view.focus()
}

/** 当前光标位置（源码偏移） */
function cursor(): number {
  return view?.state.selection.main.head ?? 0
}

/** 把某条批注滚进视野并选中它 */
function scrollToAnn(id: number): void {
  const span = annRanges.get(id)
  if (!view || !span) return
  view.dispatch({
    selection: { anchor: span.from, head: span.to },
    effects: EditorView.scrollIntoView(span.from, { y: 'center' }),
  })
  view.focus()
}

/** 是否有可画的批注（父组件据此判断"点侧栏要不要滚动"） */
function hasAnn(id: number): boolean {
  return annRanges.has(id)
}

defineExpose({ insertText, replaceRange, cursor, scrollToAnn, hasAnn, focus: () => view?.focus() })
</script>

<style scoped>
.md-ed {
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  background: var(--bg);
}

.md-ed.is-readonly {
  background: var(--surface);
}

/* CM 的根节点要撑满：否则内容短时点空白处不聚焦 */
.md-ed :deep(.cm-editor) {
  flex: 1;
  min-height: 0;
  background: transparent;
}

.md-ed :deep(.cm-editor.cm-focused) {
  outline: none;
}

.md-ed :deep(.cm-scroller) {
  overflow-y: auto;
  padding: var(--sp-4) var(--sp-6) 15vh;
  font-family: var(--font-ui, inherit);
  font-size: var(--fs-md, 14px);
  line-height: 1.75;
  color: var(--text-primary);
}

.md-ed :deep(.cm-content) {
  caret-color: var(--primary, #7c6ff0);
  max-width: 78ch;
}

.md-ed :deep(.cm-line) {
  padding: 0;
}

.md-ed :deep(.cm-cursor) {
  border-left-color: var(--primary, #7c6ff0);
}

/* 选区用主题色薄薄一层，别盖住高亮底色 */
.md-ed :deep(.cm-selectionBackground),
.md-ed :deep(.cm-focused .cm-selectionBackground) {
  background: color-mix(in srgb, var(--primary, #7c6ff0) 18%, transparent) !important;
}

.md-ed :deep(.cm-placeholder) {
  color: var(--text-tertiary);
}

/* ── 行内渲染 ── */

.md-ed :deep(.cm-md-strong) {
  font-weight: 650;
}

.md-ed :deep(.cm-md-em) {
  font-style: italic;
}

.md-ed :deep(.cm-md-strike) {
  text-decoration: line-through;
  color: var(--text-tertiary);
}

.md-ed :deep(.cm-md-code) {
  padding: 1px 4px;
  border-radius: 3px;
  background: var(--surface-muted);
  font-family: var(--font-num);
  font-size: 0.92em;
}

/* ── 块级渲染 ── */

.md-ed :deep(.cm-md-h1) {
  font-size: 1.62em;
  font-weight: 650;
  line-height: 1.35;
  padding-top: 0.5em;
}

.md-ed :deep(.cm-md-h2) {
  font-size: 1.34em;
  font-weight: 650;
  line-height: 1.4;
  padding-top: 0.45em;
}

.md-ed :deep(.cm-md-h3) {
  font-size: 1.16em;
  font-weight: 600;
  padding-top: 0.35em;
}

.md-ed :deep(.cm-md-h4),
.md-ed :deep(.cm-md-h5),
.md-ed :deep(.cm-md-h6) {
  font-weight: 600;
}

.md-ed :deep(.cm-md-quote) {
  padding-left: var(--sp-3);
  border-left: 3px solid var(--border-strong, var(--border));
  color: var(--text-secondary);
}

.md-ed :deep(.cm-md-codeblock) {
  background: var(--surface-muted);
  font-family: var(--font-num);
  font-size: 0.92em;
}

/* ── 双链 / 文章引用 chip ── */

.md-ed :deep(.cm-md-chip) {
  display: inline;
  padding: 0 3px;
  border-radius: 3px;
  background: var(--primary-soft, rgba(124, 111, 240, 0.12));
  color: var(--primary-text, var(--primary, #7c6ff0));
  cursor: pointer;
  text-decoration: none;
}

.md-ed :deep(.cm-md-chip:hover) {
  background: color-mix(in srgb, var(--primary, #7c6ff0) 22%, transparent);
}

.md-ed :deep(.cm-md-chip.is-article) {
  background: var(--surface-muted);
  color: var(--text-secondary);
}

/* ── 批注底色：颜色来自批注本身，与 preview 模式同一套 --hl-* 令牌 ── */

.md-ed :deep(.cm-ann) {
  border-radius: 2px;
  box-decoration-break: clone;
  -webkit-box-decoration-break: clone;
  cursor: pointer;
}

.md-ed :deep(.cm-ann-yellow) {
  background: var(--hl-yellow, rgba(250, 204, 21, 0.35));
}

.md-ed :deep(.cm-ann-green) {
  background: var(--hl-green, rgba(74, 222, 128, 0.3));
}

.md-ed :deep(.cm-ann-blue) {
  background: var(--hl-blue, rgba(96, 165, 250, 0.3));
}

.md-ed :deep(.cm-ann-pink) {
  background: var(--hl-pink, rgba(244, 114, 182, 0.3));
}

.md-ed :deep(.cm-ann-purple) {
  background: var(--hl-purple, rgba(167, 139, 250, 0.3));
}

.md-ed :deep(.cm-ann.is-active) {
  outline: 2px solid var(--primary);
  outline-offset: 1px;
}
</style>
