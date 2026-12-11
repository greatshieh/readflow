<template>
  <!--
    实体仪表盘（弹窗）：点实体后弹出的完整仪表盘。
    以实体为中心一屏聚合：综合舆情 + 财务快照 + 近期事件 + 多源交叉验证 + 关联文章。
    尺寸 2xl（820px，沿用此前「仪表盘偏小、适当放大」的定档），内容区内部滚动。
    数据来自既有后端命令（entity_sentiment / financial_data_list_by_entity /
    research_cross_reference / entity_articles / research_events_timeline），
    本组件只做并行聚合与结构化渲染，不引入任何新查询。
    入口：实体列表项 / 时间线分组头 / 关系图节点 经 `open-entity-dashboard` 事件，
    由 App.vue 调 uiStore.openEntityDashboard 打开本弹窗。
  -->
  <BaseModal :open="open" size="3xl" title="实体仪表盘" @close="onClose">
    <div class="dash-modal">
      <!-- 头部：标题 + 实体名/类型 + 关闭钮（关闭钮复用全局 .btn-icon） -->
      <header class="dash-modal-head">
        <div class="dash-head-titles">
          <h3 class="dash-head-title">实体仪表盘</h3>
          <span class="dash-head-name">{{ entityName }}</span>
          <span v-if="entityTypeLabel" class="dash-head-type">{{ entityTypeLabel }}</span>
        </div>
        <button class="btn btn-icon btn-quiet" @click="onClose" aria-label="关闭" title="关闭">
          <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5">
            <line x1="18" y1="6" x2="6" y2="18"></line>
            <line x1="6" y1="6" x2="18" y2="18"></line>
          </svg>
        </button>
      </header>

      <!-- 主体：加载态/错误态/五区内容，内部纵向滚动 -->
      <div class="dash-modal-body">
        <div v-if="loading" class="dash-state">加载中…</div>
        <div v-else-if="error" class="dash-state dash-error">{{ error }}</div>

        <div v-else class="dash">
          <!-- Hero 头：实体名大标题 + 类型徽标 -->
          <header class="tech-hero">
            <h3 class="tech-hero-title">{{ entityName }}</h3>
            <div class="tech-hero-chips">
              <span v-if="entityTypeLabel" class="badge">{{ entityTypeLabel }}</span>
              <span class="badge" :class="sentimentClass">{{ sentimentLabel }}</span>
              <!-- 归属关系：产品/子公司/人物显示上级，公司显示旗下清单。
                   两边都可点——"这东西是谁的"往往就是下一个要看的东西。 -->
              <span v-if="parentEntity" class="dash-rel">
                属于
                <button type="button" class="dash-rel-link" @click="openRelated(parentEntity.id)">
                  {{ parentEntity.name }}
                </button>
              </span>
              <span v-if="childrenEntities.length" class="dash-rel">
                旗下
                <button
                  v-for="child in childrenEntities"
                  :key="child.id"
                  type="button"
                  class="dash-rel-link"
                  @click="openRelated(child.id)"
                >
                  {{ child.name }}
                </button>
              </span>
              <!-- 关注入口放在 Hero 而不是埋在设置里：看到一家公司觉得"这个要盯着"，
                   是一秒钟的决定。放进覆盖页签要切页签、选标的、填表单，
                   等走完流程那股劲已经没了。

                   一步写入、默认「观察」档、理由与退出条件留空：
                   起点时间戳只能靠写入采集，等用户把表单填完再存，
                   记下的"开始关注"永远晚于真实起点。

                   已关注时**不渲染成按钮**：移出覆盖要删行（连带把"为什么盯"沉到
                   覆盖率史里），不该由 Hero 上一个顺手的位置触发；档位与退出条件
                   也在「覆盖」页签改。这里只表达状态，不给一个半真半假的开关。 -->
              <button
                v-if="coverageRow === null"
                type="button"
                class="dash-follow"
                :disabled="following"
                @click="follow"
              >
                {{ following ? '加入中…' : '加入关注' }}
              </button>
              <span v-else class="dash-follow on">
                已关注 · {{ tierLabel(coverageRow.tier) }}
              </span>
              <span v-if="coverageRow" class="dash-follow-meta">
                已盯 {{ coverageRow.daysTracked }} 天 · 起于
                {{ coverageRow.firstTrackedAt.slice(0, 10) }}
              </span>
            </div>
          </header>

          <!-- 关键指标四宫格：数据全部来自已加载的聚合结果，零新增查询 -->
          <div class="tech-kpi-grid">
            <div class="tech-kpi">
              <div class="tech-kpi-label">财务</div>
              <div class="tech-kpi-value">{{ financials.length }}<em>项</em></div>
            </div>
            <div class="tech-kpi">
              <div class="tech-kpi-label">事件</div>
              <div class="tech-kpi-value">{{ events.length }}</div>
            </div>
            <div class="tech-kpi">
              <div class="tech-kpi-label">来源验证</div>
              <div class="tech-kpi-value">{{ crossRefs.length }}</div>
            </div>
            <div class="tech-kpi">
              <div class="tech-kpi-label">关联文章</div>
              <div class="tech-kpi-value">{{ articles.length }}</div>
            </div>
          </div>

          <!-- 行情面板（外部数据源能力，突出显示） -->
          <section class="dash-card">
            <h4 class="dash-h">行情面板（外部数据源）</h4>
            <MarketPanel :entity-id="entityId" @toast="onPanelToast" />
          </section>

          <!-- 双列紧凑区：综合舆情 + 财务快照 -->
          <div class="dash-row">
            <section class="dash-card">
              <h4 class="dash-h">综合舆情</h4>
              <div class="dash-sentiment">
                <span class="badge" :class="sentimentClass">{{ sentimentLabel }}</span>
                <span class="dash-stat">
                  利好 {{ counts.positive }} · 利空 {{ counts.negative }} · 中性 {{ counts.neutral }}
                </span>
              </div>
            </section>

            <section class="dash-card">
              <h4 class="dash-h">财务快照</h4>
              <ul v-if="financials.length" class="dash-fin">
                <li v-for="f in financials" :key="f.id" class="fin-item">
                  <span class="fin-k">{{ metricLabel(f.metric_key) }}</span>
                  <span class="fin-v">{{ f.metric_value }}<em v-if="f.currency"> {{ f.currency }}</em></span>
                  <span v-if="f.period" class="fin-p">{{ f.period }}</span>
                </li>
              </ul>
              <p v-else class="dash-empty">暂无财务数据</p>
            </section>
          </div>

          <!-- 近期事件：按事件类型分组，组内按日期倒序（零新增查询，纯前端分组） -->
          <section class="dash-card">
            <h4 class="dash-h">近期事件</h4>
            <div v-if="groupedEvents.length" class="tech-groups">
              <section
                v-for="(grp, gi) in groupedEvents"
                :key="grp.type"
                class="tech-group"
              >
                <!-- 分组头：序号 chip + 类型名 + 计数徽标 -->
                <header class="tech-group-head">
                  <span class="tech-index">{{ pad2(gi + 1) }}</span>
                  <span class="tech-group-title">{{ grp.label }}</span>
                  <span class="tech-count">{{ grp.items.length }} 条</span>
                </header>

                <!-- 组内卡片流 -->
                <div class="tech-timeline">
                  <article
                    v-for="(ev, ei) in grp.items"
                    :key="ev.id"
                    class="tech-tl-item"
                  >
                    <div class="tech-card">
                      <span class="tech-card-num">{{ pad2(ei + 1) }}</span>
                      <div class="tech-card-body">
                        <h5 class="tech-card-title">{{ ev.fact }}</h5>
                        <div class="tech-meta">
                          <span
                            class="tech-meta-time"
                            :class="{ 'is-inferred': !ev.event_date }"
                            :title="ev.event_date ? undefined : '原文未写明事件发生日期，这里显示的是报道日期'"
                          >{{ ev.display_date || '日期未知' }}</span>
                          <span class="badge" :class="`type-${ev.event_type}`">
                            {{ typeLabel(ev.event_type) }}
                          </span>
                          <span class="badge" :class="sentClass(ev.sentiment ?? 'neutral')">
                            {{ sentLabel(ev.sentiment ?? 'neutral') }}
                          </span>
                          <span v-if="ev.entity_name" class="tech-meta-src">
                            {{ ev.entity_name }}
                          </span>
                        </div>
                        <p v-if="ev.evidence" class="tech-summary">{{ ev.evidence }}</p>
                        <!-- source 跳转：点则收缩弹窗并在主区域打开文章。
                             可点性看 article_title 是否为 null——那是 LEFT JOIN 没命中
                             的唯一信号（即文章已被保留策略清理）。不要用 article_link：
                             文章还在但来源没给外链时，它同样是空。 -->
                        <button
                          class="tech-link"
                          :disabled="!ev.article_title"
                          @click="openArticle(ev)"
                          :title="ev.article_title ? '在主区域打开来源文章' : '来源文章已被清理，无法跳转'"
                        >
                          查看原文
                          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75">
                            <line x1="7" y1="17" x2="17" y2="7"></line>
                            <polyline points="7 7 17 7 17 17"></polyline>
                          </svg>
                        </button>
                      </div>
                    </div>
                  </article>
                </div>
              </section>
            </div>
            <p v-else class="dash-empty">暂无相关事件</p>
          </section>

          <!-- 在跟的事：读到这个标的时最容易想起"我还在等它的什么"。
               入口必须在这一屏里——切到论点页签再找，是三步导航，
               而"顺手记一条"是一秒钟的决定。 -->
          <section class="dash-card">
            <div class="dash-card-head">
              <h4 class="dash-h">在跟的事（{{ watchNotes.length }}）</h4>
              <button
                class="btn btn-default btn-sm"
                type="button"
                @click="addingNote = !addingNote"
              >
                {{ addingNote ? '取消' : '+ 记一条' }}
              </button>
            </div>

            <div v-if="addingNote" class="dash-note-form">
              <textarea
                v-model="noteTitle"
                class="form-input form-textarea"
                rows="2"
                maxlength="200"
                placeholder="要跟踪什么？例：下季度看毛利率守不守得住"
                @keydown.ctrl.enter.prevent="submitNote"
                @keydown.meta.enter.prevent="submitNote"
              ></textarea>
              <div class="dash-note-form-row">
                <input
                  v-model="noteDue"
                  class="form-input"
                  type="date"
                  title="什么时候该看（可不填）"
                />
                <span v-if="noteError" class="dash-note-error">{{ noteError }}</span>
                <span class="dash-spacer"></span>
                <button
                  class="btn btn-primary btn-sm"
                  type="button"
                  :disabled="noteTitle.trim().length === 0 || savingNote"
                  @click="submitNote"
                >
                  {{ savingNote ? '保存中…' : '记下' }}
                </button>
              </div>
            </div>

            <ul v-if="watchNotes.length" class="dash-notes">
              <li v-for="n in watchNotes" :key="n.id" class="dash-note">
                <span class="dash-note-due" :class="noteDueClass(n)">{{ noteDueLabel(n) }}</span>
                <span v-if="formatDateUtc(n.createdAt)" class="dash-note-at">
                  记于 {{ formatDateUtc(n.createdAt) }}
                </span>
                <span class="dash-note-main">
                  <span class="dash-note-title">{{ n.title }}</span>
                  <span v-if="n.detail" class="dash-note-detail">{{ n.detail }}</span>
                  <!-- 点进度只报"还剩几个"：这张卡是速览，点的勾选与结论在「待跟」段里做。
                       不在这里渲染子列表——那会把仪表盘撑成第二个待跟页。 -->
                  <span v-if="n.items.length" class="dash-note-detail">
                    {{ pendingItems(n) > 0 ? `还剩 ${pendingItems(n)} 个点没看` : '点都看过了' }}
                  </span>
                </span>
                <button
                  class="btn btn-default btn-sm"
                  type="button"
                  :disabled="busyNoteId === n.id"
                  @click="closeNote(n)"
                >
                  跟完了
                </button>
              </li>
            </ul>
            <p v-else class="dash-empty">
              还没有要跟的事。读到"这事得等下季度才知道"的时候记一条，到那天它会进首页待办。
            </p>
          </section>

          <!-- 判断编年史：什么时候开始盯的、期间怎么变的、后来对了没有 -->
          <section class="dash-card">
            <TimelineCard ref="timelineRef" :entity-id="entityId" :active="open" />
          </section>

          <!-- 多源交叉验证 -->
          <section class="dash-card">
            <h4 class="dash-h">来源验证（{{ crossRefs.length }}）</h4>
            <div v-if="crossRefs.length" class="tech-grid">
              <div v-for="c in crossRefs" :key="c.event_id" class="tech-item">
                <div class="tech-meta">
                  <span class="tech-meta-src">{{ c.source_name ?? '未知来源' }}</span>
                  <span class="badge" :class="sentClass(c.sentiment)">{{ sentLabel(c.sentiment) }}</span>
                </div>
                <p class="tech-summary">{{ c.fact }}</p>
              </div>
            </div>
            <p v-else class="dash-empty">该实体暂无多源报道</p>
          </section>

          <!-- 关联文章 -->
          <section class="dash-card">
            <h4 class="dash-h">关联文章</h4>
            <div v-if="hasNameMatch" class="dash-reextract">
              <button
                class="btn btn-secondary btn-sm"
                :disabled="reextracting"
                @click="handleReextract"
              >
                {{ reextracting ? '抽取中...' : '重新抽取历史事件' }}
              </button>
              <span class="dash-reextract-hint">「名称匹配」文章尚未经 AI 抽取，点击补齐历史事件</span>
            </div>
            <div v-if="articles.length" class="tech-grid">
              <div v-for="a in articles" :key="a.id" class="tech-item">
                <div class="tech-meta">
                  <span v-if="a.match_type === 'name'" class="badge">名称匹配</span>
                  <!-- 可点性只看文章是否在库里：能出现在这个列表，说明它就是库里的行，
                       一定能打开。不要用 link 判定——本地资料与手动收录没有外链，
                       但同样需要能点开。 -->
                  <button
                    class="tech-link"
                    :disabled="a.id <= 0"
                    :title="a.id > 0 ? '在主区域打开这篇' : '文章标识异常，无法跳转'"
                    @click="openArticleById(a)"
                  >
                    {{ a.title }}
                  </button>
                </div>
              </div>
            </div>
            <p v-else class="dash-empty">暂无关联文章</p>
          </section>
        </div>
      </div>
    </div>

    <!-- 收缩态：右上角悬浮按钮（Teleport 到 body，避开面板 overflow 裁剪）
         v-if 额外要求 props.open：父组件真正关闭弹窗后（关闭钮/Esc）必须一并消失，
         否则会留下一个"召回已关闭仪表盘"的孤儿按钮。 -->
    <Teleport to="body">
      <button
        v-if="open && collapsed"
        class="tech-collapse-fab"
        @click="expand"
        title="返回实体仪表盘"
      >
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75">
          <polyline points="15 18 9 12 15 6"></polyline>
        </svg>
        <span>实体仪表盘</span>
        <span class="tech-fab-badge">{{ events.length }}</span>
      </button>
    </Teleport>
  </BaseModal>
