<template>
  <!-- ═══ Tab：实体管理 ═══
       只做一件事：系统要盯谁（增删 / 启停 / 重评分 / 告警规则）。
       「覆盖」曾是本页签内的第二个视图，已拆成平级页签——两个任务是不同的心智
       （这里是**配置**，覆盖是**台账/决策记录**），理由见 `ResearchWorkbench` 页签条注释。 -->
  <div class="m-body" ref="bodyRef">
    <!-- 实体列表：按归属展开成树（公司行 → 旗下产品/子公司/人物缩进一级）。
         顺序仍是后端给的 id 升序，树只是把它重排成"谁属于谁"，
         不引入第二套排序规则（否则同一份数据在别处看起来是另一个顺序）。 -->
    <div class="entity-list" v-if="entitiesStore.entities.length > 0" :class="{ 'is-selecting': selectMode }">
      <div
        v-for="row in orderedEntities"
        :key="row.entity.id"
        class="entity-item"
        :class="{ 'is-disabled': !row.entity.enabled, 'is-child': row.depth > 0, 'is-focus': focusRowId === row.entity.id, 'is-selected': selectedIds.has(row.entity.id) }"
        :data-entity-id="row.entity.id"
        :style="row.depth > 0 ? { paddingLeft: `calc(var(--sp-3) + ${row.depth * 14}px)` } : undefined"
        @contextmenu.prevent="onEntityContextMenu(row.entity, $event)"
      >
        <!-- 批量模式下的勾选框：插在信息区之前，行内操作按钮同时隐藏
             （见下方 v-if），整行的语义从"看仪表盘"变成"勾选" -->
        <SelectionBox
          v-if="selectMode"
          :checked="selectedIds.has(row.entity.id)"
          :label="`选择 ${row.entity.name}`"
          @change="toggleSelect(row.entity.id)"
        />
        <div
          class="entity-info clickable"
          role="button"
          :title="selectMode ? '点击勾选 / 取消' : '查看实体仪表盘'"
          @click="onRowClick(row.entity)"
        >
          <span class="entity-name">{{ row.entity.name }}</span>
          <!-- 类型与状态同占一行：`.entity-info` 是纵向两行（名字 / 元信息），
               如果「已禁用」再单独占一行，每一行会变成三行高，列表密度骤降 -->
          <span class="entity-meta">
            <span class="entity-type">{{ entityTypeLabel(row.entity.entity_type) }}</span>
            <!-- 归属：产品/子公司/人物显示"属于谁"，公司显示"旗下几个"。
                 两者都是元信息，不与类型抢行。 -->
            <span v-if="row.parentName" class="entity-parent" :title="`归属：${row.parentName}`">
              属于 {{ row.parentName }}
            </span>
            <span v-else-if="childCounts.get(row.entity.id)" class="entity-parent">
              旗下 {{ childCounts.get(row.entity.id) }} 个
            </span>
            <!-- 禁用态必须给文字标记，不能只靠降色：降色在低对比与色觉差异下都读不出
                 "它为什么不参与评分"。列表改成含禁用项之后，这一行才第一次可见。 -->
            <span v-if="!row.entity.enabled" class="entity-off">已禁用</span>
          </span>
        </div>
        <!-- 单行操作在批量模式内整体隐藏：此时批量条上有同一组动作的"作用于所选"版本，
             两套并排会让人分不清点哪个按钮作用于一行、哪个作用于全部 -->
        <div class="entity-actions" v-if="!selectMode">
          <!-- 关注：一步加入覆盖（默认「观察」档，理由与退出条件留空）。
               为什么这一步值得单独一个按钮：加入覆盖原本要切到「覆盖」页签、
               选标的、填表单共五步，而"这个要盯着"是一秒钟的决定。
               更要紧的是**起点时间戳只能靠写入采集**——等用户把表单填完再存，
               记下的"开始关注"永远晚于真实起点。

               已关注时不再渲染成按钮：移出覆盖要删行（连带把"为什么盯"沉到
               覆盖率史里），不该由列表里一个顺手的位置触发；档位与退出条件
               在「覆盖」页签改。 -->
          <button
            v-if="!coveredIds.has(row.entity.id)"
            class="btn btn-sm entity-follow"
            type="button"
            :disabled="followingId === row.entity.id"
            @click="follow(row.entity)"
          >
            {{ followingId === row.entity.id ? '加入中…' : '关注' }}
          </button>
          <span v-else class="entity-follow on">已关注</span>
          <!-- 启用/禁用开关：一个圆点，开=实心主色，关=空心灰。
               不用 ✓ / ○ 字形——它们是字体里的字符，字号、基线、粗细都不可控，
               而且和旁边三个 SVG 图标不是同一套语言。
               状态色由 `.enabled` 类承载，按钮外观仍是全局 `.btn .btn-icon .btn-round`。 -->
          <button
            class="btn btn-icon btn-round entity-switch"
            :class="{ enabled: row.entity.enabled }"
            :aria-pressed="row.entity.enabled"
            @click="handleToggle(row.entity)"
            :title="row.entity.enabled ? '已启用，点击禁用' : '已禁用，点击启用'"
            :aria-label="row.entity.enabled ? '禁用' : '启用'"
          >
            <span class="entity-switch-dot" aria-hidden="true"></span>
          </button>
          <!-- 删除按钮：`.btn-quiet-danger` = 幽灵底 + 悬停透出危险色 -->
          <button
            class="btn btn-icon btn-quiet btn-quiet-danger"
            @click="handleDelete(row.entity)"
            title="删除"
          >
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
              <polyline points="3 6 5 6 21 6"></polyline>
              <path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2"></path>
            </svg>
          </button>
          <!-- 名称与合并：别名维护 + 把重复条目并走。
               与「删除」的区别是它不丢历史——合并只是搬家，删的是那一行。 -->
          <button
            class="btn btn-icon btn-quiet"
            @click="openIdentity(row.entity)"
            title="名称与合并"
          >
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
              <path d="M4 7h9a4 4 0 0 1 0 8H8"></path>
              <polyline points="11 12 8 15 11 18"></polyline>
              <path d="M20 17h-9"></path>
              <path d="M3 4v4M6 4v4"></path>
            </svg>
          </button>
          <!-- 告警规则按钮（实体级告警 P1-F） -->
          <button
            class="btn btn-icon btn-quiet"
            @click="openRuleModal(row.entity)"
            title="告警规则"
          >
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
              <path d="M18 8A6 6 0 0 0 6 8c0 7-3 9-3 9h18s-3-2-3-9"></path>
              <path d="M13.73 21a2 2 0 0 1-3.46 0"></path>
            </svg>
          </button>
        </div>
      </div>
    </div>

    <!-- 空状态 -->
    <div v-else class="empty-state">
      <p>暂无关注的实体</p>
      <p class="hint">添加你关心的公司、人物或产品，系统会据此智能评分文章</p>
    </div>

    <!-- 添加新实体 -->
    <div class="add-entity">
      <div class="input-row">
        <input
          v-model="newName"
          type="text"
          placeholder="输入实体名称（如 腾讯）"
          class="entity-input"
          @keyup.enter="handleAdd"
        />
        <AppSelect
          v-model="newType"
          :options="entityTypeOptions"
          width="auto"
          class="type-select"
        />
        <button class="btn btn-primary btn-form" @click="handleAdd" :disabled="!newName.trim()">
          添加
        </button>
      </div>
      <div v-if="entitiesStore.error" class="error-msg">{{ entitiesStore.error }}</div>
    </div>

    <!-- 批量操作：评分结果与失败原因都落在按钮左侧的行内提示上 ——
         例行操作不该弹窗打断，失败也不该只写进控制台。
         批量模式内整条换成选择条（同一位置，模式切换时不跳）。 -->
    <div class="batch-actions" :class="{ 'is-selecting': selectMode }">
      <template v-if="selectMode">
        <SelectionBox
          :checked="allSelected"
          :indeterminate="someSelected"
          label="全选所有实体"
          @change="toggleSelectAll"
        />
        <span class="sel-count">{{ selectedIds.size }} 已选</span>
        <span class="sel-spacer"></span>
        <button class="btn btn-soft btn-sm" :disabled="selectedIds.size === 0" @click="applyEnabled(true)">
          启用
        </button>
        <button class="btn btn-soft btn-sm" :disabled="selectedIds.size === 0" @click="applyEnabled(false)">
          禁用
        </button>
        <button
          class="btn btn-soft btn-sm btn-quiet-danger"
          :disabled="selectedIds.size === 0"
          @click="batchDelete"
        >
          删除
        </button>
        <button class="btn btn-quiet btn-sm" @click="exitSelectMode">完成</button>
      </template>
      <template v-else>
        <span v-if="scoreMsg" class="score-msg" :class="{ err: scoreError }">{{ scoreMsg }}</span>
        <div class="batch-buttons">
          <button class="btn btn-soft" @click="handleFindDuplicates" :disabled="dedupeLoading">
            {{ dedupeLoading ? '查重中...' : 'AI 查重' }}
          </button>
          <button class="btn btn-soft" @click="handleScore" :disabled="entitiesStore.loading">
            {{ entitiesStore.loading ? '评分中...' : '重新评分' }}
          </button>
          <!-- 批量编辑入口：低频且带删除能力，放在最后一位，与两个日常动作拉开距离 -->
          <button class="btn btn-soft" @click="enterSelectMode">批量编辑</button>
        </div>
      </template>
    </div>

    <!-- AI 查重结果：只出候选，合并要逐组点。
         不做"一键全并"——合并会搬七张表的引用、撞唯一约束的还会丢数据，
         让模型连点确认一起替人做掉是不负责任的。 -->
    <div v-if="duplicates.length" class="dup-box">
      <div class="dup-head">
        <span class="dup-title">可能重复的实体（{{ duplicates.length }} 组）</span>
        <button class="btn btn-quiet btn-sm" @click="duplicates = []">收起</button>
      </div>
      <p class="dup-hint">
        模型认为同一条目有多个写法。点右边的按钮把重复的那行并到第一个上，
        会先显示影响面再让你确认。
      </p>
      <div v-for="(group, gi) in duplicates" :key="gi" class="dup-group">
        <div class="dup-names">{{ group.names.join(' / ') }}</div>
        <p class="dup-reason">{{ group.reason }}</p>
        <div class="dup-actions">
          <button
            v-for="name in group.names.slice(1)"
            :key="name"
            class="btn btn-soft btn-mini"
            :disabled="group.entity_ids.length < 2"
            @click="mergeSuggestion(group.entity_ids[0], name)"
          >
            「{{ name }}」并到「{{ group.names[0] }}」
          </button>
        </div>
      </div>
    </div>

    <!-- 已删除（屏蔽）的实体：删除的"持久"部分就落在这里。
         用原生 <details>：summary 天然可聚焦、可键盘展开、读屏会播报展开状态，
         自己写一套折叠要额外补 aria-expanded 与键盘处理，还容易半套。 -->
    <details v-if="entitiesStore.blocked.length" class="blocked-box">
      <summary class="blocked-summary">
        已删除的实体（{{ entitiesStore.blocked.length }}）
      </summary>
      <p class="blocked-hint">
        这些名字不会被系统自动添加回来。点「恢复」只是解除拦截，
        并不会把实体重新建好——下次文章里再出现这个名字时才会重新建立。
      </p>
      <div
        v-for="item in entitiesStore.blocked"
        :key="item.name"
        class="blocked-item"
      >
        <span class="blocked-name">{{ item.name }}</span>
        <button class="btn btn-soft btn-sm" @click="handleUnblock(item)">恢复</button>
      </div>
    </details>

    <!-- 实体级告警规则编辑弹窗（P1-F） -->
    <EntityAlertRuleModal
      :open="ruleModalOpen"
      :entity="ruleEntity"
      @close="ruleModalOpen = false"
    />

    <!-- 名称与合并：别名维护 + 把重复条目并走 -->
    <EntityIdentityModal
      :open="identityOpen"
      :entity="identityEntity"
      :suggested-target="identityTarget"
      @close="identityOpen = false"
      @changed="handleIdentityChanged"
    />
  </div>
