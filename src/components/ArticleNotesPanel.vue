<template>
  <div class="anp">
    <!-- ── 本篇批注 ─────────────────────────────────────────────────── -->
    <section class="anp-sec">
      <header class="anp-head">
        <h3 class="anp-title">本篇批注</h3>
        <span class="anp-n">{{ notes.length }}</span>
        <span class="anp-grow"></span>
        <button
          v-if="notes.length"
          class="anp-act"
          type="button"
          title="把本篇的批注汇编成一篇笔记"
          :disabled="compiling"
          @click="compile"
        >
          汇编成笔记
        </button>
      </header>

      <p v-if="!notes.length" class="anp-empty">
        在正文里划一段文字，选「写批注」——那一刻的想法比事后回忆准。
      </p>
      <ul v-else class="anp-list">
        <li
          v-for="h in notes"
          :key="h.id"
          class="anp-item"
          :class="{ 'has-note': !!h.note.trim() }"
          role="button"
          tabindex="0"
          :title="h.text.slice(0, 120)"
          @click="jump(h.id)"
          @keydown.enter.prevent="jump(h.id)"
        >
          <span class="anp-quote">{{ h.text }}</span>
          <span v-if="h.note.trim()" class="anp-mine">{{ h.note }}</span>
          <span v-else class="anp-bare">未写批注</span>
        </li>
      </ul>
    </section>

    <!-- ── 引用了本篇的笔记 ─────────────────────────────────────────── -->
    <section class="anp-sec">
      <header class="anp-head">
        <h3 class="anp-title">相关笔记</h3>
        <span class="anp-n" v-if="backlinks.length">{{ backlinks.length }}</span>
      </header>

      <p v-if="!notesStore.root" class="anp-empty">
        还没指定笔记目录。
        <button class="anp-link" type="button" @click="notesStore.pickRoot()">选择文件夹</button>
      </p>
      <p v-else-if="!backlinks.length" class="anp-empty">
        还没有笔记引用这篇文章。上面「汇编成笔记」会把这批批注排成草稿。
      </p>
      <ul v-else class="anp-list">
        <li
          v-for="b in backlinks"
          :key="b.note_id"
          class="anp-item note"
          role="button"
          tabindex="0"
          @click="openNote(b.rel_path)"
          @keydown.enter.prevent="openNote(b.rel_path)"
        >
          <span class="anp-note-title">{{ b.title }}</span>
          <span v-if="b.excerpt" class="anp-quote sm">{{ b.excerpt }}</span>
        </li>
      </ul>
    </section>
  </div>
</template>

<script setup lang="ts">
/**
 * 阅读右栏 · 笔记页签
 *
 * # 为什么批注清单放在这里，而不是另开一个"批注面板"弹窗
 * 批注是在读的过程中写的，它的消费也发生在读的过程中：看一眼"我在这篇里标了什么"，
 * 点一下回到那一句。弹窗会遮住正文，而这恰恰是它要对照的东西。
 *
 * # 为什么这里只列有内容的高亮
 * 纯高亮（没有批注）已经用颜色标在正文上了，再列一遍只是把正文重复成一列文字。
 * 这里的价值是"我写过什么判断"，所以列表以 note 为主、无批注的项弱化显示——
 * 用户仍然需要知道"这段我划了但没写"，那往往正是该补一句的地方。
 */
import { computed, ref, watch } from 'vue'
import { useArticlesStore } from '@/stores/articles'
import { useNotesStore } from '@/stores/notes'
import { useUiStore } from '@/stores/ui'
import type { NoteBacklink } from '@/types'

const props = defineProps<{
  /** 当前文章 ID；null 表示没有选中文章 */
  articleId: number | null
}>()

const articlesStore = useArticlesStore()
const notesStore = useNotesStore()
const uiStore = useUiStore()

const backlinks = ref<NoteBacklink[]>([])
const compiling = ref(false)

/** 按正文顺序排列的高亮（后端已按 start_offset 排序，这里再兜一层） */
const notes = computed(() =>
  [...articlesStore.highlights].sort((a, b) => a.start_offset - b.start_offset)
)

/** 换成另一篇文章时重查反链 */
watch(
  () => props.articleId,
  async (id) => {
    backlinks.value = []
    if (!id) return
    backlinks.value = await notesStore.backlinksOfArticle(id)
  },
  { immediate: true }
)

