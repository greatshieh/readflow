/**
 * 本地 Markdown 笔记 Store
 *
 * # 职责
 * 承载笔记列表（索引）、当前打开的笔记（正文）、自动保存与冲突处理，
 * 以及"笔记 ↔ 文章"的双向关联查询。
 *
 * # 边界：文件是真源，这里没有业务数据副本
 * 正文永远以磁盘上的 `.md` 为准。store 里的 `notes` 是后端索引的镜像，`draft` 是
 * 编辑器里的临时文本；任何时刻都可以丢弃它们重扫一遍恢复原状。这条边界决定了
 * 两件事：**保存失败不能让用户以为已经存上了**（见 `dirty`），以及**冲突时必须
 * 停下来问**（见 `conflict`），而不是"最后写入者获胜"。
 *
 * # 自动保存的三个触发点
 * 输入停顿 1.2s、切换笔记、组件卸载。只靠 debounce 会丢掉"打完最后一个字就切走"
 * 的那段内容，只靠失焦又会让长文长时间不落盘——两者都要。
 *
 * # 为什么冲突不自动合并
 * 用户在 Obsidian 里改过、又在应用里改过，两边的改动无法机械合并（Markdown 没有
 * 结构化的行级锚点）。这时候唯一正确的做法是把两个版本都留住，让人选。自动合并
 * 会把某一边的思考静默丢掉，而笔记恰恰是"丢了就没了"的东西。
 */