</template>

<script setup lang="ts">
/**
 * 研究工作台 · 实体管理页签
 *
 * 增删关注实体、启停与重新评分。评分是批量提取与研究报告的上游闸门
 * （提取的候选条件是 `entity_score >= 阈值`），因此增删/启停后都紧跟一次评分，
 * 让新状态立刻对存量文章生效（评分为纯本地字符串匹配，不消耗 AI 额度）。
 *
 * # 职责边界（不要再把覆盖塞回来）
 * 本页签只回答"系统要盯谁"。「覆盖」（为什么盯、何时退出）是**平级页签**，
 * 不在这里，也不再受 `entityView` 这类二级状态驱动——那套结构曾让同一个
 * 二选一在侧栏和页签内各出现一次，且两处都在宣称覆盖从属于实体。
 *
 * # 归属树
 * 列表按 `parent_id` 展开成"公司 → 旗下产品/子公司/人物"的树，层级只影响缩进与
 * 一行的先后，不引入第二套排序（同层仍按后端给的 id 升序）。归属是展示层的
 * 从属关系：不参与评分、不搬事件（见 `db::Entity::set_parent` 的说明）。
 *
 * # 外部定位（`focus` prop）
 * 时间线分组头点进来时，外壳切到本页签并传入 `{ id, seq }`。本页签负责滚动到
 * 那一行并做一次短暂高亮——只有它知道行在哪、滚动容器是谁。
 *
 * # 与外壳/其它页签的契约
 * - 实体列表的加载由外壳在进入工作台时统一保证（时间线筛选下拉、覆盖页签共用）；
 * - 评分/增删/启停会让已加载的关系图过期：本页签只 emit `entities-changed`
 *   通知外壳，由外壳据当前主屏视图决定「立即重算」还是「作废待重算」
 *   （见 `ResearchWorkbench` 的 `onEntitiesChanged`），省掉一次看不见的全库扫描。
 */
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import AppSelect, { type SelectOption } from './AppSelect.vue'
import EntityAlertRuleModal from './EntityAlertRuleModal.vue'
import EntityIdentityModal from './EntityIdentityModal.vue'
import SelectionBox from './SelectionBox.vue'
import { useEntitiesStore } from '@/stores/entities'
import { useCoverageStore } from '@/stores/coverage'
import { showConfirm } from '@/stores/modal'
import { useToastStore } from '@/stores/toast'
import { useContextMenuStore } from '@/stores/contextMenu'
import { CTX_ICONS } from '@/utils/ctxIcons'
import { ENTITY_TYPE_LABELS, entityTypeLabel } from '@/utils/entityLabels'
import type { Entity, EntityBlock, EntityImpact, MergeCandidate } from '@/types'

