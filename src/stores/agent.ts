/**
 * 研究助手抽屉的状态（Pinia）
 *
 * # 职责
 * 管理"向 Agent 提一个问题"的问答记录与在途状态。真正的自主循环在 Rust 侧
 * （`src-tauri/src/agent/runner.rs`），本 store 只做三件事：发问、存结果、暴露
 * 停止原因给界面。
 *
 * # 为什么不接流式
 * 后端目前是整轮返回：循环中间回合要完整的 `tool_calls` 与 usage，流式只会
 * 增加拼接复杂度；而最终答案那一步的逐字体验属于后续优化。所以这里只有
 * `busy`（在跑）与 `report`（跑完）两种状态，不伪造"逐字生成"的假进度——
 * 假进度会让用户以为界面卡住时模型还在写。
 *
 * # 为什么不做"停止"按钮
 * 循环内没有取消检查点，`invoke` 一旦发出就会跑完全程（最长 150 秒硬上限）。
 * 做一个点了没用的停止按钮，比没有按钮更糟：用户会以为请求被省下了。
 *
 * # 为什么只在内存
 * 与文章追问同一口径：问答是私有草稿，不落库。真正需要留痕的是 trace
 * （`agent_traces` / `agent_trace_steps` 两张表），那是诊断用的，不是内容。
 */

