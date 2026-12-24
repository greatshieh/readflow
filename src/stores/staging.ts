/**
 * 抽取审核包 Store
 *
 * # 职责
 * 后台批量抽取命中的高风险事件先进 `extract_staging`，人看过再入库。
 * 本 store 只做三件事：列待审、批准、拒绝，以及给工作台提供角标数。
 *
 * # 设计意图
 * - 判定全在后端（`research/staging.rs`）：前端不做任何风险判断，
 *   只把后端给的 `riskKind` / `riskDetail` 原样显示出来。
 * - 处置后就地从列表里移除，不整页重拉：整页重拉会让列表跳回顶部，
 *   用户正在逐条看时会被打断。
 *
 * # Tauri invoke 参数约定
 * 前端传参一律 camelCase，Rust 端以 snake_case 接收，Tauri 自动转换。
 */

import { defineStore } from 'pinia'
import { ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'

/** 待审事件本体（后端 `ExtractedEvent`，字段为 snake_case，未做 camelCase 转换） */
export interface StagedEvent {
  canonical_name: string
  aliases: string[]
  entity_type: string
  event_type: string
  event_date: string
  fact: string
  evidence: string
  sentiment?: string | null
  sentiment_confidence?: number | null
  financial_metrics?: [string, string][] | null
  financial_period?: string | null
}

/** 一条待审事件（后端 `StagedItem`，字段为 camelCase） */
export interface StagedItem {
  id: number
  articleId: number
  articleTitle: string
  articleLink: string
  batchKey: string
  riskKind: string
  riskDetail: string
  status: string
  model: string
  createdAt: string
  event: StagedEvent
}

/** 风险类别 → 给人看的说法（图标与措辞只在界面这一处定义） */
export const RISK_LABELS: Record<string, string> = {
  new_entity: '新标的',
  covered_entity: '在盯的标的',
  strong_sentiment: '强情感',
  metric_no_period: '缺期间的指标'
}

export const useStagingStore = defineStore('staging', () => {
  const items = ref<StagedItem[]>([])
  const loading = ref(false)
  const error = ref('')
  /** 正在处置中（批准 / 拒绝请求在飞） */
  const busy = ref(false)
  /** 待审条数（工作台角标用；与 `items.length` 分开是因为角标要在面板没打开时也有值） */
  const pendingCount = ref(0)

  async function load(): Promise<void> {
    loading.value = true
    error.value = ''
    try {
      items.value = await invoke<StagedItem[]>('staging_list', { status: 'pending', limit: 200 })
      pendingCount.value = items.value.length
    } catch (e) {
      // 失败必须能与"确实没有待审"区分开：只吞成空数组会被渲染成"没有待审事件"
      items.value = []
      error.value = e instanceof Error ? e.message : String(e)
    } finally {
      loading.value = false
    }
  }

  /** 只刷角标数（进工作台时用，不拉全量） */
  async function loadCount(): Promise<void> {
    try {
      pendingCount.value = await invoke<number>('staging_pending_count')
    } catch {
      // 角标失败不影响主流程：它只是提示，不是数据
    }
  }

  /**
   * 批准若干条
   *
   * 处置后就地移除已处置的条目，不整页重拉——用户正在逐条看时列表跳回顶部会被打断。
   * 角标按移除条数递减。
   */
  async function accept(ids: number[], providerId?: string): Promise<number> {
    if (ids.length === 0) return 0
    busy.value = true
    try {
      const n = await invoke<number>('staging_accept', { ids, providerId: providerId ?? null })
      removeIds(ids)
      return n
    } finally {
      busy.value = false
    }
  }

  async function reject(ids: number[]): Promise<number> {
    if (ids.length === 0) return 0
    busy.value = true
    try {
      const n = await invoke<number>('staging_reject', { ids })
      removeIds(ids)
      return n
    } finally {
      busy.value = false
    }
  }

  function removeIds(ids: number[]): void {
    const gone = new Set(ids)
    const before = items.value.length
    items.value = items.value.filter((i) => !gone.has(i.id))
    pendingCount.value = Math.max(0, pendingCount.value - (before - items.value.length))
  }

  return { items, loading, error, busy, pendingCount, load, loadCount, accept, reject }
})
