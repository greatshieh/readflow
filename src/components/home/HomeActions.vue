<template>
  <!-- 首页「就地处理」区：把最常见的推进动作放在首页办掉，不必先切空间。
       只收四类：判据到期（要结论）、覆盖待定（要不要继续盯）、静默标的（是不是源断了）、
       备忘到期（当初记下"到那天要看"的事到了）。
       其余待办（财报 / 预警 / 结构有偏）仍然只做跳转——它们要么需要看原文，
       要么需要进复盘看证据结构，搬到首页反而是在首页开第二个工作台。 -->
  <section v-if="hasAny" class="ha" aria-label="就地处理">
    <header class="ha-head">
      <h4 class="ha-title">就地处理</h4>
      <span class="ha-hint">办完就消失，不出首页</span>
    </header>

    <!-- ① 判据到期：一句话结论 + 一句理由。
         按钮不是「已证实/已证伪」两个开关，而是"选了之后必须写理由"——
         理由是这个功能唯一的长期产出（半年后结论没用，理由有用）。 -->
    <article v-for="c in dueCards" :key="c.thesisId" class="ha-card">
      <div class="ha-card-head">
        <span class="ha-entity">{{ c.entityName }}</span>
        <span class="ha-badge">{{ dueLabel(c.overdueDays) }}</span>
        <span class="ha-badge ha-badge-quiet">置信 {{ c.confidence }}</span>
      </div>

      <p class="ha-statement">{{ c.statement }}</p>

      <p v-if="c.falsifier" class="ha-falsifier">
        <span class="ha-f-label">判据</span>{{ c.falsifier.statement }}
      </p>

      <!-- 证据计数：不展开列表（那是复盘页的事），但至少要让人看到"支持几条、反驳几条"，
           否则"已证实"只能凭印象点 -->
      <p class="ha-meta">
        支持 {{ c.supportCount }} · 反驳 {{ c.opposeCount }}<template v-if="c.mixedCount > 0"> · 存疑 {{ c.mixedCount }}</template>
        <template v-if="c.lastEvidenceDays !== null"> · 最近证据 {{ c.lastEvidenceDays }} 天前</template>
        <template v-else> · 从未挂证据</template>
      </p>

      <div v-if="activeThesisId !== c.thesisId" class="ha-acts">
        <button type="button" class="ha-btn ha-btn-primary" :disabled="busyId === c.thesisId" @click="beginVerdict(c, 'refuted')">
          已证伪
        </button>
        <button type="button" class="ha-btn" :disabled="busyId === c.thesisId" @click="beginVerdict(c, 'confirmed')">
          已证实
        </button>
        <button type="button" class="ha-btn" :disabled="busyId === c.thesisId" @click="keepAsIs(c)">保持</button>
        <button type="button" class="ha-btn ha-btn-quiet" @click="gotoReview">看证据 →</button>
      </div>

      <!-- 理由输入：就地展开，不弹窗。Ctrl/Cmd+Enter 提交，Esc 收起。
           多行是因为理由常常不止一句——"已证伪"要写清是哪个条件没兑现。 -->
      <form v-else class="ha-reason" @submit.prevent="submitVerdict(c)">
        <textarea
          :ref="setReasonInput"
          v-model="reasonDraft"
          class="ha-input"
          :class="{ invalid: reasonInvalid }"
          rows="2"
          maxlength="200"
          :placeholder="`为什么判${pendingStatus === 'refuted' ? '已证伪' : '已证实'}？（必填）`"
          @keydown.ctrl.enter.prevent="submitVerdict(c)"
          @keydown.meta.enter.prevent="submitVerdict(c)"
          @keydown.esc.stop.prevent="cancelVerdict"
        ></textarea>
        <button type="submit" class="ha-btn ha-btn-primary" :disabled="busyId === c.thesisId">确认</button>
        <button type="button" class="ha-btn" @click="cancelVerdict">取消</button>
      </form>
      <p v-if="activeThesisId === c.thesisId && reasonInvalid" class="ha-error">理由不能为空——它比结论更值钱</p>
    </article>

    <!-- ② 覆盖待定 / 静默标的 / 备忘到期：一行动作，不需要理由 -->
    <ul v-if="quickItems.length" class="ha-list">
      <li v-for="it in quickItems" :key="`${it.kind}:${it.targetId}`" class="ha-item">
        <span class="ha-kind" :class="`ha-kind-${it.kind}`">{{ KIND_LABELS[it.kind].short }}</span>
        <span class="ha-item-main">
          <span class="ha-item-title">{{ it.title }}</span>
          <span class="ha-item-detail">{{ it.detail }}</span>
        </span>

        <span class="ha-item-acts">
          <template v-if="it.kind === 'coverage_exit'">
            <button type="button" class="ha-btn ha-btn-sm" :disabled="busyId === it.targetId" @click="keepCoverage(it)">
              继续盯
            </button>
            <button
              v-if="confirmDropId !== it.targetId"
              type="button"
              class="ha-btn ha-btn-sm ha-btn-danger"
              :disabled="busyId === it.targetId"
              @click="confirmDropId = it.targetId"
            >
              不再盯
            </button>
            <!-- 移出覆盖会删行（连带把"为什么盯"沉到覆盖率史里），所以必须二次确认 -->
            <button
              v-else
              type="button"
              class="ha-btn ha-btn-sm ha-btn-danger on"
              :disabled="busyId === it.targetId"
              @click="dropCoverage(it)"
            >
              确认移出
            </button>
          </template>
          <template v-else-if="it.kind === 'watch_due'">
            <button type="button" class="ha-btn ha-btn-sm" :disabled="busyId === it.targetId" @click="finishWatch(it)">
              跟完了
            </button>
            <button type="button" class="ha-btn ha-btn-sm ha-btn-quiet" :disabled="busyId === it.targetId" @click="laterWatch(it)">
              再等等
            </button>
          </template>
          <template v-else>
            <button type="button" class="ha-btn ha-btn-sm" :disabled="busyId === it.targetId" @click="ackSilence(it)">
              知道了
            </button>
            <button type="button" class="ha-btn ha-btn-sm ha-btn-quiet" @click="openEntity(it.targetId)">
              去查源
            </button>
          </template>
        </span>
      </li>
    </ul>

    <p v-if="error" class="ha-error">{{ error }}</p>
  </section>