</template>

<script setup lang="ts">
/**
 * 实体仪表盘（弹窗）
 *
 * # 职责
 * 以实体为中心聚合研究流水线的五类产物：情感倾向（综合舆情）、财务指标、
 * 近期事件、多源交叉验证、关联文章。数据全部来自既有后端命令，
 * 经 research store 的封装方法并行取回（这些封装此前在 store 里定义却未被任何
 * 组件调用，本组件是它们的首个正式消费者）。
 *
 * # 形态
 * 以弹窗（BaseModal，size=2xl 820px）呈现：点实体后弹出，展示完整仪表盘，
 * 不占用主屏、不隐藏订阅栏。区别于关系图的全屏视图（uiStore.mainView==='graph'）。
 *
 * # 打开方式
 * 由 `open-entity-dashboard` 事件经 App.vue 调 `uiStore.openEntityDashboard(id)`
 * 打开；本组件常驻挂载（BaseModal 受 `open` 控制显隐），故数据加载由
 * `watch(open ? entityId : null)` 驱动——打开或切换实体时重新聚合。
 *
 * # 数据聚合方式
 * 按当前 entityId 并行 Promise.allSettled 拉取五类数据；实体名/类型优先从
 * entitiesStore.entities 解析，为空时补拉一次。实体级情感取 entity_sentiment，
 * 事件级情感分布（利好/利空/中性计数）由近期事件列表本地统计，避免再发聚合查询。
 */
