<template>
  <!-- 待跟踪备忘录：「论点」页签里的第二段（与「判断」分段并列）。
       两者是同一件事的两个成熟度——都是"我对这家公司的看法"，
       拆成两个页签反而错；这个判断与当初把覆盖从实体页签里拆出去不是一回事
       （那次的理由是配置与台账心智不同）。

       记是冲动：新建表单直接内联在顶部，一步之内能记下，不弹窗。
       弹窗会让人"等一下再记"，而"等一下"之后通常就不记了。 -->
  <div class="wn">
    <header class="wn-head">
      <div class="wn-title-row">
        <h2>待跟</h2>
        <span v-if="openNotes.length > 0" class="wn-count">{{ openNotes.length }} 件在跟</span>
        <span class="wn-spacer"></span>
        <button class="btn btn-primary btn-sm" type="button" @click="toggleAdd">
          {{ adding ? '取消' : '+ 记一条' }}
        </button>
      </div>
      <p class="wn-tip">
        记的是<b>还没成型</b>的东西："下季度看它毛利率守不守得住"、"等新厂投产"。
        它既不是判断（判断会进准确率统计），也不是判据（判据绑在判断上）。
        跟出结论之后可以升级成判断，这条备忘的来龙去脉在编年史里仍然连得上。
      </p>
    </header>

    <!-- 新建表单：标的必填。没有归属的条目三个月后自己都不知道在说谁，
         而且进不了任何编年史，只会变成只增不减的堆积。 -->
    <div v-if="adding" class="wn-add">
      <div class="wn-add-grid">
        <label class="wn-field">
          <span>盯哪个标的</span>
          <AppSelect v-model="form.entityId" :options="entityOptions" placeholder="选一个标的" />
        </label>
        <label class="wn-field">
          <span>什么时候该看（可不填）</span>
          <input v-model="form.dueAt" class="form-input" type="date" />
        </label>
      </div>
      <label class="wn-field">
        <span>要跟踪什么（一句话）</span>
        <input
          v-model="form.title"
          class="form-input"
          maxlength="200"
          placeholder="例：下季度看毛利率守不守得住"
          data-autofocus
          @keydown.enter.prevent="submitAdd"
        />
      </label>
      <label class="wn-field">
        <span>为什么盯 / 怎么才算跟完了（可不填）</span>
        <input
          v-model="form.detail"
          class="form-input"
          maxlength="1000"
          placeholder="例：跌破 20% 就说明价格战已经打到毛利了"
        />
      </label>
      <div class="wn-add-actions">
        <span v-if="addError" class="wn-error">{{ addError }}</span>
        <span class="wn-spacer"></span>
        <button class="btn btn-default btn-sm" type="button" @click="adding = false">取消</button>
        <button
          class="btn btn-primary btn-sm"
          type="button"
          :disabled="!canAdd || saving"
          @click="submitAdd"
        >
          {{ saving ? '保存中…' : '记下' }}
        </button>
      </div>
      <p v-if="entities.entities.length === 0" class="wn-note">
        还没有实体。备忘录必须挂在标的上——先去「实体管理」加一个。
      </p>
    </div>

    <div v-if="store.error" class="wn-error-box">{{ store.error }}</div>
    <div v-if="store.loading && store.notes.length === 0" class="wn-empty">加载中…</div>

    <div v-else-if="store.notes.length === 0" class="wn-empty">
      <p class="wn-empty-title">还没有要跟的事</p>
      <p class="wn-empty-desc">
        读到"这事得等下季度才知道"的时候记一条。记下来之后它会进首页待办，
        到那天提醒你看一眼；跟完了写一句结论，编年史里就有这段时间的痕迹。
      </p>
    </div>

    <template v-else>
      <ul v-if="openNotes.length" class="wn-list">
        <li v-for="n in openNotes" :key="n.id" class="wn-item">
          <div class="wn-row">
            <span class="wn-entity">{{ n.entityName }}</span>
            <span class="wn-due" :class="dueClass(n)">{{ dueLabel(n) }}</span>
            <span class="wn-spacer"></span>
            <button
              class="btn btn-default btn-sm"
              type="button"
              :disabled="busyId === n.id"
              @click="openPromote(n)"
            >
              写成判断
            </button>
            <button
              class="btn btn-default btn-sm"
              type="button"
              :disabled="busyId === n.id"
              @click="closeDone(n)"
            >
              跟完了
            </button>
            <button
              class="btn btn-default btn-sm wn-quiet"
              type="button"
              :disabled="busyId === n.id"
              @click="closeDropped(n)"
            >
              不跟了
            </button>
          </div>
          <p class="wn-title">{{ n.title }}</p>
          <p v-if="n.detail" class="wn-detail">{{ n.detail }}</p>

          <!-- 升级成判断：就地展开，不弹窗。
               判断句预填备忘标题——用户写备忘时用的就是自己的话，
               让他重打一遍等于惩罚"当时没想清楚"。 -->
          <div v-if="promotingId === n.id" class="wn-promote">
            <label class="wn-field">
              <span>这句话作为判断（可以改）</span>
              <textarea
                v-model="promoteStatement"
                class="form-input wn-textarea"
                rows="2"
                maxlength="400"
              ></textarea>
            </label>
            <div class="wn-conf">
              <span class="wn-conf-label">初始置信</span>
              <button
                v-for="i in 5"
                :key="i"
                type="button"
                class="btn btn-icon btn-mini btn-round wn-conf-dot"
                :class="{ on: i <= promoteConfidence }"
                :aria-label="`${i} 分 · ${CONFIDENCE_HINT[i]}`"
                :aria-pressed="i === promoteConfidence"
                @click="promoteConfidence = i"
              >
                {{ i }}
              </button>
              <span class="wn-conf-text">{{ CONFIDENCE_HINT[promoteConfidence] }}</span>
            </div>
            <div class="wn-add-actions">
              <span v-if="promoteError" class="wn-error">{{ promoteError }}</span>
              <span class="wn-spacer"></span>
              <button class="btn btn-default btn-sm" type="button" @click="promotingId = 0">
                取消
              </button>
              <button
                class="btn btn-primary btn-sm"
                type="button"
                :disabled="!canPromote || busyId === n.id"
                @click="submitPromote(n)"
              >
                立论并关联
              </button>
            </div>
          </div>
        </li>
      </ul>

      <!-- 已落幕的默认收起：它们是历史，看的时候是"我当初跟出了什么"，
           不该和在跟的事抢首屏。 -->
      <details v-if="closedNotes.length" class="wn-closed">
        <summary>已落幕 {{ closedNotes.length }} 条</summary>
        <ul class="wn-list">
          <li v-for="n in closedNotes" :key="n.id" class="wn-item is-closed">
            <div class="wn-row">
              <span class="wn-entity">{{ n.entityName }}</span>
              <span class="wn-status" :class="`s-${n.status}`">
                {{ WATCH_STATUS_LABEL[n.status] }}
              </span>
              <span class="wn-spacer"></span>
              <button
                class="btn btn-default btn-sm wn-quiet"
                type="button"
                :disabled="busyId === n.id"
                @click="reopen(n)"
              >
                重新打开
              </button>
              <button
                class="btn btn-default btn-sm wn-quiet wn-danger"
                type="button"
                :disabled="busyId === n.id"
                @click="removeNote(n)"
              >
                删除
              </button>
            </div>
            <p class="wn-title">{{ n.title }}</p>
            <p v-if="n.resolvedNote" class="wn-resolved"><b>结论</b>{{ n.resolvedNote }}</p>
            <p v-else class="wn-resolved is-empty">（没写结论）</p>
          </li>
        </ul>
      </details>
    </template>
  </div>
