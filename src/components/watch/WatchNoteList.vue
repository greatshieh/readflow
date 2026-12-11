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
        <span>这一轮要跟什么（一句话概括）</span>
        <textarea
          v-model="form.title"
          class="form-input form-textarea"
          rows="2"
          maxlength="200"
          placeholder="例：下季度财报出来看这几件事"
          data-autofocus
          @keydown.ctrl.enter.prevent="submitAdd"
          @keydown.meta.enter.prevent="submitAdd"
        ></textarea>
      </label>
      <!-- 跟踪点：一轮跟踪里要看的几件事。
           标题是概括，点才是具体要看的；每点各有一句结论、成熟时间也不同，
           塞进标题一句话里就都没地方放了。 -->
      <div class="wn-field">
        <span>具体要跟哪几件事（可不填，之后也能补）</span>
        <div v-for="(_, i) in form.items" :key="i" class="wn-item-draft">
          <span class="wn-item-no">{{ i + 1 }}</span>
          <textarea
            v-model="form.items[i]"
            class="form-input form-textarea"
            rows="1"
            maxlength="200"
            :placeholder="i === 0 ? '例：毛利率守不守得住' : '再加一件'"
          ></textarea>
          <button
            class="btn btn-default btn-sm wn-quiet"
            type="button"
            aria-label="去掉这一条"
            @click="form.items.splice(i, 1)"
          >
            ×
          </button>
        </div>
        <button
          v-if="form.items.length < MAX_ITEMS"
          class="btn btn-default btn-sm wn-add-item"
          type="button"
          @click="form.items.push('')"
        >
          + 再加一件
        </button>
      </div>
      <label class="wn-field">
        <span>为什么盯 / 怎么才算跟完了（可不填）</span>
        <textarea
          v-model="form.detail"
          class="form-input form-textarea"
          rows="3"
          maxlength="1000"
          placeholder="例：跌破 20% 就说明价格战已经打到毛利了"
        ></textarea>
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
            <span v-if="formatDateUtc(n.createdAt)" class="wn-at">
              记于 {{ formatDateUtc(n.createdAt) }}
            </span>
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

          <!-- 跟踪点：这轮要看的几件事。
               点级「已看」不等于备忘落幕——部分看完继续跟是常态，
               所以这里不提供"全部看完就自动落幕"的动作。 -->
          <ul v-if="n.items.length" class="wn-items">
            <li
              v-for="it in n.items"
              :key="it.id"
              class="wn-item-row"
              :class="{ 'is-done': it.resolvedAt !== null }"
            >
              <button
                class="wn-check"
                type="button"
                :aria-pressed="it.resolvedAt !== null"
                :aria-label="it.resolvedAt !== null ? '取消已看' : '标为已看'"
                :disabled="busyId === n.id"
                @click="toggleItem(n, it)"
              >
                {{ it.resolvedAt !== null ? '✓' : '' }}
              </button>
              <div class="wn-item-body">
                <span class="wn-item-text">{{ it.text }}</span>
                <!-- 什么时候看的：点级「已看」本身就是一个时点，
                     不写出来就只剩一个勾，半年后分不清是几时看的。 -->
                <span v-if="it.resolvedAt && formatDateUtc(it.resolvedAt)" class="wn-item-at">
                  {{ formatDateUtc(it.resolvedAt) }}看
                </span>
                <span v-if="it.thesisId" class="wn-item-linked">已写成判断</span>
                <p v-if="it.resolvedNote" class="wn-item-note">{{ it.resolvedNote }}</p>
                <!-- 写结论：就地展开，不弹窗。showPrompt 是单行的，
                     而一句结论常常要写两行（"守住了，但靠的是一次性收益"）。 -->
                <div v-if="notingItemId === it.id" class="wn-item-noting">
                  <textarea
                    ref="itemNoteInput"
                    v-model="itemNoteDraft"
                    class="form-input form-textarea"
                    rows="2"
                    maxlength="500"
                    placeholder="看出了什么？写一句（可留空）"
                  ></textarea>
                  <div class="wn-item-noting-actions">
                    <button
                      class="btn btn-default btn-sm wn-quiet"
                      type="button"
                      @click="notingItemId = 0"
                    >
                      取消
                    </button>
                    <button
                      class="btn btn-primary btn-sm"
                      type="button"
                      :disabled="busyId === n.id"
                      @click="saveItemNote(n, it)"
                    >
                      记下
                    </button>
                  </div>
                </div>
              </div>
              <span class="wn-spacer"></span>
              <button
                class="btn btn-default btn-sm wn-quiet"
                type="button"
                :disabled="busyId === n.id"
                @click="openItemNote(it)"
              >
                {{ it.resolvedNote ? '改结论' : '写结论' }}
              </button>
              <button
                class="btn btn-default btn-sm wn-quiet"
                type="button"
                :disabled="busyId === n.id || it.thesisId !== null"
                :title="it.thesisId !== null ? '已经写成判断了' : '把这一条升级成判断'"
                @click="openPromoteItem(n, it)"
              >
                写成判断
              </button>
              <button
                class="btn btn-default btn-sm wn-quiet wn-danger"
                type="button"
                :disabled="busyId === n.id"
                aria-label="删掉这个点"
                @click="removeItem(n, it)"
              >
                ×
              </button>
            </li>
          </ul>

          <!-- 补一个点：就地一行。备忘记下之后再想到"还有一件也得看"是常态，
               逼用户回新建表单重填标的与到期日等于惩罚这个行为。 -->
          <div v-if="addingItemNoteId === n.id" class="wn-item-add">
            <textarea
              ref="newItemInput"
              v-model="newItemText"
              class="form-input form-textarea"
              rows="1"
              maxlength="200"
              placeholder="这一件要跟什么？"
              @keydown.ctrl.enter.prevent="submitAddItem(n)"
              @keydown.meta.enter.prevent="submitAddItem(n)"
            ></textarea>
            <button
              class="btn btn-default btn-sm wn-quiet"
              type="button"
              @click="addingItemNoteId = 0"
            >
              取消
            </button>
            <button
              class="btn btn-primary btn-sm"
              type="button"
              :disabled="!newItemText.trim() || busyId === n.id"
              @click="submitAddItem(n)"
            >
              加进去
            </button>
          </div>
          <button
            v-else-if="n.items.length < MAX_ITEMS"
            class="btn btn-default btn-sm wn-quiet wn-add-item"
            type="button"
            @click="openAddItem(n)"
          >
            + 加一个点
          </button>

          <!-- 升级成判断：就地展开，不弹窗。
               判断句预填来源文字——用户写备忘时用的就是自己的话，
               让他重打一遍等于惩罚"当时没想清楚"。
               整条与单个点共用这一块表单（`promoteTarget` 记着在给谁升级）：
               渲染两份会让两处措辞与校验迟早分叉。 -->
          <div v-if="promoteTarget && promoteTarget.noteId === n.id" class="wn-promote">
            <p class="wn-promote-from">正在把「{{ promoteTarget.source }}」写成判断</p>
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
              <button class="btn btn-default btn-sm" type="button" @click="promoteTarget = null">
                取消
              </button>
              <button
                class="btn btn-primary btn-sm"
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
              <span v-if="n.closedAt && formatDateUtc(n.closedAt)" class="wn-at">
                落幕于 {{ formatDateUtc(n.closedAt) }}
              </span>
              <span v-if="formatDateUtc(n.createdAt)" class="wn-at">
                记于 {{ formatDateUtc(n.createdAt) }}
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
            <!-- 已落幕的点是只读的历史：当初跟的是哪几件事、各自看出了什么。
                 不给勾选与删除——整条已落幕时点也是历史，改它等于无声重写。 -->
            <ul v-if="n.items.length" class="wn-items">
              <li
                v-for="it in n.items"
                :key="it.id"
                class="wn-item-row"
                :class="{ 'is-done': it.resolvedAt !== null }"
              >
                <span class="wn-check is-static">{{ it.resolvedAt !== null ? '✓' : '' }}</span>
                <div class="wn-item-body">
                  <span class="wn-item-text">{{ it.text }}</span>
                  <span v-if="it.resolvedAt && formatDateUtc(it.resolvedAt)" class="wn-item-at">
                    {{ formatDateUtc(it.resolvedAt) }}看
                  </span>
                  <span v-if="it.thesisId" class="wn-item-linked">已写成判断</span>
                  <p v-if="it.resolvedNote" class="wn-item-note">{{ it.resolvedNote }}</p>
                </div>
              </li>
            </ul>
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
import { computed, nextTick, onMounted, reactive, ref } from 'vue'
import AppSelect, { type SelectOption } from '@/components/AppSelect.vue'
import {
  useWatchStore,
  WATCH_STATUS_LABEL,
  type WatchNote,
  type WatchItem,
} from '@/stores/watch'
import { useEntitiesStore } from '@/stores/entities'
import { useThesesStore, CONFIDENCE_HINT } from '@/stores/theses'
import { useToastStore } from '@/stores/toast'
import { showConfirm, showPrompt } from '@/stores/modal'
import { formatDateUtc } from '@/utils/format'

