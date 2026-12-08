/**
 * 本机资料 → 研究时间线
 *
 * 笔记与 PDF 不是「源」，标题、正文、发布时间都不在 `articles` 里。把它们纳入
 * 时间线的做法是物化出一篇**影子文章**，让抽取、入库、主题归属、报告、Agent 检索
 * 全都不必知道来源是 RSS 还是一个本地文件。
 *
 * 这一层只负责把四个动作串起来：查状态、纳入 / 解绑、分段抽取预览、确认入库。
 * 判断逻辑全在后端——前端多做一层判断，两边就会有一天不一致。
 */
import { defineStore } from 'pinia'
import { ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'

/** 一篇本机资料纳入时间线后的状态 */
export interface LocalStatus {
  /** 影子文章 id */
  articleId: number
  /** 'note' | 'document' */
  kind: string
  /** 源文件标识（笔记为相对路径，文档为 id 字符串） */
  refKey: string
  syncedAt: string
  /** 源文件内容与纳入时不一致（仅单项查询会真的比对文件） */
  stale: boolean
  /** 这篇影子文章下已入库的事件数 */
  eventCount: number
}

/** 预览里的一条事件 */
export interface PreviewEvent {
  /** 从 1 起，用于显示序号 */
  index: number
  canonicalName: string
  aliases: string[]
  eventType: string
  eventDate: string
  fact: string
  evidence: string
  sentiment: string
  /** 页码标签（「第 12–15 页」或「第 3/8 段」） */
  pages: string
  /** 这一条合并掉了几条重复 */
  merged: number
}

/** 一次分段抽取的总览 */
export interface LocalPreview {
  token: string
  articleId: number
  title: string
  totalPages: number
  matchedPages: number
  /** 是否有真实页边界；false 表示源文档没有页信息，按固定窗口切 */
  pageBounded: boolean
  windows: number
  droppedSegments: number
  failedWindows: number
  rawEvents: number
  mergedDuplicates: number
  events: PreviewEvent[]
  emptyWindows: string[]
}

export const useLocalStore = defineStore('local', () => {
  const busy = ref(false)
  const error = ref('')

  function wrap<T>(fn: () => Promise<T>): Promise<T> {
    busy.value = true
    error.value = ''
    return fn()
      .catch((e) => {
        error.value = e instanceof Error ? e.message : String(e)
        throw e
      })
      .finally(() => {
        busy.value = false
      })
  }

  /** 查一篇资料当前是否已纳入（未纳入返回 null） */
  function status(kind: string, refKey: string): Promise<LocalStatus | null> {
    const cmd = kind === 'note' ? 'local_note_status' : 'local_document_status'
    return invoke<LocalStatus | null>(cmd, kind === 'note' ? { rel: refKey } : { docId: Number(refKey) })
  }

  /** 纳入时间线（幂等：重复纳入返回既有映射） */
  function ingest(kind: string, refKey: string): Promise<LocalStatus> {
    const cmd = kind === 'note' ? 'local_note_ingest' : 'local_document_ingest'
    return invoke<LocalStatus>(cmd, kind === 'note' ? { rel: refKey } : { docId: Number(refKey) })
  }

  /** 解绑：删影子文章与其事件，不影响源文件 */
  function detach(kind: string, refKey: string): Promise<void> {
    const cmd = kind === 'note' ? 'local_note_detach' : 'local_document_detach'
    return invoke<void>(cmd, kind === 'note' ? { rel: refKey } : { docId: Number(refKey) })
  }

  /**
   * 分段抽取（只读，不写库）
   *
   * 会发起 N 次模型调用，N 与文档长度有关、上限 40。长文档必须走这条路径：
   * 整篇抽取只看前 8000 字，一本 500 页的招股书等于只读了封面。
   */
  function preview(kind: string, refKey: string, providerId?: string): Promise<LocalPreview> {
    return invoke<LocalPreview>('local_preview', {
      kind,
      refKey,
      providerId: providerId ?? null,
    })
  }

  /** 把预览里保留的事件写进时间线，返回实际写入条数 */
  function commit(token: string, keep: number[], providerId?: string): Promise<number> {
    return invoke<number>('local_commit', {
      token,
      keep,
      providerId: providerId ?? null,
    })
  }

  return { busy, error, wrap, status, ingest, detach, preview, commit }
})
