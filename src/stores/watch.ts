/**
 * 待跟踪备忘录 Store（模块 21）
 *
 * # 职责
 * 「我接下来要等什么」这一层的前端状态：列表、新建、改、落幕、重开、升级成论点。
 *
 * # 为什么单独一个 store，而不是塞进 theses.ts
 * 备忘录**还没有方向**——它既不是判断（`theses` 会进准确率分母），
 * 也不是判据（绑在论点上、一对一）。把两种成熟度的东西塞进同一个 store，
 * 迟早会有人顺手给它加个"置信度"字段，那一刻它就悄悄变成了判断。
 *
 * # 序列化约定
 * 出参是 Rust 的 camelCase（`entityId` / `dueAt` / `overdueDays`），
 * 入参是**内层 snake_case**（`entity_id` / `due_at` / `resolved_note`），
 * 与 `CoverageInput` / `FalsifierInput` 同一约定。写错会硬失败
 * `invalid args for command`，不会静默写空值。
 */
import { acceptHMRUpdate, defineStore } from 'pinia'
import { ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'

/** 状态：open 在跟 / done 已跟完 / dropped 不跟了 */
export type WatchStatus = 'open' | 'done' | 'dropped'

/** 一条备忘录（与 Rust `watch::WatchNote` 对齐） */
export interface WatchNote {
  id: number
  entityId: number
  entityName: string
  /** 一句话：要跟踪什么 */
  title: string
  /** 为什么盯 / 怎么才算跟完了 */
  detail: string
  /** `YYYY-MM-DD`；null = 不定期 */
  dueAt: string | null
  status: WatchStatus
  /** 跟出结论后升级成的论点 */
  thesisId: number | null
  /** 跟完时的一句话结论 */
  resolvedNote: string
  createdAt: string
  updatedAt: string
  /** 落幕时间；open 时为 null */
  closedAt: string | null
  /** 到期天数：负数 = 还没到，0 = 今天到期，正数 = 已逾期；无到期日时为 null */
  overdueDays: number | null
  /** 这一轮挂的跟踪点；没有点时是空数组（不是 null） */
  items: WatchItem[]
}

/** 新建入参（内层 snake_case） */
export interface NewWatchNote {
  entity_id: number
  title: string
  detail?: string
  /** `YYYY-MM-DD`；不传或空串 = 不定期 */
  due_at?: string | null
  /** 一并建出来的跟踪点（空行会被后端丢掉） */
  items?: string[]
}

/** 更新入参（不传的字段不改；`due_at` 传空串表示清空到期日） */
export interface WatchPatch {
  title?: string
  detail?: string
  due_at?: string
}

/** 落幕入参 */
export interface CloseWatchInput {
  id: number
  /** done / dropped */
  status: 'done' | 'dropped'
  /** done 必须写一句结论（后端会拒空的） */
  resolved_note?: string
}

/**
 * 一个跟踪点（与 Rust `watch::WatchItem` 对齐）
 *
 * 一条备忘 = 一轮跟踪，点是"这轮要看的几件事"。三个点各有一句结论、
 * 成熟时间也不同，塞进 `title` 一句话里就都没地方放了。
 */
export interface WatchItem {
  id: number
  noteId: number
  seq: number
  /** 一句话：这一条要跟什么 */
  text: string
  /** 看过了之后的一句结论（可空） */
  resolvedNote: string
  /** 什么时候看的；null = 还没看 */
  resolvedAt: string | null
  /** 这一条升级成的论点 */
  thesisId: number | null
  createdAt: string
  updatedAt: string
}

/** 跟踪点的新建入参（内层 snake_case） */
export interface NewWatchItem {
  note_id: number
  text: string
}

/** 跟踪点的更新入参（不传的字段不改） */
export interface WatchItemPatch {
  text?: string
  resolved_note?: string
  /** true = 标为已看；false = 取消已看（后端会连带清空结论） */
  resolved?: boolean
}

/** 状态中文名（与 Rust `watch::status_label` 同一套措辞） */
export const WATCH_STATUS_LABEL: Record<WatchStatus, string> = {
  open: '在跟',
  done: '已跟完',
  dropped: '不跟了',
}

export const useWatchStore = defineStore('watch', () => {
  /** 全部备忘录（`load` 不带 entityId 时是全集） */
  const notes = ref<WatchNote[]>([])
  const loading = ref(false)
  const error = ref('')

  /**
   * 拉列表
   *
   * @param entityId - 只看某个标的；不传 = 全部
   */
  async function load(entityId?: number) {
    loading.value = true
    error.value = ''
    try {
      notes.value = await invoke<WatchNote[]>('watch_note_list', {
        entityId: entityId ?? null,
      })
    } catch (e) {
      error.value = e instanceof Error ? e.message : String(e)
      throw e
    } finally {
      loading.value = false
    }
  }

  /**
   * 新建一条
   *
   * @param input - 内容（实体必填：没有归属的条目进不了任何编年史）
   * @returns 新行 ID
   */
  async function create(input: NewWatchNote): Promise<number> {
    const id = await invoke<number>('watch_note_create', { input })
    await load()
    return id
  }

  /**
   * 改标题 / 正文 / 到期日
   *
   * 已落幕的条目后端会拒绝——要改先 `reopen`。
   */
  async function update(id: number, patch: WatchPatch) {
    await invoke('watch_note_update', { id, patch })
    await load()
  }

  /**
   * 落幕：跟完了（done，必须写结论）或不跟了（dropped）
   */
  async function close(input: CloseWatchInput) {
    await invoke('watch_note_close', { input })
    await load()
  }

  /** 重新打开一条已落幕的条目（结论清空） */
  async function reopen(id: number) {
    await invoke('watch_note_reopen', { id })
    await load()
  }

  /** 把备忘录挂到它升级出来的论点上（只关联，不改状态） */
  async function linkThesis(id: number, thesisId: number) {
    await invoke('watch_note_link_thesis', { id, thesisId })
    await load()
  }

  /** 删除一条 */
  async function remove(id: number) {
    await invoke('watch_note_delete', { id })
    await load()
  }

  // ─── 跟踪点 ───────────────────────────────────────────────────────────────
  //
  // 点级「已看」不等于备忘落幕：部分看完继续跟是常态。
  // 点级 thesisId 独立于备忘级——三个点成熟一个升一个。

  /** 给一轮跟踪加一个点 */
  async function addItem(input: NewWatchItem): Promise<number> {
    const id = await invoke<number>('watch_item_add', { input })
    await load()
    return id
  }

  /**
   * 改一个点：文字 / 结论 / 已看状态
   *
   * 所属备忘已落幕时后端会拒绝——要改先 `reopen`。
   */
  async function updateItem(id: number, patch: WatchItemPatch) {
    await invoke('watch_item_update', { id, patch })
    await load()
  }

  /** 删掉一个点（剩下自动重排顺序） */
  async function removeItem(id: number) {
    await invoke('watch_item_delete', { id })
    await load()
  }

  /** 把一个点挂到它升级出来的论点上（只关联，不改状态、不自动标已看） */
  async function linkItemThesis(id: number, thesisId: number) {
    await invoke('watch_item_link_thesis', { id, thesisId })
    await load()
  }

  return {
    notes,
    loading,
    error,
    load,
    create,
    update,
    close,
    reopen,
    linkThesis,
    remove,
    addItem,
    updateItem,
    removeItem,
    linkItemThesis,
  }
})

if (import.meta.hot) {
  import.meta.hot.accept(acceptHMRUpdate(useWatchStore, import.meta.hot))
}