const props = defineProps<{
  /**
   * 外部要求定位到某个实体（时间线分组头点进来时由外壳传入）
   *
   * `seq` 是自增序号：同一个实体连续点两次也要重新滚动并高亮，
   * 只比 id 的话第二次点击会被判成"没变化"，而用户明明又点了一次。
   */
  focus?: { id: number; seq: number } | null
}>()

const emit = defineEmits<{
  /** 实体集合或评分已变化，已加载的关系图随之过期（外壳转交失效处理） */
  (e: 'entities-changed'): void
  /** 请在覆盖页签里查看覆盖清单（右键菜单的出口，由外壳切页签） */
  (e: 'goto-coverage'): void
}>()

const entitiesStore = useEntitiesStore()
const coverageStore = useCoverageStore()
const toast = useToastStore()
const ctxMenu = useContextMenuStore()

/** 已在覆盖清单里的实体 ID（用于行内「关注 / 已关注」） */
const coveredIds = computed(() => new Set(coverageStore.rows.map(r => r.entityId)))
/** 正在加入关注的实体 ID（防连点） */
const followingId = ref(0)

/**
 * 一步加入关注（默认「观察」档，理由与退出条件留空）
 *
 * # 为什么这里能一步写，而覆盖页签的表单要求填三个字段
 * 两处不矛盾：这里采集的是**起点**——"我什么时候开始盯它"只能靠写入时刻记录，
 * 等用户把表单填完再存，记下的起点永远晚于真实起点。
 * 理由与退出条件是**内容**，仍然在覆盖页签补；空着比编一个更诚实。
 *
 * @param entity - 被关注的实体
 */
async function follow(entity: Entity) {
  if (followingId.value) return
  followingId.value = entity.id
  try {
    await coverageStore.save({
      entity_id: entity.id,
      tier: 'watch',
      reason: '',
      exit_condition: '',
      position_note: '',
    })
    toast.show(`已关注「${entity.name}」（观察档）——档位与退出条件在「覆盖」页签补`)
  } catch (e) {
    toast.show(`加入失败：${e instanceof Error ? e.message : String(e)}`)
  } finally {
    followingId.value = 0
  }
}

/** 页签根元素：滚动的容器，定位到某个实体时用它查行 */
const bodyRef = ref<HTMLElement | null>(null)

/** 正在高亮的行（-1 = 无），用于让"跳过来看这一行"有落点 */
const focusRowId = ref<number>(-1)

/** 高亮自动消退的定时器 */
let focusTimer: ReturnType<typeof setTimeout> | undefined

/** 列表行：实体 + 它在归属树中的层级 + 上级名 */
interface EntityRow {
  entity: Entity
  depth: number
  parentName: string
}

/**
 * 直接下级数量（父行 meta 上显示「旗下 N 个」）
 *
 * 只数**直接**下级：它回答的是"这一行下面紧跟着几行"，
 * 而不是整棵子树的规模——后者在多层结构里会让人以为列表漏了行。
 */
const childCounts = computed<Map<number, number>>(() => {
  const counts = new Map<number, number>()
  for (const e of entitiesStore.entities) {
    if (e.parent_id === null || e.parent_id === undefined) continue
    counts.set(e.parent_id, (counts.get(e.parent_id) ?? 0) + 1)
  }
  return counts
})

