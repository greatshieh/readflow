<template>
  <!-- 资料库列表栏：与文章列表同构（窄栏 + 行式条目），切换空间时骨架不动 -->
  <aside class="nl" aria-label="资料库">
    <header class="nl-head">
      <h2 class="nl-title">资料库</h2>
      <!-- 计数不显示 0：空目录下面挂一个「0」只会让人以为出了错。
           跟着当前档走——批注档下列「12 篇笔记」会让人以为切错了。 -->
      <span v-if="headCount" class="nl-count">{{ headCount }}</span>
      <span class="nl-grow"></span>
      <!-- 导入与新建只属于笔记档：批注是在阅读空间里划出来的，这里没有可新建的东西 -->
      <button
        v-if="ns.root && ui.libraryTab === 'notes'"
        class="nl-icon-btn"
        type="button"
        title="导入资料（PDF、Word、Excel、图片或 Markdown）"
        aria-label="导入资料"
        :disabled="ds.importing"
        @click="onImport"
      >
        <IconFileUp class="nl-ico" />
      </button>
      <button
        v-if="ns.root && ui.libraryTab === 'notes'"
        class="nl-icon-btn"
        type="button"
        title="新建笔记"
        aria-label="新建笔记"
        @click="onCreate"
      >
        <IconPlus class="nl-ico" />
      </button>
      <button
        v-if="ns.root && ui.libraryTab === 'notes'"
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

    <!-- 两档切换：笔记与资料是"存下来的东西"，批注是"我在原文上写过的东西"。
         同属资料库，但找法不同——前者按文件找，后者按"哪篇文章"找。
         必须排在下面的 v-if / v-else-if 链**之前**：中间插一个不带条件的元素
         会让 v-else-if 找不到它的 if，模板编译直接报错。 -->
    <div class="nl-tabs seg" role="group" aria-label="资料库内容">
      <button
        class="seg-item"
        :class="{ active: ui.libraryTab === 'notes' }"
        type="button"
        @click="ui.libraryTab = 'notes'"
      >
        笔记
      </button>
      <button
        class="seg-item"
        :class="{ active: ui.libraryTab === 'annotations' }"
        type="button"
        @click="switchToAnnotations"
      >
        批注
        <span v-if="articlesStore.annotatedArticles.length" class="nl-tab-n">
          {{ articlesStore.annotatedArticles.length }}
        </span>
      </button>
    </div>

    <!-- 根目录未配置：这里不是错误，是新用户的第一屏 -->
    <div v-if="!ns.root && ui.libraryTab === 'notes'" class="nl-guide">
      <p class="nl-guide-t">还没指定笔记目录</p>
      <p class="nl-guide-d">
        笔记存成普通的 .md 文件，放在你选的文件夹里。可以用 Obsidian、Typora 打开，
        也能被 Git 管或云盘同步。导入的 Markdown 也变成笔记放在这里；PDF、Word、
        Excel 与图片则由应用自己保管一份副本。
      </p>
      <button class="btn btn-primary nl-guide-btn" type="button" @click="ns.pickRoot()">
        选择文件夹
      </button>
      <p class="nl-guide-hint">也可以先读文章——右栏「笔记」页签里能把批注汇编成笔记。</p>
    </div>

    <template v-else-if="ui.libraryTab === 'notes'">
      <div class="nl-search">
        <IconSearch class="nl-search-ico" />
        <input v-model="ns.query" class="nl-search-input" type="search" placeholder="搜索笔记与资料标题" />
      </div>

      <div class="nl-scroll">
        <p v-if="ns.error" class="nl-error">{{ ns.error }}</p>

        <!-- 我的笔记 -->
        <section v-if="ns.myNotes.length" class="nl-group">
          <button class="nl-group-t" type="button" @click="toggle('notes')">
            <IconChevronRight class="nl-chev" :class="{ open: !isCollapsed('notes') }" />
            <span class="nl-group-name">我的笔记</span>
            <span class="nl-group-n">{{ ns.myNotes.length }}</span>
          </button>
          <ul v-show="!isCollapsed('notes')" class="nl-list">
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
                <span class="nl-item-time">{{ formatAgo(n.mtime) }}</span>
                <span class="nl-dot" aria-hidden="true"></span>
                <span>{{ n.words }} 字</span>
              </span>
            </li>
          </ul>
        </section>

        <!-- 资料：PDF 在应用内读、图片直接看，Word / Excel 交给系统里的软件 -->
        <section v-if="docs.length" class="nl-group">
          <button class="nl-group-t" type="button" @click="toggle('docs')">
            <IconChevronRight class="nl-chev" :class="{ open: !isCollapsed('docs') }" />
            <span class="nl-group-name">资料</span>
            <span class="nl-group-n">{{ docs.length }}</span>
          </button>
          <ul v-show="!isCollapsed('docs')" class="nl-list">
            <li
              v-for="d in docs"
              :key="`doc${d.id}`"
              class="nl-item is-doc"
              :class="{ on: ds.currentId === d.id }"
              role="button"
              tabindex="0"
              @click="openDoc(d)"
              @keydown.enter.prevent="openDoc(d)"
            >
              <span class="nl-item-t">{{ d.title }}</span>
              <span class="nl-item-x">
                <span class="nl-tag">{{ docTag(d.file_name) }}</span>
                <span v-if="d.pages" class="nl-dot" aria-hidden="true"></span>
                <span v-if="d.pages">{{ d.pages }} 页</span>
                <span class="nl-dot" aria-hidden="true"></span>
                <span>{{ formatAgoUtc(d.created_at) }}</span>
                <button
                  class="nl-item-del"
                  type="button"
                  title="删除资料（应用内副本与批注一并删除，原文件不受影响）"
                  @click.stop="onRemoveDoc(d)"
                >
                  <IconTrash2 class="nl-ico" />
                </button>
              </span>
            </li>
          </ul>
        </section>

        <!-- 文章导出件：只读，点开看内容 -->
        <section v-if="ns.articleNotes.length" class="nl-group">
          <button class="nl-group-t" type="button" @click="toggle('articles')">
            <IconChevronRight class="nl-chev" :class="{ open: !isCollapsed('articles') }" />
            <span class="nl-group-name">文章</span>
            <span class="nl-group-n">{{ ns.articleNotes.length }}</span>
            <span class="nl-group-note">只读</span>
          </button>
          <ul v-show="!isCollapsed('articles')" class="nl-list">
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
                <span class="nl-item-time">{{ formatAgo(n.mtime) }}</span>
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
        <p v-if="(ns.notes.length || ds.documents.length) && !ns.filtered.length && !docs.length" class="nl-empty">
          没有匹配「{{ ns.query }}」的资料
        </p>
      </div>
    </template>

    <!-- 批注档：按文章列，点一篇进右栏看它的全部批注 -->
    <template v-else>
      <div class="nl-scroll">
        <p v-if="!articlesStore.annotatedLoaded" class="nl-empty">正在读取…</p>

        <div v-else-if="articlesStore.annotatedArticles.length === 0" class="nl-empty">
          <p class="nl-empty-t">还没有批注</p>
          <p class="nl-empty-hint">
            读文章时划一段、写一句，这里就会按文章把它们汇总起来。
          </p>
        </div>

        <ul v-else class="nl-list nl-ann-list">
          <li
            v-for="a in articlesStore.annotatedArticles"
            :key="a.articleId"
            class="nl-item"
            :class="{ on: ui.annotationArticleId === a.articleId }"
            role="button"
            tabindex="0"
            @click="openAnnotations(a.articleId)"
            @keydown.enter.prevent="openAnnotations(a.articleId)"
          >
            <span class="nl-item-t">{{ a.title }}</span>
            <span class="nl-item-x">
              <span v-if="a.feedName">{{ a.feedName }}</span>
              <span v-if="a.feedName" class="nl-dot" aria-hidden="true"></span>
              <span>{{ a.total }} 条</span>
              <!-- 只有划了线、一句没写的，给一个更淡的提示：不然"批注档"里
                   全是纯高亮，用户会以为写批注那一步没生效 -->
              <span v-if="a.noted === 0" class="nl-ann-bare">未写</span>
              <span class="nl-item-time">{{ formatAgoUtc(a.lastAt) }}</span>
            </span>
          </li>
        </ul>
      </div>
    </template>
  </aside>