/** 一轮跟踪最多挂几个点（与 Rust `watch::MAX_ITEMS_PER_NOTE` 同一上限） */
const MAX_ITEMS = 12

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
  /** 这一轮要跟的几件事；空行由后端丢掉 */
  items: [] as string[],
})

/** 正在执行动作的条目 ID（防连点） */
const busyId = ref(0)

/**
 * 正在升级成判断的目标（`null` = 没有）
 *
 * 整条备忘与单个点共用同一块升级表单：判断句预填来源文字、置信度、
 * 关联回填三件事完全一样，渲染两份只会让措辞与校验迟早分叉。
 * `kind` 决定回填时写备忘级还是点级的 `thesis_id`。
 */
const promoteTarget = ref<{
  kind: 'note' | 'item'
  /** 备忘 ID（两种 kind 都要：回填后要刷新，且表单挂在卡片里） */
  noteId: number
  /** `kind='item'` 时是点 ID */
  itemId: number
  /** 预填用的来源文字 */
  source: string
  entityId: number
} | null>(null)
const promoteStatement = ref('')
const promoteConfidence = ref(3)
const promoteError = ref('')

/** 正在写结论的点 ID（0 = 没有） */
const notingItemId = ref(0)
const itemNoteDraft = ref('')

/** 正在补点的备忘 ID（0 = 没有） */
const addingItemNoteId = ref(0)
const newItemText = ref('')

