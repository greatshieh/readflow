/**
 * 主题层 Store（Pinia）
 *
 * # 职责
 * 承载「跨实体的研究对象」这一层的前端状态：主题列表、新建/改名/归档，
 * 以及（6.3 起）主题详情与文章归属的读写。
 *
 * # 为什么主题不能由实体兼任
 * 实体的颗粒是**具体对象**（宁德时代、英伟达），主题的颗粒是**问题**
 * （固态电池、低空经济、关税落地）。一个主题横跨 N 个实体，一个实体也同时
 * 属于 N 个主题；把它们压成一层，要么在实体名里写复合词（"固态电池-宁德时代"），
 * 要么每次看主题都得人肉把几个实体的事件拼起来。
 *
 * # 边界
 * 不替用户判断某篇文章该归哪个主题。AI 归属由抽取链路在入库时写入
 * （`source='ai'`），本 store 只负责读、以及把手动勾选原样送到后端——
 * 后端有意让"手动"与"AI"两批归属共存，手动清空不会误伤 AI 归属。
 */

import { acceptHMRUpdate, defineStore } from 'pinia'
import { computed, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import type { ResearchEventWithContext } from '@/types'

/** 主题行（与后端 `TopicRow` 一致，字段名必须对齐） */
export interface Topic {
  id: number
  name: string
  /** 一句话边界：哪些算、哪些不算 */
  definition: string
  industryId: number | null
  industryName: string | null
  status: 'active' | 'archived'
  articleCount: number
  eventCount30d: number
  createdAt: string
  updatedAt: string
}

/** 主题详情里的论点摘要 */
export interface TopicThesisBrief {
  id: number
  statement: string
  status: string
  confidence: number
  updatedAt: string
}

/** 主题详情里的一条文章 */
export interface TopicArticleBrief {
  id: number
  title: string
  link: string
  /** 自填来源优先、订阅源名兜底 */
  sourceName: string
  publishedAt: string
  /** ai / manual：这条归属是模型标的还是自己勾的 */
  source: 'ai' | 'manual'
}

/** 主题详情：近 N 天事件 + 关联论点 + 文章列表 */
export interface TopicDigest {
  topic: Topic
  /** 事件沿用时间线的行类型（Rust 侧没有 camelCase 转换，字段是 snake_case） */
  events: ResearchEventWithContext[]
  theses: TopicThesisBrief[]
  articles: TopicArticleBrief[]
}

export const useTopicsStore = defineStore('topics', () => {
  /** 主题列表（默认不含归档） */
  const topics = ref<Topic[]>([])

  const loading = ref(false)
  const error = ref<string | null>(null)

  /** 当前是否带出已归档主题（界面上的"显示归档"开关） */
  const includeArchived = ref(false)

  /** 活跃主题（归档的可能还要看，但下拉只该出现活的） */
  const activeTopics = computed(() => topics.value.filter((t) => t.status === 'active'))

  /**
   * 拉取主题列表
   *
   * @param withArchived - 是否带出已归档；不传则沿用当前开关状态
   */
  async function load(withArchived?: boolean) {
    if (withArchived !== undefined) includeArchived.value = withArchived
    loading.value = true
    error.value = null
    try {
      topics.value = await invoke<Topic[]>('topics_list', {
        includeArchived: includeArchived.value,
      })
    } catch (e) {
      error.value = e instanceof Error ? e.message : String(e)
    } finally {
      loading.value = false
    }
  }

  /**
   * 新建主题
   *
   * @returns 新主题 id；失败抛错（错误文案已是人话，调用方可直接展示）
   */
  async function create(name: string, definition: string, industryId: number | null) {
    const id = await invoke<number>('topics_create', { name, definition, industryId })
    await load()
    return id
  }

  /** 修改名称 / 定义 / 归属行业（改名不重建，归属跟着走） */
  async function update(id: number, name: string, definition: string, industryId: number | null) {
    await invoke('topics_update', { id, name, definition, industryId })
    await load()
  }

  /** 归档 / 恢复 */
  async function setStatus(id: number, status: 'active' | 'archived') {
    await invoke('topics_set_status', { id, status })
    await load()
  }

  /** 删除（后端在仍有文章归属时会拒绝，理由文案可直接展示） */
  async function remove(id: number) {
    await invoke('topics_delete', { id })
    await load()
  }

  /** 读某篇文章已归属的主题 id */
  async function topicsOfArticle(articleId: number) {
    return await invoke<number[]>('article_topics_get', { articleId })
  }

  /** 设置某篇文章的手动归属（整体替换，AI 归属不动） */
  async function setManual(articleId: number, topicIds: number[]) {
    await invoke('article_topics_set_manual', { articleId, topicIds })
  }

  /** 主题详情：近 `days` 天事件 + 关联论点（days=0 表示全部） */
  async function digest(id: number, days = 30) {
    return await invoke<TopicDigest>('topic_digest', { id, days })
  }

  return {
    topics,
    activeTopics,
    loading,
    error,
    includeArchived,
    load,
    create,
    update,
    setStatus,
    remove,
    topicsOfArticle,
    setManual,
    digest,
  }
})

if (import.meta.hot) {
  import.meta.hot.accept(acceptHMRUpdate(useTopicsStore, import.meta.hot))
}