import { ref, watch, computed, nextTick, onMounted, onBeforeUnmount } from 'vue'
import BaseModal from './BaseModal.vue'
import MarketPanel from './MarketPanel.vue'
import TimelineCard from './coverage/TimelineCard.vue'
import { useResearchStore } from '@/stores/research'
import { useEntitiesStore } from '@/stores/entities'
import { useEventTypesStore } from '@/stores/eventTypes'
import { useToastStore } from '@/stores/toast'
import { useCoverageStore, type CoverageTier } from '@/stores/coverage'
import { useWatchStore, type WatchNote } from '@/stores/watch'
import { showPrompt } from '@/stores/modal'
import { entityTypeLabel as labelOf } from '@/utils/entityLabels'
import { metricLabel } from '@/utils/metricLabel'
import { formatDateUtc } from '@/utils/format'
import { navigateToArticle } from '@/utils/navigateToArticle'
import type { EventSentiment, FinancialData, CrossReferenceEntry, ArticlePreview, ResearchEventWithContext } from '@/types'

const props = defineProps<{
  /** 弹窗是否打开 */
  open: boolean
  /** 目标实体 ID（null = 未指定，打开即忽略） */
  entityId: number | null
}>()

const emit = defineEmits<{ (e: 'close'): void }>()

/** 全局轻提示：行情面板的检查结果等一次性反馈统一走这里 */
const toastStore = useToastStore()