/**
 * 跳回正文里对应的那句
 *
 * 用全局查询而不是从宿主传 ref：正文容器只有一个（ContentColumn 的 content-body），
 * 而 mark 是 `renderHighlightMarks` 直接写进 DOM 的。传 ref 只会让本组件多一个
 * 与之无关的依赖。
 */
function jump(id: number): void {
  const el = document.querySelector(`mark[data-highlight-id="${id}"]`)
  if (!(el instanceof HTMLElement)) return
  el.scrollIntoView({ behavior: 'smooth', block: 'center' })
  // 闪一下：滚动过程中用户不一定看得出落在哪一句
  el.classList.add('hl-flash')
  setTimeout(() => el.classList.remove('hl-flash'), 1200)
}

/** 打开一篇笔记：切到笔记空间并选中它 */
async function openNote(relPath: string): Promise<void> {
  uiStore.setMainView('notes')
  await notesStore.open(relPath)
}

/** 把本篇的批注汇编成笔记草稿并落盘 */
async function compile(): Promise<void> {
  if (!props.articleId || compiling.value) return
  compiling.value = true
  try {
    const rel = await notesStore.compileAndSave(props.articleId)
    if (rel) {
      backlinks.value = await notesStore.backlinksOfArticle(props.articleId)
      uiStore.setMainView('notes')
    }
  } finally {
    compiling.value = false
  }
}
</script>

<style scoped>
.anp {
  display: flex;
  flex-direction: column;
  min-height: 0;
  height: 100%;
  overflow-y: auto;
  padding-bottom: var(--sp-3);
}

.anp-sec {
  padding: var(--sp-2) var(--sp-2) var(--sp-1);
}

.anp-sec + .anp-sec {
  border-top: 1px solid var(--border);
}

.anp-head {
  display: flex;
  align-items: center;
  gap: var(--sp-1);
  padding: var(--sp-1) var(--sp-1) var(--sp-1);
}

.anp-title {
  margin: 0;
  font-size: var(--fs-xs);
  font-weight: 500;
  letter-spacing: var(--ls-wide);
  color: var(--text-tertiary);
}

.anp-n {
  font-family: var(--font-num);
  font-size: 11px;
  color: var(--text-tertiary);
}

.anp-grow {
  flex: 1;
}

.anp-act {
  border: none;
  background: transparent;
  font-family: inherit;
  font-size: 11px;
  color: var(--primary-text);
  cursor: pointer;
  padding: 2px 6px;
  border-radius: var(--r-sm);
}

.anp-act:hover:not(:disabled) {
  background: var(--primary-soft);
}

.anp-act:disabled {
  opacity: 0.5;
  cursor: default;
}

.anp-empty {
  margin: var(--sp-1);
  font-size: var(--fs-xs);
  line-height: 1.65;
  color: var(--text-tertiary);
}

.anp-link {
  border: none;
  background: none;
  padding: 0;
  font: inherit;
  color: var(--primary-text);
  cursor: pointer;
  text-decoration: underline;
}

.anp-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: var(--sp-1);
}

.anp-item {
  display: flex;
  flex-direction: column;
  gap: 3px;
  padding: var(--sp-1) var(--sp-2);
  border-radius: var(--r-sm);
  border-left: 2px solid var(--hl-yellow);
  background: var(--surface-muted);
  cursor: pointer;
}

.anp-item:hover {
  background: var(--hover-bg);
}

/* 没写批注的项弱化：它在列表里的作用是提醒"这里该补一句" */
.anp-item:not(.has-note) {
  border-left-color: var(--border);
  opacity: 0.72;
}

.anp-item.note {
  border-left-color: var(--primary);
}

.anp-quote {
  font-size: var(--fs-xs);
  line-height: 1.55;
  color: var(--text-secondary);
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}

.anp-quote.sm {
  -webkit-line-clamp: 1;
  color: var(--text-tertiary);
}

/* 自己写的话用正文字色 + 稍重一点，与引文区分开 */
.anp-mine {
  font-size: var(--fs-xs);
  line-height: 1.6;
  color: var(--text-primary);
  display: -webkit-box;
  -webkit-line-clamp: 3;
  -webkit-box-orient: vertical;
  overflow: hidden;
}

.anp-bare {
  font-size: 11px;
  color: var(--text-tertiary);
}

.anp-note-title {
  font-size: var(--fs-xs);
  color: var(--text-primary);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
</style>