</template>

<script setup lang="ts">
/**
 * 资料库列表栏：笔记 + 资料 + 文章导出件
 *
 * # 为什么笔记与资料放在同一个入口
 * Markdown 导入即落成笔记（走笔记的编辑器、双链与反链），其余格式只能存副本、
 * 在应用内读或交给系统软件——两者是同一个资料库里的两类条目，分成两个入口
 * 只是让用户在找一份东西之前先想"它当时是哪种格式"。差别收在类型分组与
 * 各自的查看器里。
 *
 * # 分组为什么可折叠
 * 三组里通常只有一组是用户此刻要找的：写笔记的时候不关心那两百份 PDF，
 * 读研报的时候也不想让导出件占掉半屏。折叠状态存 localStorage——它是纯布局
 * 偏好，与列宽同理，不进 settings 表。**搜索时折叠失效**：搜出来的东西被藏在
 * 折起的分组里，用户只会以为没搜到。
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
import { computed, onMounted, ref } from 'vue'
import { showConfirm } from '@/stores/modal'
import { useNotesStore } from '@/stores/notes'
import { useDocumentsStore, type DocumentMeta } from '@/stores/documents'
import { useArticlesStore } from '@/stores/articles'
import { useUiStore } from '@/stores/ui'
import { formatAgo, formatAgoUtc } from '@/utils/format'
import { docTag } from '@/utils/docKind'
import type { NoteMeta } from '@/types'
import IconPlus from '~icons/lucide/plus'
import IconFileUp from '~icons/lucide/file-up'
import IconRefreshCw from '~icons/lucide/refresh-cw'
import IconSearch from '~icons/lucide/search'
import IconTrash2 from '~icons/lucide/trash-2'
import IconChevronRight from '~icons/lucide/chevron-right'

const ns = useNotesStore()
const ds = useDocumentsStore()
const articlesStore = useArticlesStore()
const ui = useUiStore()

/** 搜索框同时过滤资料：只看标题（正文检索在后续的统一素材索引里做） */
const docs = computed(() => {
  const q = ns.query.trim().toLowerCase()
  if (!q) return ds.documents
  return ds.documents.filter((d) => d.title.toLowerCase().includes(q))
})