</template>

<script setup lang="ts">
/**
 * 首页就地处理区
 *
 * # 解决的是什么问题
 * 首页原来只有「待办列表 + 跳转按钮」，于是"推进一件事"的路径是：
 * 首页 → 切空间 → 找页签 → 找到那一条 → 处置。四步里三步是导航。
 * 本组件把那几类**不需要看原文就能下结论**的动作直接放到首页办掉。
 *
 * # 为什么只有这四类
 * 判据到期（有判据就有结论标准）、覆盖待定（要不要继续盯是纯决策）、
 * 静默标的（要么源断了要么真没事）、备忘到期（当初记下"到那天要看"的事到了）。
 * 财报要看公告原文，价格预警要看去行情，
 * 结构有偏要进复盘看证据结构——把它们搬到首页等于在首页开第二个工作台。
 *
 * # 与今日待办条的分工
 * `TodayBar` 仍是"清单 + 入口"，在阅读栏顶部也有一份；本组件只在首页出现，
 * 是清单之上的一层"能直接办"的补充。两边共用同一个 `workbench` store，
 * 处置后统一重拉，不做本地删除（counts 由后端算，本地删会出现计数不同步）。
 *
 * # 会话是懒创建的
 * 只有真正提交"已证实/已证伪/保持"时才 `thesis_review_start`（见 review store
 * 的 `ensureSessionId`）。否则光打开首页就会凭空多出一个进行中的复盘会话。
 */
import { computed, nextTick, ref, watch } from 'vue'
import { KIND_LABELS, useWorkbenchStore, type TodoItem } from '@/stores/workbench'
import { useReviewStore, type ReviewCard } from '@/stores/review'
import { useCoverageStore } from '@/stores/coverage'
import { useWatchStore } from '@/stores/watch'
import { useUiStore } from '@/stores/ui'
import { showPrompt } from '@/stores/modal'

/** 首页最多铺几张到期卡片：一张都没有时整块不渲染，多了会把这页变成复盘页 */
const DUE_LIMIT = 2
/** 覆盖待定静默天数：与后端 `COVERAGE_STALE_DAYS` 对齐，到期正好再问一次 */
const COVERAGE_SNOOZE_DAYS = 30
/** 静默标的天数：与后端 `SILENCE_DAYS` 对齐 */
const SILENCE_SNOOZE_DAYS = 14
/** 备忘到期「再等等」的天数：两周，与静默标的同一节律 */
const WATCH_SNOOZE_DAYS = 14