/**
 * 行情面板上抛的提示
 *
 * 面板自己不做 Toast（保持"只渲染"的分工），由仪表盘决定展示位置。
 */
function onPanelToast(message: string) {
  toastStore.show(message)
}

/** 通知父组件关闭弹窗（Esc / 点遮罩 / 点关闭钮都走 BaseModal 的 @close） */
function onClose() {
  emit('close')
}

const researchStore = useResearchStore()
const entitiesStore = useEntitiesStore()
const eventTypesStore = useEventTypesStore()
const coverageStore = useCoverageStore()
const watchStore = useWatchStore()

/** 当前实体行（归属关系从这里读；列表未加载时为空） */
const currentEntity = computed(
  () => entitiesStore.entities.find(e => e.id === props.entityId) ?? null,
)

/** 上级公司（有归属时才有值） */
const parentEntity = computed(() => {
  const pid = currentEntity.value?.parent_id
  if (pid === null || pid === undefined) return null
  return entitiesStore.entities.find(e => e.id === pid) ?? null
})

/** 旗下实体（直接下级，按列表原顺序） */
const childrenEntities = computed(() =>
  props.entityId === null
    ? []
    : entitiesStore.entities.filter(e => e.parent_id === props.entityId),
)

/**
 * 在同一弹窗里切到另一个实体（上级 / 旗下）
 *
 * 走与外部入口相同的事件，而不是自己改 `uiStore.entityDashboardId`：
 * 弹窗的重新聚合由 `watch(open ? entityId : null)` 驱动，改 store 就够了；
 * 但入口保持单一，别处将来接入时不会漏掉"先打开再设 id"的语义。
 *
 * @param id - 目标实体 ID
 */
function openRelated(id: number) {
  if (id === props.entityId) return
  window.dispatchEvent(new CustomEvent('open-entity-dashboard', { detail: { entityId: id } }))
}

// 仪表盘打开时加载一次生效事件类型枚举，供事件区中文标签
watch(
  () => props.open,
  (isOpen) => {
    if (isOpen) void eventTypesStore.loadAll()
  },
  { immediate: true },
)

/** 实体名称（首屏兜底显示「实体 #id」） */
const entityName = ref('')
/** 实体类型中文标签 */
const entityTypeLabel = ref('')

/** 加载中 */
const loading = ref(false)
/** 加载失败信息（空串 = 成功） */
const error = ref('')

/** 实体级情感（综合舆情区展示） */
const sentiment = ref<EventSentiment | null>(null)
/** 财务指标列表 */
const financials = ref<FinancialData[]>([])
/** 近期事件列表（用于迷你时间线 + 情感分布统计） */
const events = ref<ResearchEventWithContext[]>([])
/** 多源交叉验证条目 */
const crossRefs = ref<CrossReferenceEntry[]>([])
/** 关联文章列表 */
const articles = ref<ArticlePreview[]>([])
/** 重新抽取（补历史事件）按钮 loading */
const reextracting = ref(false)
/** 是否存在"名称匹配"文章（尚未经过 AI 抽取，可触发补抽） */
const hasNameMatch = computed(() => articles.value.some((a) => a.match_type === 'name'))

/* ── 关注（覆盖）与在跟的事 ─────────────────────────────────────────────
   两块都放在仪表盘里，因为"看到这家公司的此刻"最容易想起"我还在等它什么"。
   但它们**各有自己的 store**：覆盖是台账，备忘录是待办，
   混在一个 store 里迟早会有人给备忘录加个"档位"字段。 */

/** 当前标的的覆盖行（null = 没加入覆盖） */
const coverageRow = computed(
  () => coverageStore.rows.find(r => r.entityId === props.entityId) ?? null,
)
/** 正在加入关注 */
const following = ref(false)

/** 档位中文名（与 CoveragePanel 同一套措辞，两处各写一份必然分叉） */
const TIER_LABELS: Record<CoverageTier, string> = {
  core: '核心',
  watch: '观察',
  exit: '本月退出',
}
function tierLabel(tier: CoverageTier): string {
  return TIER_LABELS[tier] ?? tier
}

/**
 * 一步加入关注
 *
 * 默认「观察」档、理由与退出条件留空：强制必填会让"加入"这一步变重，
 * 而"先加进来再想清楚"是正常的思考顺序。更要紧的是**起点时间戳只能靠写入采集**——
 * 等用户把表单填完再存，记下的"开始关注"永远晚于真实起点。
 */
async function follow() {
  if (props.entityId === null || following.value) return
  following.value = true
  try {
    await coverageStore.save({
      entity_id: props.entityId,
      tier: 'watch',
      reason: '',
      exit_condition: '',
      position_note: '',
    })
    toastStore.show('已加入关注（观察档）——档位与退出条件在「覆盖」页签补')
    // 编年史的"开始关注"那一行要立刻出现，否则用户会以为没生效
    await timelineRef.value?.reload()
  } catch (e) {
    toastStore.show(`加入失败：${e instanceof Error ? e.message : String(e)}`)
  } finally {
    following.value = false
  }
}

/** 这个标的下还在跟的备忘录 */
const watchNotes = computed(() => watchStore.notes.filter(n => n.status === 'open'))
/** 记一条表单 */
const addingNote = ref(false)
const noteTitle = ref('')
const noteDue = ref('')
const noteError = ref('')
const savingNote = ref(false)
/** 正在落幕的备忘录 ID */
const busyNoteId = ref(0)
/** 编年史卡片实例（加入关注 / 落幕后要重拉） */
const timelineRef = ref<InstanceType<typeof TimelineCard> | null>(null)

