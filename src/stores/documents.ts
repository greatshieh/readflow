/**
 * 资料库 store：资料（PDF / Word / Excel / PowerPoint / 图片）的元数据、全文索引，
 * 以及资料与笔记共用的高亮批注
 *
 * # 职责边界
 * - 元数据与全文：Rust 侧 `documents` 表是唯一真源，本 store 只做缓存与命令转发；
 * - PDF 全文索引在**前端**做：导入后异步调 pdf.js 逐页抽文本回传
 *   （见 {@link indexPdf}）——理由是 pdf.js 的文本层与查看器渲染同源，
 *   不必在 Rust 侧再引一个 PDF 解析依赖。其余格式不建索引：Word / Excel
 *   要抽正文得解压缩包里的 XML，抽出来的纯文本丢掉表格与排版，不如不做；
 * - 导入：一个对话框收资料与 Markdown（`importFiles`），Markdown 在 Rust 侧直接
 *   落成笔记，这里只把结果分开交还给调用方，不碰笔记列表；
 * - 批注：`doc_annotations` 表按宿主（一份资料或一篇笔记）整组加载，
 *   读写即时同步 Rust，本地数组只做乐观更新。资料与笔记共用同一组方法，
 *   区别只在锚点（矩形 vs 引文前后文）。同一时刻只有一个宿主在显示批注，
 *   所以 `annotations` 只有一份。
 */