/**
 * 两处内联编辑器的输入框
 *
 * `data-autofocus` 是 BaseModal 的约定（弹窗打开时找它聚焦），
 * 这两处在页签里、不在弹窗里，写了不生效——所以自己拿 ref 聚焦。
 * 用户点「+ 加一个点」之后就该能直接打字，不该再点一次输入框。
 */
const newItemInput = ref<HTMLTextAreaElement | null>(null)
const itemNoteInput = ref<HTMLTextAreaElement | null>(null)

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
  form.items = []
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
      // 空行交给后端丢：表单里留了空行是常事，报错等于逼用户回去删那一行
      items: form.items,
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

/** 展开整条备忘的「写成判断」 */
function openPromote(n: WatchNote) {
  if (promoteTarget.value?.kind === 'note' && promoteTarget.value.noteId === n.id) {
    promoteTarget.value = null
    return
  }
  promoteTarget.value = {
    kind: 'note',
    noteId: n.id,
    itemId: 0,
    source: n.title,
    entityId: n.entityId,
  }
  promoteStatement.value = n.title
  promoteConfidence.value = 3
  promoteError.value = ''
}

/** 展开单个点的「写成判断」 */
function openPromoteItem(n: WatchNote, it: WatchItem) {
  if (promoteTarget.value?.kind === 'item' && promoteTarget.value.itemId === it.id) {
    promoteTarget.value = null
    return
  }
  promoteTarget.value = {
    kind: 'item',
    noteId: n.id,
    itemId: it.id,
    source: it.text,
    entityId: n.entityId,
  }
  promoteStatement.value = it.text
  promoteConfidence.value = 3
  promoteError.value = ''
}

const canPromote = computed(() => promoteStatement.value.trim().length > 0)

/**
 * 立论并回填关联
 *
 * 先建论点再回填：建失败就没有可关联的东西；回填失败时判断已经存在，
 * 提示用户手动去关联比把判断删掉好——判断是更贵的东西。
 *
 * 回填按 `kind` 分流：整条走 `linkThesis`（备忘级 `thesis_id`），
 * 点走 `linkItemThesis`（点级）。点级升级**不写**备忘级字段——
 * 那会让"三个点各升一个"退化成"整条只认最后一条"。
 */