/** 标题右侧的计数：跟着当前档走，0 时不显示 */
const headCount = computed(() =>
  ui.libraryTab === 'annotations'
    ? articlesStore.annotatedArticles.length
    : ns.notes.length + ds.documents.length
)

/* ─── 分组折叠 ─────────────────────────────────────────────────────────────── */

/** 三个可折叠分组：我的笔记 / 资料 / 文章 */
type GroupKey = 'notes' | 'docs' | 'articles'

const COLLAPSE_KEY = 'readflow.library.collapsed'

/** 读取折叠状态；坏数据按全展开处理——藏东西的错误比露出来严重得多 */
function loadCollapsed(): Record<GroupKey, boolean> {
  try {
    const raw = localStorage.getItem(COLLAPSE_KEY)
    if (!raw) return { notes: false, docs: false, articles: false }
    const parsed = JSON.parse(raw) as Partial<Record<GroupKey, boolean>>
    return {
      notes: parsed.notes === true,
      docs: parsed.docs === true,
      articles: parsed.articles === true,
    }
  } catch {
    return { notes: false, docs: false, articles: false }
  }
}

const collapsed = ref<Record<GroupKey, boolean>>(loadCollapsed())

/** 当前分组是否折起（搜索期间恒为展开，理由见文件头注释） */
function isCollapsed(key: GroupKey): boolean {
  if (ns.query.trim()) return false
  return collapsed.value[key]
}

/** 折起 / 展开一个分组并落盘 */
function toggle(key: GroupKey): void {
  collapsed.value[key] = !collapsed.value[key]
  localStorage.setItem(COLLAPSE_KEY, JSON.stringify(collapsed.value))
}

/* ─── 条目操作 ─────────────────────────────────────────────────────────────── */

/** 打开一篇笔记：先落盘上一篇的改动（open 内部会 flush） */
function open(n: NoteMeta): void {
  // 右栏若正开着资料，先让回编辑器；同一篇笔记重复点击只做这一步
  ds.currentId = null
  if (ns.current?.rel_path === n.rel_path) return
  void ns.open(n.rel_path)
}

/** 打开一份资料：右栏按扩展名切到 pdf.js 或图片/附件查看器（编辑器卸载时会先落盘草稿） */
function openDoc(d: DocumentMeta): void {
  if (ds.currentId === d.id) return
  ds.currentId = d.id
}

/** 导入资料：成功的资料已进列表；落成的笔记要重扫目录才看得见 */
async function onImport(): Promise<void> {
  const outcome = await ds.importFiles()
  if (outcome.notePaths.length > 0) {
    await ns.refresh(false)
    // 打开第一篇导入的笔记；右栏若正开着资料，先让编辑器回来
    ds.currentId = null
    const first = outcome.notePaths[0]
    if (first) await ns.open(first)
  }
}