/**
 * 把扁平实体列表展开成"父 → 子"的行序列
 *
 * 排序规则刻意保持**后端给的 id 升序**：树只负责重排"谁跟在谁后面"，
 * 不引入第二套排序（按名字、按启用状态等），否则同一批数据在不同界面
 * 会呈现不同顺序。环在写入侧已被禁止，这里仍用 visited 兜底脏数据——
 * 真正的环会让递归永不结束。
 */
const orderedEntities = computed<EntityRow[]>(() => {
  const byId = new Map(entitiesStore.entities.map(e => [e.id, e]))
  const children = new Map<number, Entity[]>()
  const roots: Entity[] = []
  for (const e of entitiesStore.entities) {
    const pid = e.parent_id
    if (pid !== null && pid !== undefined && pid !== e.id && byId.has(pid)) {
      const list = children.get(pid) ?? []
      list.push(e)
      children.set(pid, list)
    } else {
      roots.push(e)
    }
  }

  const rows: EntityRow[] = []
  const visited = new Set<number>()
  const walk = (entity: Entity, depth: number, parentName: string) => {
    if (visited.has(entity.id)) return
    visited.add(entity.id)
    rows.push({ entity, depth, parentName })
    for (const child of children.get(entity.id) ?? []) {
      walk(child, depth + 1, entity.name)
    }
  }
  for (const root of roots) walk(root, 0, '')
  // 兜底：落在环里的行没有根可达，不补这一步它们会从列表里凭空消失
  for (const entity of entitiesStore.entities) {
    if (!visited.has(entity.id)) walk(entity, 0, '')
  }
  return rows
})

/** 还没定位成功的 focus 目标（列表尚未加载时会出现） */
const pendingFocusId = ref<number | null>(null)

/**
 * 尝试把当前 focus 目标滚到视野中央
 *
 * 找不到行时不报错而是记进 `pendingFocusId`：外壳在实体列表加载完之前
 * 就会把 focus 传进来（页签常驻挂载），此时行还没渲染，滚不动是正常的。
 */
async function locateFocus() {
  const target = props.focus
  if (!target) return
  await nextTick()
  const el = bodyRef.value?.querySelector<HTMLElement>(
    `[data-entity-id="${target.id}"]`,
  )
  if (!el) {
    pendingFocusId.value = target.id
    return
  }
  pendingFocusId.value = null
  const reduceMotion = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches
  el.scrollIntoView({ block: 'center', behavior: reduceMotion ? 'auto' : 'smooth' })
  focusRowId.value = target.id
  if (focusTimer) clearTimeout(focusTimer)
  focusTimer = window.setTimeout(() => {
    focusRowId.value = -1
  }, 1400)
}

watch(() => props.focus, () => void locateFocus(), { immediate: true })

/** 列表到位后补一次：focus 先于数据到达时，行是在这之后才渲染出来的 */
watch(
  () => entitiesStore.entities.length,
  () => {
    if (pendingFocusId.value !== null) void locateFocus()
  },
)

onBeforeUnmount(() => {
  if (focusTimer) clearTimeout(focusTimer)
  document.removeEventListener('keydown', onDocKeydown)
})

/** 新实体的名称输入 */
const newName = ref('')
/** 新实体的类型选择 */
const newType = ref('company')

/** 评分提示：成功条数 / 无待评分文章 / 失败原因 */
const scoreMsg = ref('')

/** 评分提示是否为错误态 */
const scoreError = ref(false)

/** 告警规则弹窗开关 */
const ruleModalOpen = ref(false)
/** 当前正在编辑规则的实体（弹窗关闭前保持引用） */
const ruleEntity = ref<(typeof entitiesStore.entities[0]) | null>(null)

/** 「名称与合并」弹窗开关 */
const identityOpen = ref(false)
/** 正在编辑身份的实体（别名主体 / 并入方） */
const identityEntity = ref<(typeof entitiesStore.entities[0]) | null>(null)
/** 预选的并入目标：从 AI 查重结果点进来时直接填好，省掉再选一次 */
const identityTarget = ref<number | null>(null)

/** AI 查重结果（只出候选，合并要逐组确认） */
const duplicates = ref<MergeCandidate[]>([])
/** 查重请求进行中 */
const dedupeLoading = ref(false)

// ─── 批量编辑（启停 / 删除）──────────────────────────────────────────────

/**
 * 是否处于批量编辑模式
 *
 * 模式内行语义改变：点击行是勾选、单行操作按钮隐藏、底部换成选择条。
 * 与订阅栏的批量模式同一套交互（同样的勾选框、同样的"完成 / Esc"退出），
 * 让用户在两个位置学到一次即可复用。
 */
const selectMode = ref(false)

/** 已勾选的实体 ID（Set 整体替换才触发响应式） */
const selectedIds = ref<Set<number>>(new Set())

/** 是否全部实体已选中（空列表时为 false） */
const allSelected = computed(
  () => orderedEntities.value.length > 0 && orderedEntities.value.every((r) => selectedIds.value.has(r.entity.id)),
)

/** 是否有勾选（全选框的 indeterminate 态） */
const someSelected = computed(() => selectedIds.value.size > 0)

/**
 * 进入批量模式
 *
 * 清空上次选择：下次进入是新的任务，沿用旧勾选会让人在不知道选了什么的情况下按删除。
 */
function enterSelectMode() {
  selectMode.value = true
  selectedIds.value = new Set()
}

/** 退出批量模式（清空选择与行内提示） */
function exitSelectMode() {
  selectMode.value = false
  selectedIds.value = new Set()
}

/**
 * 勾选 / 取消勾选一个实体
 *
 * @param id - 实体 ID
 */
function toggleSelect(id: number) {
  const next = new Set(selectedIds.value)
  if (next.has(id)) next.delete(id)
  else next.add(id)
  selectedIds.value = next
}

/** 全选 / 清空（与三态全选框的通行语义一致） */
function toggleSelectAll() {
  if (allSelected.value) {
    selectedIds.value = new Set()
    return
  }
  selectedIds.value = new Set(orderedEntities.value.map((r) => r.entity.id))
}

/**
 * 行点击
 *
 * 批量模式下勾选，否则打开仪表盘——两件事都不该同时发生：正在挑要删的行时
 * 跳进仪表盘会把选择上下文整个换掉。
 *
 * @param entity - 被点击的实体
 */