/** 到期文案：没写日期是"不定期"（合法状态，不能显示成逾期） */
function noteDueLabel(n: WatchNote): string {
  if (!n.dueAt) return '不定期'
  const d = n.overdueDays
  if (d === null) return n.dueAt
  if (d < 0) return `${n.dueAt.slice(5)} · 还有 ${-d} 天`
  if (d === 0) return '今天到期'
  return `逾期 ${d} 天`
}

function noteDueClass(n: WatchNote): string {
  const d = n.overdueDays
  if (d === null || d < 0) return 'is-normal'
  return d === 0 ? 'is-today' : 'is-overdue'
}

/** 还没看的点数（这张卡只报进度，点的勾选与结论在「待跟」段里做） */
function pendingItems(n: WatchNote): number {
  return n.items.filter((i) => i.resolvedAt === null).length
}

/** 记一条待跟（到期日可空：空着比编一个更诚实） */
async function submitNote() {
  if (props.entityId === null || noteTitle.value.trim().length === 0 || savingNote.value) return
  savingNote.value = true
  noteError.value = ''
  try {
    await watchStore.create({
      entity_id: props.entityId,
      title: noteTitle.value.trim(),
      detail: '',
      due_at: noteDue.value,
    })
    noteTitle.value = ''
    noteDue.value = ''
    addingNote.value = false
    toastStore.show('记下了，到那天会进首页待办')
    await timelineRef.value?.reload()
  } catch (e) {
    noteError.value = e instanceof Error ? e.message : String(e)
  } finally {
    savingNote.value = false
  }
}

/**
 * 跟完了
 *
 * 结论必填（后端会拒空的）："跟完了"和"忘了它"在半年后无法区分。
 */
async function closeNote(n: WatchNote) {
  const note = await showPrompt({
    title: '跟完了',
    message: `「${n.title.slice(0, 40)}${n.title.length > 40 ? '…' : ''}」\n跟出了什么？写一句结论（必填）：`,
  })
  if (!note?.trim()) return
  busyNoteId.value = n.id
  try {
    await watchStore.close({ id: n.id, status: 'done', resolved_note: note.trim() })
    await timelineRef.value?.reload()
  } catch (e) {
    toastStore.show(`落幕失败：${e instanceof Error ? e.message : String(e)}`)
  } finally {
    busyNoteId.value = 0
  }
}

/** 事件级情感分布计数（利好/利空/中性） */
const counts = computed(() => {
  const c = { positive: 0, negative: 0, neutral: 0 }
  for (const ev of events.value) {
    const s = (ev.sentiment ?? 'neutral') as keyof typeof c
    if (s in c) c[s] += 1
  }
  return c
})

/** 综合舆情徽标文案 */
const sentimentLabel = computed(() => {
  const s = sentiment.value?.sentiment
  if (s === 'positive') return '利好'
  if (s === 'negative') return '利空'
  if (s === 'neutral') return '中性'
  return '暂无舆情'
})

/** 综合舆情徽标样式类 */
const sentimentClass = computed(() => {
  const s = sentiment.value?.sentiment
  if (s === 'positive') return 'positive'
  if (s === 'negative') return 'negative'
  if (s === 'neutral') return 'neutral'
  return 'neutral'
})

/** 事件类型 → 中文标签（来自生效枚举：预设领域 ∪ 自定义类型） */
function typeLabel(t: string): string {
  return eventTypesStore.effectiveTypes.find((i) => i.value === t)?.label ?? t
}

/** 序号补零：分组序号与卡片序号统一两位（01 / 02），对齐科技风的数字锚点语汇 */
function pad2(n: number): string {
  return n < 10 ? `0${n}` : String(n)
}

/**
 * 近期事件按「事件类型」分组，组内按日期倒序
 *
 * # 为什么在前端分组
 * `events` 已是 `getEntityEvents` 拉回的完整列表（含 event_type / display_date），
 * 分组只是换个展示顺序，**不需要任何新增查询**——这与项目「零新增请求」的边界一致。
 *
 * # 排序规则
 * 组间：保持后端返回的顺序（即按该类型的最新事件聚在一起，语义稳定，
 * 不做二次排序以免与用户对"主要类型"的直觉错位）；组内：`display_date` 倒序。
 *
 * # 日期解析
 * `display_date` 形如 `YYYY-MM-DD`（后端已把缺事件日的行回退到报道日）。
 * 用字符串比较即可——该格式字典序与时间序一致，无需 `new Date()`（避免时区把日期偏移一天）。
 */
const groupedEvents = computed(() => {
  const map = new Map<string, ResearchEventWithContext[]>()
  for (const ev of events.value) {
    const key = ev.event_type || 'other'
    const list = map.get(key)
    if (list) list.push(ev)
    else map.set(key, [ev])
  }
  return Array.from(map.entries()).map(([type, items]) => ({
    type,
    label: typeLabel(type),
    items: items
      .slice()
      .sort((a, b) => (b.display_date || '').localeCompare(a.display_date || ''))
  }))
})

/** 是否处于收缩态（弹窗已隐藏但状态保留，由右上角悬浮按钮召回） */
const collapsed = ref(false)

/** 展开（从收缩态恢复弹窗）。nextTick 等 DOM 回来后再聚焦，键盘用户不错位。 */
async function expand() {
  collapsed.value = false
  await nextTick()
}

/**
 * 打开某条事件的来源文章：收缩弹窗 + 在主区域正文区打开 + 高亮订阅与列表
 *
 * # 交互契约（需求：source 跳转但不关闭仪表盘）
 * 1. 先收缩（`collapsed=true`）——弹窗只是隐藏，组件不销毁，
 *    数据与滚动位置原样保留，用户可随时用右上角按钮召回；
 * 2. 交给 `utils/navigateToArticle`：切订阅源 → 打开文章 → 等条目出现 →
 *    滚动并高亮该条目（研究工作台与命令面板走的是同一条路径）；
 * 3. 真正关闭仍只走关闭钮或 Esc（收缩态下 BaseModal 已出栈、
 *    它自身的 Esc 失效，故由本组件的 keydown 监听接管，见 `onKeydown`）。
 *
 * # 为什么传 articleId 而不是链接
 * `ResearchEvent` 自带 `article_id`（事件与来源文章的关联键），
 * 直接用 id 让订阅栏能精确定位所属源、用列表能精确定位条目；
 * 若传链接则订阅源无从得知，"高亮对应订阅"这条需求就无法满足。
 */