const workbenchStore = useWorkbenchStore()
const reviewStore = useReviewStore()
const coverageStore = useCoverageStore()
const watchStore = useWatchStore()
const uiStore = useUiStore()

/** 正在执行的条目（targetId 或 thesisId），用于防连点 */
const busyId = ref(0)
/** 错误文案（就地显示，不弹窗） */
const error = ref('')

/** 当前展开理由输入框的论点 ID（0 = 没有） */
const activeThesisId = ref(0)
/** 待提交的状态：confirmed / refuted */
const pendingStatus = ref<'confirmed' | 'refuted'>('refuted')
/** 理由草稿 */
const reasonDraft = ref('')
/** 理由为空时的高亮（提交过一次才亮，避免一展开就报错） */
const reasonInvalid = ref(false)
/** 理由输入框引用：展开后自动聚焦。
 *  用函数 ref 而不是 `ref<HTMLInputElement>`：输入框写在 `v-for` 里，
 *  模板 ref 会自动变成数组，取值处就得处理"空数组 / 单元素"两种形态。 */
const reasonInput = ref<HTMLTextAreaElement | null>(null)

function setReasonInput(el: unknown) {
  reasonInput.value = (el as HTMLTextAreaElement) ?? null
}
/** 「不再盯」的二次确认对象 */
const confirmDropId = ref(0)

/** 到期卡片（按逾期天数倒序，后端已排好） */
const dueCards = computed<ReviewCard[]>(() => (reviewStore.overview?.due ?? []).slice(0, DUE_LIMIT))

/** 能就地办的三类：覆盖待定、静默标的、备忘到期 */
const quickItems = computed<TodoItem[]>(() =>
  workbenchStore.visibleItems.filter(
    (i) => i.kind === 'coverage_exit' || i.kind === 'silence' || i.kind === 'watch_due',
  ),
)

/** 有没有东西可办（整块显隐） */
const hasAny = computed(() => dueCards.value.length > 0 || quickItems.value.length > 0)

/** 逾期文案：0 天是"今天到期"，不是"逾期 0 天" */
function dueLabel(days: number | null): string {
  if (days === null) return '到期'
  return days === 0 ? '今天到期' : `逾期 ${days} 天`
}

/** 展开理由输入框 */
async function beginVerdict(card: ReviewCard, status: 'confirmed' | 'refuted') {
  activeThesisId.value = card.thesisId
  pendingStatus.value = status
  reasonDraft.value = ''
  reasonInvalid.value = false
  await nextTick()
  reasonInput.value?.focus()
}

function cancelVerdict() {
  activeThesisId.value = 0
  reasonInvalid.value = false
}

/**
 * 处置之后的收尾
 *
 * 复盘四区不用在这里重拉：`reviewStore.mark` 内部已经 `refresh()` 过一次
 * （见 store 里 mark 的实现）。再调一次只是白跑一条 IPC，同时让"刷新时机"
 * 出现两个来源——以后改刷新策略就得改两处。
 */
async function afterMark() {
  await workbenchStore.load()
}

/**
 * 提交结论（已证实 / 已证伪）
 *
 * 理由必填是后端契约（`ReviewMarkInput.reason` 除 unchanged 外必须非空），
 * 这里只是把校验提前到输入框上，避免用户点完才看到报错。
 */
async function submitVerdict(card: ReviewCard) {
  const reason = reasonDraft.value.trim()
  if (!reason) {
    reasonInvalid.value = true
    return
  }
  busyId.value = card.thesisId
  error.value = ''
  try {
    const reviewId = await reviewStore.ensureSessionId()
    await reviewStore.mark({
      review_id: reviewId,
      thesis_id: card.thesisId,
      action: 'status',
      status: pendingStatus.value,
      reason,
    })
    activeThesisId.value = 0
    await afterMark()
  } catch (e) {
    error.value = `提交失败：${e instanceof Error ? e.message : String(e)}`
  } finally {
    busyId.value = 0
  }
}

/**
 * 保持不变
 *
 * `unchanged` 是唯一允许不填理由的动作（后端契约）：它的语义是"看过了，
 * 判据还没到能下结论的时候"，硬要理由会逼用户写"暂无"，那等于没有记录。
 */