import { acceptHMRUpdate, defineStore } from 'pinia'
import { ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { useUiStore } from './ui'
import { useArticlesStore } from './articles'
import { useSettingsStore } from './settings'

/** 后端 `agent::RunReport` 的前端镜像（Rust 侧 camelCase 序列化） */
export interface AgentReport {
  /** 本次运行的 trace 标识，可在 agent_traces 表里定位 */
  traceId: string
  /** 最终答案；未完整作答时是部分结论 */
  answer: string
  steps: number
  totalTokens: number
  /** 停止原因：answered / max_steps / budget / wall_clock / no_progress */
  stopReason: string
  complete: boolean
  /** 墙钟耗时（毫秒） */
  elapsedMs: number
  /** 答案里的来源标记是否由后端补的（模型自己没标）。
   *  兜底保证「交付物可回溯」，但也顺手盖住了模型"越来越不标来源"的回归，
   *  所以界面要显式提示，不能让用户以为末尾那行是模型写的 */
  citationsAdded: boolean
  /** 答案里在本次查阅记录中找不到出处的数字处数（0 = 全部有据可查）。
   *  与 citationsAdded 是两层：前者管"有没有标来源"，本字段管"数字对不对得上" */
  unverifiedCount: number
}

export interface AgentTurn {
  question: string
  /** 答案正文；失败时是错误信息 */
  answer: string
  /** 完整运行报告；失败时为 null */
  report: AgentReport | null
  /** 是否为失败的一轮（渲染时用错误样式） */
  error?: boolean
}

/** 一次运行记录的概要（后端 `agent::history::TraceSummary`） */
export interface TraceSummary {
  traceId: string
  /** running / answered / stopped / failed */
  status: string
  question: string
  steps: number
  totalTokens: number
  /** 失败原因；正常为空串 */
  error: string
  /** 开始时间（ISO 8601，UTC） */
  startedAt: string
  /** 结束时间；仍在跑时为 null */
  finishedAt: string | null
  /** 墙钟毫秒；仍在跑时为 null */
  durationMs: number | null
}

/** 一步工具调用（后端 `agent::history::TraceStep`） */
export interface TraceStep {
  step: number
  tool: string
  args: string
  ok: boolean
  /** 失败分类；成功为空串 */
  errorKind: string
  durationMs: number
  promptTokens: number
  completionTokens: number
}

export interface TraceDetail {
  summary: TraceSummary
  steps: TraceStep[]
}

/** 一条可撤销的本地文件/命令动作（后端 `agent::local_tools::LocalAction`） */
export interface LocalAction {
  id: number
  traceId: string
  tool: string
  action: string
  targetPath: string | null
  backupPath: string | null
  command: string | null
  detail: string | null
  createdAt: string
  undoneAt: string | null
}

/** 一条待确认提案（后端 `agent::proposal::ProposalRow`） */
export interface ProposalRow {
  id: number
  /** 来源于哪次运行，空串表示不在循环里产生 */
  traceId: string
  /** thesis / evidence / coverage / thesis_patch */
  kind: string
  /** 标的 ID（仅 thesis / coverage 有） */
  entityId: number | null
  /** 标的名称；join 出来的，空串表示未关联实体 */
  entityName: string
  /** 业务入参原文：四种 kind 结构不同，卡片按 kind 分支渲染 */
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  payload: Record<string, any>
  /** 为什么提这条 */
  rationale: string
  /** 创建时间（ISO 8601，UTC） */
  createdAt: string
}

/** 一次确认 / 拒绝的结果（后端 `agent::proposal::Decision`） */
export interface ProposalDecision {
  /** 是否真的执行了业务写入；拒绝、重复点击、已过期都是 false */
  applied: boolean
  targetId: number | null
  message: string
}

/** 已安装的外部 Skill（后端 `agent::skills::SkillMeta`） */
export interface AgentSkillMeta {
  name: string
  description: string
  version: string
  permissions: string
  enabled: boolean
  contractOk: boolean
  path: string
}

export function proposalKindLabel(kind: string): string {
  switch (kind) {
    case 'thesis':
      return '新建论点'
    case 'evidence':
      return '补证据'
    case 'coverage':
      return '纳入覆盖'
    case 'thesis_patch':
      return '调整论点'
    case 'event_fix':
      return '修正事件'
    case 'entity_alias':
      return '补别名'
    case 'topic':
      return '新建主题'
    case 'install_skill':
      return '安装 Skill'
    case 'import_mcp':
      return '导入 MCP 服务'
    default:
      return kind
  }
}

/** 证据立场的中文说明：反驳单独一色，避免混在"补证据"里被整体通过 */
export function stanceLabel(stance: string): string {
  switch (stance) {
    case 'support':
      return '支持'
    case 'oppose':
      return '反驳'
    case 'mixed':
      return '部分支持'
    default:
      return stance
  }
}

export function traceStatusLabel(status: string): string {
  switch (status) {
    case 'running':
      return '进行中'
    case 'answered':
      return '已完成'
    case 'stopped':
      return '被上限截断'
    case 'failed':
      return '失败'
    default:
      return status
  }
}

/** 工具失败分类的中文说明 */
export function errorKindLabel(kind: string): string {
  switch (kind) {
    case 'bad_args':
      return '参数有误'
    case 'not_found':
      return '查无此项'
    case 'upstream_down':
      return '上游不可用'
    case 'forbidden':
      return '需确认'
    case 'internal':
      return '内部错误'
    default:
      return kind
  }
}

/** 停止原因的中文说明：给用户看"为什么只答了一半" */
export function stopReasonLabel(reason: string): string {
  switch (reason) {
    case 'answered':
      return '已完成'
    case 'max_steps':
      return '达到步数上限'
    case 'budget':
      return '达到 token 预算'
    case 'wall_clock':
      return '超时'
    case 'no_progress':
      return '检索无新进展，已提前收尾'
    default:
      return reason
  }
}

export const useAgentStore = defineStore('agent', () => {
  /**
   * 抽屉是否打开
   *
   * 放在 store 而不是 App.vue 的局部 ref：入口有两处（标题栏按钮、命令面板），
   * Esc 关闭的判定又在 App.vue 的全局键盘处理里。三处各持一份状态必然不同步，
   * 而这份状态只描述"界面现在长什么样"，没有持久化价值，因此只在内存。
   */
  const open = ref(false)

  /** 问答记录（内存，应用关闭即丢失） */
  const turns = ref<AgentTurn[]>([])

  const busy = ref(false)

  /** 最近一次失败的提示（下一轮提问时清空） */
  const error = ref('')

  /**
   * 当前展示哪一面：问答 / 轨迹 / 待确认
   *
   * 放在 store 而不是组件局部：答案元信息里那行 trace 也能跳到轨迹，
   * 两处入口改同一份状态。切走再切回不重置，符合"我刚才在看哪"的预期。
   */
  const view = ref<'chat' | 'trace' | 'proposal'>('chat')

  /** 批量审核：逐条独立 CAS，允许部分成功；高风险提案后端强制排除 */
  async function decideBatch(ids: number[], accept: boolean): Promise<void> {
    if (!ids.length || busy.value) return
    busy.value = true
    try {
      await invoke('agent_proposal_decide_batch', { ids, accept })
    } finally {
      busy.value = false
      void loadProposals()
    }
  }

  /** 一键清除会话记忆（只删状态卡，不碰业务台账；TTL 30 天自动过期） */
  async function clearSessionMemory(): Promise<void> {
    await invoke('agent_state_card_clear', { sessionKey: null })
    decisionNote.value = '已清除会话状态卡。问答记录与台账数据不受影响。'
  }

  /** 最近的运行记录（按时间倒序，最多 30 条） */
  const traces = ref<TraceSummary[]>([])

  const tracesLoading = ref(false)

  /** 轨迹列表加载失败的提示 */
  const tracesError = ref('')

  /** 当前展开的运行详情；null = 都收起 */
  const detail = ref<TraceDetail | null>(null)

  const detailLoading = ref(false)

  /** 详情加载失败的提示 */
  const detailError = ref('')

  /**
   * 待确认提案
   *
   * 只存 pending 的：采纳 / 拒绝后立刻从这份列表移除，而不是改本地状态。
   * 后端 `list_pending` 只返回 pending，前端若保留已处理项，两份"待确认"迟早会打架。
   */
  const proposals = ref<ProposalRow[]>([])

  const proposalsLoading = ref(false)

  /** 提案列表加载失败的提示 */
  const proposalsError = ref('')

  /** 正在处理的提案 ID；0 = 无在途操作 */
  const decidingId = ref(0)

  /** 上一次采纳 / 拒绝的结果提示（成功后展示一次，下次操作覆盖） */
  const decisionNote = ref('')

  /** 自动采集当前工作上下文（scope）：用户可关，关掉后原文不外发额外上下文 */
  function collectScope(): string | null {
    const settings = useSettingsStore()
    if (settings.getSetting('agent_scope_enabled') === '0') return null
    const ui = useUiStore()
    const articles = useArticlesStore()
    const parts = [`当前视图：${ui.mainView}`]
    const current = articles.selectedArticle
    if (current) {
      parts.push(`当前查看文章：文章#${current.id}「${current.title}」`)
    }
    return parts.join('；')
  }

  async function ask(text: string, skill?: string): Promise<void> {
    const question = text.trim()
    // 在途时拒绝新提问：后端一次只跑一个循环，并发只会让两边都在烧 token
    if (!question || busy.value) return

    error.value = ''
    busy.value = true
    try {
      const report = await invoke<AgentReport>('agent_ask', {
        question,
        // 显式传 null 而不是省略字段：Tauri 对 Option 参数的缺失与 null 处理不同，
        // 省略会落到 "missing required key" 上
        providerId: null,
        scope: collectScope(),
        skill: skill || null
      })
      turns.value.push({
        question: skill ? `/${skill} ${question}` : question,
        answer: report.answer,
        report
      })
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e)
      error.value = msg
      // 失败也留在记录里：用户要能看见自己问了什么，并据此改写问题重试
      turns.value.push({ question, answer: msg, report: null, error: true })
    } finally {
      busy.value = false
      // 一轮问答可能刚产生提案。不刷新的话，用户根本不知道"待确认"里有东西，
      // 提案就成了散落在聊天里无人处理的消息（这是提案制最大的失效模式）。
      void loadProposals()
      void loadLocalActions()
    }
  }

  /** 最近本地文件/命令操作，供一键撤销 */
  const localActions = ref<LocalAction[]>([])
  const localActionError = ref('')

  async function loadLocalActions(): Promise<void> {
    try {
      localActions.value = await invoke<LocalAction[]>('agent_local_actions_list', { limit: 30 })
      localActionError.value = ''
    } catch (e) {
      localActionError.value = e instanceof Error ? e.message : String(e)
    }
  }

  async function undoLocalAction(id: number): Promise<void> {
    if (busy.value) return
    busy.value = true
    try {
      await invoke<string>('agent_local_undo', { id })
      localActionError.value = ''
      await loadLocalActions()
    } catch (e) {
      localActionError.value = e instanceof Error ? e.message : String(e)
    } finally {
      busy.value = false
    }
  }

  /**
   * 打开抽屉
   *
   * 不清记录：用户合上再打开，"刚才问过什么"应当还在。
   */
  /** 已启用 Skill 列表：供输入框输入 `/` 时直接选取 */
  const skills = ref<AgentSkillMeta[]>([])

  async function loadSkills(): Promise<void> {
    try {
      const all = await invoke<AgentSkillMeta[]>('agent_skills_list')
      skills.value = all.filter((s) => s.enabled && s.contractOk)
    } catch {
      skills.value = []
    }
  }

  function openDrawer(): void {
    open.value = true
    void loadSkills()
    void loadLocalActions()
  }

  /**
   * 待填入输入框的问题（外部触发时使用）
   *
   * 为什么不让调用方直接写组件里的 textarea：面板可能还没挂载（抽屉从未打开过），
   * 组件局部变量在那时根本不存在。放在 store 里，面板挂载 / 显示时再取走。
   * 取走后必须清空，否则下次打开又会把旧问题灌回输入框。
   */
  const pendingQuestion = ref('')

  /**
   * 带预填问题打开抽屉
   *
   * 供「事件行右键 → 让 Agent 改这条」使用：用户不必先描述上下文，
   * 事件 id、实体、类型已经拼进问题里，模型少猜一轮。
   */
  function openWithDraft(text: string): void {
    pendingQuestion.value = text
    view.value = 'chat'
    open.value = true
    void loadSkills()
  }

  /** 关闭抽屉（在途请求不中断，结果仍会写入 turns） */
  function closeDrawer(): void {
    open.value = false
  }

  function toggleDrawer(): void {
    open.value = !open.value
  }

  /**
   * 清空全部问答记录
   *
   * 不清 trace：那是诊断数据，跟"界面上的草稿"不是一回事。
   */
  function clear(): void {
    turns.value = []
    error.value = ''
  }

  /**
   * 切换展示面
   *
   *          必须立刻可见——缓存住反而会让用户以为没记录）
   */
  function setView(next: 'chat' | 'trace' | 'proposal'): void {
    view.value = next
    if (next === 'trace') void loadTraces()
    if (next === 'proposal') void loadProposals()
  }

  /**
   * 拉取待确认提案
   *
   * 顺带刷新数量：后端在读路径上清理超过 14 天的 pending（`expire_stale`），
   * 所以这个调用本身也是"打开面板即整理收件箱"。
   */
  async function loadProposals(): Promise<void> {
    proposalsLoading.value = true
    proposalsError.value = ''
    try {
      proposals.value = await invoke<ProposalRow[]>('agent_proposals_list', { limit: 50 })
    } catch (e) {
      proposalsError.value = e instanceof Error ? e.message : String(e)
    } finally {
      proposalsLoading.value = false
    }
  }

  /**
   * 采纳 / 拒绝一条提案
   *
   * 采纳时后端才真去调业务命令落库；拒绝只改状态。两种情况下这条都应从待确认
   * 列表移除（已不是 pending）——只有抛错时保留，因为后端已把状态退回 pending，
   * 用户重试即可。
   */
  async function decideProposal(id: number, accept: boolean): Promise<void> {
    if (decidingId.value) return
    decidingId.value = id
    proposalsError.value = ''
    try {
      const res = await invoke<ProposalDecision>('agent_proposal_decide', { id, accept })
      proposals.value = proposals.value.filter((p) => p.id !== id)
      decisionNote.value = res.message
    } catch (e) {
      proposalsError.value = e instanceof Error ? e.message : String(e)
    } finally {
      decidingId.value = 0
    }
  }

  /**
   * 打开待确认面
   *
   * 问答底部那条「有 N 条待确认」的入口调这里：它既要切面，也要拉数据。
   */
  function openProposals(): void {
    setView('proposal')
  }

  async function loadTraces(): Promise<void> {
    tracesLoading.value = true
    tracesError.value = ''
    try {
      traces.value = await invoke<TraceSummary[]>('agent_trace_list', { limit: 30 })
    } catch (e) {
      tracesError.value = e instanceof Error ? e.message : String(e)
    } finally {
      tracesLoading.value = false
    }
  }

  async function openTrace(traceId: string): Promise<void> {
    if (detail.value?.summary.traceId === traceId) {
      detail.value = null
      detailError.value = ''
      return
    }
    detailLoading.value = true
    detailError.value = ''
    try {
      detail.value = await invoke<TraceDetail>('agent_trace_detail', { traceId })
    } catch (e) {
      detail.value = null
      detailError.value = e instanceof Error ? e.message : String(e)
    } finally {
      detailLoading.value = false
    }
  }

  function showTrace(traceId: string): void {
    view.value = 'trace'
    void (async () => {
      await loadTraces()
      await openTrace(traceId)
    })()
  }

  return {
    open,
    turns,
    busy,
    error,
    view,
    traces,
    tracesLoading,
    tracesError,
    detail,
    detailLoading,
    detailError,
    proposals,
    proposalsLoading,
    proposalsError,
    decidingId,
    decisionNote,
    ask,
    clear,
    openDrawer,
    closeDrawer,
    toggleDrawer,
    pendingQuestion,
    openWithDraft,
    setView,
    loadTraces,
    openTrace,
    showTrace,
    loadProposals,
    decideProposal,
    openProposals,
    decideBatch,
    clearSessionMemory,
    skills,
    loadSkills,
    localActions,
    localActionError,
    loadLocalActions,
    undoLocalAction
  }
})

// 开发期热更新：用新定义重建 Pinia 实例（理由同 articleChat.ts）
if (import.meta.hot) {
  import.meta.hot.accept(acceptHMRUpdate(useAgentStore, import.meta.hot))
}