</template>

<script setup lang="ts">
/**
 * 待跟踪备忘录列表（「论点」页签 · 「待跟」分段）
 *
 * # 职责
 * 列出在跟的事、就地新建、落幕（跟完 / 不跟了）、重开、升级成判断。
 *
 * # 为什么新建是内联而不是弹窗
 * 记备忘是冲动行为：读到"这事得等下季度才知道"的那一秒就得记下来。
 * 弹窗的"点开 → 填 → 保存 → 关掉"四步会把冲动磨掉，
 * 而立论用弹窗恰恰相反——立论需要停顿，两者不该用同一种交互。
 *
 * # 为什么落幕不弹二次确认
 * `done` / `dropped` 都能 `reopen`，且落幕时写下的结论会留在编年史里。
 * 为一个可撤销的动作加确认框，等于训练用户无条件点"确定"。
 * 唯一不可撤销的是删除，而删除放在已落幕区、默认收起。
 *
 * # 为什么升级成判断要回填 `thesisId`
 * 这是备忘与判断之间唯一的连接：编年史靠它把"当初为什么开始跟"
 * 和"后来判断对不对"接成一条线。不回填的话，升级过的备忘和判断
 * 在时间线上就是两件互不相识的事。
 */
import { computed, onMounted, reactive, ref } from 'vue'
import AppSelect, { type SelectOption } from '@/components/AppSelect.vue'
import { useWatchStore, WATCH_STATUS_LABEL, type WatchNote } from '@/stores/watch'
import { useEntitiesStore } from '@/stores/entities'
import { useThesesStore, CONFIDENCE_HINT } from '@/stores/theses'
import { useToastStore } from '@/stores/toast'
import { showConfirm, showPrompt } from '@/stores/modal'