function onRowClick(entity: Entity) {
  if (selectMode.value) toggleSelect(entity.id)
  else openDashboard(entity)
}

/**
 * 批量设置启用状态
 *
 * 用"设为某状态"而不是逐条 toggle（后端同样是 set_enabled）：混选时逐条取反
 * 会一半开一半关。启停改变评分口径，因此完成后必须重新评分。
 *
 * @param enabled - 目标状态
 */
async function applyEnabled(enabled: boolean) {
  const ids = [...selectedIds.value]
  if (ids.length === 0) return
  try {
    await entitiesStore.batchSetEnabled(ids, enabled)
    await runScore()
    // runScore 会写自己的评分提示，这里覆盖成更有信息量的那句
    scoreError.value = false
    scoreMsg.value = enabled ? `已启用 ${ids.length} 个实体` : `已禁用 ${ids.length} 个实体`
    exitSelectMode()
  } catch (e) {
    scoreError.value = true
    scoreMsg.value = `批量${enabled ? '启用' : '禁用'}失败：${e instanceof Error ? e.message : String(e)}`
  }
}

/**
 * 批量删除所选实体
 *
 * 与单条删除一样不可逆，且批量取不到每一条的影响面（N 次查询才能给出精确数字），
 * 所以文案退回"说明连带范围"的写法，但不省略——用户仍应知道会丢什么。
 */
async function batchDelete() {
  const ids = [...selectedIds.value]
  if (ids.length === 0) return
  const ok = await showConfirm({
    title: '删除实体',
    message: [
      `确定删除选中的 ${ids.length} 个实体吗？`,
      '它们名下的研究事件、论点、覆盖记录、市场标的与财务数据会一并删除。',
      '这些名字以后不会再被自动添加，且此操作不可撤销。',
    ].join('\n'),
  })
  if (!ok) return
  try {
    await entitiesStore.batchDeleteEntities(ids)
    // 查重候选里可能有刚被删掉的实体，继续展示会点到空
    duplicates.value = []
    await entitiesStore.loadBlocked()
    await runScore()
    scoreError.value = false
    scoreMsg.value = `已删除 ${ids.length} 个实体`
    exitSelectMode()
  } catch (e) {
    scoreError.value = true
    scoreMsg.value = `批量删除失败：${e instanceof Error ? e.message : String(e)}`
  }
}

/**
 * 批量模式下 Esc 退出
 *
 * 只在全局确认 / 提示框没开时生效：用户按 Esc 的意图多半是"取消删除"，
 * 若同时退出模式，取消动作会连带清掉刚勾好的选择。
 *
 * 不用 `anyDialogOpen` 判断：它统计全部 `BaseModal`，而这里要判定的只有全局确认框
 * （删除确认），按 `.base-modal.global` 直查更精确。
 *
 * @param e - 键盘事件
 */
function onDocKeydown(e: KeyboardEvent) {
  if (e.key !== 'Escape' || !selectMode.value) return
  if (document.querySelector('.base-modal.global')) return
  e.preventDefault()
  exitSelectMode()
}

/** 实体类型下拉选项：直接从全局映射派生，新增类型只改 utils/entityLabels.ts 一处 */
const entityTypeOptions: SelectOption[] = Object.entries(ENTITY_TYPE_LABELS).map(
  ([value, label]) => ({ value, label }),
)

/**
 * 触发一次重新评分，并把结果或失败原因落到界面提示上
 *
 * 失败时若只写控制台，整条研究链路的表现就是"什么都没发生"——`entity_score`
 * 曾经长期全为 NULL 却无人察觉，正是这个原因，因此这里必须让失败可见。
 *
 * @returns 无返回值；结果写入 `scoreMsg` / `scoreError`
 */
async function runScore() {
  scoreError.value = false
  try {
    const count = await entitiesStore.scoreArticles()
    scoreMsg.value = count > 0 ? `已重新评分 ${count} 篇文章` : '所有文章评分已是最新'
  } catch (e) {
    scoreError.value = true
    scoreMsg.value = `评分失败：${e instanceof Error ? e.message : String(e)}`
  }
  // 关系图依赖「关注实体」集合，评分后图已过期；失效处理时机由外壳决定
  emit('entities-changed')
}

/**
 * 添加新实体
 *
 * 后端会先判"这个名字是不是已有实体的另一种写法"：是则并入并返回 `merged_into`，
 * 否则新建并补全别名。所以提示语必须按返回值分三种写——用户点完「添加」
 * 发现列表没多出一行时，只有明确告诉他"已并入「谷歌」"才不会以为没生效。
 *
 * 新实体必须立刻参与评分才对存量文章生效，否则批量提取仍然捞不到它们
 * （候选条件是评分达到阈值）。评分为纯本地字符串匹配，不消耗 AI 额度。
 */
async function handleAdd() {
  const name = newName.value.trim()
  if (!name) return
  try {
    const outcome = await entitiesStore.createEntity(name, newType.value)
    newName.value = ''
    // 实体集合变了，上一轮查重结果已经不作数
    duplicates.value = []
    const message = outcome.merged_into
      ? `「${name}」已并入已有实体「${outcome.merged_into}」，并记为它的别名`
      : outcome.aliases.length
        ? `已添加「${outcome.name}」，同时补全 ${outcome.aliases.length} 个别名`
        : `已添加「${outcome.name}」`
    await runScore()
    // runScore 会写自己的评分提示，这里覆盖成更有信息量的那句
    scoreError.value = false
    scoreMsg.value = message
  } catch (e) {
    // 错误已在 store 中处理
  }
}

/**
 * 打开「名称与合并」弹窗（别名维护 + 并入其他实体）
 *
 * @param entity - 被点击的实体
 */
function openIdentity(entity: typeof entitiesStore.entities[0]) {
  identityEntity.value = entity
  identityTarget.value = null
  identityOpen.value = true
}

/**
 * 身份弹窗报告变化：重新评分并刷新提示
 *
 * 别名与合并都会改变"哪篇文章算命中这个实体"，所以评分必须重算；
 * 关系图的失效交给外壳（emit `entities-changed`，由 `runScore` 一并触发）。
 *
 * @param message - 可展示的结果描述
 */