async function onRemoveDoc(d: DocumentMeta): Promise<void> {
  const ok = await showConfirm({
    title: '删除资料',
    message: `「${d.title}」的应用内副本与全部批注会被删除，你电脑上的原文件不受影响。此操作不可撤销。`,
  })
  if (ok) await ds.remove(d)
}

/** 新建：标题即文件名，用户可随时在文件管理器里改名（索引会跟随） */
/**
 * 新建笔记：不弹窗，直接落一篇「未命名」并进入编辑器
 *
 * 与 Obsidian 一致：新建那一刻用户通常还不知道该叫什么，先有内容再起标题才顺。
 * 编辑器标题栏有「AI 起标题」，读完正文后可以一键改。连点两次会得到
 * 「未命名」「未命名 (2)」——重名由后端 unique_name 处理，不会覆盖。
 */
async function onCreate(): Promise<void> {
  await ns.create('未命名')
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

/* ─── 批注档 ─────────────────────────────────────────────────────────────── */

/**
 * 切到批注档
 *
 * 每次切都重拉一次：批注是在阅读空间里产生的，用户可能刚写完就切过来，
 * 缓存一份"上次的结果"只会让人以为没记上。聚合查询按文章分组，量级是几十行。
 */
function switchToAnnotations(): void {
  ui.libraryTab = 'annotations'
  void articlesStore.loadAnnotatedArticles()
}

/** 选中一篇文章，右栏显示它的全部批注 */
function openAnnotations(articleId: number): void {
  ui.annotationArticleId = articleId
}

onMounted(() => {
  // 列表自己保证有数据：直接进资料库时不必让父组件先加载
  void ns.refresh(false)
  void ds.load().catch((e) => console.error('加载资料列表失败:', e))
  // 批注计数要显示在分段控件上，所以进资料库就取一次
  void articlesStore.loadAnnotatedArticles()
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

/* ─── 两档切换（笔记 / 批注）───
   用现成的 .seg 分段控件：设置页与工具条已用它表达"几选一"，
   这里不再发明第二种样式。左右留白与搜索框对齐（--sp-2）。 */
.nl-tabs {
  margin: var(--sp-2) var(--sp-2) 0;
  flex-shrink: 0;
  align-self: flex-start;
}
/* 批注档的条数徽标：数字小一号、颜色淡一档，不抢"批注"两个字 */
.nl-tab-n {
  margin-left: var(--sp-1);
  font-size: 10px;
  color: var(--text-tertiary);
}
.seg-item.active .nl-tab-n {
  color: inherit;
}

/* 批注档列表：条目是两行（标题 + 元信息），比笔记行多一行高度 */
.nl-ann-list .nl-item {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 2px;
}
.nl-ann-list .nl-item-t {
  width: 100%;
}
/* "只划线没写字"的提示：不是错误，只是状态，所以用中性色而不是警示色 */
.nl-ann-bare {
  padding: 0 4px;
  border-radius: var(--r-sm);
  background: var(--fill);
  color: var(--text-tertiary);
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

/* 分组头：整行可点，点哪都能折起——三角只有 12px，让用户瞄准它是在刁难人 */
.nl-group-t {
  display: flex;
  align-items: baseline;
  gap: var(--sp-1);
  width: 100%;
  margin: 0;
  padding: var(--sp-1) var(--sp-3);
  border: none;
  background: none;
  font-family: inherit;
  font-size: var(--fs-xs);
  font-weight: 500;
  letter-spacing: var(--ls-wide);
  color: var(--text-tertiary);
  text-align: left;
  cursor: pointer;
}

.nl-group-t:hover {
  color: var(--text-secondary);
}

/* 折叠三角：展开时转 90°，与文件树的方向一致（朝下 = 已展开） */
.nl-chev {
  width: 12px;
  height: 12px;
  flex-shrink: 0;
  align-self: center;
  transition: transform 0.15s ease;
}

.nl-chev.open {
  transform: rotate(90deg);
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

/* 资料行的类型角标：等宽小字，让 PDF / DOCX / PNG 在列里对齐 */
.nl-tag {
  font-family: var(--font-num);
  font-size: 10px;
  letter-spacing: 0.04em;
  padding: 0 3px;
  border-radius: var(--r-sm);
  background: var(--fill);
  color: var(--text-tertiary);
}

/* 资料行的删除钮：悬停才出现，与列表的克制风格一致 */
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