const props = defineProps<{
  /**
   * 挂载时是否直接展开「记一条」表单
   *
   * 来自命令面板的「记一条待跟」：记是冲动，落在列表上还要用户自己再点一次
   * 「+ 记一条」，那股劲通常就没了。
   */
  openAdd?: boolean
}>()

const store = useWatchStore()
const entities = useEntitiesStore()
const theses = useThesesStore()
const toast = useToastStore()

/** 新建表单开关 */
const adding = ref(false)
const saving = ref(false)
const addError = ref('')

const form = reactive({
  /** 空串 = 未选（AppSelect 的 v-model 只吃 string | number） */
  entityId: '' as string | number,
  title: '',
  detail: '',
  /** `YYYY-MM-DD`；空串 = 不定期 */
  dueAt: '',
})

/** 正在执行动作的条目 ID（防连点） */
const busyId = ref(0)

/** 正在升级成判断的条目 ID（0 = 没有） */
const promotingId = ref(0)
const promoteStatement = ref('')
const promoteConfidence = ref(3)
const promoteError = ref('')

const entityOptions = computed<SelectOption[]>(() =>
  entities.entities.map(e => ({ value: e.id, label: e.name })),
)

const canAdd = computed(
  () => form.title.trim().length > 0 && form.entityId !== '',
)

/** 在跟的（后端已排好序：open 在前、有到期日的在前） */
const openNotes = computed(() => store.notes.filter(n => n.status === 'open'))
const closedNotes = computed(() => store.notes.filter(n => n.status !== 'open'))

/**
 * 到期文案
 *
 * 三档分开说：没写日期是"不定期"（合法状态，不能显示成"逾期"），
 * 还没到是"还有 N 天"，到了/过了才是"今天到期 / 逾期 N 天"。
 */
function dueLabel(n: WatchNote): string {
  if (n.dueAt === null || n.dueAt === '') return '不定期'
  const d = n.overdueDays
  if (d === null) return n.dueAt
  if (d < 0) return `${n.dueAt.slice(5)} · 还有 ${-d} 天`
  if (d === 0) return '今天到期'
  return `逾期 ${d} 天`
}

/** 到期徽标色调：逾期警示、今天到期次之、其余中性 */
function dueClass(n: WatchNote): string {
  const d = n.overdueDays
  if (d === null || d < 0) return 'is-normal'
  return d === 0 ? 'is-today' : 'is-overdue'
}

function toggleAdd() {
  adding.value = !adding.value
  form.entityId = entities.entities[0]?.id ?? ''
  form.title = ''
  form.detail = ''
  form.dueAt = ''
  addError.value = ''
}

/** 提交新建 */
async function submitAdd() {
  if (!canAdd.value || saving.value) return
  saving.value = true
  addError.value = ''
  try {
    await store.create({
      entity_id: Number(form.entityId),
      title: form.title.trim(),
      detail: form.detail.trim(),
      // 空串就是"不定期"：后端用 NULLIF 把空串落成 NULL
      due_at: form.dueAt,
    })
    adding.value = false
    toast.show('记下了，到那天会进首页待办')
  } catch (e) {
    // 就地显示：日期格式 / 标题为空这类错误必须出现在填的地方
    addError.value = e instanceof Error ? e.message : String(e)
  } finally {
    saving.value = false
  }
}

/** 展开「写成判断」 */
function openPromote(n: WatchNote) {
  if (promotingId.value === n.id) {
    promotingId.value = 0
    return
  }
  promotingId.value = n.id
  promoteStatement.value = n.title
  promoteConfidence.value = 3
  promoteError.value = ''
}

const canPromote = computed(() => promoteStatement.value.trim().length > 0)

/**
 * 立论并回填关联
 *
 * 先建论点再回填：建失败就没有可关联的东西；回填失败时判断已经存在，
 * 提示用户手动去关联比把判断删掉好——判断是更贵的东西。
 */
async function submitPromote(n: WatchNote) {
  if (!canPromote.value) return
  busyId.value = n.id
  promoteError.value = ''
  try {
    const thesisId = await theses.create({
      statement: promoteStatement.value.trim(),
      entityId: n.entityId,
      confidence: promoteConfidence.value,
    })
    try {
      await store.linkThesis(n.id, thesisId)
      toast.show('已立论并关联——这条备忘的来龙去脉会接进编年史')
    } catch (e) {
      toast.show(`判断已建好，但关联失败：${e instanceof Error ? e.message : String(e)}`)
    }
    promotingId.value = 0
  } catch (e) {
    promoteError.value = e instanceof Error ? e.message : String(e)
  } finally {
    busyId.value = 0
  }
}