async function handleIdentityChanged(message: string) {
  // 合并后上一轮候选里可能有已被删掉的实体，继续展示会点到空
  duplicates.value = []
  // 改名不会关弹窗，而 `identityEntity` 存的是旧对象引用：不换成 store 里的新对象，
  // 弹窗标题与行内名字会停在改名前的写法（store 已就地替换了那一项）
  const openId = identityEntity.value?.id
  if (openId !== undefined) {
    identityEntity.value = entitiesStore.entities.find(e => e.id === openId) ?? null
  }
  await runScore()
  scoreError.value = false
  scoreMsg.value = message
}

/**
 * 让模型找出可能重复的实体（只出候选，不合并）
 */
async function handleFindDuplicates() {
  dedupeLoading.value = true
  scoreError.value = false
  scoreMsg.value = ''
  try {
    const found = await entitiesStore.suggestMerges()
    duplicates.value = found
    if (!found.length) scoreMsg.value = '没有发现疑似重复的实体'
  } catch (e) {
    duplicates.value = []
    scoreError.value = true
    scoreMsg.value = `查重失败：${e instanceof Error ? e.message : String(e)}`
  } finally {
    dedupeLoading.value = false
  }
}

/**
 * 按 AI 建议发起一次合并：把「sourceName」并到 targetEntityId
 *
 * 只负责把弹窗摆好（选中并入方、预选目标），真正的确认与执行在弹窗里——
 * 影响面必须先展示，不能在这里直接合并。
 *
 * @param targetEntityId - 保留方实体 ID（候选组里的第一个）
 * @param sourceName - 并入方实体名
 */
function mergeSuggestion(targetEntityId: number, sourceName: string) {
  const source = entitiesStore.entities.find(e => e.name === sourceName)
  if (!source) {
    scoreError.value = true
    scoreMsg.value = `找不到实体「${sourceName}」，可能已被合并或删除`
    return
  }
  identityEntity.value = source
  identityTarget.value = targetEntityId
  identityOpen.value = true
}

/**
 * 删除实体（先算影响面，再二次确认）
 *
 * 删除是不可逆的：该实体的研究事件、论点（含手写正文与反驳证据）、覆盖、
 * 市场标的、财务数据会被外键级联清空。所以顺序是**先查再问**——
 * 不能在用户不知道要丢什么的情况下让他点"确定"。
 *
 * 同时后端会把名字写进屏蔽表，此后归一化不再为它自动创建实体；
 * 否则删完下一轮 AI 提取就把它建回来了，等于没删。
 */
async function handleDelete(entity: typeof entitiesStore.entities[0]) {
  // 影响面查失败不阻断删除（删除本身仍要能进行），但文案要退回到"不列数字"的写法，
  // 绝不能因为查不到就假装"没什么可丢的"
  let impact: EntityImpact | null = null
  try {
    impact = await entitiesStore.fetchImpact(entity.id)
  } catch {
    impact = null
  }

  const lines = [`确定删除实体「${entity.name}」吗？`]
  if (impact) {
    const parts: string[] = []
    if (impact.events) parts.push(`${impact.events} 条研究事件`)
    if (impact.theses) parts.push(`${impact.theses} 条论点`)
    if (impact.coverage) parts.push(`${impact.coverage} 条覆盖记录`)
    if (impact.market_symbols) parts.push(`${impact.market_symbols} 条市场标的`)
    if (impact.financial) parts.push(`${impact.financial} 条财务数据`)
    if (parts.length) lines.push(`将同时删除：${parts.join('、')}。`)
  } else {
    lines.push('它名下的研究事件、论点与覆盖记录也会一并删除。')
  }
  lines.push('该名字以后不会再被自动添加，且此操作不可撤销。')

  const ok = await showConfirm({ title: '删除实体', message: lines.join('\n') })
  if (!ok) return
  try {
    await entitiesStore.deleteEntity(entity.id)
    await entitiesStore.loadBlocked()
    await runScore()
  } catch (e) {
    console.error('删除实体失败:', e)
    scoreError.value = true
    scoreMsg.value = `删除实体失败：${e instanceof Error ? e.message : String(e)}`
  }
}

/**
 * 解除屏蔽：该名字之后又能被自动创建
 *
 * 不会把实体建回来——恢复是"不再拦着"，而不是替用户决定重新关注。
 */
async function handleUnblock(item: EntityBlock) {
  try {
    await entitiesStore.unblockEntity(item.name)
  } catch (e) {
    scoreError.value = true
    scoreMsg.value = `恢复失败：${e instanceof Error ? e.message : String(e)}`
  }
}

/**
 * 切换实体启用/禁用状态
 */
async function handleToggle(entity: typeof entitiesStore.entities[0]) {
  try {
    await entitiesStore.toggleEntity(entity.id)
    // 状态变更后重新评分：停用的实体不应再贡献分数
    await runScore()
  } catch (e) {
    // 错误已在 store 中处理
  }
}

/**
 * 触发全库文章重新评分
 */
async function handleScore() {
  scoreMsg.value = ''
  await runScore()
}

/**
 * 打开「实体仪表盘」聚合页
 *
 * 走 window 事件 `open-entity-dashboard`（与 open-settings 同构的跨组件开弹窗模式），
 * 由 App.vue 监听后切换主屏到实体仪表盘全屏视图。实体信息区可点击，让"看某实体的
 * 舆情/财务/事件"从"钻进关系图找节点"变成一步直达。
 *
 * @param entity - 被点击的实体
 */
function openDashboard(entity: typeof entitiesStore.entities[0]) {
  window.dispatchEvent(
    new CustomEvent('open-entity-dashboard', { detail: { entityId: entity.id } })
  )
}

/**
 * 实体行右键：弹出实体菜单
 *
 * # 为什么是「在覆盖清单中查看」而不是「加入覆盖」
 * 加入覆盖已经由行内的「关注」按钮一步完成（默认观察档、理由留空），
 * 菜单里再放一个同义动作只会让人分不清点哪个。菜单保留的是**跳转**：
 * 档位、理由、退出条件这些内容仍然在覆盖页签里补。
 *
 * @param entity - 被右键的实体
 * @param e - contextmenu 事件
 * @returns 无返回值
 */