function openArticle(ev: ResearchEventWithContext) {
  // article_title 为 null ⟺ 文章行已被清理（LEFT JOIN 没命中）。
  // 不用 article_link 判定：它为空可能只是来源没给外链，文章本身还在。
  if (!ev.article_title) return
  collapsed.value = true
  void navigateToArticle(ev.article_id)
}

/**
 * 打开关联文章区的一条文章（同 `openArticle` 的跳转契约，只是入参形态不同）
 *
 * 关联文章走的是 `ArticlePreview`（含文章 id 与原文链接，但**不含 feed_id**——
 * 后端 `list_articles_by_entity` 只回预览字段）。因此这里只传文章 id：
 * 订阅源由 `navigateToArticle` 取详情后依据文章自身的 `feed_id` 切换，
 * 避免为一次跳转在预览结构上新增字段（预览结构是后端 SQL 定死的）。
 */
function openArticleById(a: ArticlePreview) {
  // 用 id 判定，不用 link：跳转本来就只依赖 id（见上面的注释），
  // 用 link 会把「库里没有外链的文章」误判成「打不开」
  if (a.id <= 0) return
  collapsed.value = true
  void navigateToArticle(a.id)
}

/** 情感 → 中文标签 */
const SENTIMENT_LABELS: Record<string, string> = {
  positive: '利好',
  negative: '利空',
  neutral: '中性'
}
function sentLabel(s: string): string {
  return SENTIMENT_LABELS[s] ?? s
}
function sentClass(s: string): string {
  return `sentiment-${s === 'positive' || s === 'negative' || s === 'neutral' ? s : 'neutral'}`
}


/**
 * 按当前 entityId 并行聚合五类数据
 *
 * 实体名/类型优先从 `entitiesStore.entities` 解析（研究工作台打开时已由外壳加载）；
 * 若为空（如从主屏关系图入口打开）则先补拉一次实体列表再解析，保证头部信息不缺失。
 */
async function load() {
  if (props.entityId == null) return
  const id = props.entityId
  loading.value = true
  error.value = ''
  // 重置上一次的数据，避免新实体看到旧实体的残留
  sentiment.value = null
  financials.value = []
  events.value = []
  crossRefs.value = []
  articles.value = []

  // 解析实体名/类型（必要时补拉实体列表）
  if (entitiesStore.entities.length === 0) {
    try {
      await entitiesStore.loadEntities()
    } catch {
      /* 解析失败仅是头部信息缺失，不阻断主数据加载 */
    }
  }
  const ent = entitiesStore.entities.find((e) => e.id === id)
  entityName.value = ent?.name ?? `实体 #${id}`
  entityTypeLabel.value = ent ? labelOf(ent.entity_type) : ''

  // 并行拉取七类数据；任一类失败只置该类的空值，不拖垮整体（交集价值不因单点失败归零）。
  // 覆盖与备忘录是另外两套数据：它们失败只影响各自那一块（Hero 的关注按钮 /
  // 「在跟的事」卡片），不该让整个仪表盘进错误态——那两块空着时用户仍然能看事件与文章。
  // 覆盖清单已在内存里就不重拉：它是全量清单，仪表盘只读其中一行。
  const [sent, fins, refs, arts, evs, , notes] = await Promise.allSettled([
    researchStore.getEntitySentiment(id),
    researchStore.getFinancialDataByEntity(id),
    researchStore.getCrossReference(id, 0),
    researchStore.getEntityArticles(id),
    researchStore.getEntityEvents(id, 90),
    coverageStore.rows.length === 0 ? coverageStore.load() : Promise.resolve(),
    watchStore.load(id),
  ])

  if (notes.status === 'rejected') console.error('加载待跟备忘录失败:', notes.reason)
  // 切实体时把记一条的表单收起：留着上一个标的的半截输入只会误提交
  addingNote.value = false
  noteTitle.value = ''
  noteDue.value = ''
  noteError.value = ''

  if (sent.status === 'fulfilled') sentiment.value = sent.value
  else console.error('加载实体舆情失败:', sent.reason)

  if (fins.status === 'fulfilled') financials.value = fins.value
  else console.error('加载财务数据失败:', fins.reason)

  if (refs.status === 'fulfilled') crossRefs.value = refs.value
  else console.error('加载交叉验证失败:', refs.reason)

  if (arts.status === 'fulfilled') articles.value = arts.value
  else console.error('加载关联文章失败:', arts.reason)

  if (evs.status === 'fulfilled') events.value = evs.value
  else console.error('加载近期事件失败:', evs.reason)

  loading.value = false
}

/**
 * 为当前实体重抽历史事件（补齐既往未识别的 AI 事件）
 *
 * 仅当存在"名称匹配"文章时可用：这些文章已被 `list_articles_by_entity` 零成本关联，
 * 但尚无 AI 事件。点击后逐篇补抽，完成后重新聚合（文章关联 / 近期事件都会刷新）。
 */
async function handleReextract() {
  if (reextracting.value || props.entityId == null) return
  reextracting.value = true
  try {
    await researchStore.reextractEntity(props.entityId)
    // 补抽完成后重新聚合五类数据（文章关联 / 近期事件都会刷新）
    await load()
  } catch (e) {
    console.error('重新抽取历史事件失败:', e)
  } finally {
    reextracting.value = false
  }
}

// 弹窗常驻挂载：打开或切换实体时重新聚合五类数据；关闭态（open=false）不触发加载。
// 用 `open ? entityId : null` 作为依赖，确保只在"打开且有实体"时聚合，避免关闭瞬间空跑。
watch(
  () => (props.open ? props.entityId : null),
  (id) => {
    if (id != null) void load()
  },
  { immediate: true }
)

