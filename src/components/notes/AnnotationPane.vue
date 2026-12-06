<template>
  <!-- 资料库 → 批注档的右栏：一篇文章的全部批注 -->
  <section class="ap" aria-label="批注">
    <!-- 没选文章：说清这一档在做什么，而不是留白屏 -->
    <div v-if="!article" class="ap-empty">
      <p class="ap-empty-t">左边选一篇文章</p>
      <p class="ap-empty-d">
        这里按文章汇总你划过的高亮与写下的批注。点任意一条可以回到原文的那一句。
      </p>
    </div>

    <template v-else>
      <header class="ap-head">
        <div class="ap-head-main">
          <h2 class="ap-title">{{ article.title }}</h2>
          <p class="ap-meta">
            <span v-if="article.feedName">{{ article.feedName }}</span>
            <span v-if="article.feedName" class="ap-dot" aria-hidden="true"></span>
            <span>{{ rows.length }} 条批注</span>
          </p>
        </div>
        <button class="btn btn-sm" type="button" @click="backToArticle">回到原文</button>
      </header>

      <div class="ap-scroll">
        <p v-if="error" class="ap-error">{{ error }}</p>

        <!-- 一条批注都没有（原文被清理、或刚在别处删光） -->
        <p v-else-if="loaded && rows.length === 0" class="ap-empty-d ap-empty-inline">
          这篇文章的批注已经没有了。原文可能已被清理，高亮随文章一起删除。
        </p>

        <ul v-else class="ap-list">
          <li v-for="h in rows" :key="h.id" class="ap-item">
            <!-- 摘录：点它回原文定位。用 button 而不是整块可点——块里还有
                 输入框与删除按钮，整块可点会把"编辑时点到空白"变成"跳走了" -->
            <button class="ap-quote" type="button" :title="`回到原文：${h.text}`" @click="jump(h.id)">
              <span class="ap-bar" :class="`is-${h.color}`" aria-hidden="true"></span>
              <span class="ap-quote-t">{{ h.text }}</span>
            </button>

            <div class="ap-note">
              <textarea
                v-if="editingId === h.id"
                ref="editorEl"
                v-model="draft"
                class="ap-note-input"
                rows="3"
                placeholder="写一句你的判断（Ctrl/⌘+Enter 保存，Esc 取消）"
                @keydown.enter.meta.prevent="save(h.id)"
                @keydown.enter.ctrl.prevent="save(h.id)"
                @keydown.esc.stop.prevent="cancelEdit"
              ></textarea>
              <template v-else>
                <p v-if="h.note.trim()" class="ap-note-t">{{ h.note }}</p>
                <p v-else class="ap-note-empty">只划了线，还没写批注</p>
                <div class="ap-actions">
                  <button class="ap-act" type="button" @click="startEdit(h)">
                    {{ h.note.trim() ? '改批注' : '写批注' }}
                  </button>
                  <button class="ap-act is-danger" type="button" @click="remove(h)">删除</button>
                  <span class="ap-time">{{ formatDateUtc(h.created_at) }}</span>
                </div>
              </template>
            </div>
          </li>
        </ul>
      </div>
    </template>
  </section>
</template>

<script setup lang="ts">
/**
 * 批注面板（资料库 → 批注档的右栏）
 *
 * # 为什么自己拉数据，不用 articles store 的 `highlights`
 * 那个数组是"当前正在读的那篇文章"的高亮，ContentColumn 用它往正文里画标记。
 * 这里如果复用它，用户在批注档翻了几篇之后再回阅读空间，正文里会残留
 * 别的文章的高亮位置（ContentColumn 只在切文章时重载，不会因为空间切换而重载）。
 * 一份局部状态、一条 `highlights_list`，比在两处共享一份再小心清理要可靠。
 *
 * # 为什么删除/改批注后要回调左栏刷新
 * 左栏的"条数 / 最近时间"是从 `highlights` 聚合出来的，删掉最后一条之后
 * 那篇文章就不该再出现在列表里。事件抛给父级统一刷新，避免这里再维护一份列表。
 */
