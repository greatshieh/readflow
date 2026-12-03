<template>
  <!-- 资料库列表栏：与文章列表同构（窄栏 + 行式条目），切换空间时骨架不动 -->
  <aside class="nl" aria-label="资料库">
    <header class="nl-head">
      <h2 class="nl-title">资料库</h2>
      <!-- 计数不显示 0：空目录下面挂一个「0」只会让人以为出了错 -->
      <span v-if="ns.notes.length || ds.documents.length" class="nl-count">
        {{ ns.notes.length + ds.documents.length }}
      </span>
      <span class="nl-grow"></span>
      <!-- 导入：一个对话框收 PDF 与 Markdown。Markdown 落成笔记（进「导入/」子文件夹），
           PDF 进应用数据目录。两者都要一个"家"——没配置笔记目录时 Markdown 无处可去，
           所以入口与新建笔记同样挂在 root 上。 -->
      <button
        v-if="ns.root"
        class="nl-icon-btn"
        type="button"
        title="导入 PDF 或 Markdown"
        aria-label="导入 PDF 或 Markdown"
        :disabled="ds.importing"
        @click="onImport"
      >
        <IconFileUp class="nl-ico" />
      </button>
      <button
        v-if="ns.root"
        class="nl-icon-btn"
        type="button"
        title="新建笔记"
        aria-label="新建笔记"
        @click="onCreate"
      >
        <IconPlus class="nl-ico" />
      </button>
      <button
        v-if="ns.root"
        class="nl-icon-btn"
        type="button"
        title="重新扫描目录（外部新建或移动过文件时用）"
        aria-label="重新扫描目录"
        :disabled="ns.scanning"
        @click="ns.refresh(true)"
      >
        <IconRefreshCw class="nl-ico" :class="{ spin: ns.scanning }" />
      </button>
    </header>

    <!-- 根目录未配置：这里不是错误，是新用户的第一屏 -->
    <div v-if="!ns.root" class="nl-guide">
      <p class="nl-guide-t">还没指定笔记目录</p>
      <p class="nl-guide-d">
        笔记存成普通的 .md 文件，放在你选的文件夹里。可以用 Obsidian、Typora 打开，
        也能被 Git 管或云盘同步。导入的 Markdown 资料也放在这里，研报 PDF 则由
        应用自己保管。
      </p>
      <button class="btn btn-primary nl-guide-btn" type="button" @click="ns.pickRoot()">
        选择文件夹
      </button>
      <p class="nl-guide-hint">也可以先读文章——右栏「笔记」页签里能把批注汇编成笔记。</p>
    </div>

    <template v-else>
      <div class="nl-search">
        <IconSearch class="nl-search-ico" />
        <input v-model="ns.query" class="nl-search-input" type="search" placeholder="搜索笔记与 PDF 标题" />
      </div>

      <div class="nl-scroll">
        <p v-if="ns.error" class="nl-error">{{ ns.error }}</p>

        <!-- 我的笔记 -->
        <section v-if="ns.myNotes.length" class="nl-group">
          <h3 class="nl-group-t">我的笔记 <span class="nl-group-n">{{ ns.myNotes.length }}</span></h3>
          <ul class="nl-list">
            <li
              v-for="n in ns.myNotes"
              :key="n.id"
              class="nl-item"
              :class="{ on: ns.current?.rel_path === n.rel_path }"
              role="button"
              tabindex="0"
              @click="open(n)"
              @keydown.enter.prevent="open(n)"
            >
              <span class="nl-item-t">{{ n.title }}</span>
              <span class="nl-item-x">
                <span class="nl-item-time">{{ ago(n.mtime) }}</span>
                <span class="nl-dot" aria-hidden="true"></span>
                <span>{{ n.words }} 字</span>
              </span>
            </li>
          </ul>
        </section>

        <!-- PDF：应用内阅读、划词高亮、写批注 -->
        <section v-if="pdfs.length" class="nl-group">
          <h3 class="nl-group-t">PDF <span class="nl-group-n">{{ pdfs.length }}</span></h3>
          <ul class="nl-list">
            <li
              v-for="d in pdfs"
              :key="`pdf${d.id}`"
              class="nl-item is-pdf"
              :class="{ on: ds.currentId === d.id }"
              role="button"
              tabindex="0"
              @click="openPdf(d)"
              @keydown.enter.prevent="openPdf(d)"
            >
              <span class="nl-item-t">{{ d.title }}</span>
              <span class="nl-item-x">
                <span v-if="d.pages">{{ d.pages }} 页</span>
                <span class="nl-dot" aria-hidden="true"></span>
                <span>{{ importedAgo(d) }}</span>
                <button
                  class="nl-item-del"
                  type="button"
                  title="删除 PDF（应用内副本与批注一并删除，原文件不受影响）"
                  @click.stop="onRemovePdf(d)"
                >
                  <IconTrash2 class="nl-ico" />
                </button>
              </span>
            </li>
          </ul>
        </section>

        <!-- 文章导出件：只读，点开看内容 -->
        <section v-if="ns.articleNotes.length" class="nl-group">
          <h3 class="nl-group-t">
            文章 <span class="nl-group-n">{{ ns.articleNotes.length }}</span>
            <span class="nl-group-note">只读</span>
          </h3>
          <ul class="nl-list">
            <li
              v-for="n in ns.articleNotes"
              :key="n.id"
              class="nl-item is-article"
              :class="{ on: ns.current?.rel_path === n.rel_path }"
              role="button"
              tabindex="0"
              @click="open(n)"
              @keydown.enter.prevent="open(n)"
            >
              <span class="nl-item-t">{{ n.title }}</span>
              <span class="nl-item-x">
                <span class="nl-item-time">{{ ago(n.mtime) }}</span>
              </span>
            </li>
          </ul>
        </section>

        <!-- 空态：直接给出"下一步做什么"，不留白屏 -->
        <div v-if="!ns.loading && !ns.notes.length && !ds.documents.length" class="nl-empty">
          <p class="nl-empty-t">这里还没有资料</p>
          <button class="btn btn-primary btn-sm" type="button" @click="onCreate">新建第一篇</button>
          <p class="nl-empty-hint">
            读文章时划一段、写一句批注，右栏「笔记」里可以把它们汇编成一篇。
          </p>
        </div>

        <!-- 有笔记但被搜索过滤光了 -->
        <p v-if="(ns.notes.length || ds.documents.length) && !ns.filtered.length && !pdfs.length" class="nl-empty">
          没有匹配「{{ ns.query }}」的资料
        </p>
      </div>
    </template>
  </aside>
