<template>
  <section class="ne" aria-label="笔记编辑器">
    <!-- 空态：不留白屏，直接说明这一块是干什么的 -->
    <div v-if="!ns.current" class="ne-blank">
      <h2 class="ne-blank-t">写点自己的东西</h2>
      <p class="ne-blank-d">
        左边选一篇，或者新建一篇。笔记就是普通的 Markdown 文件，存在你指定的目录里，
        随时能用 Obsidian、Typora 打开。
      </p>
      <ul class="ne-blank-list">
        <li>读文章时划一段、写一句批注，右侧「笔记」页签里能把它们汇编成一篇草稿</li>
        <li>正文里输入 <code>[[</code> 可以链到另一篇笔记，或引用一篇文章</li>
        <li>引用的那句话会以纯文本抄进笔记，原文被清理了也还读得懂</li>
      </ul>
    </div>

    <template v-else>
      <header class="ne-head">
        <div class="ne-head-main">
          <span class="ne-title" :title="ns.current.title">{{ ns.current.title }}</span>
          <span class="ne-path" :title="ns.current.rel_path">{{ ns.current.rel_path }}</span>
        </div>

        <span v-if="ns.readOnly" class="ne-badge">文章导出件 · 只读</span>
        <span v-else class="ne-status" :class="{ dirty: ns.dirty }">{{ statusText }}</span>

        <!-- 研究链路入口：这篇笔记要不要进时间线、要不要抽事件 -->
        <LocalIngestToggle
          v-if="!ns.readOnly"
          kind="note"
          :ref-key="ns.current.rel_path"
          :label="ns.current.title"
        />

        <!-- 三档循环：源码 → 实时预览 → 预览。一个按钮比三个并排更省位置，
             而且"下一个是什么"比"现在在哪一档"更贴近实际用法 -->
        <button
          v-if="!ns.readOnly"
          class="ne-mode-cycle"
          type="button"
          :title="`${modeLabel}（Ctrl+E 切换）`"
          @click="cycleMode"
        >
          <component :is="modeIcon" class="ne-ico" />
          <span class="ne-mode-t">{{ modeShort }}</span>
        </button>

        <button
          v-if="!ns.readOnly"
          class="ne-act"
          type="button"
          :disabled="!canSuggestTitle || titling"
          :title="titleHint"
          aria-label="AI 起标题"
          @click="onSuggestTitle"
        >
          <IconSparkles class="ne-ico" :class="{ spin: titling }" />
        </button>
        <button
          v-if="!ns.readOnly"
          class="ne-act"
          type="button"
          title="插入引用（也可以直接输入 [[）"
          @click="openPicker()"
        >
          <IconLink class="ne-ico" />
        </button>
        <button
          v-if="ns.readOnly"
          class="ne-act"
          type="button"
          title="在阅读区打开原文"
          @click="openSource"
        >
          <IconExternalLink class="ne-ico" />
        </button>
        <button
          v-if="canAnnotate"
          class="ne-act"
          :class="{ on: annOpen }"
          type="button"
          title="高亮批注"
          aria-label="高亮批注"
          @click="annOpen = !annOpen"
        >
          <IconHighlighter class="ne-ico" />
        </button>
        <button
          v-if="!ns.readOnly"
          class="ne-act is-danger"
          type="button"
          title="删除这篇笔记（移到回收目录）"
          @click="onRemove"
        >
          <IconTrash class="ne-ico" />
        </button>
      </header>

      <!-- 冲突：不自动合并，让人选。两边都是用户的想法，机械合并必丢一边 -->
      <div v-if="ns.conflict" class="ne-conflict">
        <div class="ne-conflict-t">这个文件在应用外被改过</div>
        <div class="ne-conflict-d">{{ ns.conflict }}</div>
        <div class="ne-conflict-a">
          <button class="btn btn-default btn-sm" type="button" @click="ns.resolveConflict(false)">
            载入磁盘版本（丢弃我的改动）
          </button>
          <button class="btn btn-danger btn-sm" type="button" @click="ns.resolveConflict(true)">
            用我的版本覆盖
          </button>
        </div>
      </div>

      <div class="ne-body">
        <div
          class="ne-main"
          :class="[`mode-${mode}`, { 'is-readonly': ns.readOnly, 'is-dropping': dropping }]"
          @dragover.prevent="onDragOver"
          @dragleave="onDragLeave"
          @drop.prevent="onDrop"
          @paste.capture="onPaste"
        >
          <!-- 源码与实时预览共用一个 CodeMirror 实例：切模式只是关掉装饰层，
               文档、撤销栈、光标都不重建（见 MarkdownEditor.vue 模块头）。
               预览档用 v-show 藏起来而不是卸载：Ctrl+E 循环一圈不该把撤销栈清掉。 -->
          <MarkdownEditor
            v-if="!ns.readOnly"
            v-show="mode !== 'preview'"
            :key="ns.current?.rel_path ?? ''"
            ref="ed"
            class="ne-editor"
            :model-value="ns.draft"
            :live="mode === 'live'"
            :annotations="annMarks"
            :active-ann-id="activeId"
            @update:model-value="ns.setDraft"
            @save="ns.flush()"
            @wikilink="onWikilink"
            @wikilink-open="openWikilink"
            @article-open="openArticle"
            @ann-request="onAnnRequest"
            @ann-select="onAnnSelect"
            @lost="onAnnLost"
          />

          <!-- 不走 v-html：每次重绘都要先把高亮 <mark> 清掉重铺，innerHTML 由脚本接管
               （见 paint） -->
          <article
            v-if="mode === 'preview' || ns.readOnly"
            ref="previewEl"
            class="rc ne-preview"
            @mouseup="onPreviewMouseUp($event)"
            @click="onPreviewClick"
          ></article>

          <!-- 只读导出件：正文由导出流程维护，给一句解释而不是禁用的编辑区 -->
          <div v-if="ns.readOnly" class="ne-readonly-hint">
            这是文章导出件，正文由导出流程维护。要写自己的看法，用
            <button class="ne-linkbtn" type="button" @click="compileFromArticle">汇编成笔记</button>。
          </div>
        </div>

        <!-- 右栏：高亮批注（与 PDF 查看器共用 AnnotationPanel） -->
        <AnnotationPanel
          v-if="annOpen && canAnnotate"
          v-model:active-id="activeId"
          class="ne-ann"
          :annotations="ds.annotations"
          :lost-ids="lostIds"
          :hint="mode === 'preview' ? '在预览里划选文字即可高亮' : '划选正文即可高亮'"
          empty="还没有批注。在预览里划选一段文字、选个颜色，它会出现在这里。"
          @locate="locateAnn"
          @remove="removeAnn"
        />
      </div>

      <!-- 调色板：预览里划选后浮出（与文章正文高亮同一个组件） -->
      <HighlightPalette
        v-if="pending"
        :colors="HIGHLIGHT_COLORS"
        :x="pendingPos?.x ?? null"
        :y="pendingPos?.y ?? null"
        @pick="createHighlight"
        @annotate="(note) => createHighlight('yellow', note)"
        @cancel="cancelPending"
      />

      <!-- 关联：默认收起，只在有内容时出现 -->
      <footer v-if="links.length || backlinks.length" class="ne-foot">
        <button class="ne-foot-head" type="button" @click="footOpen = !footOpen">
          <IconChevronRight class="ne-ico ne-chev" :class="{ open: footOpen }" />
          <span>关联</span>
          <span class="ne-foot-n">
            <template v-if="links.length">引用 {{ links.length }}</template>
            <template v-if="links.length && backlinks.length"> · </template>
            <template v-if="backlinks.length">被引用 {{ backlinks.length }}</template>
          </span>
        </button>
        <div v-if="footOpen" class="ne-foot-body">
          <div v-if="backlinks.length" class="ne-foot-group">
            <span class="ne-foot-label">链到这里的笔记</span>
            <button
              v-for="b in backlinks"
              :key="b.note_id"
              class="ne-foot-item"
              type="button"
              @click="ns.open(b.rel_path)"
            >
              {{ b.title }}
            </button>
          </div>
          <div v-if="links.length" class="ne-foot-group">
            <span class="ne-foot-label">这篇引用了</span>
            <!-- 后端返回的是 [kind, ref_id, excerpt] 元组，用下标取值 -->
            <span v-for="(l, i) in links" :key="i" class="ne-foot-chip">
              {{ l[0] === 'article' ? `文章 #${l[1]}` : l[0] === 'highlight' ? `高亮 #${l[1]}` : l[2] }}
            </span>
          </div>
        </div>
      </footer>
    </template>

    <!-- 引用选择器：笔记 / 文章两组，回车选第一条 -->
    <div v-if="picker" class="ne-picker-scrim" @click.self="closePicker">
      <div class="ne-picker" role="dialog" aria-label="插入引用">
        <div class="ne-picker-head">
          <IconSearch class="ne-ico" />
          <input
            ref="pickerInput"
            v-model="pickerQuery"
            class="ne-picker-input"
            placeholder="搜索笔记标题或文章标题"
            @keydown.esc.stop="closePicker"
            @keydown.enter.prevent="pickFirst"
            @keydown.up.prevent="movePick(-1)"
            @keydown.down.prevent="movePick(1)"
          />
        </div>
        <div class="ne-picker-body">
          <template v-if="noteHits.length">
            <div class="ne-picker-group">笔记</div>
            <button
              v-for="(n, i) in noteHits"
              :key="`n${n.id}`"
              class="ne-picker-item"
              :class="{ on: cursor === i }"
              type="button"
              @click="insertNote(n.title)"
            >
              <IconNotebookPen class="ne-ico" />
              <span class="ne-picker-t">{{ n.title }}</span>
              <span class="ne-picker-x">{{ n.rel_path }}</span>
            </button>
          </template>
          <template v-if="articleHits.length">
            <div class="ne-picker-group">文章（会插入引文块）</div>
            <button
              v-for="(a, i) in articleHits"
              :key="`a${a.id}`"
              class="ne-picker-item"
              :class="{ on: cursor === noteHits.length + i }"
              type="button"
              @click="insertArticle(a)"
            >
              <IconNewspaper class="ne-ico" />
              <span class="ne-picker-t">{{ a.title }}</span>
            </button>
          </template>
          <p v-if="!noteHits.length && !articleHits.length" class="ne-picker-empty">
            {{ pickerQuery ? '没有匹配结果' : '输入关键字开始搜索' }}
          </p>
        </div>
      </div>
    </div>
  </section>
</template>

<script setup lang="ts">
/**
 * 笔记编辑器
 *
 * # 为什么是三档而不是所见即所得
 * 渲染器是 Markdown 的一个子集（表格、围栏代码块是后补的），纯 WYSIWYG 会让人
 * 插进渲染不出来的东西、切到源码才发现坏了。写研报的人需要表格对齐、脚注、
 * callout 这些语法本身，它们是表达力而不是负担。
 *
 * 所以给三档：`source` 纯源码、`live` 实时预览（光标所在行显源码，其余按渲染
 * 效果显示）、`preview` 只读渲染。默认 `live`——绝大多数时候人要的是"看起来
 * 像成稿、需要时能改标记"，这正是 Live Preview 的定义。三档共用同一份源码，
 * `live` 只是把装饰层关掉（见 `MarkdownEditor.vue`）。
 *
 * # 为什么引用选择器只有"笔记 / 文章"两级
 * 高亮级引用（引用文章里的某一句话）不在这个面板里做，交给「汇编」：离开原文语境
 * 去挑一句话，用户根本记不住那句话说什么；汇编是在读完之后、带着上下文做的。
 *
 * # 冲突为什么让人选而不是自动合并
 * 见 stores/notes.ts 头注释：Markdown 没有行级锚点，机械合并必丢一边。
 *
 * # 高亮为什么用引文锚点
 * 笔记可以编辑，PDF 的矩形、文章的文本偏移都不适用——改一个字就全错位。
 * 这里存"选中的文字 + 前后各 32 字符"，每次重绘后在正文里按文字重新定位
 * （`utils/mdAnchor.ts`）。只要被标的那句话还在，前后增删都不影响；那句话被删改
 * 的批注不丢，侧栏标"未定位"。批注存 `doc_annotations`（按笔记索引 id 挂靠），
 * **不写进 .md 文件**——与 PDF 同一条约定：文件保持用户自己的样子。
 *
 * 已知限制：在 Obsidian 里移动或改名文件后，索引行会重建、id 变化，这篇笔记的
 * 高亮随之失效（找不到宿主）。要解决需要给笔记加稳定标识，暂未做。
 */
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch, type Component } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { showConfirm } from '@/stores/modal'
import { useToastStore } from '@/stores/toast'
import { useNotesStore } from '@/stores/notes'
import { useDocumentsStore, type DocAnnotation } from '@/stores/documents'
import { useUiStore } from '@/stores/ui'
import { useArticlesStore } from '@/stores/articles'
import { renderMarkdown } from '@/utils/markdown'
import { HIGHLIGHT_COLORS } from '@/composables/useHighlights'
import {
  anchorAt,
  flatText,
  locateAll,
  offsetFromStart,
  paintLocated,
  type QuoteAnchor,
} from '@/utils/mdAnchor'
import HighlightPalette from '@/components/HighlightPalette.vue'
import AnnotationPanel from './AnnotationPanel.vue'
import MarkdownEditor from './MarkdownEditor.vue'
import LocalIngestToggle from './LocalIngestToggle.vue'
// 预览与报告共用同一套 `.rc` 版式（表格/代码块/任务项/双链的样式都在里面）。
// 这份 CSS 是按需引入的，别的组件引入过也不会对本组件生效——各引各的。
import '@/styles/report-content.css'
import type { Article, NoteBacklink, NoteMeta } from '@/types'
import IconLink from '~icons/lucide/link'
import IconTrash from '~icons/lucide/trash-2'
import IconSearch from '~icons/lucide/search'
import IconChevronRight from '~icons/lucide/chevron-right'
import IconExternalLink from '~icons/lucide/external-link'
import IconNotebookPen from '~icons/lucide/notebook-pen'
import IconHighlighter from '~icons/lucide/highlighter'
import IconNewspaper from '~icons/lucide/newspaper'
import IconSparkles from '~icons/lucide/sparkles'
import IconCode from '~icons/lucide/code'
import IconPenLine from '~icons/lucide/pen-line'
import IconEye from '~icons/lucide/eye'

type Mode = 'source' | 'live' | 'preview'

/** 三档按这个顺序循环；`live` 是默认档，也是唯一"边写边看"的档 */
const MODES: { key: Mode; short: string; label: string; icon: Component }[] = [
  { key: 'source', short: '源码', label: '纯源码，标记全部显形', icon: IconCode },
  { key: 'live', short: '实时预览', label: '实时预览：光标所在行显源码，其余按渲染效果显示', icon: IconPenLine },
  { key: 'preview', short: '预览', label: '只看渲染结果，不可编辑', icon: IconEye },
]

const ns = useNotesStore()
const ds = useDocumentsStore()
const uiStore = useUiStore()
const articlesStore = useArticlesStore()

const mode = ref<Mode>('live')

/** 只读件（文章导出件）只有预览：没有可编辑的源码，切档没有意义 */
watch(
  () => ns.readOnly,
  (ro) => {
    if (ro) mode.value = 'preview'
  },
  { immediate: true },
)

const currentMode = computed(() => MODES.find((m) => m.key === mode.value) ?? MODES[1])
const modeShort = computed(() => currentMode.value.short)
const modeLabel = computed(() => currentMode.value.label)
const modeIcon = computed(() => currentMode.value.icon)

function cycleMode(): void {
  const i = MODES.findIndex((m) => m.key === mode.value)
  mode.value = MODES[(i + 1) % MODES.length].key
}

const footOpen = ref(false)
const ed = ref<InstanceType<typeof MarkdownEditor> | null>(null)

/** 批注 → 编辑器装饰需要的字段（与 `AnnMark` 同形） */
const annMarks = computed(() =>
  ds.annotations.map((a) => ({
    id: a.id,
    text: a.text,
    prefix: a.prefix,
    suffix: a.suffix,
    color: a.color,
    note: a.note,
  })),
)

/** 正向引用（这篇引用了什么）：[kind, ref_id, excerpt] */
const links = ref<[string, number, string][]>([])
/** 反向引用（谁链到了这篇） */
const backlinks = ref<NoteBacklink[]>([])

/**
 * 当前笔记所在目录（相对笔记根目录，根目录为空串）
 *
 * 图片的相对路径以**笔记所在目录**为基准，不是笔记根目录：用户在子文件夹里写
 * `![](图.png)`，指的就是那个子文件夹里的图。根目录用空串表达，拼路径时会被
 * `joinRelative` 跳过。
 */
const noteDir = computed(() => {
  const rel = ns.current?.rel_path ?? ''
  const cut = rel.lastIndexOf('/')
  return cut < 0 ? '' : rel.slice(0, cut)
})

const html = computed(() => renderMarkdown(ns.draft || '', { baseDir: noteDir.value }))

/* ─── 高亮批注 ──────────────────────────────────────────────────────────── */

const previewEl = ref<HTMLElement | null>(null)
const annOpen = ref(false)
/** 侧栏里正展开的批注 id（null = 都收起） */
const activeId = ref<number | null>(null)
/** 定位失效的批注 id（原文被改，那句话找不到了） */
const lostIds = ref<Set<number>>(new Set())

/** 能不能给当前笔记做高亮：文章导出件只读；没进索引的笔记（id = 0）没有挂靠点 */
const canAnnotate = computed(() => !!ns.current && !ns.readOnly && ns.current.id > 0)

/** 引文锚点前后文各取的字符数（与 Rust 侧 ANCHOR_CONTEXT_CHARS 一致） */
const ANCHOR_CHARS = 32

/** 待高亮的引文锚点（调色板确认后用它建批注） */
const pending = ref<{ text: string; prefix: string; suffix: string } | null>(null)

/** 调色板锚点（视口坐标）。null 时退回工具条下方的默认位置——键盘触发的选区没有鼠标坐标 */
const pendingPos = ref<{ x: number; y: number } | null>(null)

/** 高亮块的外观：颜色按批注写在内联 background 上，带批注的给悬浮提示 */
function decorateMark(mark: HTMLElement, id: number): void {
  const ann = ds.annotations.find((a) => a.id === id)
  mark.className = 'ne-hl'
  mark.dataset.annId = String(id)
  mark.style.background = `var(--hl-${ann?.color ?? 'yellow'}, var(--hl-yellow))`
  if (ann?.note.trim()) mark.title = ann.note
}

/** 定位与裁剪的纯逻辑在 utils/mdAnchor.ts；这里只负责把锚点字段对上 */
function toAnchor(ann: DocAnnotation): QuoteAnchor {
  return { id: ann.id, text: ann.text, prefix: ann.prefix, suffix: ann.suffix }
}

/** 当前展开的批注在正文里的高亮块加强调（列表与正文两处同步） */
function highlightActive(): void {
  const id = activeId.value
  previewEl.value?.querySelectorAll<HTMLElement>('mark.ne-hl').forEach((m) => {
    m.classList.toggle('is-active', Number(m.dataset.annId) === id)
  })
}
watch(activeId, highlightActive)

/** 从渲染器输出重新铺正文，再把全部批注画上去 */
function paint(): void {
  const el = previewEl.value
  if (!el) return
  el.innerHTML = html.value
  if (canAnnotate.value && ds.annotations.length > 0) {
    const { ordered, lost } = locateAll(flatText(el), ds.annotations.map(toAnchor))
    paintLocated(el, ordered, decorateMark)
    lostIds.value = lost
  } else if (lostIds.value.size > 0) {
    lostIds.value = new Set()
  }
  highlightActive()
}

// flush: post —— 等 Vue 把预览元素挂上/更新完再接管它的内容
watch([html, previewEl], paint, { flush: 'post' })
watch(() => ds.annotations, paint, { deep: true, flush: 'post' })

/** 切笔记：换一组批注；关掉笔记则清空 */
watch(
  () => ns.current?.id,
  (id) => {
    activeId.value = null
    lostIds.value = new Set()
    if (id && canAnnotate.value) void ds.loadNoteAnnotations(id).catch(() => ds.clearAnnotations())
    else ds.clearAnnotations()
  },
  { immediate: true },
)

/** 侧栏条目被点击：滚到正文里的高亮块（实时预览滚编辑器，预览档滚 DOM） */
function locateAnn(id: number): void {
  if (!ns.readOnly && mode.value !== 'preview' && ed.value) {
    ed.value.scrollToAnn(id)
    return
  }
  previewEl.value
    ?.querySelector(`mark[data-ann-id="${id}"]`)
    ?.scrollIntoView({ behavior: 'smooth', block: 'center' })
}

/** 编辑器里划选了一段：浮出调色板（只读件与未进索引的笔记不做） */
function onAnnRequest(anchor: { text: string; prefix: string; suffix: string }): void {
  pending.value = canAnnotate.value ? anchor : null
  // 键盘/快捷键触发的选区没有鼠标坐标，退回工具条下方
  pendingPos.value = null
}

/** 点编辑器里的高亮块：展开侧栏对应条目 */
function onAnnSelect(id: number): void {
  activeId.value = id
  annOpen.value = true
}

/** 编辑器报告定位失败：侧栏标"未定位" */
function onAnnLost(ids: Set<number>): void {
  lostIds.value = ids
}

/** 预览松开鼠标：捕获选区并浮出调色板 */
function onPreviewMouseUp(e: MouseEvent): void {
  const el = previewEl.value
  const selection = window.getSelection()
  if (!el || !canAnnotate.value || !selection || selection.isCollapsed || selection.rangeCount === 0) {
    pending.value = null
    return
  }
  const range = selection.getRangeAt(0)
  // 只接受起止都落在预览里的选区：从批注栏划进来的一段不该建高亮
  if (!el.contains(range.startContainer) || !el.contains(range.endContainer)) {
    pending.value = null
    return
  }
  const anchor = anchorAt(
    flatText(el),
    offsetFromStart(el, range.startContainer, range.startOffset),
    offsetFromStart(el, range.endContainer, range.endOffset),
    ANCHOR_CHARS,
  )
  // 全是空白：不建高亮
  if (!anchor) {
    pending.value = null
    return
  }
  pending.value = anchor
  // 调色板贴着鼠标落位：长文里顶部居中的浮层与选区隔着半屏，用户会以为没选中。
  // 用鼠标松手处而不是 range 的矩形——矩形在跨段选区内会取整块包围盒，中心可能落在别的段上。
  pendingPos.value =
    e.clientX > 0 || e.clientY > 0
      ? { x: e.clientX, y: e.clientY }
      : (() => {
          const r = range.getBoundingClientRect()
          return { x: r.left + r.width / 2, y: r.bottom }
        })()
}

/** 放弃这次选区：锚点一起清掉，否则下次从工具栏触发会用到旧坐标 */
function cancelPending(): void {
  pending.value = null
  pendingPos.value = null
}

/** 按所选颜色创建高亮（可带一句批注）；第一次创建时顺手展开侧栏 */
async function createHighlight(color: string, note = ''): Promise<void> {
  const p = pending.value
  const noteId = ns.current?.id ?? 0
  pending.value = null
  pendingPos.value = null
  // 预览档的选区是浏览器原生选区，用完清掉；实时预览的选区归 CodeMirror 管，
  // 从外面 removeAllRanges 会和它的内部状态对不上
  if (mode.value === 'preview') window.getSelection()?.removeAllRanges()
  if (!p || !noteId) return
  await ds.addNoteAnnotation(noteId, { ...p, page: 0, rects: [], color, note })
  annOpen.value = true
}

async function removeAnn(ann: DocAnnotation): Promise<void> {
  const ok = await showConfirm({
    title: '删除高亮',
    message: '确定删除这条高亮吗？批注会一并删除，此操作不可撤销。',
  })
  if (!ok) return
  if (activeId.value === ann.id) activeId.value = null
  await ds.deleteAnnotation(ann.id)
}

const statusText = computed(() => {
  if (ns.saving) return '保存中…'
  if (ns.dirty) return '未保存'
  return ns.lastSavedAt ? '已保存' : ''
})

/** 切换笔记后重新拉关联，并清空展开状态 */
watch(
  () => ns.current?.rel_path,
  async () => {
    footOpen.value = false
    links.value = []
    backlinks.value = []
    const file = ns.current
    if (!file) return
    if (file.id) {
      try {
        backlinks.value = await ns.backlinksOfNote(file.id)
      } catch {
        backlinks.value = []
      }
    }
    try {
      links.value = await invoke<[string, number, string][]>('notes_links', {
        noteId: file.id,
      })
    } catch {
      links.value = []
    }
  },
  { immediate: true }
)

/** 离开编辑器前落盘：切空间、关窗口都走这条 */
onBeforeUnmount(() => {
  window.removeEventListener('keydown', onGlobalKey)
  void ns.flush()
})

/**
 * Ctrl/Cmd+E 切档
 *
 * 挂在 window 上而不是编辑器上：预览档没有编辑器实例，而"从预览切回去"恰恰
 * 是最需要快捷键的时候。只读件不响应。
 */
function onGlobalKey(e: KeyboardEvent): void {
  if (!(e.metaKey || e.ctrlKey) || e.key.toLowerCase() !== 'e') return
  if (ns.readOnly || !ns.current) return
  e.preventDefault()
  cycleMode()
}

onMounted(() => window.addEventListener('keydown', onGlobalKey))

/* ─── 输入与插入 ────────────────────────────────────────────────────────── */

/** 待替换的起点（输入 `[[` 时记下，插入引用时把这两个字符换掉） */
let replaceStart = -1

/** 编辑器刚输入了 `[[`：记下替换起点并打开引用选择器 */
function onWikilink(pos: number): void {
  replaceStart = pos - 2
  openPicker()
}

/** 在光标处插入文本（图片、Tab 缩进都走这里） */
function insertText(text: string): void {
  ed.value?.insertText(text)
}

/* ─── 图片：粘贴 / 拖入 ──────────────────────────────────────────────────── */

/** 拖拽悬停中：给编辑区加一层虚线框，告诉用户"松手就插进来" */
const dropping = ref(false)

/** 允许落盘的图片类型 → 扩展名（与 `src-tauri/src/asset.rs` 的白名单一致） */
const IMAGE_EXT: Record<string, string> = {
  'image/png': 'png',
  'image/jpeg': 'jpg',
  'image/gif': 'gif',
  'image/webp': 'webp',
  'image/svg+xml': 'svg',
}

/**
 * 从 FileList 里挑出图片
 *
 * @param list - 剪贴板或拖拽带来的文件列表
 * @returns 图片文件（其余类型忽略，不打断正常的文本粘贴 / 拖入）
 */
function imageFilesOf(list: FileList | null | undefined): File[] {
  if (!list) return []
  return Array.from(list).filter((f) => f.type.startsWith('image/'))
}

function onDragOver(e: DragEvent): void {
  if (ns.readOnly || !e.dataTransfer?.types.includes('Files')) return
  dropping.value = true
  e.dataTransfer.dropEffect = 'copy'
}

/** 移到子元素上也会触发 dragleave，靠 relatedTarget 判断是否真的离开了容器 */
function onDragLeave(e: DragEvent): void {
  const el = e.currentTarget as HTMLElement | null
  if (el && e.relatedTarget instanceof Node && el.contains(e.relatedTarget)) return
  dropping.value = false
}

async function onDrop(e: DragEvent): Promise<void> {
  dropping.value = false
  if (ns.readOnly) return
  const files = imageFilesOf(e.dataTransfer?.files)
  if (files.length) await insertImages(files)
}

async function onPaste(e: ClipboardEvent): Promise<void> {
  const files = imageFilesOf(e.clipboardData?.files)
  if (!files.length) return
  // 有图片就整段接管：否则文本域会把文件名当文本粘进来
  e.preventDefault()
  if (!ns.readOnly) await insertImages(files)
}

/**
 * 落盘并插入图片引用
 *
 * 一张一张写：附件名带时间戳，同一秒内多张靠 `unique_file` 加序号，
 * 串行才能保证序号与插入顺序一致。
 *
 * @param files - 要落盘的图片
 */
async function insertImages(files: File[]): Promise<void> {
  const note = ns.current
  if (!note) return
  // 预览模式没有可编辑区：先切回实时预览，否则插入无处落地
  if (mode.value === 'preview') {
    mode.value = 'live'
    await nextTick()
  }
  const marks: string[] = []
  for (const f of files) {
    const ext = IMAGE_EXT[f.type] ?? 'png'
    const name = f.name.includes('.') ? f.name : `粘贴图片.${ext}`
    const data = Array.from(new Uint8Array(await f.arrayBuffer()))
    try {
      const rel = await invoke<string>('notes_save_attachment', {
        relPath: note.rel_path,
        fileName: name,
        data,
      })
      marks.push(`![](${rel})`)
    } catch (err) {
      useToastStore().show(`插入图片失败：${String(err)}`)
    }
  }
  if (marks.length) insertText(`${marks.join('\n')}\n`)
}

/* ─── 引用选择器 ────────────────────────────────────────────────────────── */

const picker = ref(false)
const pickerQuery = ref('')
const pickerInput = ref<HTMLInputElement | null>(null)
const noteHits = ref<NoteMeta[]>([])
const articleHits = ref<Article[]>([])
const cursor = ref(0)

let searchTimer: ReturnType<typeof setTimeout> | null = null

function openPicker(): void {
  // 预览档没有可编辑区：先切回实时预览，否则插入的结果用户看不见
  if (mode.value === 'preview') mode.value = 'live'
  picker.value = true
  pickerQuery.value = ''
  noteHits.value = []
  articleHits.value = []
  cursor.value = 0
  if (replaceStart < 0) {
    // 从工具栏点开：替换点就是当前光标
    replaceStart = ed.value?.cursor() ?? -1
  }
  void nextTick(() => pickerInput.value?.focus())
}

function closePicker(): void {
  picker.value = false
  replaceStart = -1
  searchTimer && clearTimeout(searchTimer)
}

/** 搜索：笔记与文章并行，任一失败不影响另一半 */
async function runSearch(): Promise<void> {
  const q = pickerQuery.value.trim()
  if (!q) {
    noteHits.value = []
    articleHits.value = []
    return
  }
  const [n, a] = await Promise.all([
    invoke<NoteMeta[]>('notes_titles_search', { query: q, limit: 8 }).catch(() => []),
    invoke<Article[]>('articles_search', { query: q, limit: 8 }).catch(() => []),
  ])
  noteHits.value = n
  articleHits.value = a
  cursor.value = 0
}

watch(pickerQuery, () => {
  if (searchTimer) clearTimeout(searchTimer)
  searchTimer = setTimeout(() => void runSearch(), 220)
})

function movePick(delta: number): void {
  const total = noteHits.value.length + articleHits.value.length
  if (!total) return
  cursor.value = (cursor.value + delta + total) % total
}

function pickFirst(): void {
  const total = noteHits.value.length + articleHits.value.length
  if (!total) return
  if (cursor.value < noteHits.value.length) {
    insertNote(noteHits.value[cursor.value].title)
  } else {
    insertArticle(articleHits.value[cursor.value - noteHits.value.length])
  }
}

/** 插入双链：身份是标题文本，改名后旧链接自然失效（与 Obsidian 一致） */
function insertNote(title: string): void {
  applyInsert(`[[${title}]]`)
}

/**
 * 插入文章引用块
 *
 * 引文写死在 md 里、链接只承担"可回跳"：文章被保留策略清理后，这句话仍然读得懂，
 * 只是失去跳转。耐久性来自快照，不来自外键。
 */
function insertArticle(a: Article): void {
  const block = `> ${a.title}\n> —— [原文](readflow://article/${a.id})\n\n`
  applyInsert(block)
}

/** 把选择器选中的内容写进正文，替换掉触发用的 `[[` */
function applyInsert(text: string): void {
  const editor = ed.value
  if (!editor) {
    closePicker()
    return
  }
  const caret = editor.cursor()
  const start = replaceStart >= 0 ? replaceStart : caret
  closePicker()
  editor.replaceRange(start, caret, text)
}

/* ─── 预览里的链接 ──────────────────────────────────────────────────────── */

/**
 * 预览点击委托：双链跳转、文章引用回跳
 *
 * 用事件委托而不是给每个 chip 绑 handler：预览是 `v-html` 字符串，每次改一个字
 * 都会重新解析成全新 DOM，绑在节点上的监听会全部失效。
 */
async function onPreviewClick(e: MouseEvent): Promise<void> {
  const target = e.target as HTMLElement

  // 点在高亮块上：展开侧栏对应条目（事件委托，<mark> 是脚本建的）
  const mark = target.closest<HTMLElement>('mark.ne-hl')
  if (mark) {
    activeId.value = Number(mark.dataset.annId)
    return
  }

  const wiki = target.closest('[data-wikilink]') as HTMLElement | null
  if (wiki) {
    e.preventDefault()
    await openWikilink(wiki.dataset.wikilink ?? '')
    return
  }

  const ref = target.closest('[data-rf-ref]') as HTMLElement | null
  if (ref) {
    e.preventDefault()
    const m = /readflow:\/\/article\/(\d+)/.exec(ref.dataset.rfRef ?? '')
    if (m) await openArticle(Number(m[1]))
  }
}

/**
 * 打开双链：目录里有同名笔记就跳，没有就问一句再建
 *
 * 问一句是必要的：打错一个字就凭空多出一篇空笔记，比"点了没反应"更让人困惑。
 */
async function openWikilink(title: string): Promise<void> {
  if (!title) return
  const hit = ns.notes.find((n) => n.title === title)
  if (hit) {
    await ns.open(hit.rel_path)
    return
  }
  const ok = await showConfirm({
    title: '创建这篇笔记',
    message: `目录里还没有「${title}」，现在创建它吗？`,
  })
  if (ok) await ns.create(title)
}

/** 打开文章引用：回到阅读区并选中那篇 */
async function openArticle(id: number): Promise<void> {
  uiStore.setMainView('articles')
  await articlesStore.selectArticle(id)
}

/* ─── 动作 ──────────────────────────────────────────────────────────────── */

/** 起标题进行中：按钮转圈并禁用，避免连点发出多次请求 */
const titling = ref(false)

/** 正文（不含 frontmatter）的字符数，用于判断"够不够起标题" */
const bodyChars = computed(() => {
  const text = ns.draft || ''
  // 粗略剥掉 frontmatter：以 --- 开头的首段
  const body = text.startsWith('---') ? text.replace(/^---[\s\S]*?---\n?/, '') : text
  return body.trim().length
})

/**
 * 能不能起标题
 *
 * 门槛放在 50 字：太短的正文让模型只能瞎猜，给出的标题反而误导。
 * 与后端 `suggest_title` 的 20 字下限是两道，前者是交互提示，后者是数据保证。
 */
const canSuggestTitle = computed(() => !ns.readOnly && bodyChars.value >= 50)

/** 按钮 tooltip：禁用时说清原因，不要只留一个灰按钮 */
const titleHint = computed(() => {
  if (ns.readOnly) return '只读文件不能改标题'
  if (bodyChars.value < 50) return `正文写到 50 字再起标题（现在 ${bodyChars.value} 字）`
  return '根据正文让 AI 起一个标题（会改文件名）'
})

/**
 * 让 AI 读当前正文起标题，确认后改名
 *
 * 两步而不是一步：AI 给的标题未必合意，直接改文件名会让用户措手不及
 * （文件名就是标题，改了就改了）。这里先弹确认，用户看到建议再决定。
 */
async function onSuggestTitle(): Promise<void> {
  if (!canSuggestTitle.value || titling.value) return
  titling.value = true
  try {
    const suggested = await ns.suggestTitle()
    if (!suggested) return
    const ok = await showConfirm({
      title: '用这个标题？',
      message: `「${suggested}」\n\n确认后会同时改文件名、frontmatter 与正文一级标题。`,
    })
    if (!ok) return
    await ns.rename(suggested)
  } finally {
    titling.value = false
  }
}

async function onRemove(): Promise<void> {
  const file = ns.current
  if (!file) return
  const ok = await showConfirm({
    title: '删除笔记',
    message: `「${file.title}」会移到笔记目录下的 .readflow-trash，不会真的消失。`,
  })
  if (ok) await ns.remove(file.rel_path)
}

/** 只读导出件：跳回阅读区看原文对应文章 */
function openSource(): void {
  const file = ns.current
  if (!file) return
  const meta = ns.notes.find((n) => n.rel_path === file.rel_path)
  if (!meta?.article_id) return
  uiStore.setMainView('articles')
  void articlesStore.selectArticle(meta.article_id)
}

/** 从当前导出件汇编一篇笔记 */
async function compileFromArticle(): Promise<void> {
  const file = ns.current
  if (!file) return
  const meta = ns.notes.find((n) => n.rel_path === file.rel_path)
  if (!meta?.article_id) return
  await ns.compileAndSave(meta.article_id)
}
</script>

<style scoped>
.ne {
  /* position 只为给调色板 / 引用选择器的遮罩（absolute）一个定位上下文 */
  position: relative;
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  background: var(--bg);
  min-height: 0;
}

/* 编辑区 + 批注侧栏并排；侧栏不展开时编辑区占满 */
.ne-body {
  flex: 1;
  min-height: 0;
  display: flex;
}

/* ── 空态 ── */
.ne-blank {
  max-width: 560px;
  margin: 0 auto;
  padding: 12vh var(--sp-6) 0;
}

.ne-blank-t {
  margin: 0 0 var(--sp-2);
  font-size: var(--fs-lg);
  font-weight: 500;
  color: var(--text-primary);
}

.ne-blank-d {
  margin: 0 0 var(--sp-4);
  font-size: var(--fs-sm);
  line-height: 1.7;
  color: var(--text-secondary);
}

.ne-blank-list {
  margin: 0;
  padding-left: 18px;
  display: flex;
  flex-direction: column;
  gap: var(--sp-2);
  font-size: var(--fs-sm);
  line-height: 1.6;
  color: var(--text-secondary);
}

.ne-blank-list code {
  padding: 1px 4px;
  border-radius: 3px;
  background: var(--surface-muted);
  font-family: var(--font-num);
  font-size: 0.92em;
}

/* ── 顶栏 ── */
.ne-head {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  height: var(--colhead-h, 44px);
  padding: 0 var(--sp-2) 0 var(--sp-3);
  border-bottom: 1px solid var(--border);
  flex-shrink: 0;
}

.ne-head-main {
  display: flex;
  align-items: baseline;
  gap: var(--sp-2);
  min-width: 0;
  flex: 1;
}

.ne-title {
  font-size: var(--fs-sm);
  font-weight: 500;
  color: var(--text-primary);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.ne-path {
  font-size: 11px;
  color: var(--text-tertiary);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  min-width: 0;
}

.ne-status {
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
  flex-shrink: 0;
}

.ne-status.dirty {
  color: var(--warning-text, var(--text-secondary));
}

.ne-badge {
  flex-shrink: 0;
  padding: 1px 6px;
  border-radius: var(--r-pill);
  background: var(--surface-muted);
  color: var(--text-tertiary);
  font-size: 11px;
}

/* 单按钮循环切档：图标 + 当前档名，比三个并排按钮省一半宽度 */
.ne-mode-cycle {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 26px;
  padding: 0 8px;
  border: none;
  border-radius: var(--r-sm);
  background: var(--surface-muted);
  color: var(--text-secondary);
  font-size: 11px;
  cursor: pointer;
  flex-shrink: 0;
}

.ne-mode-cycle:hover {
  background: var(--hover-bg);
  color: var(--text-primary);
}

.ne-mode-t {
  white-space: nowrap;
}

.ne-act {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 26px;
  height: 26px;
  border: none;
  border-radius: var(--r-sm);
  background: transparent;
  color: var(--text-secondary);
  cursor: pointer;
  flex-shrink: 0;
}

.ne-act:hover {
  background: var(--hover-bg);
  color: var(--text-primary);
}

.ne-act.is-danger:hover {
  color: var(--danger-text, var(--danger));
}

.ne-act.on {
  background: var(--primary-soft);
  color: var(--primary-text);
}

.ne-ico {
  width: 15px;
  height: 15px;
  flex-shrink: 0;
}

/* 起标题进行中：图标转圈，比换文案更省空间（标题栏按钮只有图标） */
.ne-ico.spin {
  animation: ne-spin 1s linear infinite;
}

@keyframes ne-spin {
  to {
    transform: rotate(360deg);
  }
}

/* ── 冲突条 ── */
.ne-conflict {
  flex-shrink: 0;
  padding: var(--sp-2) var(--sp-3);
  background: var(--danger-soft, rgba(200, 60, 60, 0.07));
  border-bottom: 1px solid var(--danger-border, rgba(200, 60, 60, 0.2));
}

.ne-conflict-t {
  font-size: var(--fs-sm);
  font-weight: 500;
  color: var(--danger-text, var(--danger));
}

.ne-conflict-d {
  margin-top: 2px;
  font-size: var(--fs-xs);
  color: var(--text-secondary);
  word-break: break-all;
}

.ne-conflict-a {
  display: flex;
  gap: var(--sp-2);
  margin-top: var(--sp-2);
}

/* ── 编辑区 ── */
.ne-main {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
}

/* 拖入图片：整块编辑区套一层虚线，说明"松手会插进正文" */
.ne-main.is-dropping {
  outline: 2px dashed var(--primary, #7c6ff0);
  outline-offset: -4px;
  background: color-mix(in srgb, var(--primary, #7c6ff0) 6%, transparent);
}

/* 编辑器自己撑满：CM 的滚动条在 `.cm-scroller` 上，这里不能再滚一层 */
.ne-editor {
  flex: 1;
  min-height: 0;
}

.ne-preview {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding: var(--sp-4) var(--sp-6) 15vh;
  background: var(--bg);
}

.ne-readonly-hint {
  flex-shrink: 0;
  padding: var(--sp-3) var(--sp-5);
  font-size: var(--fs-sm);
  color: var(--text-secondary);
  border-top: 1px solid var(--border);
}

.ne-linkbtn {
  border: none;
  background: none;
  padding: 0;
  color: var(--primary-text);
  cursor: pointer;
  text-decoration: underline;
  font-size: inherit;
}

/* ── 高亮块：<mark> 由脚本创建、拿不到 data-v，只能经带 data-v 的 .ne-main 往下穿 ── */
.ne-main :deep(.ne-hl) {
  color: inherit;
  border-radius: 2px;
  padding: 1px 0;
  cursor: pointer;
  box-decoration-break: clone;
  -webkit-box-decoration-break: clone;
}

.ne-main :deep(.ne-hl.is-active) {
  outline: 2px solid var(--primary);
  outline-offset: 1px;
}

/* ── 关联 ── */
.ne-foot {
  flex-shrink: 0;
  border-top: 1px solid var(--border);
  background: var(--surface);
  max-height: 40%;
  overflow-y: auto;
}

.ne-foot-head {
  display: flex;
  align-items: center;
  gap: var(--sp-1);
  width: 100%;
  padding: 6px var(--sp-3);
  border: none;
  background: transparent;
  color: var(--text-secondary);
  font-size: var(--fs-xs);
  cursor: pointer;
  text-align: left;
}

.ne-foot-head:hover {
  background: var(--hover-bg);
}

.ne-chev {
  transition: transform var(--dur, 0.15s) var(--ease, ease);
}

.ne-chev.open {
  transform: rotate(90deg);
}

.ne-foot-n {
  color: var(--text-tertiary);
}

.ne-foot-body {
  padding: 0 var(--sp-3) var(--sp-2);
  display: flex;
  flex-direction: column;
  gap: var(--sp-1);
}

.ne-foot-group {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: var(--sp-1);
}

.ne-foot-label {
  font-size: 11px;
  color: var(--text-tertiary);
  margin-right: var(--sp-1);
}

.ne-foot-item,
.ne-foot-chip {
  padding: 1px 7px;
  border: 1px solid var(--border);
  border-radius: var(--r-pill);
  background: var(--surface-muted);
  font-size: 11px;
  color: var(--text-secondary);
  cursor: pointer;
  max-width: 260px;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.ne-foot-item:hover {
  border-color: var(--primary);
  color: var(--primary-text);
}

.ne-foot-chip {
  cursor: default;
}

/* ── 引用选择器 ── */
.ne-picker-scrim {
  position: absolute;
  inset: 0;
  z-index: 30;
  display: flex;
  justify-content: center;
  padding-top: 12vh;
  background: var(--overlay-scrim, rgba(0, 0, 0, 0.18));
}

.ne-picker {
  width: 440px;
  max-height: 60%;
  display: flex;
  flex-direction: column;
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: var(--r-md);
  box-shadow: var(--shadow-pop);
  overflow: hidden;
}

.ne-picker-head {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  padding: var(--sp-2) var(--sp-3);
  border-bottom: 1px solid var(--border);
}

.ne-picker-input {
  flex: 1;
  border: none;
  outline: none;
  background: transparent;
  color: var(--text-primary);
  font-size: var(--fs-sm);
}

.ne-picker-body {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding: var(--sp-1) 0 var(--sp-2);
}

.ne-picker-group {
  padding: var(--sp-1) var(--sp-3);
  font-size: 11px;
  color: var(--text-tertiary);
  letter-spacing: var(--ls-wide);
}

.ne-picker-item {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  width: 100%;
  padding: 6px var(--sp-3);
  border: none;
  background: transparent;
  cursor: pointer;
  text-align: left;
  color: var(--text-secondary);
}

.ne-picker-item.on,
.ne-picker-item:hover {
  background: var(--primary-soft);
}

.ne-picker-t {
  flex: 1;
  min-width: 0;
  font-size: var(--fs-sm);
  color: var(--text-primary);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.ne-picker-x {
  font-size: 11px;
  color: var(--text-tertiary);
  max-width: 150px;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.ne-picker-empty {
  margin: 0;
  padding: var(--sp-3);
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
  text-align: center;
}
</style>