function onEntityContextMenu(entity: Entity, e: MouseEvent) {
  ctxMenu.open({
    scope: 'entity',
    x: e.clientX,
    y: e.clientY,
    anchor: e.currentTarget as HTMLElement,
    items: [
      { key: 'dashboard', label: '打开仪表盘', icon: CTX_ICONS.dashboard },
      { key: 'identity', label: '编辑别名与归属…', icon: CTX_ICONS.user },
      { key: 'coverage', label: '在覆盖清单中查看', icon: CTX_ICONS.target },
      { key: 'sep-1', separator: true },
      { key: 'copy', label: '复制名称', icon: CTX_ICONS.copy },
    ],
    actions: {
      dashboard: () => openDashboard(entity),
      identity: () => openIdentity(entity),
      coverage: () => emit('goto-coverage'),
      copy: async () => {
        await navigator.clipboard.writeText(entity.name)
        toast.show('已复制名称')
      },
    },
  })
}

/**
 * 打开「实体告警规则」编辑弹窗（P1-F）
 *
 * 把被点击实体透传给弹窗；弹窗内部自行加载并保存该实体的 `alert_rules`，
 * 本页签不持有规则状态，避免与列表产生第二份真相。
 *
 * @param entity - 被点击的实体
 */
function openRuleModal(entity: typeof entitiesStore.entities[0]) {
  ruleEntity.value = entity
  ruleModalOpen.value = true
}

// 已屏蔽列表只在"删除/恢复"时变化，不随实体列表一起刷新。
// 挂载时取一次即可；取失败在 store 内已降级（不抛），页签不会因此报错。
onMounted(() => {
  void entitiesStore.loadBlocked()
  // 覆盖清单决定行内显示「关注」还是「已关注」。它可能已被覆盖页签拉过，
  // 已在内存就不重拉（这是全量清单，重拉一次只是白跑一条查询）。
  if (coverageStore.rows.length === 0) {
    void coverageStore.load().catch(() => {
      /* 失败时行内一律显示「关注」，点下去后端会给出真实错误 */
    })
  }
  // Esc 退出批量模式（文档级：模式内点击可能落在页签外，焦点不在行上）
  document.addEventListener('keydown', onDocKeydown)
})
</script>

<style scoped>
/* ═══ 实体管理（列表 + 新增表单）═══ */
.entity-list {
  display: flex;
  flex-direction: column;
  gap: var(--sp-2);
}
.entity-item {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: var(--sp-15) var(--sp-3);
  background: var(--fill);
  border-radius: var(--r-md);
  transition: background var(--m-tap) var(--m-ease-out);
}
.entity-item:hover {
  background: var(--hover-bg);
}
.entity-info {
  display: flex;
  flex-direction: column;
  gap: var(--sp-025);
  /* 占满中间剩余宽度：右侧操作区固定宽，名字过长时由 .entity-name 的 ellipsis 收 */
  flex: 1;
  min-width: 0;
}
.entity-info.clickable {
  cursor: pointer;
  border-radius: var(--r-sm);
}
.entity-info.clickable:hover .entity-name {
  color: var(--primary);
}
/* 列表行主字段：13/500 —— 与 DigestModal 的 .article-title 同一角色（密集列表用标签档）。
   卡片式条目（如设置页任务卡）才用 14/600，这里的行只有两行信息，不需要那么重。 */
.entity-name {
  font-size: var(--fs-modal-label);
  font-weight: 500;
  line-height: var(--lh-modal-label);
  color: var(--text-primary);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.entity-type {
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
}
/* 归属标注 `.entity-parent` 是全局类（时间线组头共用），定义在 styles.css */
/* 从时间线跳过来时的一次性落点提示：描边 + 淡底，1.4s 后自动消退（类由脚本摘掉）。
   不用动画闪烁——「闪」在密集列表里读作"出错了"。 */
.entity-item.is-focus {
  background: var(--primary-tint);
  box-shadow: inset 0 0 0 2px var(--primary);
}
/* 类型 + 状态挤在同一行：两者都是元信息，不该各占一行 */
.entity-meta {
  display: flex;
  align-items: center;
  gap: var(--sp-1);
  min-width: 0;
}
/* 「已禁用」用描边小胶囊而不是实色：它只是状态注记，不是当前选中项，
   抢主色会让人误以为要操作它。面积远小于阈值，故不加底色。 */
.entity-off {
  padding: 0 var(--sp-05);
  border: 1px solid var(--border);
  border-radius: var(--r-sm);
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
  white-space: nowrap;
}
/* 禁用行整体降一档：名字从主文降到次级，但「已禁用」文字标记仍在，不靠颜色单独表意 */
.entity-item.is-disabled .entity-name {
  color: var(--text-secondary);
}
.entity-actions {
  display: flex;
  align-items: center;
  gap: var(--sp-05);
  flex-shrink: 0;
}

/* 关注：与右侧三个图标钮同高的一枚文字钮。
   已关注态是静态徽标而不是按钮——移出覆盖要删行，不该由列表里顺手的位置触发。 */
.entity-follow {
  border: 1px solid var(--border);
  background: var(--surface);
  color: var(--text-secondary);
  font-family: inherit;
  font-size: var(--fs-modal-meta);
  line-height: 1.7;
  padding: 0 var(--sp-2);
  border-radius: var(--r-sm);
  cursor: pointer;
  white-space: nowrap;
}
.entity-follow:hover:not(:disabled) {
  border-color: var(--primary);
  color: var(--primary);
}
.entity-follow:disabled {
  opacity: 0.6;
  cursor: default;
}
.entity-follow.on {
  cursor: default;
  border-color: transparent;
  background: color-mix(in srgb, var(--primary) 14%, transparent);
  color: var(--primary-text);
}

/* 批量模式：勾选框占一列，行内间距收紧一档；被勾选的行给主色淡底。
   与 is-focus（"跳转过来看这一行"的 2px 主色描边）刻意区分：一个是选择，
   一个是定位，同色同形会让人以为跳转高亮等于"已勾选"。 */
.entity-list.is-selecting .entity-item {
  gap: var(--sp-2);
}
.entity-item.is-selected,
.entity-item.is-selected:hover {
  background: var(--primary-tint);
}
/* 行内三个图标钮（启停 / 删除 / 告警）的尺寸与外观全部来自全局
   `.btn .btn-icon`（32×32）与 `.btn-quiet`，本文件不再持有任何按钮配色——
   此前这里有三份逐字复制的 32×32 + 显式 transition，改一个就要改三处。 */

/* 启用开关里的圆点：只有"点"是状态，按钮本体仍是标准图标钮。
   开 = 10px 实心主色；关 = 10px 空心，1.5px 描边。 */
.entity-switch-dot {
  width: 10px;
  height: 10px;
  border-radius: 50%;
  border: 1.5px solid var(--text-tertiary);
  background: transparent;
  transition: background var(--dur) var(--ease), border-color var(--dur) var(--ease);
}
.entity-switch.enabled .entity-switch-dot {
  background: var(--primary);
  border-color: var(--primary);
}
.add-entity {
  display: flex;
  flex-direction: column;
  gap: var(--sp-2);
  padding-top: var(--sp-3);
  border-top: 1px solid var(--border);
}
.input-row {
  display: flex;
  gap: var(--sp-2);
}
.entity-input {
  flex: 1;
  height: 34px;
  border: 1px solid var(--border);
  border-radius: var(--r-md);
  padding: 0 var(--sp-15);
  font-size: var(--fs-modal-body);
  background: var(--fill);
  color: var(--text-primary);
  outline: none;
  transition: border-color var(--m-state) var(--m-ease-out);
}
.entity-input:focus {
  border-color: var(--primary);
}
.entity-input::placeholder {
  color: var(--text-tertiary);
}
.type-select {
  flex-shrink: 0;
}
/* 「添加」与输入框同一行，所以用 `.btn-form`（34px）而不是默认 32px——
   这一行的 `.entity-input` / `.type-select` 都是 34px，按钮矮 2px 会读成没对齐。 */
.batch-actions {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--sp-2);
  padding-top: var(--sp-1);
}
/* 右侧两个批量动作成组：与左侧的行内提示分开，提示再长也只挤自己 */
.batch-buttons {
  display: flex;
  gap: var(--sp-1);
  flex-shrink: 0;
}