import { acceptHMRUpdate, defineStore } from 'pinia'
import { ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { openPdf } from '@/utils/pdf'
import { docKind, docTag } from '@/utils/docKind'
import { useModalStore } from '@/stores/modal'
import { useToastStore } from '@/stores/toast'

/** 高亮矩形的归一化坐标（0~1，相对页面渲染宽高） */
export interface DocRect {
  x: number
  y: number
  w: number
  h: number
}

/** 一份资料的元数据（字段与 Rust `documents::DocumentMeta` 一一对应） */
export interface DocumentMeta {
  id: number
  /** 展示标题 = 原始文件名去扩展名 */
  title: string
  /** 用户导入时的原始文件名（含扩展名；右栏按它判类型） */
  file_name: string
  /** 相对存储目录的副本路径 */
  rel_path: string
  /** 副本字节数 */
  size: number
  /** 页数（pdf.js 打开后回传），未打开过或非 PDF 恒为 0 */
  pages: number
  /** 全文是否已入索引（0/1），非 PDF 恒为 0 */
  indexed: number
  created_at: string
}

/**
 * 一条高亮/批注（字段与 Rust `documents::DocAnnotation` 一一对应）
 *
 * 两种锚点：PDF 用 `page` + `rects`；笔记用引文（`text`）+ 前后文
 * （`prefix` / `suffix`），此时 `page` = 0、`rects` 为空。宿主二选一：
 * `doc_id` 与 `note_id` 其中一个为 0。
 */
export interface DocAnnotation {
  id: number
  doc_id: number
  note_id: number
  /** 1 起的页码；笔记批注为 0 */
  page: number
  rects: DocRect[]
  /** 引文锚点：选中文字之前紧邻的字符（笔记用；PDF 为空串） */
  prefix: string
  /** 引文锚点：选中文字之后紧邻的字符（笔记用；PDF 为空串） */
  suffix: string
  color: string
  /** 摘录文本 */
  text: string
  /** 用户批注（可空） */
  note: string
  created_at: string
  updated_at: string
}

/** 新建批注的入参（PDF 传 page + rects，笔记传 prefix / suffix） */
export interface AddAnnotationInput {
  page: number
  rects: DocRect[]
  prefix?: string
  suffix?: string
  color: string
  text: string
  note?: string
}

/** 单文件导入结果（Rust `documents::ImportResult`） */
interface ImportResult {
  ok: boolean
  document: DocumentMeta | null
  /** Markdown 落成笔记后的相对路径 */
  note_path: string | null
  error: string
}

/** {@link importFiles} 的结果：成功入库的资料与落成笔记的路径 */
export interface ImportOutcome {
  docs: DocumentMeta[]
  notePaths: string[]
}

/** 单条高亮摘录的最大字符数（与后端口径一致，防整页摘录） */
const MAX_EXCERPT_CHARS = 2000

export const useDocumentsStore = defineStore('documents', () => {
  // ─── 文档列表 ──────────────────────────────────────────────────────────────

  /** 全部资料（按导入时间倒序，与后端排序一致） */
  const documents = ref<DocumentMeta[]>([])
  /** 是否已完成过一次加载（空列表与"还没加载"要区分开，空态文案不同） */
  const loaded = ref(false)
  /** 导入进行中（对话框已确认、后端还在复制/抽文本） */
  const importing = ref(false)
  /** 正在建立全文索引的 PDF 数（0 = 没有后台任务） */
  const indexing = ref(0)
  /** 正在排队或建索引中的 PDF id（防止重复排队） */
  const indexingIds = new Set<number>()
  /** 当前在资料库右栏打开的资料（null = 右栏是笔记编辑器） */
  const currentId = ref<number | null>(null)

  /**
   * 拉取资料列表（幂等，可安全重复调用）
   *
   * 顺带补索引：页数为 0 且未建索引，说明抽文本从没跑完（导入中途被打断、进程被关等），
   * 在后台重建一次。**只对 PDF**：其余格式本来就不建索引，页数会永远是 0，
   * 不加这道闸，每次进资料库都会把整个 Word / 图片列表重排一遍抽取队列。
   * 纯扫描件抽不出文字时页数照样会写入，不会落进这个条件。
   */
  async function load(): Promise<void> {
    documents.value = await invoke<DocumentMeta[]>('documents_list')
    loaded.value = true
    const pending = documents.value.filter(
      (d) => docKind(d.file_name) === 'pdf' && d.pages === 0 && !d.indexed
    )
    if (pending.length > 0) void indexInBackground(pending)
  }

  /**
   * 导入资料：弹系统多选对话框（文档、图片与 Markdown 都可选）
   *
   * Markdown 在后端落成笔记（进笔记目录的 `导入/`），其余进资料库。成功的 PDF 会在
   * 后台逐个补全文索引（不 await，见 {@link indexPdf}）；失败逐条汇总成 alert
   * （导入是显式操作，静默丢文件比报错更伤）。
   *
   * @returns 成功入库的资料与落成笔记的路径（用户取消或全部失败时两样皆空）
   */
  async function importFiles(): Promise<ImportOutcome> {
    const modal = useModalStore()
    const toast = useToastStore()
    importing.value = true
    try {
      const results = await invoke<ImportResult[]>('documents_import')
      const outcome: ImportOutcome = { docs: [], notePaths: [] }
      const errors: string[] = []
      const done: string[] = []
      for (const r of results) {
        if (r.ok && r.document) {
          // 导入即置顶（列表按时间倒序，前端不再重排）
          documents.value.unshift(r.document)
          outcome.docs.push(r.document)
          done.push(docTag(r.document.file_name))
        } else if (r.ok && r.note_path) {
          outcome.notePaths.push(r.note_path)
          done.push('笔记')
        } else if (!r.ok) {
          errors.push(r.error)
        }
      }

      if (done.length > 0) toast.show(`已导入 ${done.length} 份资料`)
      const needIndex = outcome.docs.filter(
        (d) => docKind(d.file_name) === 'pdf' && !d.indexed
      )
      if (needIndex.length > 0) {
        // 后台建索引：导入立即可用，全文检索稍后就绪
        void indexInBackground(needIndex)
      }
      if (errors.length > 0) {
        modal.showAlert({
          title: '部分资料导入失败',
          message: errors.join('\n'),
        })
      }
      return outcome
    } finally {
      importing.value = false
    }
  }

  /**
   * 后台逐个建立 PDF 全文索引
   *
   * 串行而不是并发：几份大 PDF 同时抽文本会同时占住 worker 与 IPC；
   * 用户感知的是"稍后能搜到"，不是"立刻能搜到"。
   * `load()` 会被反复调用，正在建索引的 PDF 用 `indexingIds` 挡住，不重复排队。
   */
  async function indexInBackground(pdfs: DocumentMeta[]): Promise<void> {
    const queue = pdfs.filter((d) => !indexingIds.has(d.id))
    if (queue.length === 0) return
    for (const d of queue) indexingIds.add(d.id)
    indexing.value += queue.length
    for (const doc of queue) {
      try {
        await indexPdf(doc)
      } catch (e) {
        console.error('PDF 全文索引失败:', doc.title, e)
      } finally {
        indexingIds.delete(doc.id)
        indexing.value = Math.max(0, indexing.value - 1)
      }
    }
  }

  /**
   * 给一份 PDF 建全文索引：读字节 → pdf.js 逐页取文本 → 回传入库
   *
   * 文本项之间直接拼接（不插空格）：中文研报的文本项天然连续，插空格会把
   * 词切碎、检索命中率反而下降；换行只在项标记 hasEOL 时补，保留段落线索。
   */
  async function indexPdf(doc: DocumentMeta): Promise<void> {
    const bytes = await invoke<ArrayBuffer>('documents_read_bytes', { id: doc.id })
    // v6 的释放入口在 loadingTask 上（PDFDocumentProxy 只有 cleanup）
    const task = await openPdf(bytes)
    const pdf = await task.promise
    const pagesText: string[] = []
    for (let i = 1; i <= pdf.numPages; i += 1) {
      const page = await pdf.getPage(i)
      const content = await page.getTextContent()
      let text = ''
      for (const item of content.items) {
        const str = (item as { str?: string }).str ?? ''
        text += str
        if ((item as { hasEOL?: boolean }).hasEOL) text += '\n'
      }
      pagesText.push(text.trim())
      page.cleanup()
    }
    const meta = await invoke<DocumentMeta>('documents_save_pdf_text', { id: doc.id, pagesText })
    // 就地更新列表里那条元数据：查看器持有的 `doc` 是同一个响应式代理
    const hit = documents.value.find((d) => d.id === meta.id)
    if (hit) Object.assign(hit, meta)
  }

  /** 删除一份资料（删应用内副本与批注；用户原文件不受影响） */
  async function remove(doc: DocumentMeta): Promise<void> {
    await invoke('documents_delete', { id: doc.id })
    documents.value = documents.value.filter((d) => d.id !== doc.id)
    if (currentId.value === doc.id) currentId.value = null
    if (hostKey.value === `doc:${doc.id}`) clearAnnotations()
  }

  /**
   * 把资料交给系统里默认的程序打开（Word / Excel / PowerPoint）
   *
   * 打开的是应用内的副本而不是用户的原文件：用户后来挪动或改名了源文件，
   * 这条入口照样能用。图片与 PDF 在应用内有自己的查看器，不走这里。
   */
  async function openExternally(doc: DocumentMeta): Promise<void> {
    const toast = useToastStore()
    try {
      await invoke('documents_open_external', { id: doc.id })
    } catch (e) {
      // 打不开的原因通常是"系统里没装能打开它的软件"，这句话值得多留一会儿
      toast.show(String(e), { duration: 6000 })
    }
  }

  /**
   * 读资料的原始字节（图片查看器用）
   *
   * 每次打开都重新读盘而不是缓存：一份扫描图可能几十 MB，缓存到 store 里
   * 会一直占着内存，而重新读盘只在切换资料时发生一次。
   */
  async function readBytes(doc: DocumentMeta): Promise<ArrayBuffer> {
    return invoke<ArrayBuffer>('documents_read_bytes', { id: doc.id })
  }

  // ─── 批注（PDF 与笔记共用）──────────────────────────────────────────────────

  /** 当前加载的批注（PDF 按页码、创建顺序排，与后端一致） */
  const annotations = ref<DocAnnotation[]>([])
  /** 当前批注所属的宿主（`doc:<id>` / `note:<id>`；空串 = 未加载） */
  const hostKey = ref('')

  /** 加载序号：清空与每次加载都自增，迟到的结果与当前序号不符就丢弃 */
  let loadSeq = 0

  function clearAnnotations(): void {
    loadSeq += 1
    annotations.value = []
    hostKey.value = ''
  }

  /**
   * 按宿主加载批注
   *
   * 加载是异步的：期间用户可能已切到别的宿主（或已关掉当前这篇），迟到的结果
   * 不能覆盖当前，所以按序号只认最后一次。
   */
  async function loadFor(host: string, args: Record<string, number>): Promise<void> {
    const seq = ++loadSeq
    const rows = await invoke<DocAnnotation[]>('doc_annotations_list', args)
    if (seq !== loadSeq) return
    annotations.value = rows
    hostKey.value = host
  }

  /** 加载一份 PDF 的批注（同文档重复调用幂等刷新） */
  function loadAnnotations(docId: number): Promise<void> {
    return loadFor(`doc:${docId}`, { docId })
  }

  /** 加载一篇笔记的批注 */
  function loadNoteAnnotations(noteId: number): Promise<void> {
    return loadFor(`note:${noteId}`, { noteId })
  }

  /**
   * 新建一条高亮（可带批注），返回带 id 的本地对象
   *
   * 后端只回 id，本地用入参补齐其余字段——几何与文本刚从选区算出来，
   * 没有必要再读一次库。
   */
  async function addFor(
    target: { docId: number } | { noteId: number },
    input: AddAnnotationInput,
  ): Promise<DocAnnotation | null> {
    const text = input.text.slice(0, MAX_EXCERPT_CHARS)
    if (!text) return null
    const docId = 'docId' in target ? target.docId : 0
    const noteId = 'noteId' in target ? target.noteId : 0
    const prefix = input.prefix ?? ''
    const suffix = input.suffix ?? ''
    const rects = input.rects
    const note = input.note ?? ''
    const id = await invoke<number>('doc_annotation_add', {
      docId: docId || null,
      noteId: noteId || null,
      page: input.page,
      rects,
      prefix,
      suffix,
      color: input.color,
      text,
      note,
    })
    const ann: DocAnnotation = {
      id,
      doc_id: docId,
      note_id: noteId,
      page: input.page,
      rects,
      prefix,
      suffix,
      color: input.color,
      text,
      note,
      created_at: '',
      updated_at: '',
    }
    annotations.value.push(ann)
    return ann
  }

  /** 给一份 PDF 新建高亮 */
  function addAnnotation(docId: number, input: AddAnnotationInput): Promise<DocAnnotation | null> {
    return addFor({ docId }, input)
  }

  /** 给一篇笔记新建高亮 */
  function addNoteAnnotation(noteId: number, input: AddAnnotationInput): Promise<DocAnnotation | null> {
    return addFor({ noteId }, input)
  }

  /** 保存批注文本（空串 = 清空批注，高亮保留） */
  async function updateAnnotationNote(id: number, note: string): Promise<void> {
    await invoke('doc_annotation_update_note', { id, note })
    const hit = annotations.value.find((a) => a.id === id)
    if (hit) hit.note = note
  }

  /** 删除一条批注 */
  async function deleteAnnotation(id: number): Promise<void> {
    await invoke('doc_annotation_delete', { id })
    annotations.value = annotations.value.filter((a) => a.id !== id)
  }

  return {
    documents,
    loaded,
    importing,
    indexing,
    currentId,
    load,
    importFiles,
    remove,
    openExternally,
    readBytes,
    annotations,
    hostKey,
    clearAnnotations,
    loadAnnotations,
    loadNoteAnnotations,
    addAnnotation,
    addNoteAnnotation,
    updateAnnotationNote,
    deleteAnnotation,
  }
})

// 开发期热更新：用新定义重建 Pinia 实例（与 ui store 同一条理由）。
if (import.meta.hot) {
  import.meta.hot.accept(acceptHMRUpdate(useDocumentsStore, import.meta.hot))
}