</template>

<script setup lang="ts">
/**
 * 资料库列表栏：笔记 + PDF + 文章导出件
 *
 * # 为什么笔记与 PDF 放在同一个入口
 * Markdown 资料导入即落成笔记（走笔记的编辑器、双链与反链），PDF 变不成笔记文件、
 * 只能在应用内读——两者是同一个资料库里的两类条目，分成两个入口只是让用户
 * 在找一份资料之前先想"它当时是哪种格式"。差别收在类型分组与各自的查看器里。
 *
 * # 为什么分几组
 * 「我的笔记」与「文章」的读写权利不同：后者是 `obsidian.rs` 投影出来的导出件，
 * 机器内容归导出流程所有，在应用内改块内内容，下次重导出必丢。分组是最省事的
 * 表达方式——不必在每一行后面挂一个"只读"角标，用户看分组就懂了。
 *
 * # 为什么时间用 mtime 而不是 updated_at
 * `updated_at` 来自 SQLite 的 `CURRENT_TIMESTAMP`（UTC 且无时区标记），
 * `new Date()` 会按本地时区解析，显示会整体偏 8 小时。`mtime` 是真正的 Unix
 * 秒级时间戳，语义也更准确——它就是"文件最后被改动的时刻"。
 */
import { computed, onMounted } from 'vue'
import { showPrompt, showConfirm } from '@/stores/modal'
import { useNotesStore } from '@/stores/notes'
import { useDocumentsStore, type DocumentMeta } from '@/stores/documents'
import type { NoteMeta } from '@/types'
import IconPlus from '~icons/lucide/plus'
import IconFileUp from '~icons/lucide/file-up'
import IconRefreshCw from '~icons/lucide/refresh-cw'
import IconSearch from '~icons/lucide/search'
import IconTrash2 from '~icons/lucide/trash-2'

const ns = useNotesStore()
const ds = useDocumentsStore()

/** 搜索框同时过滤 PDF：只看标题（PDF 没有摘要，全文检索在后续的统一素材索引里做） */
const pdfs = computed(() => {
  const q = ns.query.trim().toLowerCase()
  if (!q) return ds.documents
  return ds.documents.filter((d) => d.title.toLowerCase().includes(q))
})