async function submitPromote(n: WatchNote) {
  const target = promoteTarget.value
  if (!target || !canPromote.value) return
  busyId.value = n.id
  promoteError.value = ''
  try {
    const thesisId = await theses.create({
      statement: promoteStatement.value.trim(),
      entityId: target.entityId,
      confidence: promoteConfidence.value,
    })
    try {
      if (target.kind === 'item') {
        await store.linkItemThesis(target.itemId, thesisId)
      } else {
        await store.linkThesis(target.noteId, thesisId)
      }
      toast.show('已立论并关联——这条备忘的来龙去脉会接进编年史')
    } catch (e) {
      toast.show(`判断已建好，但关联失败：${e instanceof Error ? e.message : String(e)}`)
    }
    promoteTarget.value = null
  } catch (e) {
    promoteError.value = e instanceof Error ? e.message : String(e)
  } finally {
    busyId.value = 0
  }
}

// ─── 跟踪点 ───────────────────────────────────────────────────────────────────

/**
 * 标已看 / 取消已看
 *
 * 取消会连带清掉结论（后端行为）。已经写了结论时先问一句：
 * 那个勾是误点的概率远低于"手滑把结论删了"。
 */
async function toggleItem(n: WatchNote, it: WatchItem) {
  const resolved = it.resolvedAt !== null
  if (resolved && it.resolvedNote) {
    const ok = await showConfirm({
      title: '取消已看',
      message: `「${it.text.slice(0, 40)}${it.text.length > 40 ? '…' : ''}」\n取消已看会把已经写下的结论一起清掉。`,
    })
    if (!ok) return
  }
  busyId.value = n.id
  try {
    await store.updateItem(it.id, { resolved: !resolved })
  } catch (e) {
    toast.show(`操作失败：${e instanceof Error ? e.message : String(e)}`)
  } finally {
    busyId.value = 0
  }
}

/** 展开「写结论」 */
function openItemNote(it: WatchItem) {
  if (notingItemId.value === it.id) {
    notingItemId.value = 0
    return
  }
  notingItemId.value = it.id
  itemNoteDraft.value = it.resolvedNote
  void nextTick(() => itemNoteInput.value?.focus())
}

/**
 * 存结论
 *
 * 写结论**不等于**标已看：有人是先写下"还没出结果"再等下一次。
 * 两种状态各自独立，用户想怎么记就怎么记。
 */
async function saveItemNote(n: WatchNote, it: WatchItem) {
  busyId.value = n.id
  try {
    await store.updateItem(it.id, { resolved_note: itemNoteDraft.value })
    notingItemId.value = 0
  } catch (e) {
    toast.show(`保存失败：${e instanceof Error ? e.message : String(e)}`)
  } finally {
    busyId.value = 0
  }
}

/** 展开「加一个点」 */
function openAddItem(n: WatchNote) {
  addingItemNoteId.value = n.id
  newItemText.value = ''
  void nextTick(() => newItemInput.value?.focus())
}

async function submitAddItem(n: WatchNote) {
  const text = newItemText.value.trim()
  if (!text) return
  busyId.value = n.id
  try {
    await store.addItem({ note_id: n.id, text })
    newItemText.value = ''
    addingItemNoteId.value = 0
  } catch (e) {
    toast.show(`加不进去：${e instanceof Error ? e.message : String(e)}`)
  } finally {
    busyId.value = 0
  }
}

/**
 * 删掉一个点
 *
 * 点没有"不跟了"档：删掉就是删掉，所以要二次确认。
 * 已经升级成判断的点，删点**不删判断**——判断是更贵的东西。
 */