/**
 * 跟完了
 *
 * 结论必填（后端会拒空的）："跟完了"和"忘了它"在半年后无法区分，
 * 这条记录就白记了。这里用输入弹窗要一句话，而不是给个默认值了事。
 */
async function closeDone(n: WatchNote) {
  const note = await showPrompt({
    title: '跟完了',
    message: `「${n.title.slice(0, 40)}${n.title.length > 40 ? '…' : ''}」\n跟出了什么？写一句结论（必填）：`,
  })
  if (!note?.trim()) return
  busyId.value = n.id
  try {
    await store.close({ id: n.id, status: 'done', resolved_note: note.trim() })
  } catch (e) {
    toast.show(`落幕失败：${e instanceof Error ? e.message : String(e)}`)
  } finally {
    busyId.value = 0
  }
}

/** 不跟了（可以不写结论："没意义"本身就是结论） */
async function closeDropped(n: WatchNote) {
  busyId.value = n.id
  try {
    await store.close({ id: n.id, status: 'dropped', resolved_note: '' })
    toast.show('已标记为不跟了（可随时重新打开）')
  } catch (e) {
    toast.show(`操作失败：${e instanceof Error ? e.message : String(e)}`)
  } finally {
    busyId.value = 0
  }
}

/** 重新打开（结论清空——重开意味着上次那个结论不算数了） */
async function reopen(n: WatchNote) {
  busyId.value = n.id
  try {
    await store.reopen(n.id)
  } catch (e) {
    toast.show(`重新打开失败：${e instanceof Error ? e.message : String(e)}`)
  } finally {
    busyId.value = 0
  }
}

/**
 * 删除
 *
 * 唯一不可撤销的动作，所以要二次确认。删除只影响这条备忘本身，
 * 已经升级出去的判断不受影响（判断是更贵的东西，不该被备忘牵连）。
 */
async function removeNote(n: WatchNote) {
  const ok = await showConfirm({
    title: '删除这条备忘',
    message: `「${n.title.slice(0, 40)}${n.title.length > 40 ? '…' : ''}」\n删除后无法恢复。已经升级出去的判断不受影响。`,
  })
  if (!ok) return
  busyId.value = n.id
  try {
    await store.remove(n.id)
  } catch (e) {
    toast.show(`删除失败：${e instanceof Error ? e.message : String(e)}`)
  } finally {
    busyId.value = 0
  }
}

onMounted(() => {
  if (entities.entities.length === 0) void entities.loadEntities()
  void store.load().catch(() => {
    /* 错误已写入 store.error，模板会显示 */
  })
  // 命令面板的「记一条待跟」：落地即展开表单，不让用户再点一次
  if (props.openAdd) toggleAdd()
})
</script>

<style scoped>
.wn {
  display: flex;
  flex-direction: column;
  min-height: 0;
  flex: 1;
  gap: var(--sp-3);
  padding: var(--sp-4) var(--sp-5);
  overflow-y: auto;
  overscroll-behavior: contain;
}

.wn-head {
  display: flex;
  flex-direction: column;
  gap: var(--sp-2);
  flex-shrink: 0;
}
.wn-title-row {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
}
.wn-title-row h2 {
  margin: 0;
  font-size: var(--fs-modal-section);
  font-weight: 600;
  color: var(--text-primary);
}
.wn-count {
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
  white-space: nowrap;
}
/* 行内弹性占位：把按钮推到右侧。用 flex 而不是 margin-left:auto，
   后者在内容溢出时不会收缩，会把右侧按钮顶出容器 */
.wn-spacer {
  flex: 1 1 auto;
  min-width: 0;
}
.wn-tip {
  margin: 0;
  font-size: var(--fs-modal-meta);
  line-height: var(--lh-modal-meta);
  color: var(--text-tertiary);
}
.wn-tip b {
  font-weight: 500;
  color: var(--text-secondary);
}