/* 选择条：与日常批量区共用同一行位置与内边距，模式切换时页签不跳。
   窗口较窄时按钮较多，允许换行——宁可多占一行，也不要横向溢出 */
.batch-actions.is-selecting {
  justify-content: flex-start;
  flex-wrap: wrap;
}
.sel-count {
  font-size: var(--fs-modal-meta);
  color: var(--text-secondary);
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}
/* 把右侧四个动作推到行尾；换行后仍能占满一行 */
.sel-spacer {
  flex: 1;
}

/* ═══ AI 查重结果 ═══
   一组一块淡底卡片：候选是"待决定的事"，不是日常配置，
   用块面与上面的实体列表区分开，扫一眼就知道这块是一次性清理任务。 */
.dup-box {
  display: flex;
  flex-direction: column;
  gap: var(--sp-2);
  padding: var(--sp-3);
  border-radius: var(--r-md);
  background: var(--fill);
}
.dup-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--sp-2);
}
.dup-title {
  font-size: var(--fs-modal-label);
  font-weight: 500;
  line-height: var(--lh-modal-label);
  color: var(--text-primary);
}
.dup-hint {
  margin: 0;
  font-size: var(--fs-modal-label);
  line-height: var(--lh-modal-meta);
  color: var(--text-tertiary);
}
.dup-group {
  display: flex;
  flex-direction: column;
  gap: var(--sp-05);
  padding-top: var(--sp-2);
  border-top: 1px solid var(--border);
}
.dup-names {
  font-size: var(--fs-modal-label);
  color: var(--text-primary);
  word-break: break-word;
}
.dup-reason {
  margin: 0;
  font-size: var(--fs-modal-meta);
  line-height: var(--lh-modal-meta);
  color: var(--text-tertiary);
}
.dup-actions {
  display: flex;
  flex-wrap: wrap;
  gap: var(--sp-1);
  padding-top: var(--sp-05);
}
/* 评分结果提示：成功/空态走中性色，失败走警告色。整句 → 正文档 14 / 1.65 */
.score-msg {
  font-size: var(--fs-modal-body);
  line-height: var(--lh-modal-body);
  color: var(--text-secondary);
}
.score-msg.err {
  color: var(--danger-text);
}
/* 错误提示是必读句子，与成功提示同档 14 */
.error-msg {
  font-size: var(--fs-modal-body);
  line-height: var(--lh-modal-body);
  color: var(--danger-text);
}

/* ═══ 已删除（屏蔽）的实体 ═══
   用原生 <details>：summary 天然可聚焦、可键盘展开、读屏会播报展开状态。
   默认收起、只占一行——它是"删过什么"的账本，不是日常操作区。 */
.blocked-box {
  margin-top: var(--sp-3);
  padding-top: var(--sp-2);
  border-top: 1px solid var(--border);
}
.blocked-summary {
  padding: var(--sp-05) 0;
  border-radius: var(--r-sm);
  font-size: var(--fs-modal-label);
  color: var(--text-secondary);
  cursor: pointer;
}
.blocked-summary:hover {
  color: var(--text-primary);
}
.blocked-summary:focus-visible {
  outline: 2px solid var(--primary);
  outline-offset: 2px;
}
.blocked-hint {
  margin: var(--sp-1) 0 var(--sp-2);
  font-size: var(--fs-modal-body);
  line-height: var(--lh-modal-body);
  color: var(--text-tertiary);
}
.blocked-item {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--sp-2);
  padding: var(--sp-05) 0;
}
.blocked-name {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: var(--fs-modal-label);
  color: var(--text-secondary);
}
/* 行内按钮不参与收缩：名字再长也只截名字 */
.blocked-item .btn {
  flex-shrink: 0;
}
</style>
