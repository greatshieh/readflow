/**
 * 论点台账 Store（Pinia）
 *
 * # 职责
 * 承载「我的判断」这一层的前端状态：论点列表、当前打开的论点详情、
 * 新建/更新/删除、证据挂接与摘除。
 *
 * # 为什么单独一个 store 而不是塞进 research.ts
 * `research.ts` 承载的是系统产出（事件/报告/实体），本 store 承载的是
 * 人的判断。两者生命周期完全不同：事件随文章增长、自动过期；
 * 论点一旦建立就应该长期存在，且"最近动过"决定列表顺序。
 *
 * # 边界
 * 不做任何语义判断——"这条证据支持还是反驳"由用户在界面上选，
 * store 只负责把它送到后端。让前端替用户猜立场，等于把确认偏误搬个地方。
 */

import { acceptHMRUpdate, defineStore } from 'pinia'
import { computed, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { useEntitiesStore } from './entities'

export type ThesisStatus = 'active' | 'confirmed' | 'refuted' | 'archived'

/**
 * 置信度档位的人话
 *
 * 光给 5 个刻度没有语义：用户不知道该填几分，也不知道 3 分意味着什么。
 * 放在 store 而不是组件里：立论表单与「备忘录升级成判断」表单都要用它，
 * 两处各写一份，措辞迟早分叉。
 */
export const CONFIDENCE_HINT: Record<number, string> = {
  1: '只是直觉',
  2: '有零星信号',
  3: '有依据，但可能错',
  4: '把握较大',
  5: '很确定',
}

type EvidenceKind = 'event' | 'highlight' | 'article'

/** 证据立场：支持 / 反驳 / 存疑 */
export type EvidenceStance = 'support' | 'oppose' | 'mixed'

/**
 * 证据性质：这句话是谁说的
 *
 * 空串 = 未判定，是合法状态而不是"最低档"——与来源档同一口径。
 * 不让 AI 自动判：这条语义的全部价值在于可信，判错一次就污染了。
 */
export type EvidenceClaimKind = 'company_claim' | 'third_party' | 'inference' | ''

/** 性质的中文名（详情页与挂载处共用，避免两处各写一份） */
export const CLAIM_KIND_LABEL: Record<EvidenceClaimKind, string> = {
  company_claim: '公司自己说的',
  third_party: '独立第三方',
  inference: '我自己推的',
  '': '未判定',
}

/** 性质选项（顺序 = 从"最该打折"到"最该信"） */
export const CLAIM_KIND_OPTIONS: Array<{ value: EvidenceClaimKind; label: string }> = [
  { value: '', label: '未判定' },
  { value: 'company_claim', label: '公司自己说的' },
  { value: 'third_party', label: '独立第三方' },
  { value: 'inference', label: '我自己推的' },
]

/** 论点（与后端 `Thesis` 一一对应，字段名必须一致） */
interface Thesis {
  id: number
  statement: string
  entityId: number
  entityName: string
  status: ThesisStatus
  confidence: number
  supportCount: number
  opposeCount: number
  mixedCount: number
  createdAt: string
  updatedAt: string
}

export interface Evidence {
  id: number
  kind: EvidenceKind
  refId: number
  stance: EvidenceStance
  /** 性质：空串 = 未判定 */
  claimKind: EvidenceClaimKind
  note: string
  snapshotText: string
  snapshotAt: string
  createdAt: string
  /** 可跳转的源文章 ID（源被删后为 null） */
  articleId: number | null
  articleTitle: string
}

export interface Revision {
  id: number
  field: 'confidence' | 'status' | 'statement'
  fromValue: string
  toValue: string
  reason: string
  createdAt: string
}

export interface ThesisDetail {
  thesis: Thesis
  evidence: Evidence[]
  revisions: Revision[]
}

/**
 * 一条判断的证据来水构成（与 Rust `Divergence` 对齐）
 *
 * 侧别分开计数是刻意的：3 家支持 + 1 家反对不能被说成"4 家互证"。
 */
export interface Divergence {
  thesisId: number
  supportSources: number
  opposeSources: number
  sources: string[]
  /** 没有来源记录的证据条数（TASK-00 之前挂的老证据） */
  unrecorded: number
}

interface NewThesisInput {
  statement: string
  entityId: number
  confidence?: number
}

/** 更新论点的入参（只传要改的字段） */
interface ThesisPatchInput {
  statement?: string
  status?: ThesisStatus
  confidence?: number
  reason?: string
}

interface NewEvidenceInput {
  thesisId: number
  kind: EvidenceKind
  refId: number
  stance: EvidenceStance
  /**
   * 性质：不给 = 这次没提（重新挂载时后端保持原值），
   * 给空串 = 明确清成未判定。两者不能混为一谈。
   */
  claimKind?: EvidenceClaimKind
  note?: string
}

/** 状态的中文名与色调（列表徽标与详情页共用，避免两处不一致） */
export const STATUS_META: Record<ThesisStatus, { label: string; tone: string }> = {
  active: { label: '观察中', tone: 'active' },
  confirmed: { label: '已验证', tone: 'ok' },
  refuted: { label: '已推翻', tone: 'bad' },
  archived: { label: '已归档', tone: 'muted' },
}

export const KIND_LABEL: Record<EvidenceKind, string> = {
  event: '研究事件',
  highlight: '高亮',
  article: '文章',
}

export const useThesesStore = defineStore('theses', () => {
  const entities = useEntitiesStore()

  /** 列表（默认不含归档） */
  const list = ref<Thesis[]>([])
  /** 列表筛选：状态 */
  const filterStatus = ref<ThesisStatus | 'all' | 'activeOnly'>('activeOnly')
  /** 列表筛选：实体（null = 全部） */
  const filterEntityId = ref<number | null>(null)
  const loading = ref(false)
  /** 当前打开的论点详情（null = 停在列表） */
  const detail = ref<ThesisDetail | null>(null)
  const detailLoading = ref(false)
  /** 最近一次错误（供界面提示） */
  const error = ref('')

  /**
   * 按论点 ID 缓存的分歧度（来源构成）
   *
   * 缓存而不是每次进详情都取：对比两条判断的证据强度是常见动作，
   * 来回切换时不该各等一次往返。键是论点 ID，删除/新增证据后重取覆盖。
   */
  const divergenceById = ref<Record<number, Divergence>>({})

  /** 顶层统计：用于列表页头部"3 个论点需要跟进"这类提示 */
  const stats = computed(() => {
    const all = list.value
    return {
      total: all.length,
      active: all.filter((t) => t.status === 'active').length,
      /** 有反驳证据的论点数量——这是"该看一下了"的最强信号 */
      challenged: all.filter((t) => t.opposeCount > 0 && t.status === 'active').length,
    }
  })

  /**
   * 拉取论点列表
   *
   * `filterStatus` 为 `'activeOnly'` 时传 `null`（后端默认隐藏归档）。
   */
  async function loadList() {
    loading.value = true
    error.value = ''
    try {
      const status =
        filterStatus.value === 'activeOnly' || filterStatus.value === 'all'
          ? null
          : filterStatus.value
      list.value = await invoke<Thesis[]>('thesis_list', {
        status,
        entityId: filterEntityId.value,
      })
      // `all` 需要归档也出现，后端 None 会隐藏归档 → 再补一次显式查询
      if (filterStatus.value === 'all') {
        list.value = await invoke<Thesis[]>('thesis_list', { status: 'all', entityId: filterEntityId.value })
      }
    } catch (e) {
      error.value = e instanceof Error ? e.message : String(e)
      list.value = []
    } finally {
      loading.value = false
    }
  }

  async function openThesis(id: number) {
    detailLoading.value = true
    error.value = ''
    try {
      detail.value = await invoke<ThesisDetail>('thesis_get', { id })
    } catch (e) {
      error.value = e instanceof Error ? e.message : String(e)
      detail.value = null
    } finally {
      detailLoading.value = false
    }
  }

  function closeThesis() {
    detail.value = null
  }

  /**
   * 重新加载当前打开的详情（增删证据、改状态后调用）
   *
   * 详情与列表是一体的：改完必须两边都刷新，否则列表里的计数会停在旧值，
   * 用户会以为"我刚挂的证据没生效"。
   */
  async function refreshCurrent() {
    const id = detail.value?.thesis.id
    if (id != null) {
      await openThesis(id)
      // 证据变了，来源构成跟着变。放在这里而不是让组件各自记得重取：
      // addEvidence / removeEvidence / update 全都汇到本函数，
      // 漏一处就是"加了证据但顶部那行还写着 1 家"
      await loadDivergence(id)
    }
    await loadList()
  }

  async function create(input: NewThesisInput): Promise<number> {
    // 后端按 entity_id 查标的，前端传 entityId（Tauri 会自动映射驼峰 → 下划线）
    const id = await invoke<number>('thesis_create', {
      input: {
        statement: input.statement,
        entity_id: input.entityId,
        confidence: input.confidence ?? 3,
      },
    })
    await loadList()
    // 实体列表的"论点计数"由后端 join 得到，这里无需刷新实体本身
    void entities
    return id
  }

  async function update(id: number, patch: ThesisPatchInput) {
    await invoke<void>('thesis_update', {
      id,
      patch: {
        statement: patch.statement,
        status: patch.status,
        confidence: patch.confidence,
        reason: patch.reason,
      },
    })
    await refreshCurrent()
  }

  /**
   * 把一条论点组装成一页 markdown（「组装」预览的取数）
   *
   * # 为什么不在前端拼
   * 章节顺序、引用写法、日期截断是内容格式，不是渲染。拼接在同族的
   * `coverage::dossier` 里也在 Rust——搬一份到前端，同一套格式就会两头各长一个，
   * 改一处漏一处，两个出口的产出物迟早互相不认识。
   * 前端只做两件事：把原文交给 `renderMarkdown` 显示、把原文写进剪贴板。
   */
  async function composeMarkdown(id: number): Promise<string> {
    return invoke<string>('thesis_compose', { id })
  }

  async function remove(id: number) {
    await invoke<void>('thesis_delete', { id })
    if (detail.value?.thesis.id === id) detail.value = null
    await loadList()
  }

  /**
   * 挂一条证据
   *
   * 同一来源重复挂载时后端会就地改立场（用户改主意是正常行为）。
   *
   * `claim_kind` 只在调用方明确给了值时才发：后端靠"有没有这个键"区分
   * 「这次没提，保持原值」与「明确清成未判定」。发 `undefined` 会被 JSON 丢掉，
   * 正好是"没提"；发空串才是清空。
   */
  async function addEvidence(input: NewEvidenceInput) {
    await invoke<number>('thesis_add_evidence', {
      input: {
        thesis_id: input.thesisId,
        kind: input.kind,
        ref_id: input.refId,
        stance: input.stance,
        claim_kind: input.claimKind,
        note: input.note ?? '',
      },
    })
    await refreshCurrent()
  }

  async function removeEvidence(evidenceId: number) {
    await invoke<void>('thesis_remove_evidence', { evidenceId })
    await refreshCurrent()
  }

  /**
   * 只改一条证据的性质
   *
   * 不走 `addEvidence`：那条路要重新读源，而源可能已被保留策略清理，
   * 那时重新挂载会直接报错——改一个标记不该依赖源还在。
   */
  async function setClaimKind(evidenceId: number, claimKind: EvidenceClaimKind) {
    await invoke<void>('thesis_evidence_claim_kind', { evidenceId, claimKind })
    await refreshCurrent()
  }

  /**
   * 反查：某条来源被挂到了哪些论点
   *
   * 阅读文章时用来显示"这条我评过没有"，避免重复挂载。
   */
  async function evidenceOf(kind: EvidenceKind, refId: number) {
    return invoke<Array<[number, EvidenceStance]>>('thesis_evidence_of', { kind, refId })
  }

  /**
   * 一条判断的证据来水构成（按来源名去重）
   *
   * # 为什么按论点 ID 缓存成 map
   * 这个数只在详情页顶部显示一行，但详情页打开、加证据、摘证据都会变。
   * 缓存成 map 而不是单个值，是为了切回上一条判断时不用重新请求——
   * 那是最常见的动作（对比两条判断的证据强度）。
   */
  async function loadDivergence(thesisId: number): Promise<Divergence | null> {
    try {
      const d = await invoke<Divergence>('thesis_divergence', { thesisId })
      divergenceById.value = { ...divergenceById.value, [thesisId]: d }
      return d
    } catch (e) {
      // 统计失败是"少一行信息"，不是错误：不写 error、不弹 toast，
      // 否则用户会在详情页看到一个与自己的动作无关的红字
      console.error('统计来源分歧失败:', e)
      return null
    }
  }

  return {
    list,
    filterStatus,
    filterEntityId,
    loading,
    detail,
    detailLoading,
    error,
    stats,
    loadList,
    openThesis,
    closeThesis,
    refreshCurrent,
    create,
    update,
    composeMarkdown,
    remove,
    addEvidence,
    removeEvidence,
    setClaimKind,
    evidenceOf,
    divergenceById,
    loadDivergence,
  }
})

// 开发期热更新：用新定义重建 Pinia 实例。
// 少了这段，Vite 热更新只重跑本模块，而 pinia 缓存里仍是旧实例的 action 集合，
// 于是新组件调用本轮新增的方法会拿到 undefined，TypeError 被事件处理器吞掉，
// 界面表现是「点了没反应」；生产构建不会进入本分支。
if (import.meta.hot) {
  import.meta.hot.accept(acceptHMRUpdate(useThesesStore, import.meta.hot))
}