/**
 * 父组件真正关闭弹窗时清掉收缩态
 *
 * 若不复位，`collapsed` 会残留为 true，下次打开弹窗时 BaseModal 直接可见
 * （`:class="{show: open}"` 只看 open），但悬浮按钮的 `v-if="open && collapsed"`
 * 也会同时成立——于是弹窗和"召回按钮"一起出现，状态错乱。
 */
watch(
  () => props.open,
  (isOpen) => {
    if (!isOpen) collapsed.value = false
  }
)

/**
 * 收缩态下的 Esc = 彻底关闭仪表盘
 *
 * # 为什么需要自己监听
 * 收缩态下 BaseModal 已因 `open=false` 出栈，它的 Esc 监听随之失效（`dialogStack`
 * 里也不再登记本弹窗），用户按 Esc 不会有任何反应——但需求明确"关闭只走关闭钮或
 * Esc"，所以这里补一个仅在「打开且已收缩」时生效的监听，把 Esc 解释为关闭。
 *
 * # 为什么不与 BaseModal 抢
 * 展开态下 BaseModal 自己处理 Esc（会先走 dialogStack 判定与全局确认框让路逻辑）；
 * 本监听在展开态直接 return，两者不会同时响应。
 */
function onKeydown(e: KeyboardEvent) {
  if (e.key !== 'Escape') return
  if (!props.open || !collapsed.value) return
  onClose()
}

onMounted(() => window.addEventListener('keydown', onKeydown))
onBeforeUnmount(() => window.removeEventListener('keydown', onKeydown))
</script>

<style scoped>
/* 弹窗内容宿主：占满 BaseModal 面板（flex 纵向），min-height:0 让内部滚动区能收缩 */
.dash-modal {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  width: 100%;
}

/* 头部：标题 + 实体名/类型 在左，关闭钮推到最右；不随内容滚动 */
.dash-modal-head {
  flex-shrink: 0;
  display: flex;
  align-items: baseline;
  gap: var(--sp-2);
  padding: var(--sp-2) var(--sp-5);
  padding-right: var(--sp-2);
  border-bottom: 1px solid var(--border);
  background: var(--surface);
}
.dash-head-titles {
  display: flex;
  align-items: baseline;
  gap: var(--sp-2);
  min-width: 0;
}
.dash-head-title {
  margin: 0;
  /* 弹窗标题角色。原先它与 .dash-head-name 同为 14/600 —— 层级比 1.000，
     标题只是"排在上面的一行字"，这是整个弹窗体系最典型的层级缺失。 */
  font-size: var(--fs-modal-title);
  font-weight: 600;
  line-height: var(--lh-modal-title);
  color: var(--text-primary);
}
.dash-head-name {
  /* 实体名降为区块标题：与"仪表盘"这级标题分开，而不是靠同为 600 硬撑 */
  font-size: var(--fs-modal-section);
  font-weight: 600;
  line-height: var(--lh-modal-section);
  color: var(--text-primary);
}
.dash-head-type {
  font-size: var(--fs-sm);
  color: var(--text-tertiary);
}
/* 关闭钮贴右：头部整体 flex 已把标题组推到左，这里用 margin-left:auto 顶到最右 */
.dash-modal-head .btn-icon {
  margin-left: auto;
}

/* 滚动区：五区内容在此纵向滚动；面板 max-height:86vh 由 BaseModal 约束，
   本区 flex:1 + overflow 让长内容在弹窗内滚动而非撑破面板 */
.dash-modal-body {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding: var(--sp-4) var(--sp-5);
}

/* 内容居中容器：整屏太宽时把文本收窄到舒适阅读宽度，但不挤占图表/事件区 */
.dash {
  max-width: 100%;
  margin: 0 auto;
  display: flex;
  flex-direction: column;
  gap: var(--sp-4);
}

.dash-state {
  text-align: center;
  padding: var(--sp-10) 0;
  color: var(--text-tertiary);
  font-size: var(--fs-base);
}
.dash-error {
  color: var(--danger-text);
}
/* 分区卡片化：每区包成浅色卡片，整体从「设置页列表」变「仪表盘」 */
.dash-card {
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: var(--r-lg);
  padding: var(--sp-3) var(--sp-4);
  display: flex;
  flex-direction: column;
  gap: var(--sp-2);
}

/* 顶部关键指标概览带：5 块指标自适应排布，窄屏自动换行 */

/* 双列紧凑区：综合舆情 + 财务快照 并排；窄屏自动塌成单列 */
.dash-row {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(260px, 1fr));
  gap: var(--sp-4);
}
.dash-h {
  margin: 0;
  /* 区块标题：原先 13px 只比正文（13）同号，靠 600 撑不出层级 */
  font-size: var(--fs-modal-section);
  font-weight: 600;
  line-height: var(--lh-modal-section);
  color: var(--text-primary);
  padding-bottom: var(--sp-05);
  border-bottom: 1px solid var(--border);
}
.dash-empty {
  margin: 0;
  font-size: var(--fs-modal-body);
  line-height: var(--lh-modal-body);
  color: var(--text-tertiary);
}
.dash-sentiment {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
}
.badge {
  font-size: var(--fs-modal-meta);
  line-height: var(--lh-modal-meta);
  font-weight: 600;
  padding: var(--sp-025) var(--sp-15);
  border-radius: var(--r-sm);
  color: var(--tone-fg);
}
.badge.positive { background: var(--entity-product); }
.badge.negative { background: var(--entity-regulatory); }
.badge.neutral { background: var(--entity-other); }
/* Hero 徽标行：类型 / 舆情 / 归属。原先这行没定义样式，三个 span 会挨着排成一片；
   加 flex + wrap 后，归属里"旗下"可能有多个名字，窄窗自动换行而不是被裁掉。 */