/** 导入时间 → 相对时间。`created_at` 是 UTC 且无时区标记，要显式按 UTC 解析 */
function importedAgo(d: DocumentMeta): string {
  const ms = Date.parse(`${d.created_at.replace(' ', 'T')}Z`)
  return Number.isNaN(ms) ? '' : ago(ms / 1000)
}

/** 相对时间：只关心"刚改过 / 今天 / 几天前"三档，不追求精确 */
function ago(mtime: number): string {
  if (!mtime) return ''
  const diff = Date.now() / 1000 - mtime
  if (diff < 60) return '刚刚'
  if (diff < 3600) return `${Math.floor(diff / 60)} 分钟前`
  if (diff < 86400) return `${Math.floor(diff / 3600)} 小时前`
  if (diff < 86400 * 7) return `${Math.floor(diff / 86400)} 天前`
  const d = new Date(mtime * 1000)
  return `${d.getMonth() + 1} 月 ${d.getDate()} 日`
}

/** 打开一篇笔记：先落盘上一篇的改动（open 内部会 flush） */
function open(n: NoteMeta): void {
  // 右栏若正开着 PDF，先让回编辑器；同一篇笔记重复点击只做这一步
  ds.currentId = null
  if (ns.current?.rel_path === n.rel_path) return
  void ns.open(n.rel_path)
}

/** 打开一份 PDF：右栏切到 PDF 查看器（编辑器卸载时会先落盘草稿） */
function openPdf(d: DocumentMeta): void {
  if (ds.currentId === d.id) return
  ds.currentId = d.id
}

/** 导入资料：成功的 PDF 已进列表；落成的笔记要重扫目录才看得见 */
async function onImport(): Promise<void> {
  const outcome = await ds.importFiles()
  if (outcome.notePaths.length > 0) {
    await ns.refresh(false)
    // 打开第一篇导入的笔记；右栏若正开着 PDF，先让编辑器回来
    ds.currentId = null
    const first = outcome.notePaths[0]
    if (first) await ns.open(first)
  }
}

async function onRemovePdf(d: DocumentMeta): Promise<void> {
  const ok = await showConfirm({
    title: '删除 PDF',
    message: `「${d.title}」的应用内副本与全部批注会被删除，你电脑上的原文件不受影响。此操作不可撤销。`,
  })
  if (ok) await ds.remove(d)
}

/** 新建：标题即文件名，用户可随时在文件管理器里改名（索引会跟随） */
async function onCreate(): Promise<void> {
  const title = await showPrompt({
    title: '新建笔记',
    message: '给这篇笔记起个名字（之后可以改文件名，笔记内容不受影响）',
    defaultValue: '',
  })
  if (title === null || !title.trim()) return
  await ns.create(title.trim())
}

/** 长按/右键删除的入口留给后续；这里先提供一个明确的确认流程供列表复用 */
async function confirmRemove(n: NoteMeta): Promise<void> {
  const ok = await showConfirm({
    title: '删除笔记',
    message: `「${n.title}」会移到笔记目录下的 .readflow-trash，不会真的消失。`,
  })
  if (ok) await ns.remove(n.rel_path)
}

defineExpose({ confirmRemove })

onMounted(() => {
  // 列表自己保证有数据：直接进资料库时不必让父组件先加载
  void ns.refresh(false)
  void ds.load().catch((e) => console.error('加载 PDF 列表失败:', e))
})
</script>

<style scoped>
.nl {
  width: 288px;
  flex-shrink: 0;
  display: flex;
  flex-direction: column;
  min-height: 0;
  background: var(--surface);
  border-right: 1px solid var(--border);
}

.nl-head {
  display: flex;
  align-items: center;
  gap: var(--sp-1);
  height: var(--colhead-h, 44px);
  padding: 0 var(--sp-2) 0 var(--sp-3);
  border-bottom: 1px solid var(--border);
  flex-shrink: 0;
}

.nl-title {
  margin: 0;
  font-size: var(--fs-md);
  font-weight: 500;
  color: var(--text-primary);
}

.nl-count {
  font-family: var(--font-num);
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
}

.nl-grow {
  flex: 1;
}

.nl-icon-btn {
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
}

.nl-icon-btn:hover:not(:disabled) {
  background: var(--hover-bg);
  color: var(--text-primary);
}