async function removeItem(n: WatchNote, it: WatchItem) {
  const ok = await showConfirm({
    title: '删掉这个点',
    message:
      `「${it.text.slice(0, 40)}${it.text.length > 40 ? '…' : ''}」` +
      (it.thesisId ? '\n已经升级出去的判断不受影响。' : '\n删除后无法恢复。'),
  })
  if (!ok) return
  busyId.value = n.id
  try {
    await store.removeItem(it.id)
  } catch (e) {
    toast.show(`删除失败：${e instanceof Error ? e.message : String(e)}`)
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
  font-size: var(--fs-modal-body);
  line-height: var(--lh-modal-body);
  color: var(--text-secondary);
}
.wn-tip b {
  font-weight: 500;
  color: var(--text-primary);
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
  font-size: var(--fs-modal-label);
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
/* 记录时间：中性色、不加底色——它只是"这条是什么时候留下的"，
   不能与到期徽标抢注意力（逾期/今天到期才是要行动的那一档）。 */
.wn-at {
  flex-shrink: 0;
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
  white-space: nowrap;
  font-variant-numeric: tabular-nums;
}
.wn-title {
  margin: var(--sp-2) 0 0;
  font-size: var(--fs-modal-body);
  line-height: 1.55;
  color: var(--text-primary);
  /* 标题与详情都是多行输入，换行必须显示出来 */
  white-space: pre-wrap;
}
.wn-detail {
  margin: var(--sp-1) 0 0;
  font-size: var(--fs-modal-label);
  line-height: 1.6;
  color: var(--text-secondary);
  white-space: pre-wrap;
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

/* ─── 跟踪点 ───
   点的视觉层级必须低于备忘标题：它们是"这轮要看的几件事"，
   不是六条并列的备忘。缩进 + 左侧勾选框 + 小一号字三样一起降级。 */
.wn-items {
  margin: var(--sp-2) 0 0;
  padding: 0;
  list-style: none;
  display: flex;
  flex-direction: column;
  gap: var(--sp-1);
}
.wn-item-row {
  display: flex;
  align-items: flex-start;
  gap: var(--sp-2);
  padding: var(--sp-1) var(--sp-2);
  border-radius: var(--r-sm);
  background: var(--surface-sunken, transparent);
}
.wn-item-row.is-done .wn-item-text {
  color: var(--text-tertiary);
}
.wn-check {
  flex: 0 0 auto;
  width: 16px;
  height: 16px;
  margin-top: 2px;
  padding: 0;
  border: 1px solid var(--border);
  border-radius: 3px;
  background: var(--surface);
  color: var(--text-primary);
  font-size: 11px;
  line-height: 1;
  cursor: pointer;
}
.wn-check[aria-pressed='true'] {
  border-color: var(--primary);
  background: var(--primary-tint);
}
.wn-check:disabled {
  cursor: default;
  opacity: 0.5;
}
/* 已落幕区里的勾选框是画出来的，不是按钮：历史只读 */
.wn-check.is-static {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: default;
}
.wn-item-body {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.wn-item-text {
  font-size: var(--fs-modal-label);
  line-height: 1.55;
  color: var(--text-primary);
  white-space: pre-wrap;
}
.wn-item-linked {
  align-self: flex-start;
  padding: 0 6px;
  border-radius: 999px;
  font-size: var(--fs-modal-meta);
  background: color-mix(in srgb, var(--primary) 12%, transparent);
  color: var(--text-secondary);
}
/* 点级时间：与「已写成判断」同档的小字，但不带底色——
   时间是背景信息，徽标是状态。 */
.wn-item-at {
  align-self: flex-start;
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
  white-space: nowrap;
  font-variant-numeric: tabular-nums;
}
.wn-item-note {
  margin: 0;
  font-size: var(--fs-modal-meta);
  line-height: 1.6;
  color: var(--text-secondary);
  white-space: pre-wrap;
}
.wn-item-noting {
  display: flex;
  flex-direction: column;
  gap: var(--sp-1);
  margin-top: var(--sp-1);
}
.wn-item-noting-actions {
  display: flex;
  justify-content: flex-end;
  gap: var(--sp-1);
}
.wn-item-add {
  display: flex;
  align-items: flex-start;
  gap: var(--sp-1);
  margin-top: var(--sp-2);
}
.wn-item-add .form-input {
  flex: 1 1 auto;
  min-width: 0;
}
.wn-add-item {
  align-self: flex-start;
  margin-top: var(--sp-2);
}
/* 新建表单里的点草稿：序号 + 输入 + 去掉 */
.wn-item-draft {
  display: flex;
  align-items: flex-start;
  gap: var(--sp-1);
  margin-top: var(--sp-1);
}
.wn-item-draft .form-input {
  flex: 1 1 auto;
  min-width: 0;
}
.wn-item-no {
  flex: 0 0 auto;
  width: 1.5em;
  padding-top: 8px;
  text-align: right;
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
}
.wn-promote-from {
  margin: 0;
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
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