import { acceptHMRUpdate, defineStore } from 'pinia'
import { computed, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import type {
  NoteBacklink,
  NoteCompileDraft,
  NoteFile,
  NoteMeta,
  NoteScanReport,
} from '@/types'
import { useToastStore } from './toast'

/** 输入停顿多久后自动保存（毫秒） */
const AUTOSAVE_DELAY = 1200

/**
 * 自动保存的定时器句柄
 *
 * 放模块级而不是 store setup 内：它只是实现细节，进 `ref` 只会让 Vue 去代理一个
 * 不需要响应式的对象；而且 HMR 重载时新旧定时器不会错位。
 */
let saveTimer: ReturnType<typeof setTimeout> | null = null

export const useNotesStore = defineStore('notes', () => {
  const toast = useToastStore()

  /** 笔记根目录（null = 未配置或目录已不存在） */
  const root = ref<string | null>(null)
  /** 索引里的全部笔记 */
  const notes = ref<NoteMeta[]>([])
  /** 列表搜索关键字（本地过滤，笔记量级下不必往返后端） */
  const query = ref('')
  const loading = ref(false)
  const scanning = ref(false)
  const error = ref('')

  /** 当前打开的笔记（null = 编辑器空态） */
  const current = ref<NoteFile | null>(null)
  /** 编辑器里的文本，与 `current.content` 可能有差异（未保存的部分） */
  const draft = ref('')
  const dirty = ref(false)
  const saving = ref(false)
  const lastSavedAt = ref(0)

  /** 冲突提示（空串 = 无冲突）；非空时自动保存停摆，等用户选择 */
  const conflict = ref('')

  /** 关键字过滤后的列表（本地过滤，笔记量级下不必往返后端） */
  const filtered = computed(() => {
    const q = query.value.trim().toLowerCase()
    if (!q) return notes.value
    return notes.value.filter(
      (n) =>
        n.title.toLowerCase().includes(q) || n.excerpt.toLowerCase().includes(q)
    )
  })

  /** 自己写的笔记 vs 文章导出件：列表里分两组，读写的权利不同 */
  const myNotes = computed(() => filtered.value.filter((n) => n.kind !== 'article'))
  const articleNotes = computed(() => filtered.value.filter((n) => n.kind === 'article'))

  /** 当前笔记是只读的（文章导出件） */
  const readOnly = computed(() => current.value?.kind === 'article')

  /** 清掉待触发的自动保存 */
  function clearTimer(): void {
    if (saveTimer !== null) {
      clearTimeout(saveTimer)
      saveTimer = null
    }
  }

  /** 读取根目录配置 */
  async function loadRoot(): Promise<void> {
    try {
      root.value = await invoke<string | null>('notes_root')
    } catch (e) {
      error.value = String(e)
    }
  }

  /** 弹目录选择框；用户取消时返回 false */
  async function pickRoot(): Promise<boolean> {
    try {
      const report = await invoke<NoteScanReport | null>('notes_pick_root')
      if (!report) return false
      await loadRoot()
      await loadList()
      toast.show(`已连接笔记目录，扫到 ${report.total} 篇`)
      return true
    } catch (e) {
      toast.show(String(e))
      return false
    }
  }

  /** 手填根目录（设置页输入框），保存后全量重扫 */
  async function saveRoot(path: string): Promise<boolean> {
    try {
      const report = await invoke<NoteScanReport>('notes_save_root', { path })
      await loadRoot()
      await loadList()
      if (!path.trim()) {
        toast.show('已清除笔记目录')
      } else {
        toast.show(`已切换笔记目录，扫到 ${report.total} 篇`)
      }
      return true
    } catch (e) {
      toast.show(String(e))
      return false
    }
  }

  /** 从索引读列表（不扫盘） */
  async function loadList(): Promise<void> {
    loading.value = true
    error.value = ''
    try {
      notes.value = await invoke<NoteMeta[]>('notes_list', { kind: '', query: '' })
    } catch (e) {
      error.value = String(e)
      notes.value = []
    } finally {
      loading.value = false
    }
  }

  /**
   * 扫描磁盘再读列表
   *
   * @param full - true 时忽略 mtime 全量重解析（"修复索引"入口用）
   *
   * 每次进入笔记空间都调一次（增量，mtime 未变不读盘）：用户可能在 Obsidian 里
   * 新建了文件，索引不扫就永远看不见。
   */
  async function refresh(full = false): Promise<void> {
    await loadRoot()
    if (!root.value) {
      notes.value = []
      return
    }
    scanning.value = true
    error.value = ''
    try {
      await invoke<NoteScanReport>('notes_scan', { full })
      await loadList()
    } catch (e) {
      error.value = String(e)
    } finally {
      scanning.value = false
    }
  }

  /** 打开一篇笔记（会先落盘上一篇未保存的内容） */
  async function open(relPath: string): Promise<void> {
    await flush()
    try {
      const file = await invoke<NoteFile>('notes_read', { relPath })
      current.value = file
      draft.value = file.content
      dirty.value = false
      conflict.value = ''
    } catch (e) {
      toast.show(String(e))
    }
  }

  /** 编辑器内容变化：标记脏并安排自动保存 */
  function setDraft(text: string): void {
    draft.value = text
    dirty.value = true
    if (readOnly.value) return
    clearTimer()
    saveTimer = setTimeout(() => {
      saveTimer = null
      void flush()
    }, AUTOSAVE_DELAY)
  }

  /**
   * 立刻保存（若有未保存内容）
   *
   * @param force - true 时忽略 mtime 校验（用户在冲突提示里选了"仍然覆盖"）
   * @returns 是否保存成功（无改动也算成功）
   */
  async function flush(force = false): Promise<boolean> {
    clearTimer()
    const file = current.value
    if (!file || readOnly.value || !dirty.value) return true
    if (conflict.value && !force) return false

    saving.value = true
    try {
      const mtime = await invoke<number>('notes_write', {
        relPath: file.rel_path,
        content: draft.value,
        expectMtime: force ? 0 : file.mtime,
      })
      // 只更新 mtime 与基线，不覆盖 draft：保存是异步的，期间用户可能又敲了几个字
      current.value = { ...file, mtime, content: draft.value }
      dirty.value = false
      lastSavedAt.value = Date.now()
      // 标题可能变了（一级标题/文件名联动），列表要跟着刷
      await loadList()
      return true
    } catch (e) {
      const msg = String(e)
      if (msg.startsWith('CONFLICT:')) {
        conflict.value = msg.replace(/^CONFLICT:/, '').trim()
        clearTimer()
      } else {
        toast.show(msg)
      }
      return false
    } finally {
      saving.value = false
    }
  }

  /** 用户在冲突提示里做选择：保留本地（覆盖）或丢弃本地（重新载入） */
  async function resolveConflict(keepMine: boolean): Promise<void> {
    const file = current.value
    if (!file) return
    conflict.value = ''
    if (keepMine) {
      dirty.value = true
      await flush(true)
    } else {
      dirty.value = false
      await open(file.rel_path)
      toast.show('已重新载入磁盘上的版本')
    }
  }

  /** 新建笔记并打开 */
  async function create(title: string, folder = '', content?: string): Promise<string | null> {
    try {
      const relPath = await invoke<string>('notes_create', {
        title,
        folder,
        content: content ?? null,
      })
      await refresh(false)
      await open(relPath)
      return relPath
    } catch (e) {
      toast.show(String(e))
      return null
    }
  }

  /**
   * 让模型根据当前草稿正文起一个标题
   *
   * 只取不落盘：改不改由用户决定。返回 `null` 表示失败（已 toast），
   * 调用方不必再判断错误信息。
   */
  async function suggestTitle(): Promise<string | null> {
    if (!draft.value) return null
    try {
      return await invoke<string>('notes_suggest_title', { content: draft.value })
    } catch (e) {
      toast.show(String(e))
      return null
    }
  }

  /**
   * 重命名当前笔记（文件名 + frontmatter title + 正文 H1 一起改）
   *
   * 后端只改索引的 `rel_path`，行 id 不变，批注与双链不断。
   * 成功后重新打开新路径，编辑器标题栏立即显示新名字。
   *
   * @returns 新的相对路径；失败返回 null（已 toast）
   */
  async function rename(newTitle: string): Promise<string | null> {
    const cur = current.value
    if (!cur) return null
    const rel = cur.rel_path
    try {
      const next = await invoke<string>('notes_rename', {
        relPath: rel,
        newTitle,
      })
      await refresh(false)
      await open(next)
      return next
    } catch (e) {
      toast.show(String(e))
      return null
    }
  }

  /** 删除笔记（后端移入回收目录，不是真删） */
  async function remove(relPath: string): Promise<void> {
    try {
      await invoke<void>('notes_delete', { relPath })
      if (current.value?.rel_path === relPath) {
        current.value = null
        draft.value = ''
        dirty.value = false
      }
      await refresh(false)
      toast.show('已移到笔记目录下的 .readflow-trash')
    } catch (e) {
      toast.show(String(e))
    }
  }

  /** 关掉编辑器（切换空间时用，会先落盘） */
  async function close(): Promise<void> {
    await flush()
    current.value = null
    draft.value = ''
    dirty.value = false
    conflict.value = ''
  }

  /** 引用某篇文章的笔记（反链） */
  async function backlinksOfArticle(articleId: number): Promise<NoteBacklink[]> {
    try {
      return await invoke<NoteBacklink[]>('notes_backlinks_article', { articleId })
    } catch {
      return []
    }
  }

  /** 链到某篇笔记的笔记（双链反查） */
  async function backlinksOfNote(noteId: number): Promise<NoteBacklink[]> {
    try {
      return await invoke<NoteBacklink[]>('notes_backlinks_note', { noteId })
    } catch {
      return []
    }
  }

  /** 把一篇文章的批注汇编成草稿（只生成文本） */
  async function compileArticle(articleId: number): Promise<NoteCompileDraft | null> {
    try {
      return await invoke<NoteCompileDraft>('notes_compile_article', { articleId })
    } catch (e) {
      toast.show(String(e))
      return null
    }
  }

  /** 汇编并落盘为笔记，返回新笔记的相对路径 */
  async function compileAndSave(articleId: number): Promise<string | null> {
    const draftDoc = await compileArticle(articleId)
    if (!draftDoc) return null
    return create(draftDoc.title, '', draftDoc.markdown)
  }

  return {
    // state
    root,
    notes,
    query,
    loading,
    scanning,
    error,
    current,
    draft,
    dirty,
    saving,
    lastSavedAt,
    conflict,
    // derived
    myNotes,
    articleNotes,
    filtered,
    readOnly,
    // actions
    loadRoot,
    pickRoot,
    saveRoot,
    loadList,
    refresh,
    open,
    setDraft,
    flush,
    resolveConflict,
    create,
    suggestTitle,
    rename,
    remove,
    close,
    backlinksOfArticle,
    backlinksOfNote,
    compileArticle,
    compileAndSave,
  }
})

if (import.meta.hot) {
  import.meta.hot.accept(acceptHMRUpdate(useNotesStore, import.meta.hot))
}