.tech-hero-chips {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: var(--sp-1);
}
/* 归属：文字用三级、名字用主色文字链（不是按钮——它是"跳到另一张页"，样式同 .source-link） */
.dash-rel {
  display: inline-flex;
  align-items: center;
  flex-wrap: wrap;
  gap: var(--sp-05);
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
}
.dash-rel-link {
  border: none;
  background: var(--primary-tint);
  color: var(--primary-text);
  font-family: inherit;
  font-size: var(--fs-modal-meta);
  padding: 0 var(--sp-1);
  border-radius: var(--r-sm);
  cursor: pointer;
}
.dash-rel-link:hover {
  text-decoration: underline;
}
.dash-rel-link:focus-visible {
  outline: 2px solid var(--primary);
  outline-offset: 1px;
}
.dash-stat {
  font-size: var(--fs-modal-body);
  line-height: var(--lh-modal-body);
  color: var(--text-secondary);
}

/* 财务快照 */
.dash-fin {
  margin: 0;
  padding: 0;
  list-style: none;
  display: flex;
  flex-direction: column;
  gap: var(--sp-05);
}
.fin-item {
  display: flex;
  align-items: baseline;
  gap: var(--sp-1);
}
.fin-k {
  font-size: var(--fs-modal-meta);
  line-height: var(--lh-modal-meta);
  color: var(--text-tertiary);
  min-width: 100px;
  flex-shrink: 0;
}
.fin-v {
  /* 键值对里的"值"：不是强调，不必 500 */
  font-size: var(--fs-modal-body);
  color: var(--text-primary);
  font-weight: 400;
}
.fin-v em {
  font-style: normal;
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
}
.fin-p {
  font-size: var(--fs-modal-meta);
  line-height: var(--lh-modal-meta);
  color: var(--text-tertiary);
  margin-left: auto;
}

/* 近期事件 */
.type-product { color: var(--tone-fg); background: var(--entity-product); }
.type-executive { color: var(--tone-fg); background: var(--entity-executive); }
.type-ma { color: var(--tone-fg); background: var(--entity-ma); }
.type-regulatory { color: var(--tone-fg); background: var(--entity-regulatory); }
.type-strategy { color: var(--tone-fg); background: var(--entity-strategy); }
.type-competition { color: var(--tone-fg); background: var(--entity-competition); }
.type-industry_signal { color: var(--tone-fg); background: var(--entity-industry_signal); }

/* 多源交叉验证 */

/* 关联文章 */

/* 文章项：链接 + 标签同行，标签不挤压链接 */

/* 名称匹配标签：区分「AI 已归类」与「仅文本命中」两类关联文章 */

/* 重新抽取历史事件操作条 */
.dash-reextract {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: var(--sp-2);
  margin-bottom: var(--sp-2);
  padding: var(--sp-2);
  background: var(--fill);
  border-radius: var(--r-md);
}
.dash-reextract-hint {
  font-size: var(--fs-modal-label);
  line-height: var(--lh-modal-meta);
  color: var(--text-tertiary);
}

/* ── 关注入口（Hero 行内）──
   已关注态是静态徽标而不是按钮：移出覆盖要删行，不该由 Hero 上一个顺手的位置触发。 */
.dash-follow {
  border: 1px solid var(--border);
  background: var(--surface);
  color: var(--text-secondary);
  font-family: inherit;
  font-size: var(--fs-modal-meta);
  padding: var(--sp-025) var(--sp-15);
  border-radius: var(--r-sm);
  cursor: pointer;
  white-space: nowrap;
}
.dash-follow:hover:not(:disabled) {
  border-color: var(--primary);
  color: var(--primary);
}
.dash-follow:disabled {
  opacity: 0.6;
  cursor: default;
}
.dash-follow.on {
  cursor: default;
  border-color: transparent;
  background: color-mix(in srgb, var(--primary) 14%, transparent);
  color: var(--primary-text);
}
.dash-follow-meta {
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

/* ── 在跟的事 ── */
.dash-card-head {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
}
.dash-card-head .dash-h {
  flex: 1 1 auto;
  min-width: 0;
}
.dash-spacer {
  flex: 1 1 auto;
  min-width: 0;
}
.dash-note-form {
  display: flex;
  flex-direction: column;
  gap: var(--sp-2);
  padding: var(--sp-2);
  background: var(--fill);
  border-radius: var(--r-md);
}
.dash-note-form-row {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
}
.dash-note-form-row .form-input {
  width: 160px;
  flex-shrink: 0;
}
.dash-note-error {
  font-size: var(--fs-modal-meta);
  color: var(--danger-text);
}
.dash-notes {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: var(--sp-1);
}
.dash-note {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  padding: var(--sp-1) 0;
  border-top: 1px solid var(--border);
}
.dash-note:first-child {
  border-top: none;
}
/* 到期三档：逾期警示、今天到期次之、其余中性。颜色是扫读时的第一信号 */
.dash-note-due {
  flex-shrink: 0;
  padding: var(--sp-025) var(--sp-1);
  border-radius: var(--r-sm);
  font-size: var(--fs-modal-meta);
  white-space: nowrap;
  font-variant-numeric: tabular-nums;
}
.dash-note-due.is-normal {
  background: var(--hover-bg);
  color: var(--text-tertiary);
}
.dash-note-due.is-today {
  background: color-mix(in srgb, var(--primary) 16%, transparent);
  color: var(--primary-text);
}
.dash-note-due.is-overdue {
  background: color-mix(in srgb, var(--warning) 16%, transparent);
  color: var(--warning-text);
}
/* 记录时间：与「待跟」页同一措辞与色调（中性、无底色），
   同一件事在两处写法不同会被读成两个字段。 */
.dash-note-at {
  flex-shrink: 0;
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
  white-space: nowrap;
  font-variant-numeric: tabular-nums;
}
.dash-note-main {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 1px;
}
.dash-note-title {
  font-size: var(--fs-modal-label);
  line-height: var(--lh-modal-label);
  color: var(--text-primary);
  white-space: pre-wrap;
}
.dash-note-detail {
  font-size: var(--fs-modal-meta);
  line-height: var(--lh-modal-meta);
  color: var(--text-tertiary);
  white-space: pre-wrap;
}
</style>