async function keepAsIs(card: ReviewCard) {
  busyId.value = card.thesisId
  error.value = ''
  try {
    const reviewId = await reviewStore.ensureSessionId()
    await reviewStore.mark({
      review_id: reviewId,
      thesis_id: card.thesisId,
      action: 'unchanged',
    })
    await afterMark()
  } catch (e) {
    error.value = `提交失败：${e instanceof Error ? e.message : String(e)}`
  } finally {
    busyId.value = 0
  }
}

/** 继续盯：静默 30 天后重新评估（不改 coverage.updated_at，避免伪造"最近编辑"） */
async function keepCoverage(item: TodoItem) {
  busyId.value = item.targetId
  error.value = ''
  try {
    await workbenchStore.snooze(item, COVERAGE_SNOOZE_DAYS)
  } catch (e) {
    error.value = `操作失败：${e instanceof Error ? e.message : String(e)}`
  } finally {
    busyId.value = 0
  }
}

/** 不再盯：移出覆盖清单（实体与论点不动） */
async function dropCoverage(item: TodoItem) {
  busyId.value = item.targetId
  error.value = ''
  try {
    await coverageStore.remove(item.targetId)
    confirmDropId.value = 0
    await workbenchStore.load()
  } catch (e) {
    error.value = `移出失败：${e instanceof Error ? e.message : String(e)}`
  } finally {
    busyId.value = 0
  }
}

/** 静默标的「知道了」：14 天后再问（不是永久屏蔽——它可能真是条信号） */
async function ackSilence(item: TodoItem) {
  busyId.value = item.targetId
  error.value = ''
  try {
    await workbenchStore.snooze(item, SILENCE_SNOOZE_DAYS)
  } catch (e) {
    error.value = `操作失败：${e instanceof Error ? e.message : String(e)}`
  } finally {
    busyId.value = 0
  }
}

/** 去查源：打开该实体的仪表盘（与今日待办条的入口一致，不另造一条路径） */
function openEntity(entityId: number) {
  window.dispatchEvent(new CustomEvent('open-entity-dashboard', { detail: { entityId } }))
}

/**
 * 备忘到期「跟完了」
 *
 * 结论必填（后端会拒空的）："跟完了"和"忘了它"在半年后无法区分，
 * 这条记录就白记了。所以这里用输入弹窗要一句话，而不是点一下就落幕。
 *
 * @param item - 待办条目（`targetId` 是**备忘录 ID**，不是实体 ID）
 */
async function finishWatch(item: TodoItem) {
  const note = await showPrompt({
    title: '跟完了',
    message: `${item.title.replace(/^该看了：/, '')}\n跟出了什么？写一句结论（必填）：`,
  })
  if (!note?.trim()) return
  busyId.value = item.targetId
  error.value = ''
  try {
    await watchStore.close({
      id: item.targetId,
      status: 'done',
      resolved_note: note.trim(),
    })
    await workbenchStore.load()
  } catch (e) {
    error.value = `落幕失败：${e instanceof Error ? e.message : String(e)}`
  } finally {
    busyId.value = 0
  }
}

/**
 * 备忘到期「再等等」
 *
 * 走静默而不是改到期日：静默是"这两周先别提醒"，到期日仍然记着当初说的那天。
 * 改到期日会把"我原以为那天能知道"这个信息抹掉。
 *
 * @param item - 待办条目（`targetId` 是备忘录 ID，静默键按它算）
 */
async function laterWatch(item: TodoItem) {
  busyId.value = item.targetId
  error.value = ''
  try {
    await workbenchStore.snooze(item, WATCH_SNOOZE_DAYS)
  } catch (e) {
    error.value = `操作失败：${e instanceof Error ? e.message : String(e)}`
  } finally {
    busyId.value = 0
  }
}

/** 看证据：进复盘页（那里才有证据结构和完整卡片） */
function gotoReview() {
  uiStore.setMainView('review')
}

/** 卡片离场后清掉残留的展开态，避免"下一张卡莫名处于输入中" */
watch(dueCards, (list) => {
  if (activeThesisId.value && !list.some((c) => c.thesisId === activeThesisId.value)) {
    activeThesisId.value = 0
  }
})

/** 挂载时取一次复盘四区（只读，不建会话） */
void reviewStore.refresh().catch(() => {
  /* 首页是入口页：复片区取失败不影响其它两段，错误留空即可 */
})
</script>

<style scoped>
.ha {
  display: flex;
  flex-direction: column;
  gap: var(--sp-2);
  padding: var(--sp-3);
  border: 1px solid var(--border);
  border-radius: var(--r-md);
  background: var(--surface);
}