import { computed, nextTick, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { useUiStore } from '@/stores/ui'
import { useArticlesStore } from '@/stores/articles'
import { showConfirm } from '@/stores/modal'
import { formatDateUtc } from '@/utils/format'
import type { Highlight } from '@/types'

const emit = defineEmits<{
  /** 批注增删后通知左栏重算分组与计数 */
  (e: 'changed'): void
}>()

const ui = useUiStore()
const articlesStore = useArticlesStore()

/** 左栏当前选中的那篇文章（从聚合列表里取，标题与来源都现成） */
const article = computed(
  () => articlesStore.annotatedArticles.find((a) => a.articleId === ui.annotationArticleId) ?? null
)

const rows = ref<Highlight[]>([])
const loaded = ref(false)
const error = ref('')

/** 正在编辑的那条（null = 全部只读展示） */
const editingId = ref<number | null>(null)
const draft = ref('')
const editorEl = ref<HTMLTextAreaElement | null>(null)

/** 拉当前文章的批注；换文章就整组换掉 */
watch(
  () => ui.annotationArticleId,
  async (id) => {
    editingId.value = null
    rows.value = []
    loaded.value = false
    error.value = ''
    if (!id) return
    try {
      rows.value = await invoke<Highlight[]>('highlights_list', { articleId: id })
    } catch (e) {
      error.value = `读取批注失败：${e instanceof Error ? e.message : String(e)}`
    } finally {
      loaded.value = true
    }
  },
  { immediate: true }
)

/** 回到原文：切阅读空间、选中文章，并让正文滚到这一条（不指定则是第一条） */
function jump(highlightId?: number): void {
  const id = article.value?.articleId
  if (!id) return
  const target = highlightId ?? rows.value[0]?.id
  if (target == null) {
    // 没有批注可定位时退化成"只打开文章"，不留一个点了没反应的按钮
    ui.setMainView('articles')
    void articlesStore.selectArticle(id)
    return
  }
  articlesStore.jumpToHighlight(id, target)
}

/** 「回到原文」按钮：定位到第一条，让用户从文章开头那处批注读起 */
function backToArticle(): void {
  jump()
}

function startEdit(h: Highlight): void {
  editingId.value = h.id
  draft.value = h.note
  void nextTick(() => editorEl.value?.focus())
}

function cancelEdit(): void {
  editingId.value = null
  draft.value = ''
}

/**
 * 保存批注文本（空串 = 清空批注，高亮保留）
 *
 * 就地改本地数组而不是整组重拉：改的只有一行，重拉会让列表跳一下。
 */
async function save(id: number): Promise<void> {
  const text = draft.value.trim()
  try {
    await invoke('highlights_update_note', { id, note: text })
    const hit = rows.value.find((h) => h.id === id)
    if (hit) hit.note = text
    editingId.value = null
    draft.value = ''
    emit('changed')
  } catch (e) {
    error.value = `保存失败：${e instanceof Error ? e.message : String(e)}`
  }
}

/** 删除一条批注：批注与高亮是同一条记录，删了就都没了 */
async function remove(h: Highlight): Promise<void> {
  const ok = await showConfirm({
    title: '删除这条批注',
    message: '高亮与批注会一并删除，原文里的标记也会消失。此操作不可撤销。',
  })
  if (!ok) return
  try {
    await invoke('highlights_delete', { id: h.id })
    rows.value = rows.value.filter((r) => r.id !== h.id)
    if (editingId.value === h.id) cancelEdit()
    emit('changed')
  } catch (e) {
    error.value = `删除失败：${e instanceof Error ? e.message : String(e)}`
  }
}

</script>

<style scoped>
.ap {
  flex: 1;
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
  background: var(--bg);
}

/* ── 空态 ── */
.ap-empty {
  margin: auto;
  max-width: 340px;
  padding: var(--sp-6);
  text-align: center;
}
.ap-empty-t {
  margin: 0 0 var(--sp-1);
  font-size: var(--fs-md);
  color: var(--text-primary);
}
.ap-empty-d {
  margin: 0;
  font-size: var(--fs-sm);
  line-height: 1.7;
  color: var(--text-tertiary);
}
.ap-empty-inline {
  padding: var(--sp-5) var(--sp-6);
}

/* ── 头部 ── */
.ap-head {
  display: flex;
  align-items: flex-start;
  gap: var(--sp-4);
  padding: var(--sp-4) var(--sp-6);
  border-bottom: 1px solid var(--border);
  background: var(--surface);
}
.ap-head-main { flex: 1; min-width: 0; }
.ap-title {
  margin: 0;
  font-size: var(--fs-lg);
  line-height: 1.4;
  color: var(--text-primary);
  /* 标题可能很长：两行封顶，不把批注列表挤下去 */
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}
.ap-meta {
  display: flex;
  align-items: center;
  gap: var(--sp-1);
  margin: var(--sp-1) 0 0;
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
}
.ap-dot {
  width: 3px;
  height: 3px;
  border-radius: 50%;
  background: currentColor;
  opacity: 0.5;
}

/* ── 列表 ── */
.ap-scroll {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding: var(--sp-4) var(--sp-6) 15vh;
}
.ap-error {
  margin: 0 0 var(--sp-3);
  font-size: var(--fs-sm);
  color: var(--danger);
}
.ap-list {
  margin: 0;
  padding: 0;
  list-style: none;
  display: flex;
  flex-direction: column;
  gap: var(--sp-3);
}

/* 一条批注：摘录 + 我写的话，两块同属一条记录，用一个卡片包住 */
.ap-item {
  border: 1px solid var(--border);
  border-radius: var(--r-lg);
  background: var(--surface);
  overflow: hidden;
}

/* 摘录：左侧一道颜色条，颜色与正文里的高亮一致，扫一眼就知道是哪一档 */
.ap-quote {
  display: flex;
  gap: var(--sp-2);
  width: 100%;
  padding: var(--sp-3);
  border: none;
  background: none;
  text-align: left;
  font-family: inherit;
  cursor: pointer;
}
.ap-quote:hover { background: var(--fill); }
.ap-bar {
  flex-shrink: 0;
  width: 3px;
  border-radius: 2px;
  background: var(--hl-yellow);
}
.ap-bar.is-green { background: var(--hl-green); }
.ap-bar.is-blue { background: var(--hl-blue); }
.ap-bar.is-pink { background: var(--hl-pink); }
.ap-quote-t {
  flex: 1;
  min-width: 0;
  font-size: var(--fs-sm);
  line-height: 1.7;
  color: var(--text-primary);
  /* 摘录最多四行：一条批注占满整屏就失去"一览"的意义 */
  display: -webkit-box;
  -webkit-line-clamp: 4;
  -webkit-box-orient: vertical;
  overflow: hidden;
}

.ap-note {
  padding: 0 var(--sp-3) var(--sp-3);
}
.ap-note-t {
  margin: 0;
  padding: var(--sp-2) var(--sp-2);
  border-radius: var(--r-md);
  background: var(--fill);
  font-size: var(--fs-sm);
  line-height: 1.7;
  color: var(--text-primary);
  white-space: pre-wrap;
}
.ap-note-empty {
  margin: 0;
  padding: var(--sp-2);
  font-size: var(--fs-sm);
  color: var(--text-tertiary);
}
.ap-note-input {
  width: 100%;
  resize: vertical;
  border: 1px solid var(--border);
  border-radius: var(--r-md);
  padding: var(--sp-2);
  font-family: inherit;
  font-size: var(--fs-sm);
  line-height: 1.7;
  color: var(--text-primary);
  background: var(--surface);
  outline: none;
}
.ap-note-input:focus { border-color: var(--primary); }

.ap-actions {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  margin-top: var(--sp-2);
}
.ap-act {
  border: none;
  background: none;
  padding: 0;
  font-family: inherit;
  font-size: var(--fs-xs);
  color: var(--text-secondary);
  cursor: pointer;
}
.ap-act:hover { color: var(--primary-text); }
.ap-act.is-danger:hover { color: var(--danger); }
/* 时间推到右边：动作在左、时间在右，扫读时不会把日期当成可点的按钮 */
.ap-time {
  margin-left: auto;
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
}
</style>