.wn-add {
  display: flex;
  flex-direction: column;
  gap: var(--sp-2);
  padding: var(--sp-3);
  border: 1px solid var(--float-edge);
  border-radius: var(--r-md);
  background: var(--fill);
}
.wn-add-grid {
  display: grid;
  grid-template-columns: 1fr 180px;
  gap: var(--sp-3);
}
.wn-field {
  display: flex;
  flex-direction: column;
  gap: var(--sp-05);
}
.wn-field > span {
  font-size: var(--fs-modal-label);
  color: var(--text-tertiary);
}
.wn-textarea {
  height: auto;
  padding: var(--sp-15);
  line-height: 1.5;
  resize: vertical;
}
.wn-add-actions {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
}
.wn-note {
  margin: 0;
  font-size: var(--fs-modal-meta);
  color: var(--warning-text);
}
.wn-error {
  font-size: var(--fs-modal-label);
  color: var(--danger-text);
}
.wn-error-box {
  padding: var(--sp-2) var(--sp-3);
  border-radius: var(--r-sm);
  background: color-mix(in srgb, var(--danger) 10%, transparent);
  color: var(--danger-text);
  font-size: var(--fs-modal-label);
}

.wn-empty {
  padding: var(--sp-6) var(--sp-2);
  text-align: center;
}
.wn-empty-title {
  margin: 0 0 var(--sp-2);
  font-size: var(--fs-modal-body);
  color: var(--text-primary);
}
.wn-empty-desc {
  margin: 0 auto;
  max-width: 34em;
  font-size: var(--fs-modal-label);
  line-height: 1.6;
  color: var(--text-tertiary);
}

.wn-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: var(--sp-2);
}
.wn-item {
  padding: var(--sp-3);
  border: 1px solid var(--float-edge);
  border-radius: var(--r-md);
  background: var(--fill);
}
.wn-item.is-closed {
  opacity: 0.72;
}
.wn-row {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  flex-wrap: wrap;
}
.wn-entity {
  flex-shrink: 0;
  font-size: var(--fs-modal-meta);
  font-weight: 500;
  color: var(--text-secondary);
}
/* 到期徽标三档：逾期警示、今天到期次之、其余中性。
   只靠文字区分不够——扫一眼时颜色才是第一信号 */
.wn-due {
  flex-shrink: 0;
  padding: var(--sp-025) var(--sp-2);
  border-radius: var(--r-sm);
  font-size: var(--fs-modal-meta);
  white-space: nowrap;
  font-variant-numeric: tabular-nums;
}
.wn-due.is-normal {
  background: var(--hover-bg);
  color: var(--text-tertiary);
}
.wn-due.is-today {
  background: color-mix(in srgb, var(--primary) 16%, transparent);
  color: var(--primary-text);
}
.wn-due.is-overdue {
  background: color-mix(in srgb, var(--warning) 16%, transparent);
  color: var(--warning-text);
}
.wn-status {
  flex-shrink: 0;
  padding: var(--sp-025) var(--sp-2);
  border-radius: var(--r-sm);
  font-size: var(--fs-modal-meta);
  white-space: nowrap;
  background: var(--hover-bg);
  color: var(--text-tertiary);
}
.wn-status.s-done {
  background: color-mix(in srgb, var(--primary) 14%, transparent);
  color: var(--primary-text);
}
.wn-title {
  margin: var(--sp-2) 0 0;
  font-size: var(--fs-modal-body);
  line-height: 1.55;
  color: var(--text-primary);
}
.wn-detail {
  margin: var(--sp-1) 0 0;
  font-size: var(--fs-modal-label);
  line-height: 1.6;
  color: var(--text-secondary);
}
.wn-resolved {
  margin: var(--sp-1) 0 0;
  font-size: var(--fs-modal-label);
  line-height: 1.6;
  color: var(--text-secondary);
}
.wn-resolved b {
  display: inline-block;
  min-width: 2.5em;
  margin-right: var(--sp-2);
  font-weight: 500;
  color: var(--text-tertiary);
}
.wn-resolved.is-empty {
  color: var(--text-tertiary);
}
.wn-quiet {
  color: var(--text-secondary);
}
.wn-danger {
  color: var(--danger-text);
}

.wn-promote {
  margin-top: var(--sp-3);
  padding-top: var(--sp-3);
  border-top: 1px dashed var(--float-edge);
  display: flex;
  flex-direction: column;
  gap: var(--sp-2);
}
.wn-conf {
  display: flex;
  align-items: center;
  gap: var(--sp-1);
}
.wn-conf-label {
  font-size: var(--fs-modal-label);
  color: var(--text-tertiary);
  margin-right: var(--sp-1);
}
.wn-conf-dot.on {
  background: var(--primary-tint);
  color: var(--primary-text);
}
.wn-conf-text {
  margin-left: var(--sp-2);
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
}

.wn-closed {
  margin-top: var(--sp-2);
}
.wn-closed > summary {
  cursor: pointer;
  font-size: var(--fs-modal-label);
  color: var(--text-tertiary);
  padding: var(--sp-1) 0;
}
.wn-closed > .wn-list {
  margin-top: var(--sp-2);
}
</style>