.nl-icon-btn:disabled {
  opacity: 0.5;
  cursor: default;
}

.nl-ico {
  width: 16px;
  height: 16px;
}

.spin {
  animation: nl-spin 1s linear infinite;
}

@keyframes nl-spin {
  to {
    transform: rotate(360deg);
  }
}

.nl-search {
  display: flex;
  align-items: center;
  gap: var(--sp-1);
  margin: var(--sp-2) var(--sp-2) var(--sp-1);
  padding: 0 var(--sp-1);
  height: 30px;
  border: 1px solid var(--border);
  border-radius: var(--r-sm);
  background: var(--surface-muted);
}

.nl-search-ico {
  width: 14px;
  height: 14px;
  color: var(--text-tertiary);
  flex-shrink: 0;
}

.nl-search-input {
  flex: 1;
  min-width: 0;
  border: none;
  background: transparent;
  color: var(--text-primary);
  font-size: var(--fs-sm);
  outline: none;
}

.nl-scroll {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding-bottom: var(--sp-3);
}

.nl-group {
  margin-top: var(--sp-2);
}

.nl-group-t {
  display: flex;
  align-items: baseline;
  gap: var(--sp-1);
  margin: 0;
  padding: var(--sp-1) var(--sp-3);
  font-size: var(--fs-xs);
  font-weight: 500;
  letter-spacing: var(--ls-wide);
  color: var(--text-tertiary);
}

.nl-group-n {
  font-family: var(--font-num);
}

.nl-group-note {
  margin-left: auto;
  font-size: 10px;
  color: var(--text-tertiary);
  opacity: 0.8;
}

.nl-list {
  list-style: none;
  margin: 0;
  padding: 0;
}

/* 条目：两行式（标题 + 读数），比文章列表更矮——笔记靠标题识别，摘要扫一眼就够 */
.nl-item {
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 7px var(--sp-3);
  cursor: pointer;
  border-left: 2px solid transparent;
}

.nl-item:hover {
  background: var(--hover-bg);
}

.nl-item.on {
  background: var(--primary-soft);
  border-left-color: var(--primary);
}

.nl-item:focus-visible {
  outline: 2px solid var(--primary);
  outline-offset: -2px;
}

.nl-item-t {
  font-size: var(--fs-sm);
  color: var(--text-primary);
  line-height: 1.4;
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}

.nl-item.is-article .nl-item-t {
  color: var(--text-secondary);
}

/* PDF 行的删除钮：悬停才出现，与列表的克制风格一致 */
.nl-item-del {
  display: none;
  border: none;
  background: none;
  padding: 2px;
  cursor: pointer;
  color: var(--text-tertiary);
  border-radius: var(--r-sm);
}

.nl-item:hover .nl-item-del {
  display: inline-flex;
}

.nl-item-del:hover {
  color: var(--danger-text, var(--danger));
}

.nl-item-del .nl-ico {
  width: 13px;
  height: 13px;
}

.nl-item-x {
  display: flex;
  align-items: center;
  gap: var(--sp-1);
  font-size: 11px;
  color: var(--text-tertiary);
}

.nl-dot {
  width: 2px;
  height: 2px;
  border-radius: 50%;
  background: currentColor;
  opacity: 0.6;
}

.nl-guide,
.nl-empty {
  padding: var(--sp-4) var(--sp-3);
}

.nl-guide-t,
.nl-empty-t {
  /* 与下方 .nl-empty-hint 的上边距对称，避免标题贴按钮、提示离按钮过远 */
  margin: 0 0 var(--sp-3);
  font-size: var(--fs-sm);
  font-weight: 500;
  color: var(--text-primary);
}

.nl-guide-d,
.nl-empty-hint,
.nl-guide-hint {
  margin: 0 0 var(--sp-3);
  font-size: var(--fs-xs);
  line-height: 1.6;
  color: var(--text-secondary);
}

.nl-guide-hint,
.nl-empty-hint {
  margin: var(--sp-3) 0 0;
  color: var(--text-tertiary);
}

.nl-guide-btn {
  width: 100%;
}

.nl-error {
  margin: var(--sp-2) var(--sp-3);
  padding: var(--sp-1) var(--sp-2);
  border-radius: var(--r-sm);
  background: var(--danger-soft, rgba(200, 60, 60, 0.08));
  color: var(--danger-text, var(--danger));
  font-size: var(--fs-xs);
  line-height: 1.5;
}
</style>