.ha-head {
  display: flex;
  align-items: baseline;
  gap: var(--sp-2);
}
.ha-title {
  margin: 0;
  font-size: var(--fs-sm);
  font-weight: 500;
  color: var(--text-primary);
}
.ha-hint {
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
}

/* ── 判据到期卡片 ── */
.ha-card {
  display: flex;
  flex-direction: column;
  gap: var(--sp-1);
  padding: var(--sp-2) var(--sp-3);
  border: 1px solid var(--border);
  border-left: 2px solid var(--warning);
  border-radius: var(--r-sm);
  background: var(--surface-muted);
}
.ha-card-head {
  display: flex;
  align-items: center;
  gap: var(--sp-1);
  flex-wrap: wrap;
}
.ha-entity {
  font-size: var(--fs-xs);
  font-weight: 500;
  color: var(--text-secondary);
}
.ha-badge {
  padding: 0 var(--sp-1);
  border-radius: var(--r-sm);
  font-size: var(--fs-xs);
  color: var(--primary-text);
  background: var(--primary-soft);
  font-variant-numeric: tabular-nums;
}
.ha-badge-quiet {
  color: var(--text-tertiary);
  background: transparent;
}
.ha-statement {
  margin: 0;
  font-size: var(--fs-md);
  line-height: 1.55;
  color: var(--text-primary);
}
.ha-falsifier {
  margin: 0;
  font-size: var(--fs-sm);
  line-height: 1.5;
  color: var(--text-secondary);
}
.ha-f-label {
  margin-right: var(--sp-1);
  color: var(--text-tertiary);
}
.ha-meta {
  margin: 0;
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
  font-variant-numeric: tabular-nums;
}

/* ── 动作行 ── */
.ha-acts,
.ha-item-acts {
  display: flex;
  align-items: center;
  gap: var(--sp-1);
  flex-wrap: wrap;
}
.ha-acts {
  margin-top: var(--sp-1);
}
.ha-btn {
  padding: 2px var(--sp-2);
  border: 1px solid var(--border);
  border-radius: var(--r-sm);
  background: var(--surface);
  color: var(--text-primary);
  font-size: var(--fs-xs);
  line-height: 1.7;
  cursor: pointer;
  white-space: nowrap;
}
.ha-btn:hover:not(:disabled) {
  border-color: var(--primary);
  color: var(--primary);
}
.ha-btn:disabled {
  opacity: 0.5;
  cursor: default;
}
.ha-btn-primary {
  border-color: var(--primary);
  color: var(--primary);
}
.ha-btn-quiet {
  border-color: transparent;
  background: transparent;
  color: var(--text-secondary);
}
.ha-btn-danger:hover:not(:disabled) {
  border-color: var(--danger-text);
  color: var(--danger-text);
}
.ha-btn-danger.on {
  border-color: var(--danger-text);
  color: var(--danger-text);
  font-weight: 500;
}
.ha-btn-sm {
  padding: 1px var(--sp-2);
}

/* ── 理由输入 ── */
.ha-reason {
  display: flex;
  align-items: center;
  gap: var(--sp-1);
  margin-top: var(--sp-1);
}
.ha-input {
  flex: 1 1 auto;
  min-width: 0;
  padding: 3px var(--sp-2);
  border: 1px solid var(--border);
  border-radius: var(--r-sm);
  background: var(--surface);
  color: var(--text-primary);
  font-size: var(--fs-sm);
  font-family: inherit;
  /* textarea：多行理由要能撑开并可拖拽 */
  line-height: 1.5;
  resize: vertical;
}
.ha-input:focus {
  outline: none;
  border-color: var(--primary);
}
.ha-input.invalid {
  border-color: var(--danger-text);
}

/* ── 覆盖 / 静默列表 ── */
.ha-list {
  margin: 0;
  padding: 0;
  list-style: none;
  display: flex;
  flex-direction: column;
  gap: var(--sp-1);
}
.ha-item {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  padding: var(--sp-1) 0;
  border-top: 1px solid var(--border);
}
.ha-kind {
  flex-shrink: 0;
  padding: 0 var(--sp-1);
  border-radius: var(--r-sm);
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
  background: var(--surface-muted);
}
.ha-item-main {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 1px;
}
.ha-item-title {
  font-size: var(--fs-sm);
  color: var(--text-primary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.ha-item-detail {
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.ha-error {
  margin: 0;
  font-size: var(--fs-xs);
  color: var(--danger-text);
}
</style>
